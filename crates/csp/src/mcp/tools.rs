//! The `search` and `find_related` tool handlers.

use std::path::Path;

use serde_json::json;

use crate::indexing::index::QueryOptions;
use crate::stats::save_search_stats;
use crate::types::{CallType, ContentType};
use crate::utils::{format_results, resolve_chunk};

use super::{get_repo_index, IndexCache, LoadOrBuild, RepoSelection};

/// `search` tool handler. Returns a JSON string (results or `{error}`), or an
/// error message string on failure (mirroring upstream `mcp.py`, where
/// `_get_one_index` turns a build failure into a `ValueError` whose message the
/// tool returns).
/// `content` is the per-call selection already resolved against the server
/// default (see [`resolve_content_selection`](super::resolve_content_selection)). `stats_file`, when `Some`,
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
        chunk,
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
mod golden_tests;
#[cfg(test)]
mod tests;
