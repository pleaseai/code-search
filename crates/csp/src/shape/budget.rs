//! Snippet budget (#133, FR-3): cap the total bytes of code a result list
//! carries, keeping the top results' code and reducing the rest to locations.

use crate::search::SearchResult;
use crate::utils::capped_content;

/// UTF-8 byte length of the content the wire carries for `result` under
/// `max_snippet_lines`; `0` when the cap omits the content.
fn cost(result: &SearchResult, max_snippet_lines: Option<usize>) -> usize {
    if result.shape.location_only {
        return 0;
    }
    capped_content(&result.chunk.content, max_snippet_lines).map_or(0, |c| c.len())
}

/// Spend `budget` bytes of code over `results` in rank order.
///
/// The top result always keeps its code, even when it alone exceeds the
/// budget; it consumes what is left. Each later result keeps its code while no
/// earlier one has been cut and its cost fits what remains. The first result
/// that does not fit, and every result after it, becomes location-only
/// (`shape.location_only`), including ones that would fit: there is no
/// backfill. A first result over the budget cuts every later one. A location-only result keeps every other field.
pub fn apply_snippet_budget(
    results: &mut [SearchResult],
    budget: usize,
    max_snippet_lines: Option<usize>,
) {
    let mut remaining = budget;
    let mut cut = false;
    for (i, result) in results.iter_mut().enumerate() {
        if cut {
            result.shape.location_only = true;
            continue;
        }
        let c = cost(result, max_snippet_lines);
        if i == 0 {
            // Always kept; one that overspends cuts everything below it.
            cut = c > remaining;
            remaining = remaining.saturating_sub(c);
        } else if c <= remaining {
            remaining -= c;
        } else {
            cut = true;
            result.shape.location_only = true;
        }
    }
}

#[cfg(test)]
#[path = "budget_tests.rs"]
mod tests;
