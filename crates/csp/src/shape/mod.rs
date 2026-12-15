//! Output shaping for search results (csp addition, #133): ranking signals,
//! same-file span merge and a snippet budget, applied after retrieval.

pub mod budget;
pub mod merge;

pub use budget::apply_snippet_budget;
pub use merge::merge_spans;

use crate::search::SearchResult;
use crate::types::Chunk;

/// Which shaping to apply. The default is all off: results are returned as
/// retrieved.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ShapeOptions {
    /// Report the ranking signals that changed each result's score.
    pub signals: bool,
    /// Merge same-file hits that sit close together into one span.
    pub merge_spans: bool,
    /// Total bytes of code across results; later results become
    /// location-only once it is spent.
    pub snippet_budget: Option<usize>,
}

/// Apply `shape` to retrieved results: merge first, then the budget, so the
/// budget is spent on the merged spans. `chunks` is the index's full chunk
/// list.
pub fn apply(
    results: Vec<SearchResult>,
    chunks: &[Chunk],
    shape: &ShapeOptions,
    max_snippet_lines: Option<usize>,
) -> Vec<SearchResult> {
    let mut results = if shape.merge_spans {
        merge_spans(results, chunks)
    } else {
        results
    };
    if let Some(budget) = shape.snippet_budget {
        apply_snippet_budget(&mut results, budget, max_snippet_lines);
    }
    results
}

#[cfg(test)]
mod shaped_tests;
