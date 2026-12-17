//! napi-rs native bindings — the in-process JS SDK for csp (`@pleaseai/csp-sdk`).
//!
//! This is the **library** distribution channel: it binds the `crates/csp` core
//! directly so JS callers run hybrid code search in-process (no subprocess, no
//! JSON round-trip), returning native objects. It is separate from the CLI/MCP
//! launcher under `npm/`, which execs the standalone `csp` binary.
//!
//! The public surface mirrors the README library contract: a `CspIndex` class
//! with `fromPath` / `fromGit` / `loadFromDisk` factories, a `merge` combinator
//! for multi-repo search, and `search` / `findRelated` / `save` / `stats`
//! methods plus a `sources` getter, over camelCase `Chunk` /
//! `SearchResult` shapes. The call-graph queries `definitions` / `neighbors` /
//! `impact` return camelCase `DefResult` / `NeighborsResult` / `ImpactResult`
//! shapes. napi-rs converts Rust `snake_case` identifiers to JS
//! `camelCase` automatically (so `file_path` → `filePath`, `from_path` →
//! `fromPath`).
//!
//! The build entrypoints (`fromPath` / `fromGit` / `loadFromDisk`) do heavy work
//! — file walking, embedding, and (for git) a network clone — so they run on the
//! libuv worker pool via napi [`AsyncTask`] and resolve a `Promise`; they do NOT
//! block the Node event loop. `merge` (in-memory, no I/O), the per-query methods
//! (`search` / `findRelated` / `definitions` / `neighbors` / `impact` / `stats`)
//! and `save` stay synchronous: they are fast and/or borrow `&self`,
//! which cannot cross to a worker thread without cloning the whole index.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use indexmap::IndexMap;
use napi::bindgen_prelude::*;
use napi::Task;
use napi_derive::napi;

use csp::indexing::index::{
    CspIndex as CoreIndex, LoadOptions as CoreLoadOptions, QueryOptions as CoreQueryOptions,
};
use csp::search::SearchResult as CoreSearchResult;
use csp::types::{chunk_location, Chunk as CoreChunk, ContentType as CoreContentType};

mod graph;

use graph::{impact_for, neighbors_for, to_js_def_result};
pub use graph::{
    CallEntry, DefResult, FileNeighbors, ImpactEntry, ImpactGroup, ImpactOptions, ImpactResult,
    NeighborsGroup, NeighborsOptions, NeighborsResult, SymbolLocation, SymbolTarget, Via,
};

/// Content type for indexing / search-pipeline selection. Mirrors the README
/// `ContentType` enum (`Code | Docs | Config`).
#[napi]
pub enum ContentType {
    Code,
    Docs,
    Config,
}

/// Build/load options shared by `fromPath` / `fromGit`.
#[napi(object)]
pub struct LoadOptions {
    /// Path to a Model2Vec model directory; omit to use the bundled default.
    pub model_path: Option<String>,
    /// Content types to index; omit for the default set.
    pub content: Option<Vec<ContentType>>,
    /// `fromPath` only: a directory holding an index persisted with `save`. When
    /// it is compatible, unchanged files are reused from it and only changed
    /// files are re-chunked and re-embedded; otherwise the index is fully
    /// rebuilt. It is only read; persist the result with `save(dir)`.
    /// `fromGit` rejects it.
    pub index_dir: Option<String>,
}

/// Query options for `search` / `findRelated`.
#[napi(object)]
pub struct QueryOptions {
    /// Maximum number of results to return.
    pub top_k: Option<u32>,
    /// Restrict results to these languages.
    pub filter_languages: Option<Vec<String>>,
    /// Restrict results to chunks whose path matches one of these substrings.
    pub filter_paths: Option<Vec<String>>,
}

/// A single indexable unit of code (camelCase JS shape, with derived `location`).
#[napi(object)]
pub struct Chunk {
    pub content: String,
    pub file_path: String,
    pub start_line: u32,
    pub end_line: u32,
    pub language: Option<String>,
    /// `filePath:startLine-endLine`.
    pub location: String,
}

/// A scored search result.
#[napi(object)]
pub struct SearchResult {
    pub chunk: Chunk,
    pub score: f64,
}

/// Aggregate index statistics.
#[napi(object)]
pub struct IndexStats {
    pub indexed_files: u32,
    pub total_chunks: u32,
    /// language → chunk count.
    pub languages: HashMap<String, u32>,
}

/// One input to `CspIndex.merge`: an index and the source it was built from.
#[napi(object, object_to_js = false)]
pub struct MergePart {
    /// The local path or git URL `index` was built from.
    pub source: String,
    pub index: ClassInstance<CspIndex>,
}

/// Hybrid (dense + learned sparse) code-search index.
#[napi(js_name = "CspIndex")]
pub struct CspIndex {
    // `Arc` so a future async `search` / `find_related` can hand a cheap shared
    // handle to a libuv worker thread instead of cloning the whole index.
    inner: Arc<CoreIndex>,
}

