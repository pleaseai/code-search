//! Resolving the tools' `repo` argument to a cached index: one source, the
//! server default, or a list merged into one.

use std::sync::Arc;

use serde_json::json;

use crate::indexing::index::CspIndex;
use crate::types::ContentType;
use crate::utils::is_git_url;

use super::{IndexCache, LoadOrBuild};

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

#[cfg(test)]
mod tests;
