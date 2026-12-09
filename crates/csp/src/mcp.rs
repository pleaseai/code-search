//! MCP server core — the session index cache, the source-safety layer, and the
//! `search` / `find_related` tool handlers. Port of the verifiable core of
//! `src/mcp/server.ts` (← semble `mcp.py`).
//!
//! The handlers and [`IndexCache`] are transport-agnostic and fully tested here.
//! The rmcp stdio server in the `csp` binary (`src/bin/csp/mcp_server.rs`, behind
//! the `cli` feature) wires these handlers onto
//! the live MCP protocol; this core is kept transport-free so it stays unit-
//! testable. [`IndexCache`] holds `Arc<CspIndex>` so it can be shared across the
//! async server's tokio tasks.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use indexmap::IndexMap;
use serde_json::json;

use crate::indexing::grammars::grammar_available_offline;
use crate::indexing::index::{
    load_or_build_index, source_fingerprint, CspIndex, LoadOrBuildOptions, QueryOptions,
};
use crate::stats::save_search_stats;
use crate::types::{CallType, ContentType};
use crate::utils::{format_results, is_git_url, resolve_chunk};

mod grammars;
mod models;
pub use models::ModelSignature;

/// Server instructions advertised to MCP clients (preserved for the transport).
pub const SERVER_INSTRUCTIONS: &str = concat!(
    "Instant code search for any local or remote git repository. ",
    "Call `search` to find relevant code; call `find_related` on a result to discover similar code elsewhere. ",
    "Pass `content` (`code`, `docs`, `config`, or `all`) to choose what a single call searches; ",
    "it defaults to the server's configured content. ",
    "Prefer these tools over Grep, Glob, or Read for any question about how code works."
);

/// Every content type in canonical (enum) order — the expansion of `all` and
/// the ordering used to normalize cache keys.
const ALL_CONTENT: [ContentType; 3] = [ContentType::Code, ContentType::Docs, ContentType::Config];

/// Per-call content selection accepted by the MCP tools (`code | docs | config
/// | all`). Mirrors upstream semble's `ContentSelection` literal (#247).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "cli", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum ContentSelection {
    Code,
    Docs,
    Config,
    All,
}

/// The `repo` argument of the MCP tools: one local path or git URL, or a list
/// of them to search together as one merged index (upstream `str | list[str]`,
/// semble #263).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "cli", derive(schemars::JsonSchema))]
#[serde(untagged)]
pub enum RepoSelection {
    One(String),
    Many(Vec<String>),
}

impl From<&str> for RepoSelection {
    fn from(repo: &str) -> Self {
        Self::One(repo.to_string())
    }
}

/// Canonical form of a content list — delegates to [`ContentType::normalize`],
/// the single normalizer the on-disk cache key also derives from.
pub fn normalize_content(content: &[ContentType]) -> Vec<ContentType> {
    ContentType::normalize(content)
}

/// Resolve a per-call `content` selection to exact index content types:
/// `None` → the server's configured default, `All` → every type, otherwise the
/// single named type (mirrors upstream `_resolve_content_selection`).
pub fn resolve_content_selection(
    selection: Option<ContentSelection>,
    default_content: &[ContentType],
) -> Vec<ContentType> {
    match selection {
        None => normalize_content(default_content),
        Some(ContentSelection::All) => ALL_CONTENT.to_vec(),
        Some(ContentSelection::Code) => vec![ContentType::Code],
        Some(ContentSelection::Docs) => vec![ContentType::Docs],
        Some(ContentSelection::Config) => vec![ContentType::Config],
    }
}

/// Maximum number of distinct sources held in the session cache (LRU).
const CACHE_MAX_SIZE: usize = 10;

/// Don't re-check a cached local path for staleness sooner than this many times
/// the last build's duration — so a slow-to-build repo isn't re-walked on every
/// query (mirrors semble#211's `_MIN_REVALIDATE_FACTOR`).
const MIN_REVALIDATE_FACTOR: u32 = 3;

/// Floor for local-path revalidation so fast disk-cache hits do not trigger a
/// full source-tree fingerprint on nearly every query.
const MIN_REVALIDATE_COOLDOWN: Duration = Duration::from_secs(2);

/// Build-or-reuse seam — defaults to [`load_or_build_index`]; tests inject a stub
/// to count calls and assert git-vs-path routing.
pub trait LoadOrBuild {
    fn load_or_build(
        &self,
        source: &str,
        content: &[ContentType],
        git_ref: Option<&str>,
    ) -> Result<CspIndex, String>;

    /// Live validity fingerprint for a local `source` (`None` for git URLs, which
    /// are URL+ref keyed and have no fingerprint to revalidate). A change from the value captured
    /// at build time means the cached index is stale and must be rebuilt.
    fn fingerprint(&self, source: &str, content: &[ContentType]) -> Option<String>;

