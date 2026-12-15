//! The shared tail of `search` and `find_related` (#133): run the shaped query,
//! record savings, and render the wire text. The MCP handlers and the CLI keep
//! only their own index acquisition, seed resolution and error messages, so the
//! two surfaces cannot drift apart.

use std::path::Path;

use serde_json::json;

use crate::indexing::index::{CspIndex, QueryOptions};
use crate::shape::ShapeOptions;
use crate::stats::save_search_stats;
use crate::types::{CallType, Chunk};
use crate::utils::format_results;

/// The text of a `search` answer: `{error}` when nothing matched, else the
/// formatted results. `stats_file`, when `Some`, records savings for the
/// shaped results.
pub fn search_output(
    index: &CspIndex,
    query: &str,
    top_k: usize,
    shape: &ShapeOptions,
    max_snippet_lines: Option<usize>,
    stats_file: Option<&Path>,
) -> String {
    let results = index.search_shaped(
        query,
        &QueryOptions {
            top_k: Some(top_k),
            ..Default::default()
        },
        shape,
        max_snippet_lines,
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

/// The text of a `find_related` answer for `seed`, which the caller resolved
/// from `file_path:line`.
// Positional like the tool signature it serves.
#[allow(clippy::too_many_arguments)]
pub fn find_related_output(
    index: &CspIndex,
    seed: &Chunk,
    file_path: &str,
    line: i64,
    top_k: usize,
    shape: &ShapeOptions,
    max_snippet_lines: Option<usize>,
    stats_file: Option<&Path>,
) -> String {
    let results = index.find_related_shaped(
        seed,
        &QueryOptions {
            top_k: Some(top_k),
            ..Default::default()
        },
        shape,
        max_snippet_lines,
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
