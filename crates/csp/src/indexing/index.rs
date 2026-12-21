//! `CspIndex` — the hybrid (dense + sparse) search orchestrator. Port of semble
//! `index/index.py`.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use indexmap::IndexMap;

use crate::chunking::source::DESIRED_CHUNK_LENGTH_CHARS;
use crate::graph::{
    resolve, CallGraph, DefResult, FileGraphs, ImpactOptions, ImpactResult, NeighborsResult,
    SymbolTarget,
};
use crate::indexing::cache::sha256_hex;
use crate::indexing::cache_orchestrator::load_previous_for_incremental;
use crate::indexing::create::{create_index_from_path, CreateIndexOptions};
use crate::indexing::dense::{load_model, make_stub_model, Model, SelectableBasicBackend};
use crate::indexing::file_sizes::FileSizes;
use crate::indexing::grammars::chunker_fingerprint;
use crate::indexing::lexical::{load_retriever, retriever_for_manifest, LexicalIndex, Retriever};
use crate::indexing::types::{validate_graph_keys, validate_layout, FileManifest, PreviousIndex};
use crate::search::{
    search as run_search, search_traced, SearchOptions as RunSearchOptions, SearchResult,
};
use crate::shape::ShapeOptions;
use crate::types::{Chunk, ContentType, IndexStats};

/// On-disk index schema version. Bump when the persisted layout changes so
/// older caches are rebuilt rather than misread. v2: per-file `files` manifest
/// and id-keyed `bm25.json` (upstream #225). v3: Shimmer `sparse_index.bin` or
/// the BM25 fallback, recorded as `retriever` / `sparseModelId` (upstream #341).
/// v4: `chunkerFingerprint` and per-file `missingGrammar` (#94). v5: a per-file
/// `slot` on every `chunks.json` entry, so a load detects swapped chunks that
/// share a `startLine` (#168). v6: each chunk's extracted `definitions` in
/// `chunks.json`, read by the definition boosts (#131). v7: per-file call-graph
/// facts in `graph.json` (#132). v8: call qualifiers, symbol owners and import
/// aliases in `graph.json` (#275). v9: receiver bindings in `graph.json` (#275).
/// v10: C and C++ function spans cover the body, so a body call names its
/// function as the caller (#294). v11: a C++ `T x(args);` local binds its type
/// and is no function symbol, and a `.h` file holding C++ takes its graph facts
/// from a C++ parse (#297). v12: a C++ function symbol's normalized parameter
/// signature (`sig` in `graph.json`), so a declaration pairs with the
/// definition of its own overload (#301). v13: a Swift method, initializer,
/// deinitializer or subscript spans its own declaration rather than its whole
/// type, so a body call names its member as the caller (#293).
pub const INDEX_SCHEMA_VERSION: u32 = 13;

/// Default content selection (code-only).
pub const DEFAULT_CONTENT: &[ContentType] = &[ContentType::Code];

/// Default result count when `top_k` is omitted.
const DEFAULT_TOP_K: usize = 5;

mod chunks_file;
mod graph_file;
mod manifest;
mod merge;
mod model_kind;
pub use manifest::{parse_manifest, CacheKeyInputs, IndexManifest};

/// Query options for [`CspIndex::search`] / [`CspIndex::find_related`].
#[derive(Debug, Clone, Default)]
pub struct QueryOptions {
    pub top_k: Option<usize>,
    pub filter_languages: Option<Vec<String>>,
    pub filter_paths: Option<Vec<String>>,
}

/// Build/load options shared by `from_path` / `from_git`.
#[derive(Debug, Clone, Default)]
pub struct LoadOptions {
    pub model_path: Option<String>,
    pub content: Option<Vec<ContentType>>,
}

/// Fully built index state.
pub struct CspIndexState {
    pub model: Model,
    pub sparse_index: LexicalIndex,
    /// Sparse model of a Shimmer `sparse_index` (`None` for BM25).
    pub sparse_model_id: Option<String>,
    pub semantic_index: SelectableBasicBackend,
    pub chunks: Vec<Chunk>,
    pub model_path: String,
    pub root: Option<String>,
    pub content: Vec<ContentType>,
    /// Per-file content hash + chunk range (empty for hand-built fixtures).
    pub files: FileManifest,
    /// Per-file call-graph facts (#132), keyed like `files` (empty for
    /// hand-built fixtures: then the index has no call graph).
    pub graph: FileGraphs,
}

