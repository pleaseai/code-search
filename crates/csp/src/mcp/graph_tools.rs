//! The `def`, `neighbors` and `impact` tool handlers (#134). Like the other
//! handlers they return the text the tool sends: rendered JSON, or a plain
//! message for a bad request or a failed build. They record no savings stats.

use crate::graph::{ImpactOptions, SymbolTarget};
use crate::indexing::index::CspIndex;
use crate::types::ContentType;
use crate::utils::render_graph;

use super::{get_repo_index, IndexCache, LoadOrBuild, RepoSelection};

const TARGET_MESSAGE: &str = "Pass either name, or file_path and line.";

/// The target of a `neighbors` or `impact` call: a name, or a file and line
/// (exactly one of the two forms).
pub fn graph_target(
    name: Option<&str>,
    file_path: Option<&str>,
    line: Option<i64>,
) -> Result<SymbolTarget, String> {
    match (name, file_path, line) {
        (Some(name), None, None) => Ok(SymbolTarget::Name(name.to_string())),
        (None, Some(file_path), Some(line)) => Ok(SymbolTarget::Location {
            file_path: file_path.to_string(),
            line,
        }),
        _ => Err(TARGET_MESSAGE.to_string()),
    }
}

/// The text of a `def` answer. Shared by the MCP tool and the CLI, so both
/// print the same bytes.
pub fn def_output(index: &CspIndex, name: &str) -> String {
    render_graph(&index.definitions(name))
}

/// The text of a `neighbors` answer, or the error message (`limit` 0).
pub fn neighbors_output(
    index: &CspIndex,
    target: &SymbolTarget,
    limit: Option<usize>,
) -> Result<String, String> {
    index.neighbors(target, limit).map(|r| render_graph(&r))
}

/// The text of an `impact` answer, or the error message (an option out of
/// range).
pub fn impact_output(
    index: &CspIndex,
    target: &SymbolTarget,
    options: &ImpactOptions,
) -> Result<String, String> {
    index.impact(target, options).map(|r| render_graph(&r))
}

/// `def` tool handler: where `name` is defined.
pub fn def_tool<S: LoadOrBuild>(
    cache: &mut IndexCache<S>,
    default_source: Option<&str>,
    default_ref: Option<&str>,
    name: &str,
    repo: Option<&RepoSelection>,
    content: &[ContentType],
) -> String {
    match get_repo_index(repo, default_source, default_ref, content, cache) {
        Ok(index) => def_output(&index, name),
        Err(e) => e,
    }
}

/// `neighbors` tool handler: direct callers, callees, tests and imports.
#[allow(clippy::too_many_arguments)]
pub fn neighbors_tool<S: LoadOrBuild>(
    cache: &mut IndexCache<S>,
    default_source: Option<&str>,
    default_ref: Option<&str>,
    name: Option<&str>,
    file_path: Option<&str>,
    line: Option<i64>,
    limit: Option<usize>,
    repo: Option<&RepoSelection>,
    content: &[ContentType],
) -> String {
    let target = match graph_target(name, file_path, line) {
        Ok(target) => target,
        Err(e) => return e,
    };
    match get_repo_index(repo, default_source, default_ref, content, cache) {
        Ok(index) => neighbors_output(&index, &target, limit).unwrap_or_else(|e| e),
        Err(e) => e,
    }
}

/// `impact` tool handler: transitive callers of the target.
#[allow(clippy::too_many_arguments)]
pub fn impact_tool<S: LoadOrBuild>(
    cache: &mut IndexCache<S>,
    default_source: Option<&str>,
    default_ref: Option<&str>,
    name: Option<&str>,
    file_path: Option<&str>,
    line: Option<i64>,
    options: &ImpactOptions,
    repo: Option<&RepoSelection>,
    content: &[ContentType],
) -> String {
    let target = match graph_target(name, file_path, line) {
        Ok(target) => target,
        Err(e) => return e,
    };
    match get_repo_index(repo, default_source, default_ref, content, cache) {
        Ok(index) => impact_output(&index, &target, options).unwrap_or_else(|e| e),
        Err(e) => e,
    }
}

#[cfg(test)]
mod graph_tools_tests;