    /// The models a build would use now. A cached index built with others
    /// (e.g. the stub or BM25 fallback, before the models recovered) is
    /// rebuilt when its entry is next revalidated. `None` skips the check.
    fn live_models(&self) -> Option<ModelSignature> {
        None
    }

    /// Whether `language`'s grammar loads now without network access. A cached
    /// index with a file line-chunked for a grammar that now loads is rebuilt
    /// when its entry is next revalidated. The default (`false`) skips the check.
    fn grammar_available(&self, _language: &str) -> bool {
        false
    }
}

/// Lets a caller pick the seam at runtime (`IndexCache<Box<dyn LoadOrBuild + Send>>`),
/// e.g. the MCP server, whose tests swap in a build-counting seam.
impl<T: LoadOrBuild + ?Sized> LoadOrBuild for Box<T> {
    fn load_or_build(
        &self,
        source: &str,
        content: &[ContentType],
        git_ref: Option<&str>,
    ) -> Result<CspIndex, String> {
        (**self).load_or_build(source, content, git_ref)
    }

    fn fingerprint(&self, source: &str, content: &[ContentType]) -> Option<String> {
        (**self).fingerprint(source, content)
    }

    fn live_models(&self) -> Option<ModelSignature> {
        (**self).live_models()
    }

    fn grammar_available(&self, language: &str) -> bool {
        (**self).grammar_available(language)
    }
}

/// Default seam: route through the shared on-disk cache.
#[derive(Debug, Clone, Default)]
pub struct DiskLoadOrBuild {
    /// Override for the cache home (`~/.csp` when `None`), threaded into
    /// [`LoadOrBuildOptions::base_dir`] so callers such as tests can keep
    /// index builds out of the real cache.
    base_dir: Option<PathBuf>,
}

impl DiskLoadOrBuild {
    /// A seam that caches indexes under `base_dir` instead of `~/.csp`.
    pub fn with_base_dir(base_dir: impl Into<PathBuf>) -> Self {
        Self {
            base_dir: Some(base_dir.into()),
        }
    }
}

impl LoadOrBuild for DiskLoadOrBuild {
    fn load_or_build(
        &self,
        source: &str,
        content: &[ContentType],
        git_ref: Option<&str>,
    ) -> Result<CspIndex, String> {
        load_or_build_index(
            source,
            &LoadOrBuildOptions {
                base_dir: self.base_dir.clone(),
                content: Some(content.to_vec()),
                git_ref: git_ref.map(str::to_string),
                ..Default::default()
            },
        )
    }

    fn fingerprint(&self, source: &str, content: &[ContentType]) -> Option<String> {
        source_fingerprint(source, content)
    }

    fn live_models(&self) -> Option<ModelSignature> {
        Some(ModelSignature::live())
    }

    fn grammar_available(&self, language: &str) -> bool {
        grammar_available_offline(language)
    }
}

/// A cached index plus the metadata needed to revalidate it on later queries.
struct CacheEntry {
    index: Arc<CspIndex>,
    /// Source fingerprint captured at build time; `None` for git URLs (no
    /// fingerprint check). A live fingerprint that differs means the entry is stale.
    fingerprint: Option<String>,
    /// Staleness re-checks (models, then fingerprint) for this entry are
    /// skipped until this instant, so a slow-to-build repo isn't re-walked on
    /// every query.
    revalidate_after: Instant,
    /// Cooldown restored after each successful revalidation.
    revalidate_cooldown: std::time::Duration,
}

/// Identity of one exact index variant in the session cache: the source (a git
/// URL's canonical form, or the resolved local path), a git URL's ref, and the
/// normalized content list (upstream `_CacheKey = tuple[str, tuple[ContentType,
/// ...]]`, #247). The ref is its own field rather than a `@ref` suffix, so a
/// URL at a ref never collides with another URL that ends in `@ref`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct CacheKey {
    source: String,
    git_ref: Option<String>,
    content: Vec<ContentType>,
}

/// Session cache of indexed repos/paths, keyed by source (git URL and ref, or the
/// resolved local path) **and** content selection, so one repo searched as
/// `code` and as `docs` holds two independent entries. LRU-bounded to
/// [`CACHE_MAX_SIZE`]. Local-path entries are revalidated against their live
/// source fingerprint on query (subject to a build-time-scaled cooldown), so an
/// entry is rebuilt once its files change. Every entry, git URLs included, is
/// also checked against the live models under the same cooldown, so one built
/// with a fallback model is rebuilt once the models recover, and against the
/// grammars it lacked, so a file line-chunked for one is re-chunked once it loads.
pub struct IndexCache<S: LoadOrBuild = DiskLoadOrBuild> {
    tasks: IndexMap<CacheKey, CacheEntry>,
    seam: S,
    /// The last multi-repo merge and the parts it was built from (upstream
    /// `_IndexCache._merged`). Dropped whenever one of those parts leaves
    /// `tasks`, so it never outlives (or keeps alive) an evicted index.
    merged: Option<MergedEntry>,
}

