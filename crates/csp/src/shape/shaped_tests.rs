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
            index.search_shaped(query, &opts(5), &ShapeOptions::default()),
            index.search(query, &opts(5)),
            "{query}"
        );
    }
    let seed = index.chunks[0].clone();
    assert_eq!(
        index.find_related_shaped(&seed, &opts(3), &ShapeOptions::default()),
        index.find_related(&seed, &opts(3))
    );
}

#[test]
fn signals_keep_order_and_scores_and_are_attached() {
    let index = golden_index();
    let plain = index.search("Greeter", &opts(5));
    let shape = ShapeOptions { signals: true };
    let shaped = index.search_shaped("Greeter", &opts(5), &shape);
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
    let shape = ShapeOptions { signals: true };
    let seed = index.chunks[0].clone();
    let out = index.find_related_shaped(&seed, &opts(3), &shape);
    assert!(!out.is_empty());
    assert!(out.iter().all(|r| r.shape.signals == Some(vec![])));
}