/// Hybrid (dense + sparse) code search index.
#[derive(Debug, Clone)]
pub struct CspIndex {
    pub model: Model,
    /// The lexical leg: Shimmer, or the BM25 offline fallback.
    pub sparse_index: LexicalIndex,
    /// Sparse model of a Shimmer `sparse_index` (`None` for BM25).
    pub sparse_model_id: Option<String>,
    pub semantic_index: SelectableBasicBackend,
    pub chunks: Vec<Chunk>,
    pub model_path: String,
    pub root: Option<String>,
    pub content: Vec<ContentType>,
    /// Per-file content hash + chunk range, used for incremental reindexing.
    pub files: FileManifest,
    /// Per-file sizes (repo-relative path → bytes) for
    /// token-savings telemetry, as `files` recorded them at build time.
    /// Derived metadata, not part of [`CspIndexState`].
    pub file_sizes: FileSizes,
    /// Repo label → source (local path or git URL), in sorted source order.
    /// Set only on an index built by [`merge`](Self::merge), whose chunk paths
    /// are `"{label}/{path}"`; empty otherwise.
    pub sources: IndexMap<String, String>,
    /// Per-file call-graph facts (#132), persisted as `graph.json`.
    pub graph: FileGraphs,
    /// The call graph resolved from [`graph`](Self::graph) over the whole
    /// index. Derived: rebuilt whenever the index is built, loaded or merged.
    pub call_graph: Arc<CallGraph>,
}

/// The caller's content selection, or [`DEFAULT_CONTENT`] when none was given.
/// Does not dedup or reorder; cache keys canonicalize with
/// [`ContentType::normalize`].
pub(crate) fn content_or_default(content: Option<Vec<ContentType>>) -> Vec<ContentType> {
    content.unwrap_or_else(|| DEFAULT_CONTENT.to_vec())
}

impl CspIndex {
    pub fn new(state: CspIndexState) -> Self {
        let file_sizes = FileSizes::from_manifest(&state.files);
        let call_graph = Arc::new(resolve(&state.graph, &state.chunks, false));
        Self {
            model: state.model,
            sparse_index: state.sparse_index,
            sparse_model_id: state.sparse_model_id,
            semantic_index: state.semantic_index,
            chunks: state.chunks,
            model_path: state.model_path,
            root: state.root,
            content: state.content,
            files: state.files,
            file_sizes,
            sources: IndexMap::new(),
            graph: state.graph,
            call_graph,
        }
    }

    /// Build an index from a local directory.
    pub fn from_path(path: &Path, options: &LoadOptions) -> Result<Self, String> {
        Self::from_path_with_previous(path, options, None)
    }

    /// Build an index from a local directory, reusing the unchanged files of a
    /// compatible previous index (see
    /// `cache_orchestrator::load_previous_for_incremental`). Only files whose
    /// content hash changed are re-chunked and re-embedded.
    pub fn from_path_with_previous(
        path: &Path,
        options: &LoadOptions,
        previous: Option<PreviousIndex>,
    ) -> Result<Self, String> {
        Self::from_path_with_retriever(path, options, previous, load_retriever())
    }

    /// Build an index from a local directory, seeded from the index persisted in
    /// `index_dir` (by [`save`](Self::save)) when it is compatible: unchanged
    /// files keep their chunks, vectors, and sparse postings, and only changed
    /// files are re-chunked and re-embedded. An absent or incompatible seed (other
    /// schema, chunker, model, retriever, or `content` set) is ignored and the
    /// index is fully rebuilt. `index_dir` is only read, and fully, before the
    /// build, so the result can be saved back into it.
    pub fn from_path_incremental(
        path: &Path,
        options: &LoadOptions,
        index_dir: &Path,
    ) -> Result<Self, String> {
        ensure_dir(path)?;
        // Resolve the build inputs once, so the seed is checked against exactly
        // the model and retriever the rebuild then uses.
        let retriever = load_retriever();
        let (model, model_path) = load_model(options.model_path.as_deref());
        let content = content_or_default(options.content.clone());
        let previous =
            load_previous_for_incremental(index_dir, &model_path, &retriever, &model, &content);
        Self::from_path_with_models(path, options, previous, retriever, model, model_path)
    }

    /// [`from_path_with_previous`](Self::from_path_with_previous) with an
    /// explicit sparse retriever instead of the one `CSP_SPARSE_MODEL_NAME`
    /// resolves to (e.g. to force the BM25 fallback).
    pub fn from_path_with_retriever(
        path: &Path,
        options: &LoadOptions,
        previous: Option<PreviousIndex>,
        retriever: Retriever,
    ) -> Result<Self, String> {
        // Checked here too so a bad path fails before a model download.
        ensure_dir(path)?;
        let (model, model_path) = load_model(options.model_path.as_deref());
        Self::from_path_with_models(path, options, previous, retriever, model, model_path)
    }