/// A memoized [`CspIndex::merge`] result keyed by the identity of its parts
/// and the spellings they were passed under. Two spellings of one git URL share
/// a session entry, so the spellings must match too, or a reused merge would
/// list an earlier call's URLs in its `repos` map.
struct MergedEntry {
    parts: Vec<Arc<CspIndex>>,
    sources: Vec<String>,
    index: Arc<CspIndex>,
}

impl IndexCache<DiskLoadOrBuild> {
    /// A cache backed by the real on-disk `load_or_build_index`.
    pub fn new() -> Self {
        Self::with_seam(DiskLoadOrBuild::default())
    }
}

impl Default for IndexCache<DiskLoadOrBuild> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S: LoadOrBuild> IndexCache<S> {
    pub fn with_seam(seam: S) -> Self {
        Self {
            tasks: IndexMap::new(),
            seam,
            merged: None,
        }
    }

    /// Drop the memoized merge when `index` is one of its parts.
    fn forget_merge_of(&mut self, index: &Arc<CspIndex>) {
        if self
            .merged
            .as_ref()
            .is_some_and(|m| m.parts.iter().any(|p| Arc::ptr_eq(p, index)))
        {
            self.merged = None;
        }
    }

    /// Return one index over `(source, index)` parts, reusing the last merge
    /// while its parts are the same cached indexes passed under the same
    /// spellings in the same order (upstream `_IndexCache.get_merged`). A part that was rebuilt is a new `Arc`, so the
    /// memo misses and the merge is redone.
    pub fn get_merged(
        &mut self,
        parts: Vec<(String, Arc<CspIndex>)>,
    ) -> Result<Arc<CspIndex>, String> {
        let indexes: Vec<Arc<CspIndex>> = parts.iter().map(|(_, index)| index.clone()).collect();
        let sources: Vec<String> = parts.iter().map(|(source, _)| source.clone()).collect();
        if let Some(memo) = &self.merged {
            if memo.sources == sources
                && memo.parts.len() == indexes.len()
                && memo
                    .parts
                    .iter()
                    .zip(&indexes)
                    .all(|(a, b)| Arc::ptr_eq(a, b))
            {
                return Ok(memo.index.clone());
            }
        }
        // `merge` consumes its parts; the cached ones stay shared, so it works
        // on copies (upstream's merge copies the chunks and vectors as well).
        let owned = parts
            .into_iter()
            .map(|(source, index)| (source, CspIndex::clone(&index)))
            .collect();
        let index = Arc::new(CspIndex::merge(owned)?);
        // A list longer than the cache evicts its own first parts while the
        // later ones load. Memoizing then would pin those evicted indexes and
        // could never hit (they reload as new `Arc`s), so only a merge whose
        // parts are all still cached is kept.
        let all_cached = indexes.iter().all(|part| {
            self.tasks
                .values()
                .any(|entry| Arc::ptr_eq(&entry.index, part))
        });
        if all_cached {
            self.merged = Some(MergedEntry {
                parts: indexes,
                sources,
                index: index.clone(),
            });
        }
        Ok(index)
    }

    fn compute_key(
        &self,
        source: &str,
        git_ref: Option<&str>,
        content: &[ContentType],
    ) -> CacheKey {
        // A git URL is keyed by its canonical form, as on disk: `r`, `r/` and
        // `r.git` are one session entry. Each ref is still its own.
        let git_ref = git_ref
            .filter(|r| is_git_url(source) && !r.is_empty())
            .map(str::to_string);
        let source = if is_git_url(source) {
            crate::indexing::source::source_key(source)
        } else {
            // Local paths go through the same normalizer as the on-disk cache
            // key (symlinks resolved), so `.`, `./r/../r`, and `/abs/r` name one
            // session entry, while `link/../x` and `x` stay two —
            // a second spelling of the same repo must not cost a duplicate
            // `Arc<CspIndex>` and an LRU slot, or make `evict` silently miss.
            crate::indexing::source::source_key(source)
        };
        CacheKey {
            source,
            git_ref,
            content: normalize_content(content),
        }
    }

