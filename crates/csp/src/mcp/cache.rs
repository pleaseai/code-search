//! The session index cache: [`IndexCache`], its build-or-reuse [`LoadOrBuild`]
//! seam, and the memoized multi-repo merge.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use indexmap::IndexMap;

use crate::indexing::grammars::grammar_available_offline;
use crate::indexing::index::{
    load_or_build_index, source_fingerprint, CspIndex, LoadOrBuildOptions,
};
use crate::types::ContentType;
use crate::utils::is_git_url;

use super::content::normalize_content;
use super::{grammars, models, ModelSignature};

/// Maximum number of distinct sources held in the session cache (LRU).
pub(super) const CACHE_MAX_SIZE: usize = 10;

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
pub(super) struct CacheEntry {
    index: Arc<CspIndex>,
    /// Source fingerprint captured at build time; `None` for git URLs (no
    /// fingerprint check). A live fingerprint that differs means the entry is stale.
    fingerprint: Option<String>,
    /// Staleness re-checks (models, then fingerprint) for this entry are
    /// skipped until this instant, so a slow-to-build repo isn't re-walked on
    /// every query.
    pub(super) revalidate_after: Instant,
    /// Cooldown restored after each successful revalidation.
    pub(super) revalidate_cooldown: std::time::Duration,
}

/// Identity of one exact index variant in the session cache: the source (a git
/// URL's canonical form, or the resolved local path), a git URL's ref, and the
/// normalized content list (upstream `_CacheKey = tuple[str, tuple[ContentType,
/// ...]]`, #247). The ref is its own field rather than a `@ref` suffix, so a
/// URL at a ref never collides with another URL that ends in `@ref`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct CacheKey {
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
    pub(super) tasks: IndexMap<CacheKey, CacheEntry>,
    pub(super) seam: S,
    /// The last multi-repo merge and the parts it was built from (upstream
    /// `_IndexCache._merged`). Dropped whenever one of those parts leaves
    /// `tasks`, so it never outlives (or keeps alive) an evicted index.
    pub(super) merged: Option<MergedEntry>,
}

/// A memoized [`CspIndex::merge`] result keyed by the identity of its parts
/// and the spellings they were passed under. Two spellings of one git URL share
/// a session entry, so the spellings must match too, or a reused merge would
/// list an earlier call's URLs in its `repos` map.
pub(super) struct MergedEntry {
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

    pub(super) fn compute_key(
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

#[cfg(test)]
mod tests;
