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

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Arc;

use indexmap::IndexMap;
use napi::bindgen_prelude::*;
use napi::Task;
use napi_derive::napi;

use csp::graph::{
    CallEntry as CoreCallEntry, DefResult as CoreDefResult, FileNeighbors as CoreFileNeighbors,
    ImpactEntry as CoreImpactEntry, ImpactGroup as CoreImpactGroup,
    ImpactOptions as CoreImpactOptions, ImpactResult as CoreImpactResult,
    NeighborsGroup as CoreNeighborsGroup, NeighborsResult as CoreNeighborsResult,
    SymbolLocation as CoreSymbolLocation, SymbolTarget as CoreSymbolTarget, Via as CoreVia,
};
use csp::indexing::index::{
    CspIndex as CoreIndex, LoadOptions as CoreLoadOptions, QueryOptions as CoreQueryOptions,
};
use csp::search::SearchResult as CoreSearchResult;
use csp::types::{chunk_location, Chunk as CoreChunk, ContentType as CoreContentType};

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

/// What a graph query is about: a symbol `name`, or a `filePath` and `line`
/// inside an indexed file. Pass exactly one of the two forms.
#[napi(object)]
pub struct SymbolTarget {
    pub name: Option<String>,
    pub file_path: Option<String>,
    pub line: Option<f64>,
}

/// Options for `neighbors`.
#[napi(object)]
pub struct NeighborsOptions {
    /// Maximum entries per list (default 50, at least 1).
    pub limit: Option<f64>,
}

/// Options for `impact`.
#[napi(object)]
pub struct ImpactOptions {
    /// How many caller hops to walk, 1 to 10 (default 3).
    pub depth: Option<f64>,
    /// Lowest edge confidence followed, 0 to 1 (default 0.8).
    pub min_confidence: Option<f64>,
    /// Maximum callers per definition (default 50, at least 1).
    pub limit: Option<f64>,
}

/// A symbol definition.
#[napi(object)]
pub struct SymbolLocation {
    pub name: String,
    pub kind: String,
    pub file_path: String,
    pub line: u32,
    pub start_line: u32,
    pub end_line: u32,
}

/// A caller, callee or test that reaches a symbol.
#[napi(object)]
pub struct CallEntry {
    pub name: Option<String>,
    pub kind: Option<String>,
    pub file_path: String,
    pub line: u32,
    pub start_line: u32,
    pub end_line: u32,
    pub call_line: u32,
    pub confidence: f64,
}

/// Result of `definitions`.
#[napi(object)]
pub struct DefResult {
    pub name: String,
    pub definitions: Vec<SymbolLocation>,
    pub message: Option<String>,
}

/// One definition with its direct callers, callees, tests and imports.
#[napi(object)]
pub struct NeighborsGroup {
    pub definition: SymbolLocation,
    pub callers: Vec<CallEntry>,
    pub callees: Vec<CallEntry>,
    pub tests: Vec<CallEntry>,
    pub imports: Vec<String>,
    pub imported_by: Vec<String>,
    /// List name (`callers`, `callees`, `tests`, `imports`, `importedBy`) →
    /// entries cut by the limit; empty when nothing was cut.
    pub omitted: IndexMap<String, u32>,
}

/// A file's imports, for a location target that is not inside any symbol.
#[napi(object)]
pub struct FileNeighbors {
    pub file_path: String,
    pub imports: Vec<String>,
    pub imported_by: Vec<String>,
    /// Same keys as `NeighborsGroup.omitted` (`imports`, `importedBy`).
    pub omitted: IndexMap<String, u32>,
}

/// Result of `neighbors`.
#[napi(object)]
pub struct NeighborsResult {
    pub target: SymbolTarget,
    pub groups: Vec<NeighborsGroup>,
    pub file: Option<FileNeighbors>,
    pub message: Option<String>,
}

/// The symbol an impact entry reaches the target through.
#[napi(object)]
pub struct Via {
    pub name: String,
    pub file_path: String,
    pub line: u32,
}