    /// Return an index for `source` restricted to `content`, building and
    /// caching it on first access. Each distinct (source, content) pair is its
    /// own entry. A build failure is not cached (the next call retries).
    ///
    /// Once its cooldown has elapsed, a cached entry is revalidated: any entry
    /// against the models a build would use now ([`LoadOrBuild::live_models`]),
    /// and a local-path entry also against its live source fingerprint (git
    /// URLs have none). A mismatch evicts it so the index is rebuilt below.
    pub fn get(
        &mut self,
        source: &str,
        git_ref: Option<&str>,
        content: &[ContentType],
    ) -> Result<Arc<CspIndex>, String> {
        let key = self.compute_key(source, git_ref, content);
        let content = key.content.as_slice();

        let mut entry = self.tasks.shift_remove(&key);
        let stale = match entry.as_mut() {
            Some(entry) if Instant::now() >= entry.revalidate_after => {
                let stale = models::models_changed(&self.seam, &entry.index)
                    || grammars::missing_grammar_loads(&self.seam, &entry.index)
                    || (entry.fingerprint.is_some()
                        && self.seam.fingerprint(source, content) != entry.fingerprint);
                if !stale {
                    entry.revalidate_after = Instant::now() + entry.revalidate_cooldown;
                }
                stale
            }
            _ => false,
        };

        if stale {
            if let Some(stale_entry) = entry.take() {
                self.forget_merge_of(&stale_entry.index);
            }
        }

        if let Some(entry) = entry {
            // Fresh (or git) → serve; touch for LRU (re-insert at the recent end).
            let index = entry.index.clone();
            self.tasks.insert(key, entry);
            return Ok(index);
        }

        // LRU eviction: drop the oldest entry when full.
        if self.tasks.len() >= CACHE_MAX_SIZE {
            if let Some((_, oldest)) = self.tasks.shift_remove_index(0) {
                self.forget_merge_of(&oldest.index);
            }
        }

        let start = Instant::now();
        let index = Arc::new(self.seam.load_or_build(source, content, git_ref)?);
        let build_elapsed = start.elapsed();
        let fingerprint = self.seam.fingerprint(source, content);
        let revalidate_cooldown =
            (build_elapsed * MIN_REVALIDATE_FACTOR).max(MIN_REVALIDATE_COOLDOWN);
        self.tasks.insert(
            key,
            CacheEntry {
                index: index.clone(),
                fingerprint,
                revalidate_after: Instant::now() + revalidate_cooldown,
                revalidate_cooldown,
            },
        );
        Ok(index)
    }

    /// Remove the cached entry for `source` at this exact `content` selection.
    pub fn evict(&mut self, source: &str, git_ref: Option<&str>, content: &[ContentType]) {
        let key = self.compute_key(source, git_ref, content);
        if let Some(entry) = self.tasks.shift_remove(&key) {
            self.forget_merge_of(&entry.index);
        }
    }

    /// Number of cached entries.
    pub fn size(&self) -> usize {
        self.tasks.len()
    }
}

/// Resolve a cached index for a repo at the given (already resolved) `content`
/// selection, rejecting unsafe git transport schemes and missing-source cases
/// with descriptive errors.
pub fn get_index<S: LoadOrBuild>(
    repo: Option<&str>,
    default_source: Option<&str>,
    default_ref: Option<&str>,
    content: &[ContentType],
    cache: &mut IndexCache<S>,
) -> Result<Arc<CspIndex>, String> {
    if let Some(r) = repo {
        if is_git_url(r) && !r.starts_with("https://") && !r.starts_with("http://") {
            return Err(format!(
                "Only https://, http://, or local directory paths are accepted as `repo`. Got: {}",
                json!(r)
            ));
        }
    }
    // An empty `repo` is the same as an omitted one. An explicit per-call
    // `repo` carries no ref; `default_ref` applies only when falling back to
    // the server's default source (so `csp mcp <url> --ref X` actually pins the
    // indexed revision instead of being silently ignored).
    let (source, git_ref) = match repo.filter(|s| !s.is_empty()) {
        Some(repo) => (Some(repo), None),
        None => (default_source.filter(|s| !s.is_empty()), default_ref),
    };
    let Some(source) = source else {
        return Err("No repo specified and no default index. \
             Pass an https:// or http:// git URL or local directory path as `repo`."
            .to_string());
    };
    cache
        .get(source, git_ref, content)
        .map_err(|e| format!("Failed to index {}: {e}", json!(source)))
}