    /// [`from_path_with_retriever`](Self::from_path_with_retriever) with the
    /// dense model resolved by the caller, so a cache checked against `model`
    /// is rebuilt with that same model. `model_path` is its resolved name.
    pub(crate) fn from_path_with_models(
        path: &Path,
        options: &LoadOptions,
        previous: Option<PreviousIndex>,
        retriever: Retriever,
        model: Model,
        model_path: String,
    ) -> Result<Self, String> {
        ensure_dir(path)?;
        let content = content_or_default(options.content.clone());

        let result = create_index_from_path(
            path,
            &CreateIndexOptions {
                model: &model,
                retriever: Some(&retriever),
                extensions: None,
                content: Some(content.clone()),
                display_root: Some(path.to_path_buf()),
                max_file_bytes: None,
                index_workers: None,
            },
            previous,
        )?;

        // Absolute, like upstream's `path.resolve()`, so an index built from
        // `.` still finds its source tree when loaded from another cwd.
        let root = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        Ok(Self::new(CspIndexState {
            model,
            sparse_index: result.sparse_index,
            sparse_model_id: retriever.model_id().map(str::to_string),
            semantic_index: result.semantic_index,
            chunks: result.chunks,
            model_path,
            root: Some(root.to_string_lossy().into_owned()),
            content,
            files: result.files,
            graph: result.graph,
        }))
    }