/// A transitive caller: every `CallEntry` field plus its hop distance.
#[napi(object)]
pub struct ImpactEntry {
    pub name: Option<String>,
    pub kind: Option<String>,
    pub file_path: String,
    pub line: u32,
    pub start_line: u32,
    pub end_line: u32,
    pub call_line: u32,
    pub confidence: f64,
    pub distance: u32,
    /// The caller lives in a test file.
    pub test: bool,
    pub via: Via,
}

/// One definition with its transitive callers.
#[napi(object)]
pub struct ImpactGroup {
    pub definition: SymbolLocation,
    pub callers: Vec<ImpactEntry>,
    /// Callers cut by the limit; 0 when nothing was cut.
    pub omitted: u32,
}

/// Result of `impact`, with the defaults filled in.
#[napi(object)]
pub struct ImpactResult {
    pub target: SymbolTarget,
    pub depth: u32,
    pub min_confidence: f64,
    pub limit: i64,
    pub groups: Vec<ImpactGroup>,
    pub message: Option<String>,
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

// --- graph query dispatch and conversions (plain Rust, unit-testable) ---

const TARGET_MESSAGE: &str = "Pass either name, or filePath and line.";

fn neighbors_for(
    index: &CoreIndex,
    target: SymbolTarget,
    options: Option<NeighborsOptions>,
) -> std::result::Result<NeighborsResult, String> {
    let target = to_core_target(target)?;
    let limit = to_core_limit(options.and_then(|o| o.limit))?;
    index.neighbors(&target, limit).map(to_js_neighbors_result)
}

fn impact_for(
    index: &CoreIndex,
    target: SymbolTarget,
    options: Option<ImpactOptions>,
) -> std::result::Result<ImpactResult, String> {
    let target = to_core_target(target)?;
    let options = options.unwrap_or(ImpactOptions {
        depth: None,
        min_confidence: None,
        limit: None,
    });
    let core_options = CoreImpactOptions {
        depth: options.depth.map(|d| to_integer("depth", d)).transpose()?,
        min_confidence: options.min_confidence,
        limit: to_core_limit(options.limit)?,
    };
    index
        .impact(&target, &core_options)
        .map(to_js_impact_result)
}

/// Exactly `{ name }` alone, or `{ filePath, line }` together.
fn to_core_target(target: SymbolTarget) -> std::result::Result<CoreSymbolTarget, String> {
    match (target.name, target.file_path, target.line) {
        (Some(name), None, None) => Ok(CoreSymbolTarget::Name(name)),
        (None, Some(file_path), Some(line)) => Ok(CoreSymbolTarget::Location {
            file_path,
            line: to_integer("line", line)?,
        }),
        _ => Err(TARGET_MESSAGE.to_string()),
    }
}

/// Largest integer a JS number holds exactly (`Number.MAX_SAFE_INTEGER`).
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

/// A JS number accepted as an integer: rejects NaN, infinities, fractions and
/// magnitudes beyond `Number.MAX_SAFE_INTEGER` instead of silently truncating,
/// zeroing or saturating them. Messages spell NaN and ±Infinity the way JS
/// does; other values print in plain decimal.
fn to_integer(name: &str, value: f64) -> std::result::Result<i64, String> {
    if value.is_finite() && value.fract() == 0.0 && value.abs() <= MAX_SAFE_INTEGER {
        return Ok(value as i64);
    }
    let shown = if value.is_nan() {
        "NaN".to_string()
    } else if value.is_infinite() {
        if value > 0.0 { "Infinity" } else { "-Infinity" }.to_string()
    } else {
        value.to_string()
    };
    Err(format!("{name} must be an integer, got {shown}"))
}

/// A `limit` taken as a signed integer so a negative one is rejected, not
/// wrapped to a huge unsigned value. 0 passes through; the core rejects it.
fn to_core_limit(limit: Option<f64>) -> std::result::Result<Option<usize>, String> {
    match limit.map(|v| to_integer("limit", v)).transpose()? {
        Some(n) if n < 0 => Err(format!("limit must be at least 1, got {n}")),
        other => Ok(other.map(|n| n as usize)),
    }
}

/// Core `omitted` keys are snake_case list names; JS uses `importedBy`.
fn to_js_omitted(omitted: BTreeMap<String, usize>) -> IndexMap<String, u32> {
    omitted
        .into_iter()
        .map(|(key, count)| {
            let key = if key == "imported_by" {
                "importedBy".to_string()
            } else {
                key
            };
            (key, count as u32)
        })
        .collect()
}

fn to_js_target(target: CoreSymbolTarget) -> SymbolTarget {
    match target {
        CoreSymbolTarget::Name(name) => SymbolTarget {
            name: Some(name),
            file_path: None,
            line: None,
        },
        CoreSymbolTarget::Location { file_path, line } => SymbolTarget {
            name: None,
            file_path: Some(file_path),
            line: Some(line as f64),
        },
    }
}

fn to_js_location(location: CoreSymbolLocation) -> SymbolLocation {
    SymbolLocation {
        name: location.name,
        kind: location.kind,
        file_path: location.file_path,
        line: location.line,
        start_line: location.start_line,
        end_line: location.end_line,
    }
}

fn to_js_call_entry(entry: CoreCallEntry) -> CallEntry {
    CallEntry {
        name: entry.name,
        kind: entry.kind,
        file_path: entry.file_path,
        line: entry.line,
        start_line: entry.start_line,
        end_line: entry.end_line,
        call_line: entry.call_line,
        confidence: entry.confidence,
    }
}

fn to_js_def_result(result: CoreDefResult) -> DefResult {
    DefResult {
        name: result.name,
        definitions: result.definitions.into_iter().map(to_js_location).collect(),
        message: result.message,
    }
}

fn to_js_neighbors_group(group: CoreNeighborsGroup) -> NeighborsGroup {
    NeighborsGroup {
        definition: to_js_location(group.definition),
        callers: group.callers.into_iter().map(to_js_call_entry).collect(),
        callees: group.callees.into_iter().map(to_js_call_entry).collect(),
        tests: group.tests.into_iter().map(to_js_call_entry).collect(),
        imports: group.imports,
        imported_by: group.imported_by,
        omitted: to_js_omitted(group.omitted),
    }
}

fn to_js_file_neighbors(file: CoreFileNeighbors) -> FileNeighbors {
    FileNeighbors {
        file_path: file.file_path,
        imports: file.imports,
        imported_by: file.imported_by,
        omitted: to_js_omitted(file.omitted),
    }
}

fn to_js_neighbors_result(result: CoreNeighborsResult) -> NeighborsResult {
    NeighborsResult {
        target: to_js_target(result.target),
        groups: result
            .groups
            .into_iter()
            .map(to_js_neighbors_group)
            .collect(),
        file: result.file.map(to_js_file_neighbors),
        message: result.message,
    }
}

fn to_js_via(via: CoreVia) -> Via {
    Via {
        name: via.name,
        file_path: via.file_path,
        line: via.line,
    }
}

fn to_js_impact_entry(entry: CoreImpactEntry) -> ImpactEntry {
    let caller = entry.caller;
    ImpactEntry {
        name: caller.name,
        kind: caller.kind,
        file_path: caller.file_path,
        line: caller.line,
        start_line: caller.start_line,
        end_line: caller.end_line,
        call_line: caller.call_line,
        confidence: caller.confidence,
        distance: entry.distance,
        test: entry.test,
        via: to_js_via(entry.via),
    }
}

fn to_js_impact_group(group: CoreImpactGroup) -> ImpactGroup {
    ImpactGroup {
        definition: to_js_location(group.definition),
        callers: group.callers.into_iter().map(to_js_impact_entry).collect(),
        omitted: group.omitted as u32,
    }
}

fn to_js_impact_result(result: CoreImpactResult) -> ImpactResult {
    ImpactResult {
        target: to_js_target(result.target),
        depth: result.depth,
        min_confidence: result.min_confidence,
        limit: i64::try_from(result.limit).unwrap_or(i64::MAX),
        groups: result.groups.into_iter().map(to_js_impact_group).collect(),
        message: result.message,
    }
}

#[cfg(test)]
mod tests;