#[napi]
impl CspIndex {
    /// Build an index from a local directory. Resolves a `Promise<CspIndex>`
    /// (the file walk + embedding runs on a worker thread).
    #[napi(ts_return_type = "Promise<CspIndex>")]
    pub fn from_path(path: String, options: Option<LoadOptions>) -> AsyncTask<BuildFromPath> {
        AsyncTask::new(BuildFromPath { path, options })
    }

    /// Build an index from a remote git URL (shallow clone into a temp dir).
    /// Resolves a `Promise<CspIndex>` (clone + build runs on a worker thread).
    #[napi(ts_return_type = "Promise<CspIndex>")]
    pub fn from_git(
        url: String,
        options: Option<LoadOptions>,
        git_ref: Option<String>,
    ) -> AsyncTask<BuildFromGit> {
        AsyncTask::new(BuildFromGit {
            url,
            options,
            git_ref,
        })
    }

    /// Load an index previously persisted with `save`. Resolves a
    /// `Promise<CspIndex>` (disk read runs on a worker thread).
    #[napi(ts_return_type = "Promise<CspIndex>")]
    pub fn load_from_disk(dir: String) -> AsyncTask<LoadFromDisk> {
        AsyncTask::new(LoadFromDisk { dir })
    }

    /// Merge indexes built from several repos into one that searches them
    /// together. Each part's chunk paths become `"{label}/{path}"`, where the
    /// label is the source's basename (`-2`, `-3`, … on a repeated name);
    /// `sources` maps each label back to its source. The inputs are copied and
    /// stay usable. Throws on an empty list, the same repo twice, or indexes
    /// built with different models or sparse retrievers. The merged index lives
    /// in memory only: `save` throws on it.
    #[napi]
    pub fn merge(parts: Vec<MergePart>) -> Result<CspIndex> {
        let parts = parts.into_iter().map(|p| (p.source, p.index.inner.clone()));
        merge_parts(parts.collect()).map_err(to_napi_err)
    }

    /// A merged index's repo labels mapped to their sources, in merge order;
    /// empty for a single-source index. JS lists integer-like keys (a repo
    /// named `123`) first, ahead of that order.
    #[napi(getter)]
    pub fn sources(&self) -> IndexMap<String, String> {
        self.inner.sources.clone()
    }

    /// Hybrid search over the indexed chunks.
    #[napi]
    pub fn search(&self, query: String, options: Option<QueryOptions>) -> Vec<SearchResult> {
        self.inner
            .search(&query, &to_core_query_options(options))
            .iter()
            .map(to_js_result)
            .collect()
    }

    /// Find chunks similar to a seed chunk, excluding the seed itself.
    #[napi]
    pub fn find_related(&self, seed: Chunk, options: Option<QueryOptions>) -> Vec<SearchResult> {
        self.inner
            .find_related(&to_core_chunk(seed), &to_core_query_options(options))
            .iter()
            .map(to_js_result)
            .collect()
    }

    /// Where `name` is defined, across the whole index (exact match).
    #[napi]
    pub fn definitions(&self, name: String) -> DefResult {
        to_js_def_result(self.inner.definitions(&name))
    }

    /// Direct callers, callees, tests and imports of the target. Throws on a
    /// target that is not exactly `{ name }` or `{ filePath, line }`, and on a
    /// `limit` below 1.
    #[napi]
    pub fn neighbors(
        &self,
        target: SymbolTarget,
        options: Option<NeighborsOptions>,
    ) -> Result<NeighborsResult> {
        neighbors_for(&self.inner, target, options).map_err(to_napi_err)
    }

    /// Transitive callers of the target: what may break when it changes.
    /// Throws on a bad target, a `depth` outside 1 to 10, a `minConfidence`
    /// outside 0 to 1, or a `limit` below 1.
    #[napi]
    pub fn impact(
        &self,
        target: SymbolTarget,
        options: Option<ImpactOptions>,
    ) -> Result<ImpactResult> {
        impact_for(&self.inner, target, options).map_err(to_napi_err)
    }

    /// Persist the index to a directory.
    #[napi]
    pub fn save(&self, dir: String, content_hash: Option<String>) -> Result<()> {
        self.inner
            .save(Path::new(&dir), content_hash.as_deref())
            .map_err(to_napi_err)
    }

    /// Aggregate index statistics.
    #[napi]
    pub fn stats(&self) -> IndexStats {
        let s = self.inner.stats();
        IndexStats {
            indexed_files: s.indexed_files as u32,
            total_chunks: s.total_chunks as u32,
            languages: s
                .languages
                .into_iter()
                .map(|(lang, count)| (lang, count as u32))
                .collect(),
        }
    }
}

// --- async build tasks (run on the libuv worker pool) ---
//
// Each holds owned inputs, runs the blocking core call in `compute`, and wraps
// the resulting core index in the JS `CspIndex` class in `resolve`. `options`
// is `take`n in `compute` (it runs once), avoiding a needless clone.

/// Backs `CspIndex.fromPath`.
pub struct BuildFromPath {
    path: String,
    options: Option<LoadOptions>,
}

impl Task for BuildFromPath {
    type Output = CoreIndex;
    type JsValue = CspIndex;