    /// Build an index from a remote git URL (shallow clone into a temp dir).
    pub fn from_git(
        url: &str,
        options: &LoadOptions,
        git_ref: Option<&str>,
    ) -> Result<Self, String> {
        let dir = tempfile::Builder::new()
            .prefix("csp-git-")
            .tempdir()
            .map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700));
        }

        clone_shallow(url, dir.path(), git_ref)?;
        let index = Self::from_path(dir.path(), options)?;
        // Re-root at the URL so a persisted manifest records a stable sourceId
        // (the temp checkout is removed when `dir` drops).
        Ok(Self::new(CspIndexState {
            model: index.model,
            sparse_index: index.sparse_index,
            sparse_model_id: index.sparse_model_id,
            semantic_index: index.semantic_index,
            chunks: index.chunks,
            model_path: index.model_path,
            root: Some(url.to_string()),
            content: index.content,
            files: index.files,
            graph: index.graph,
        }))
    }

    /// Aggregate index statistics.
    pub fn stats(&self) -> IndexStats {
        let mut files: HashSet<&str> = HashSet::new();
        let mut languages: BTreeMap<String, usize> = BTreeMap::new();
        for chunk in &self.chunks {
            files.insert(chunk.file_path.as_str());
            if let Some(lang) = &chunk.language {
                *languages.entry(lang.clone()).or_insert(0) += 1;
            }
        }
        IndexStats {
            indexed_files: files.len(),
            total_chunks: self.chunks.len(),
            languages,
        }
    }

    /// Hybrid search over the indexed chunks. Returns `[]` for blank queries,
    /// non-positive `top_k`, an empty index, or filters that match nothing.
    pub fn search(&self, query: &str, options: &QueryOptions) -> Vec<SearchResult> {
        self.run_query(query, options, false)
    }

    /// [`search`](Self::search) with the output shaping in `shape` (ranking
    /// signals). With `ShapeOptions::default()` the result equals `search`.
    pub fn search_shaped(
        &self,
        query: &str,
        options: &QueryOptions,
        shape: &ShapeOptions,
    ) -> Vec<SearchResult> {
        self.run_query(query, options, shape.signals)
    }

    /// The one search path: `record_signals` reads each result's ranking
    /// signals into `shape.signals` without changing order or scores.
    fn run_query(
        &self,
        query: &str,
        options: &QueryOptions,
        record_signals: bool,
    ) -> Vec<SearchResult> {
        let top_k = options.top_k.unwrap_or(DEFAULT_TOP_K);
        if query.trim().is_empty() || top_k == 0 || self.chunks.is_empty() {
            return Vec::new();
        }

        let selector = self.build_selector(options);
        if let Some(sel) = &selector {
            if sel.is_empty() {
                return Vec::new();
            }
        }

        let run_options = RunSearchOptions {
            alpha: None,
            selector,
            rerank: None,
            graph: Some(Arc::clone(&self.call_graph)),
        };
        if record_signals {
            return search_traced(
                query,
                &self.model,
                &self.semantic_index,
                &self.sparse_index,
                &self.chunks,
                top_k,
                &run_options,
            )
            .into_iter()
            .map(|(mut result, signals)| {
                result.shape.signals = Some(signals);
                result
            })
            .collect();
        }
        run_search(
            query,
            &self.model,
            &self.semantic_index,
            &self.sparse_index,
            &self.chunks,
            top_k,
            &run_options,
        )
    }

    /// Where `name` is defined, across the whole index (exact match).
    pub fn definitions(&self, name: &str) -> DefResult {
        crate::graph::query::definitions(&self.call_graph, name)
    }

    /// Direct callers, callees, tests and imports of the target symbol.
    pub fn neighbors(
        &self,
        target: &SymbolTarget,
        limit: Option<usize>,
    ) -> Result<NeighborsResult, String> {
        crate::graph::query::neighbors(&self.call_graph, target, limit)
    }

    /// Transitive callers of the target symbol (what may break).
    pub fn impact(
        &self,
        target: &SymbolTarget,
        options: &ImpactOptions,
    ) -> Result<ImpactResult, String> {
        crate::graph::query::impact(&self.call_graph, target, options)
    }

    /// Find chunks similar to a seed, excluding the seed itself. Candidates are
    /// limited to the seed's language when it has one.
    pub fn find_related(&self, seed: &Chunk, options: &QueryOptions) -> Vec<SearchResult> {
        let top_k = options.top_k.unwrap_or(DEFAULT_TOP_K);
        if top_k == 0 || self.chunks.is_empty() {
            return Vec::new();
        }

        // Mirror upstream (`if target.language`): an absent or empty language is
        // falsy there, so the search stays unrestricted.
        let selector = seed
            .language
            .as_ref()
            .filter(|lang| !lang.is_empty())
            .and_then(|lang| {
                self.build_selector(&QueryOptions {
                    filter_languages: Some(vec![lang.clone()]),
                    ..Default::default()
                })
            });
        if selector.as_ref().is_some_and(Vec::is_empty) {
            return Vec::new();
        }

        let query_embedding = self.model.encode(std::slice::from_ref(&seed.content));
        let batch = self
            .semantic_index
            .query(&query_embedding, top_k + 1, selector.as_deref())
            .unwrap_or_default();
        let Some(first) = batch.into_iter().next() else {
            return Vec::new();
        };

        let mut results = Vec::new();
        for (index, distance) in first {
            let Some(chunk) = self.chunks.get(index) else {
                continue;
            };
            if chunk.same_source(seed) {
                continue;
            }
            results.push(SearchResult::new(
                chunk.clone(),
                1.0 - distance,
                self.call_graph.covering_test(index, &self.chunks),
            ));
            if results.len() >= top_k {
                break;
            }
        }
        results
    }

    /// [`find_related`](Self::find_related) followed by the output shaping in
    /// `shape`. `find_related` never runs the ranking pipeline, so with
    /// `signals` every result carries an empty signal list. With
    /// `ShapeOptions::default()` the result equals `find_related`.
    pub fn find_related_shaped(
        &self,
        seed: &Chunk,
        options: &QueryOptions,
        shape: &ShapeOptions,
    ) -> Vec<SearchResult> {
        let mut results = self.find_related(seed, options);
        if shape.signals {
            for result in &mut results {
                result.shape.signals = Some(Vec::new());
            }
        }
        results
    }

    /// Build a candidate-index selector from filters, or `None` when none set.
    /// An empty `Vec` (filters matched nothing) is returned as-is.
    fn build_selector(&self, options: &QueryOptions) -> Option<Vec<u32>> {
        let lang_filter = options.filter_languages.as_ref().filter(|l| !l.is_empty());
        let path_filter = options.filter_paths.as_ref().filter(|p| !p.is_empty());
        if lang_filter.is_none() && path_filter.is_none() {
            return None;
        }

        let mut indices = Vec::new();
        for (i, chunk) in self.chunks.iter().enumerate() {
            if let Some(langs) = lang_filter {
                let lang = chunk.language.as_deref().unwrap_or("");
                if !langs.iter().any(|l| l == lang) {
                    continue;
                }
            }
            if let Some(paths) = path_filter {
                if !paths.iter().any(|p| chunk.file_path.contains(p.as_str())) {
                    continue;
                }
            }
            indices.push(i as u32);
        }
        Some(indices)
    }

    /// Persist the index to `dir` (chunks.json / sparse_index.bin or bm25.json /
    /// vectors.bin / args.json / manifest.json). `content_hash` overrides the manifest hash.
    ///
    /// Errors on a merged index (non-empty [`sources`](Self::sources)): it has
    /// no single source to record or rebuild from, so — as upstream never
    /// persists one — save each part instead.
    pub fn save(&self, dir: &Path, content_hash: Option<&str>) -> Result<(), String> {
        self.save_with_cache_key(dir, content_hash, None)
    }

    /// [`save`](Self::save), recording `cache_key` in the manifest. Only the
    /// global-cache write (`load_or_build_index`) passes one.
    pub(crate) fn save_with_cache_key(
        &self,
        dir: &Path,
        content_hash: Option<&str>,
        cache_key: Option<CacheKeyInputs>,
    ) -> Result<(), String> {
        if !self.sources.is_empty() {
            return Err(
                "A merged index cannot be saved; save each of its parts instead".to_string(),
            );
        }
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;

        let chunks_json = chunks_file::to_json(&self.chunks)?;
        std::fs::write(dir.join("chunks.json"), &chunks_json).map_err(|e| e.to_string())?;
        graph_file::write(dir, &self.graph)?;

        self.sparse_index.save(dir).map_err(|e| e.to_string())?;
        self.semantic_index.save(dir).map_err(|e| e.to_string())?;

        let manifest = IndexManifest {
            schema_version: INDEX_SCHEMA_VERSION,
            content_hash: content_hash
                .map(str::to_string)
                .unwrap_or_else(|| sha256_hex(chunks_json.as_bytes())),
            source_id: self.root.clone(),
            content: self.content.clone(),
            model_id: self.model_path.clone(),
            model_kind: Some(self.model.kind().to_string()),
            chunk_size: Some(DESIRED_CHUNK_LENGTH_CHARS as u32),
            retriever: Some(self.sparse_index.kind().to_string()),
            sparse_model_id: self.sparse_model_id.clone(),
            chunker_fingerprint: Some(chunker_fingerprint().to_string()),
            files: self.files.clone(),
            cache_key,
        };
        let manifest_json = serde_json::to_string(&manifest).map_err(|e| e.to_string())?;
        std::fs::write(dir.join("manifest.json"), manifest_json).map_err(|e| e.to_string())
    }

    /// Load an index previously persisted with [`save`](Self::save).
    ///
    /// Beyond upstream semble's check that chunks, vectors, and the sparse
    /// index have the same row count, the persisted layout is validated so a
    /// same-sized but reordered or corrupted `chunks.json` is rejected instead
    /// of serving sparse scores for the wrong chunks:
    ///
    /// - Every index: each file's chunks form one contiguous run, in
    ///   non-decreasing `start_line` order.
    /// - When the manifest carries a `files` entry (every index `from_path`,
    ///   `from_git`, and the cache write), it must tile the chunk list exactly,
    ///   each range must hold only that file's chunks, and the sparse document
    ///   order must equal the [`make_chunk_id`](crate::indexing::types::make_chunk_id)
    ///   ids it implies.
    /// - The file manifest is optional: an index assembled through
    ///   [`CspIndexState`] with an empty `files` (e.g. a positional-id
    ///   `Bm25Index::build` fixture) gets only the count and order checks.
    /// - The manifest's `modelKind` must equal the [`kind`](Model::kind) of the
    ///   model that loaded, checked before a stub stands in for a dimension
    ///   mismatch, so stub-embedded vectors never meet real query vectors or the
    ///   other way round; an index built with the `static` model also fails when
    ///   that model now has another dimension (#166). A manifest without
    ///   `modelKind` gets only the dimension alignment.
    ///
    /// A cached index that fails these checks is rebuilt by
    /// `load_or_build_index`; an explicit index directory returns the error.
    pub fn load_from_disk(dir: &Path) -> Result<Self, String> {
        if !dir.exists() {
            return Err(format!("Index not found: {}", dir.display()));
        }
        let missing = |name: &str| format!("Missing: {}", dir.join(name).display());
        if !dir.join("manifest.json").exists() {
            return Err(missing("manifest.json"));
        }
        let raw = std::fs::read_to_string(dir.join("manifest.json")).map_err(|e| e.to_string())?;
        let value: serde_json::Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
        let version = value
            .get("schemaVersion")
            .and_then(serde_json::Value::as_u64);
        if version != Some(u64::from(INDEX_SCHEMA_VERSION)) {
            return Err(format!(
                "Index schema version mismatch: expected {INDEX_SCHEMA_VERSION}, got {}",
                version.map_or_else(|| "undefined".to_string(), |v| v.to_string())
            ));
        }
        let manifest = parse_manifest(&value)?;
        let kind = manifest.retriever.as_deref().unwrap_or("undefined");
        for name in [
            "chunks.json",
            graph_file::FILE_NAME,
            LexicalIndex::file_name(kind),
            "vectors.bin",
            "args.json",
        ] {
            if !dir.join(name).exists() {
                return Err(missing(name));
            }
        }

        let retriever = retriever_for_manifest(kind, manifest.sparse_model_id.as_deref())?;
        let (chunks, slots) = chunks_file::read(dir)?;
        let sparse_index = LexicalIndex::load(dir, &retriever).map_err(|e| e.to_string())?;
        let semantic_index = SelectableBasicBackend::load(dir)?;
        if chunks.len() != sparse_index.num_docs() || chunks.len() != semantic_index.vectors.len() {
            return Err("Persisted index components have inconsistent document counts".to_string());
        }
        let graph = graph_file::read(dir)?;
        validate_layout(&chunks, &manifest.files, sparse_index.doc_order())
            .and_then(|()| chunks_file::validate_slots(&chunks, &slots))
            .and_then(|()| validate_graph_keys(&manifest.files, &graph))
            .map_err(|e| {
            format!(
                "Persisted index at {} has an inconsistent layout: {e}. Rebuild it with `csp index`.",
                dir.display()
            )
        })?;

        let (model, model_path) = load_model(Some(&manifest.model_id));
        // Check the loaded model against the vectors, then align its dim with
        // them where a stub stand-in is consistent.
        let query_model = model_kind::check_query_model(
            dir,
            &manifest.model_id,
            manifest.model_kind.as_deref(),
            model.kind(),
            model.dim(),
            semantic_index.dim,
        )?;
        let model = match query_model {
            model_kind::QueryModel::Loaded => model,
            model_kind::QueryModel::StubOfIndexDim => make_stub_model(semantic_index.dim),
        };

        Ok(Self::new(CspIndexState {
            model,
            sparse_index,
            sparse_model_id: retriever.model_id().map(str::to_string),
            semantic_index,
            chunks,
            model_path,
            root: manifest.source_id,
            content: manifest.content,
            files: manifest.files,
            graph,
        }))
    }
}

