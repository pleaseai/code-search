//! The shaped `CspIndex` entry points over the offline golden fixture.

use crate::indexing::index::QueryOptions;
use crate::mcp::test_support::golden_index;
use crate::shape::ShapeOptions;

fn opts(top_k: usize) -> QueryOptions {
    QueryOptions {
        top_k: Some(top_k),
        ..Default::default()
    }
}

#[test]
fn all_off_equals_search_and_find_related() {
    let index = golden_index();
    for query in ["Greeter", "how do I greet a user", "parse"] {
        assert_eq!(
            index.search_shaped(query, &opts(5), &ShapeOptions::default(), Some(2)),
            index.search(query, &opts(5)),
            "{query}"
        );
    }
    let seed = index.chunks[0].clone();
    assert_eq!(
        index.find_related_shaped(&seed, &opts(3), &ShapeOptions::default(), None),
        index.find_related(&seed, &opts(3))
    );
}

#[test]
fn signals_keep_order_and_scores_and_are_attached() {
    let index = golden_index();
    let plain = index.search("Greeter", &opts(5));
    let shape = ShapeOptions {
        signals: true,
        ..Default::default()
    };
    let shaped = index.search_shaped("Greeter", &opts(5), &shape, None);
    assert_eq!(plain.len(), shaped.len());
    for (p, s) in plain.iter().zip(&shaped) {
        assert_eq!(p.chunk, s.chunk);
        assert_eq!(p.score.to_bits(), s.score.to_bits());
        assert_eq!(p.covering_test, s.covering_test);
        assert!(s.shape.signals.is_some());
    }
    let names: Vec<_> = shaped[0]
        .shape
        .signals
        .as_ref()
        .unwrap()
        .iter()
        .map(|s| s.name())
        .collect();
    assert!(names.contains(&"definition"), "{names:?}");
}

#[test]
fn find_related_with_signals_lists_nothing_per_result_ac010() {
    let index = golden_index();
    let shape = ShapeOptions {
        signals: true,
        ..Default::default()
    };
    let seed = index.chunks[0].clone();
    let out = index.find_related_shaped(&seed, &opts(3), &shape, None);
    assert!(!out.is_empty());
    assert!(out.iter().all(|r| r.shape.signals == Some(vec![])));
}

#[test]
fn a_budget_cuts_later_results_through_the_entry_point() {
    let index = golden_index();
    let shape = ShapeOptions {
        snippet_budget: Some(1),
        ..Default::default()
    };
    let out = index.search_shaped("Greeter", &opts(5), &shape, None);
    assert!(out.len() > 1);
    assert!(!out[0].shape.location_only);
    assert!(out[1..].iter().all(|r| r.shape.location_only));
    let wire = crate::utils::format_results("q", &out, None, &Default::default());
    assert!(wire["results"][0].get("content").is_some());
    assert!(wire["results"][1].get("content").is_none());
}

#[test]
fn merging_through_the_entry_point_combines_same_file_hits() {
    let index = golden_index();
    let shape = ShapeOptions {
        merge_spans: true,
        ..Default::default()
    };
    let plain = index.search("Greeter", &opts(5));
    let out = index.search_shaped("Greeter", &opts(5), &shape, None);
    // src/greeter.py contributes two hits (lines 1-6 and 8-13).
    assert_eq!(out.len(), plain.len() - 1);
    let merged = out
        .iter()
        .find(|r| !r.shape.merged_from.is_empty())
        .expect("a merged result");
    assert_eq!(merged.chunk.file_path, "src/greeter.py");
    assert_eq!((merged.chunk.start_line, merged.chunk.end_line), (1, 13));
}