    fn compute(&mut self) -> Result<Self::Output> {
        build_from_path(&self.path, self.options.take()).map_err(to_napi_err)
    }

    fn resolve(&mut self, _env: Env, output: Self::Output) -> Result<Self::JsValue> {
        Ok(CspIndex {
            inner: Arc::new(output),
        })
    }
}

/// Backs `CspIndex.fromGit`.
pub struct BuildFromGit {
    url: String,
    options: Option<LoadOptions>,
    git_ref: Option<String>,
}

impl Task for BuildFromGit {
    type Output = CoreIndex;
    type JsValue = CspIndex;

    fn compute(&mut self) -> Result<Self::Output> {
        build_from_git(&self.url, self.options.take(), self.git_ref.as_deref()).map_err(to_napi_err)
    }

    fn resolve(&mut self, _env: Env, output: Self::Output) -> Result<Self::JsValue> {
        Ok(CspIndex {
            inner: Arc::new(output),
        })
    }
}

/// Backs `CspIndex.loadFromDisk`.
pub struct LoadFromDisk {
    dir: String,
}

impl Task for LoadFromDisk {
    type Output = CoreIndex;
    type JsValue = CspIndex;

    fn compute(&mut self) -> Result<Self::Output> {
        CoreIndex::load_from_disk(Path::new(&self.dir)).map_err(to_napi_err)
    }

    fn resolve(&mut self, _env: Env, output: Self::Output) -> Result<Self::JsValue> {
        Ok(CspIndex {
            inner: Arc::new(output),
        })
    }
}

// --- build dispatch (plain Rust, so it is unit-testable without a JS runtime) ---

/// `fromPath`: seed from `indexDir` when it is set, else a plain build.
fn build_from_path(
    path: &str,
    mut options: Option<LoadOptions>,
) -> std::result::Result<CoreIndex, String> {
    let index_dir = options.as_mut().and_then(|o| o.index_dir.take());
    let path = Path::new(path);
    let core_options = to_core_load_options(options);
    match index_dir {
        Some(dir) => CoreIndex::from_path_incremental(path, &core_options, Path::new(&dir)),
        None => CoreIndex::from_path(path, &core_options),
    }
}

/// `merge`: clones each part, since its JS handle keeps it alive and usable.
fn merge_parts(parts: Vec<(String, Arc<CoreIndex>)>) -> std::result::Result<CspIndex, String> {
    let parts = parts
        .into_iter()
        .map(|(source, index)| (source, Arc::unwrap_or_clone(index)))
        .collect();
    CoreIndex::merge(parts).map(|merged| CspIndex {
        inner: Arc::new(merged),
    })
}

/// `fromGit`: rejects `indexDir` (before cloning) rather than ignoring it.
fn build_from_git(
    url: &str,
    options: Option<LoadOptions>,
    git_ref: Option<&str>,
) -> std::result::Result<CoreIndex, String> {
    if options.as_ref().is_some_and(|o| o.index_dir.is_some()) {
        return Err(
            "fromGit does not support `indexDir`; it always builds the clone from scratch"
                .to_string(),
        );
    }
    CoreIndex::from_git(url, &to_core_load_options(options), git_ref)
}

// --- conversions between the JS-facing and core types ---

fn to_napi_err(message: String) -> Error {
    Error::from_reason(message)
}

fn to_core_content(content: &ContentType) -> CoreContentType {
    match content {
        ContentType::Code => CoreContentType::Code,
        ContentType::Docs => CoreContentType::Docs,
        ContentType::Config => CoreContentType::Config,
    }
}

fn to_core_load_options(options: Option<LoadOptions>) -> CoreLoadOptions {
    match options {
        None => CoreLoadOptions::default(),
        Some(o) => CoreLoadOptions {
            model_path: o.model_path,
            content: o
                .content
                .map(|types| types.iter().map(to_core_content).collect()),
        },
    }
}

fn to_core_query_options(options: Option<QueryOptions>) -> CoreQueryOptions {
    match options {
        None => CoreQueryOptions::default(),
        Some(o) => CoreQueryOptions {
            top_k: o.top_k.map(|n| n as usize),
            filter_languages: o.filter_languages,
            filter_paths: o.filter_paths,
        },
    }
}

fn to_core_chunk(chunk: Chunk) -> CoreChunk {
    // `location` is derived; never trusted on the way in.
    CoreChunk {
        content: chunk.content,
        file_path: chunk.file_path,
        start_line: chunk.start_line,
        end_line: chunk.end_line,
        language: chunk.language,
        definitions: None,
    }
}

fn to_js_chunk(chunk: &CoreChunk) -> Chunk {
    Chunk {
        content: chunk.content.clone(),
        file_path: chunk.file_path.clone(),
        start_line: chunk.start_line,
        end_line: chunk.end_line,
        language: chunk.language.clone(),
        location: chunk_location(chunk),
    }
}

fn to_js_result(result: &CoreSearchResult) -> SearchResult {
    SearchResult {
        chunk: to_js_chunk(&result.chunk),
        score: result.score,
    }
}

#[cfg(test)]
mod tests;
