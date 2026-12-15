//! The `search` and `find_related` tool handlers.

use std::path::Path;

use crate::shape::ShapeOptions;
use crate::types::ContentType;
use crate::utils::resolve_chunk;

use super::{get_repo_index, shaped_output, IndexCache, LoadOrBuild, RepoSelection};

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
    shape: &ShapeOptions,
    max_snippet_lines: Option<usize>,
    stats_file: Option<&Path>,
) -> String {
    let index = match get_repo_index(repo, default_source, default_ref, content, cache) {
        Ok(idx) => idx,
        Err(e) => return e,
    };
    shaped_output::search_output(&index, query, top_k, shape, max_snippet_lines, stats_file)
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
    shape: &ShapeOptions,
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
    shaped_output::find_related_output(
        &index,
        chunk,
        file_path,
        line,
        top_k,
        shape,
        max_snippet_lines,
        stats_file,
    )
}

#[cfg(test)]
mod golden_tests;
#[cfg(test)]
mod tests;
