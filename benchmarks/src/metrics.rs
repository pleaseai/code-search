//! Ranking metrics. Port of semble `benchmarks/metrics.py` (MinishLab/semble@22a6c4c).

use csp::search::SearchResult;

use crate::data::{target_matches_location, Target};

/// Discounted cumulative gain of a ranked relevance list.
///
/// Upstream `metrics.dcg`: `sum(rel / log2(i + 2))` over 0-based positions `i`.
pub fn dcg(relevances: &[f64]) -> f64 {
    relevances
        .iter()
        .enumerate()
        .map(|(i, rel)| rel / ((i + 2) as f64).log2())
        .sum()
}

/// NDCG@k from the 1-based ranks at which relevant targets were found.
///
/// Upstream `metrics.ndcg_at_k`: relevance is binary — every target (primary
/// *and* secondary) counts as 1, a rank occupied by several targets still
/// counts once, ranks beyond `k` are ignored, and the ideal list holds
/// `min(k, n_relevant)` ones.
pub fn ndcg_at_k(relevant_ranks: &[usize], n_relevant: usize, k: usize) -> f64 {
    if n_relevant == 0 {
        return 0.0;
    }
    let mut relevances = vec![0.0; k];
    for &rank in relevant_ranks {
        if (1..=k).contains(&rank) {
            relevances[rank - 1] = 1.0;
        }
    }
    // dcg() of `min(k, n_relevant)` ones, without building the list.
    let ideal = (0..k.min(n_relevant))
        .map(|i| 1.0 / ((i + 2) as f64).log2())
        .sum::<f64>();
    if ideal > 0.0 {
        dcg(&relevances) / ideal
    } else {
        0.0
    }
}

/// 1-based rank of the first result whose chunk covers `target`.
///
/// Upstream `metrics.target_rank`.
pub fn target_rank(results: &[SearchResult], target: &Target) -> Option<usize> {
    results
        .iter()
        .position(|r| {
            let c = &r.chunk;
            target_matches_location(&c.file_path, c.start_line, c.end_line, target)
        })
        .map(|i| i + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use csp::types::Chunk;

    fn result(path: &str, start: u32, end: u32) -> SearchResult {
        SearchResult {
            chunk: Chunk {
                content: String::new(),
                file_path: path.into(),
                start_line: start,
                end_line: end,
                language: None,
                definitions: None,
            },
            score: 0.0,
            covering_test: None,
        }
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-12
    }

    #[test]
    fn perfect_and_empty_rankings() {
        assert!(close(ndcg_at_k(&[1], 1, 10), 1.0));
        assert!(close(ndcg_at_k(&[1, 2], 2, 10), 1.0));
        assert!(close(ndcg_at_k(&[], 2, 10), 0.0));
        assert!(close(ndcg_at_k(&[1], 0, 10), 0.0));
    }

    #[test]
    fn rank_discount_matches_upstream_formula() {
        // One relevant target found at rank 3: 1/log2(4) / 1.
        assert!(close(ndcg_at_k(&[3], 1, 10), 0.5));
        // Two relevant targets, one found at rank 2: (1/log2 3) / (1 + 1/log2 3).
        let expected = (1.0 / 3f64.log2()) / (1.0 + 1.0 / 3f64.log2());
        assert!(close(ndcg_at_k(&[2], 2, 10), expected));
    }

    #[test]
    fn ranks_beyond_k_and_duplicates_are_ignored() {
        assert!(close(ndcg_at_k(&[11], 1, 10), 0.0));
        // Two targets hit by the same chunk only fill one slot.
        let expected = 1.0 / (1.0 + 1.0 / 3f64.log2());
        assert!(close(ndcg_at_k(&[1, 1], 2, 10), expected));
    }

    #[test]
    fn ideal_dcg_is_capped_at_k() {
        let ranks: Vec<usize> = (1..=5).collect();
        assert!(close(ndcg_at_k(&ranks, 12, 5), 1.0));
    }

    #[test]
    fn target_rank_finds_first_covering_chunk() {
        let results = vec![
            result("b.rs", 1, 5),
            result("src/a.rs", 1, 9),
            result("a.rs", 10, 20),
        ];
        let whole = Target {
            path: "a.rs".into(),
            start_line: None,
            end_line: None,
        };
        let span = Target {
            path: "a.rs".into(),
            start_line: Some(12),
            end_line: Some(14),
        };
        let missing = Target {
            path: "c.rs".into(),
            start_line: None,
            end_line: None,
        };
        assert_eq!(target_rank(&results, &whole), Some(2));
        assert_eq!(target_rank(&results, &span), Some(3));
        assert_eq!(target_rank(&results, &missing), None);
    }
}