/// Resolve the tool's `repo` argument to one index: a single source (or none,
/// for the server default) as [`get_index`] does, or a list merged into one
/// (upstream `_get_index`). A list is de-duplicated in order
/// ([`dedup_sources`](crate::indexing::source::dedup_sources)); each entry is
/// fetched exactly as a single explicit `repo` is (so the server's `--ref`
/// never applies to it), and two or more distinct entries are merged through
/// the cache's memoized [`IndexCache::get_merged`]. An empty list, or an empty
/// entry, is an error.
pub fn get_repo_index<S: LoadOrBuild>(
    repo: Option<&RepoSelection>,
    default_source: Option<&str>,
    default_ref: Option<&str>,
    content: &[ContentType],
    cache: &mut IndexCache<S>,
) -> Result<Arc<CspIndex>, String> {
    let list = match repo {
        None => return get_index(None, default_source, default_ref, content, cache),
        Some(RepoSelection::One(repo)) => {
            return get_index(Some(repo), default_source, default_ref, content, cache)
        }
        Some(RepoSelection::Many(list)) => list,
    };
    if list.iter().any(String::is_empty) {
        return Err("`repo` list entries must be non-empty local paths or git URLs.".to_string());
    }
    // Each repo loads under the first spelling the caller gave, so the cache
    // keys match what a single-repo call with that spelling uses.
    let repos = crate::indexing::source::dedup_sources(list);
    if repos.is_empty() {
        return Err("`repo` must name at least one local path or git URL.".to_string());
    }
    let mut parts = Vec::with_capacity(repos.len());
    for repo in repos {
        let index = get_index(Some(repo), None, None, content, cache)?;
        parts.push((repo.to_string(), index));
    }
    if parts.len() == 1 {
        return Ok(parts.remove(0).1);
    }
    cache.get_merged(parts)
}

/// `search` tool handler. Returns a JSON string (results or `{error}`), or an
/// error message string on failure (mirroring the TS handler's catch).
/// `content` is the per-call selection already resolved against the server
/// default (see [`resolve_content_selection`]). `stats_file`, when `Some`,
/// records token-savings telemetry (tests pass `None`).
// Positional transport params mirror the MCP tool signature; a struct would just
// move the plumbing without clarifying it (same call as `find_related_tool`).
#[allow(clippy::too_many_arguments)]
pub fn search_tool<S: LoadOrBuild>(
    cache: &mut IndexCache<S>,
    default_source: Option<&str>,
    default_ref: Option<&str>,
    query: &str,
    repo: Option<&RepoSelection>,
    content: &[ContentType],
    top_k: usize,
    max_snippet_lines: Option<usize>,
    stats_file: Option<&Path>,
) -> String {
    let index = match get_repo_index(repo, default_source, default_ref, content, cache) {
        Ok(idx) => idx,
        Err(e) => return e,
    };
    let results = index.search(
        query,
        &QueryOptions {
            top_k: Some(top_k),
            ..Default::default()
        },
    );
    if let Some(stats_file) = stats_file {
        save_search_stats(
            stats_file,
            &results,
            CallType::Search,
            &index.file_sizes,
            max_snippet_lines,
        );
    }
    if results.is_empty() {
        json!({ "error": "No results found." }).to_string()
    } else {
        format_results(query, &results, max_snippet_lines, &index.sources).to_string()
    }
}

/// `find_related` tool handler.
// Positional transport params mirror the MCP tool signature; a struct would just
// move the plumbing without clarifying it.
#[allow(clippy::too_many_arguments)]
pub fn find_related_tool<S: LoadOrBuild>(
    cache: &mut IndexCache<S>,
    default_source: Option<&str>,
    default_ref: Option<&str>,
    file_path: &str,
    line: i64,
    repo: Option<&RepoSelection>,
    content: &[ContentType],
    top_k: usize,
    max_snippet_lines: Option<usize>,
    stats_file: Option<&Path>,
) -> String {
    let index = match get_repo_index(repo, default_source, default_ref, content, cache) {
        Ok(idx) => idx,
        Err(e) => return e,
    };
    // Guard the full u32 range, not just the lower bound — a line number above
    // u32::MAX would otherwise wrap on `as u32` and resolve the wrong chunk.
    let chunk = if (0..=i64::from(u32::MAX)).contains(&line) {
        resolve_chunk(&index.chunks, file_path, line as u32)
    } else {
        None
    };
    let Some(chunk) = chunk else {
        return format!(
            "No chunk found at {file_path}:{line}. \
             Make sure the file is indexed and the line number is within a known chunk."
        );
    };
    let results = index.find_related(
        &chunk.clone(),
        &QueryOptions {
            top_k: Some(top_k),
            ..Default::default()
        },
    );
    if let Some(stats_file) = stats_file {
        save_search_stats(
            stats_file,
            &results,
            CallType::FindRelated,
            &index.file_sizes,
            max_snippet_lines,
        );
    }
    if results.is_empty() {
        json!({ "error": format!("No related chunks found for {file_path}:{line}.") }).to_string()
    } else {
        format_results(
            &format!("Chunks related to {file_path}:{line}"),
            &results,
            max_snippet_lines,
            &index.sources,
        )
        .to_string()
    }
}

