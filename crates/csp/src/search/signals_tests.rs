//! Traced-vs-untraced equivalence and signal attribution on the offline golden
//! fixture (#133).

use super::*;
use crate::mcp::test_support::golden_index;
use crate::ranking::boosting::apply_query_boost_traced;
use crate::ranking::penalties::rerank_top_k_traced;

fn run(
    query: &str,
    rerank: bool,
    alpha: Option<f64>,
    traced: bool,
) -> Vec<(SearchResult, Vec<Signal>)> {
    let index = golden_index();
    let options = SearchOptions {
        rerank: Some(rerank),
        alpha,
        ..Default::default()
    };
    let args = (
        query,
        &index.model,
        &index.semantic_index,
        &index.sparse_index,
        &index.chunks[..],
        5,
        &options,
    );
    if traced {
        search_traced(args.0, args.1, args.2, args.3, args.4, args.5, args.6)
    } else {
        search(args.0, args.1, args.2, args.3, args.4, args.5, args.6)
            .into_iter()
            .map(|r| (r, Vec::new()))
            .collect()
    }
}

fn names(signals: &[Signal]) -> Vec<&'static str> {
    signals.iter().map(|s| s.name()).collect()
}

fn signals_of<'a>(
    results: &'a [(SearchResult, Vec<Signal>)],
    file: &str,
    start: u32,
) -> &'a [Signal] {
    &results
        .iter()
        .find(|(r, _)| r.chunk.file_path == file && r.chunk.start_line == start)
        .unwrap_or_else(|| panic!("{file}:{start} not in results"))
        .1
}

#[test]
fn traced_run_matches_untraced_order_and_scores() {
    for query in ["Greeter", "how do I greet a user", "parse", "greet_all"] {
        for rerank in [true, false] {
            for alpha in [None, Some(1.0), Some(0.0)] {
                let plain = run(query, rerank, alpha, false);
                let traced = run(query, rerank, alpha, true);
                assert_eq!(plain.len(), traced.len(), "{query} {rerank} {alpha:?}");
                for ((p, _), (t, _)) in plain.iter().zip(&traced) {
                    assert_eq!(p, t, "{query} rerank={rerank} alpha={alpha:?}");
                    assert_eq!(p.score.to_bits(), t.score.to_bits());
                }
            }
        }
    }
}

#[test]
fn a_symbol_defining_chunk_lists_definition() {
    let results = run("Greeter", true, None, true);
    let signals = names(signals_of(&results, "src/greeter.py", 1));
    assert!(signals.contains(&"definition"), "{signals:?}");
    // Pipeline order: coherence before definition.
    let first = signals.iter().position(|s| *s == "definition").unwrap();
    if let Some(c) = signals.iter().position(|s| *s == "file_coherence") {
        assert!(c < first, "{signals:?}");
    }
}

#[test]
fn path_penalties_are_named_per_component() {
    let results = run("Greeter", true, None, true);
    assert!(
        names(signals_of(&results, "types/greeter.d.ts", 1)).contains(&"declaration_file_penalty")
    );
    assert!(names(signals_of(&results, "src/__init__.py", 1)).contains(&"reexport_penalty"));

    let nl = run("how do I greet a user", true, None, true);
    assert!(names(signals_of(&nl, "tests/test_greeter.py", 1)).contains(&"test_file_penalty"));
}

#[test]
fn rerank_off_records_nothing() {
    let results = run("Greeter", false, None, true);
    assert!(!results.is_empty());
    assert!(results.iter().all(|(_, signals)| signals.is_empty()));
}

#[test]
fn penalties_are_not_recorded_when_the_sparse_leg_is_off() {
    // alpha = 1.0: penalties inactive (alpha_weight < 1.0 is false).
    let results = run("how do I greet a user", true, Some(1.0), true);
    assert!(results
        .iter()
        .all(|(_, signals)| !names(signals).iter().any(|n| n.ends_with("_penalty"))));
}

#[test]
fn a_second_chunk_from_one_file_lists_saturation_decay() {
    let results = run("Greeter", true, None, true);
    // src/greeter.py contributes two chunks; the lower-ranked one decays.
    let (first, second) = {
        let mut hits = results
            .iter()
            .filter(|(r, _)| r.chunk.file_path == "src/greeter.py");
        (hits.next().unwrap(), hits.next().unwrap())
    };
    assert!(first.0.score > second.0.score);
    assert!(!names(&first.1).contains(&"file_saturation_decay"));
    assert!(names(&second.1).contains(&"file_saturation_decay"));
}

#[test]
fn a_chunk_no_stage_touched_lists_nothing() {
    let chunks = golden_index().chunks;
    let mut scores = Scores::new();
    scores.insert(4, 1.0); // src/parser.py: no stem/definition match for this query
    let mut log = SignalLog::new();
    let boosted = apply_query_boost_traced(&scores, "zzz qqq", &chunks, Some(&mut log));
    let ranked = rerank_top_k_traced(&boosted, &chunks, 5, true, Some(&mut log));
    assert_eq!(ranked.len(), 1);
    assert!(log.signals_for(4).is_empty());
}