/// Read and validate `<dir>/chunks.json`, including each chunk's slot.
pub(crate) fn read_chunks(dir: &Path) -> Result<Vec<Chunk>, String> {
    let (chunks, slots) = chunks_file::read(dir)?;
    chunks_file::validate_slots(&chunks, &slots)?;
    Ok(chunks)
}

/// Read `<dir>/graph.json`.
pub(crate) fn read_graph(dir: &Path) -> Result<FileGraphs, String> {
    graph_file::read(dir)
}

/// Shallow-clone `url` into `dir`, non-interactively. Rejects a ref starting
/// with `-` (git-flag injection, CWE-88).
fn clone_shallow(url: &str, dir: &Path, git_ref: Option<&str>) -> Result<(), String> {
    if let Some(r) = git_ref {
        if r.starts_with('-') {
            return Err(format!("Invalid git ref (must not start with '-'): {r}"));
        }
    }

    let mut cmd = Command::new("git");
    cmd.args(["clone", "--depth", "1"]);
    if let Some(r) = git_ref {
        cmd.args(["--branch", r]);
    }
    cmd.arg("--").arg(url).arg(dir);
    cmd.env("GIT_TERMINAL_PROMPT", "0");

    let output = cmd
        .output()
        .map_err(|e| format!("git clone failed for {url}: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = stderr.trim();
        let detail = if detail.is_empty() {
            "unknown error"
        } else {
            detail
        };
        return Err(format!("git clone failed for {url}: {detail}"));
    }
    Ok(())
}

pub use crate::indexing::cache_orchestrator::{
    load_or_build_index, source_fingerprint, LoadOrBuildOptions,
};

/// Errors unless `path` is an existing directory.
pub(crate) fn ensure_dir(path: &Path) -> Result<(), String> {
    let meta =
        std::fs::metadata(path).map_err(|_| format!("Path does not exist: {}", path.display()))?;
    if !meta.is_dir() {
        return Err(format!("Path is not a directory: {}", path.display()));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