#[cfg(test)]
mod repo_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::indexing::dense::make_stub_model;
    use crate::indexing::dense::SelectableBasicBackend;
    use crate::indexing::index::CspIndexState;
    use crate::indexing::lexical::LexicalIndex;
    use crate::indexing::sparse::Bm25Index;
    use crate::types::Chunk;
    use std::cell::RefCell;

    const CODE: &[ContentType] = &[ContentType::Code];

    fn empty_index() -> CspIndex {
        CspIndex::new(CspIndexState {
            model: make_stub_model(4),
            sparse_index: LexicalIndex::Bm25(Bm25Index::build(&[])),
            sparse_model_id: None,
            semantic_index: SelectableBasicBackend::from_vectors(vec![]).unwrap(),
            chunks: vec![],
            model_path: "test".to_string(),
            root: None,
            content: vec![ContentType::Code],
            files: Default::default(),
        })
    }

    fn index_with_chunk() -> CspIndex {
        let chunk = Chunk {
            content: "fn main() {}".to_string(),
            file_path: "a.ts".to_string(),
            start_line: 1,
            end_line: 10,
            language: Some("typescript".to_string()),
        };
        CspIndex::new(CspIndexState {
            model: make_stub_model(4),
            sparse_index: LexicalIndex::Bm25(Bm25Index::build(&[vec!["main".to_string()]])),
            sparse_model_id: None,
            semantic_index: SelectableBasicBackend::from_vectors(vec![vec![1.0, 0.0, 0.0, 0.0]])
                .unwrap(),
            chunks: vec![chunk],
            model_path: "test".to_string(),
            root: None,
            content: vec![ContentType::Code],
            files: Default::default(),
        })
    }

    /// Stub seam: counts git vs path builds, never touches disk. `fingerprint`
    /// simulates a local source's live validity token (mutate it to fake a file
    /// change); git URLs report `None` like the real seam.
    struct Stub {
        git_calls: RefCell<usize>,
        path_calls: RefCell<usize>,
        fail: bool,
        fingerprint: RefCell<Option<String>>,
    }
    impl Stub {
        fn new() -> Self {
            Self {
                git_calls: RefCell::new(0),
                path_calls: RefCell::new(0),
                fail: false,
                fingerprint: RefCell::new(Some("fp1".to_string())),
            }
        }
    }
    impl LoadOrBuild for Stub {
        fn load_or_build(
            &self,
            source: &str,
            _c: &[ContentType],
            _r: Option<&str>,
        ) -> Result<CspIndex, String> {
            if self.fail {
                return Err("boom".to_string());
            }
            if is_git_url(source) {
                *self.git_calls.borrow_mut() += 1;
            } else {
                *self.path_calls.borrow_mut() += 1;
            }
            Ok(empty_index())
        }

        fn fingerprint(&self, source: &str, _c: &[ContentType]) -> Option<String> {
            if is_git_url(source) {
                None
            } else {
                self.fingerprint.borrow().clone()
            }
        }
    }

    #[test]
    fn cache_reuses_second_call() {
        let mut cache = IndexCache::with_seam(Stub::new());
        let first = cache.get("/tmp/repo", None, CODE).unwrap();
        let second = cache.get("/tmp/repo", None, CODE).unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(*cache.seam.path_calls.borrow(), 1);
    }

    #[test]
    fn cache_keys_on_content() {
        let mut cache = IndexCache::with_seam(Stub::new());
        let code = cache.get("/tmp/repo", None, CODE).unwrap();
        let docs = cache
            .get("/tmp/repo", None, &[ContentType::Code, ContentType::Docs])
            .unwrap();
        // Same repo, different content → a distinct index, not a cache hit.
        assert!(!Arc::ptr_eq(&code, &docs));
        assert_eq!(cache.size(), 2);
        assert_eq!(*cache.seam.path_calls.borrow(), 2);

        // Order and duplicates don't matter: the key is normalized.
        let again = cache
            .get(
                "/tmp/repo",
                None,
                &[ContentType::Docs, ContentType::Code, ContentType::Docs],
            )
            .unwrap();
        assert!(Arc::ptr_eq(&docs, &again));
        assert_eq!(*cache.seam.path_calls.borrow(), 2);

        // Evicting one content variant leaves the other in place.
        cache.evict("/tmp/repo", None, CODE);
        assert_eq!(cache.size(), 1);
        assert!(Arc::ptr_eq(
            &docs,
            &cache
                .get("/tmp/repo", None, &[ContentType::Code, ContentType::Docs])
                .unwrap()
        ));
    }

    #[test]
    fn resolve_content_selection_maps_default_all_and_single() {
        let default = [ContentType::Docs, ContentType::Code];
        // None → the server default, normalized to enum order.
        assert_eq!(
            resolve_content_selection(None, &default),
            vec![ContentType::Code, ContentType::Docs]
        );
        assert_eq!(
            resolve_content_selection(Some(ContentSelection::All), &default),
            vec![ContentType::Code, ContentType::Docs, ContentType::Config]
        );
        assert_eq!(
            resolve_content_selection(Some(ContentSelection::Config), &default),
            vec![ContentType::Config]
        );
    }

    #[test]
    fn content_selection_deserializes_lowercase_only() {
        for (raw, want) in [
            ("code", ContentSelection::Code),
            ("docs", ContentSelection::Docs),
            ("config", ContentSelection::Config),
            ("all", ContentSelection::All),
        ] {
            let got: ContentSelection = serde_json::from_value(json!(raw)).unwrap();
            assert_eq!(got, want);
        }
        assert!(serde_json::from_value::<ContentSelection>(json!("Docs")).is_err());
        assert!(serde_json::from_value::<ContentSelection>(json!("tests")).is_err());
    }

    #[test]
    fn cache_evict_forces_rebuild() {
        let mut cache = IndexCache::with_seam(Stub::new());
        cache.get("/tmp/repo", None, CODE).unwrap();
        assert_eq!(*cache.seam.path_calls.borrow(), 1);
        cache.evict("/tmp/repo", None, CODE);
        assert_eq!(cache.size(), 0);
        cache.get("/tmp/repo", None, CODE).unwrap();
        assert_eq!(*cache.seam.path_calls.borrow(), 2);
    }

    #[test]
    fn cache_lru_evicts_oldest() {
        let mut cache = IndexCache::with_seam(Stub::new());
        for i in 0..10 {
            cache.get(&format!("/tmp/repo-{i}"), None, CODE).unwrap();
        }
        assert_eq!(cache.size(), 10);
        cache.get("/tmp/repo-10", None, CODE).unwrap();
        assert_eq!(cache.size(), 10);
        // repo-0 (oldest) was evicted → re-getting it rebuilds.
        let before = *cache.seam.path_calls.borrow();
        cache.get("/tmp/repo-0", None, CODE).unwrap();
        assert_eq!(*cache.seam.path_calls.borrow(), before + 1);
    }

    #[test]
    fn cache_git_vs_path_routing() {
        let mut cache = IndexCache::with_seam(Stub::new());
        cache
            .get("https://github.com/org/repo.git", None, CODE)
            .unwrap();
        assert_eq!(*cache.seam.git_calls.borrow(), 1);
        assert_eq!(*cache.seam.path_calls.borrow(), 0);
        cache.get("/tmp/local", None, CODE).unwrap();
        assert_eq!(*cache.seam.path_calls.borrow(), 1);
    }

    #[test]
    fn cache_revalidates_stale_local_path() {
        let mut cache = IndexCache::with_seam(Stub::new());
        let key = cache.compute_key("/tmp/repo", None, CODE);

        cache.get("/tmp/repo", None, CODE).unwrap();
        assert_eq!(*cache.seam.path_calls.borrow(), 1);
        assert!(cache.tasks.get(&key).unwrap().revalidate_cooldown >= MIN_REVALIDATE_COOLDOWN);

        // Within the cooldown window the entry is served without a fingerprint
        // check, so it's not rebuilt even if the fingerprint has drifted.
        *cache.seam.fingerprint.borrow_mut() = Some("fp2".to_string());
        cache.get("/tmp/repo", None, CODE).unwrap();
        assert_eq!(*cache.seam.path_calls.borrow(), 1);

        // Force the cooldown to have elapsed → the next get revalidates, sees the
        // changed fingerprint, evicts, and rebuilds.
        cache.tasks.get_mut(&key).unwrap().revalidate_after = Instant::now();
        cache.get("/tmp/repo", None, CODE).unwrap();
        assert_eq!(*cache.seam.path_calls.borrow(), 2);
        assert_eq!(cache.size(), 1);

        // Rebuilt entry captured fp2; past the cooldown with an unchanged
        // fingerprint → revalidated but matches → served, no rebuild, and the
        // next revalidation is deferred by a fresh cooldown window.
        cache.tasks.get_mut(&key).unwrap().revalidate_after = Instant::now();
        cache.get("/tmp/repo", None, CODE).unwrap();
        assert_eq!(*cache.seam.path_calls.borrow(), 2);
        assert!(cache.tasks.get(&key).unwrap().revalidate_after > Instant::now());
    }

    #[test]
    fn cache_git_url_not_revalidated() {
        let mut cache = IndexCache::with_seam(Stub::new());
        let url = "https://github.com/org/repo.git";
        cache.get(url, None, CODE).unwrap();
        assert_eq!(*cache.seam.git_calls.borrow(), 1);

        // Even if the (local-only) fingerprint changes, git URLs are keyed by
        // URL+ref and never revalidated → always served from cache.
        *cache.seam.fingerprint.borrow_mut() = Some("fp2".to_string());
        cache.get(url, None, CODE).unwrap();
        assert_eq!(*cache.seam.git_calls.borrow(), 1);
    }

    #[test]
    fn cache_failure_not_poisoned() {
        let mut seam = Stub::new();
        seam.fail = true;
        let mut cache = IndexCache::with_seam(seam);
        assert!(cache.get("/tmp/will-fail", None, CODE).is_err());
        assert_eq!(cache.size(), 0);
    }

    #[test]
    fn get_index_rejects_unsafe_schemes() {
        let mut cache = IndexCache::with_seam(Stub::new());
        for url in [
            "ssh://git@github.com/o/r.git",
            "git://github.com/o/r.git",
            "file:///tmp/x",
        ] {
            let err = get_index(Some(url), None, None, CODE, &mut cache).unwrap_err();
            assert!(err.contains("Only https://, http://"), "{url}: {err}");
        }
    }

    #[test]
    fn get_index_requires_source() {
        let mut cache = IndexCache::with_seam(Stub::new());
        let err = get_index(None, None, None, CODE, &mut cache).unwrap_err();
        assert!(err.contains("No repo specified"));
    }

    #[test]
    fn get_index_allows_https_and_path() {
        let mut cache = IndexCache::with_seam(Stub::new());
        assert!(get_index(
            Some("https://github.com/o/r.git"),
            None,
            None,
            CODE,
            &mut cache
        )
        .is_ok());
        assert!(get_index(None, Some("/tmp/default"), None, CODE, &mut cache).is_ok());
    }

    #[test]
    fn search_tool_no_results() {
        let mut cache = IndexCache::with_seam(Stub::new());
        let out = search_tool(
            &mut cache,
            Some("/tmp/repo"),
            None,
            "anything",
            None,
            CODE,
            5,
            None,
            None,
        );
        assert_eq!(out, json!({ "error": "No results found." }).to_string());
    }

    struct OneChunkSeam;
    impl LoadOrBuild for OneChunkSeam {
        fn load_or_build(
            &self,
            _s: &str,
            _c: &[ContentType],
            _r: Option<&str>,
        ) -> Result<CspIndex, String> {
            Ok(index_with_chunk())
        }

        fn fingerprint(&self, _s: &str, _c: &[ContentType]) -> Option<String> {
            None
        }
    }

    #[test]
    fn search_tool_returns_results_json() {
        let mut cache = IndexCache::with_seam(OneChunkSeam);
        let out = search_tool(
            &mut cache,
            Some("/tmp/repo"),
            None,
            "main",
            None,
            CODE,
            5,
            None,
            None,
        );
        let value: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert!(value.get("query").is_some());
        assert!(value["results"].as_array().is_some());
        // Full content by default (max_snippet_lines = None).
        assert!(value["results"][0].get("content").is_some());
    }

    #[test]
    fn search_tool_records_savings_when_stats_file_given() {
        let mut cache = IndexCache::with_seam(OneChunkSeam);
        let dir = tempfile::tempdir().unwrap();
        let stats_file = dir.path().join("savings.jsonl");
        let _ = search_tool(
            &mut cache,
            Some("/tmp/repo"),
            None,
            "main",
            None,
            CODE,
            5,
            None,
            Some(&stats_file),
        );
        let content = std::fs::read_to_string(&stats_file).unwrap();
        let lines: Vec<&str> = content.lines().filter(|l| !l.is_empty()).collect();
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("\"call\":\"search\""));
    }

    #[test]
    fn search_tool_respects_max_snippet_lines_zero() {
        let mut cache = IndexCache::with_seam(OneChunkSeam);
        let out = search_tool(
            &mut cache,
            Some("/tmp/repo"),
            None,
            "main",
            None,
            CODE,
            5,
            Some(0),
            None,
        );
        let value: serde_json::Value = serde_json::from_str(&out).unwrap();
        let entry = &value["results"][0];
        // 0 lines → no content, but the location metadata is still present.
        assert!(entry.get("content").is_none());
        assert_eq!(entry["file_path"], "a.ts");
    }

    #[test]
    fn find_related_no_chunk_message() {
        let mut cache = IndexCache::with_seam(OneChunkSeam);
        let out = find_related_tool(
            &mut cache,
            Some("/tmp/repo"),
            None,
            "nope.ts",
            1,
            None,
            CODE,
            5,
            None,
            None,
        );
        assert!(out.contains("No chunk found at nope.ts:1"));
    }

    #[test]
    fn find_related_returns_json_for_known_chunk() {
        let mut cache = IndexCache::with_seam(OneChunkSeam);
        let out = find_related_tool(
            &mut cache,
            Some("/tmp/repo"),
            None,
            "a.ts",
            5,
            None,
            CODE,
            5,
            None,
            None,
        );
        // Either related results or the no-related error — both valid JSON.
        let value: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert!(value.get("query").is_some() || value.get("error").is_some());
    }
}
