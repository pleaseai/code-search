use super::*;
use crate::search::SearchResult;
use crate::shape::{apply, ShapeOptions};
use crate::types::Chunk;

fn hit(path: &str, content: &str) -> SearchResult {
    SearchResult::new(
        Chunk {
            content: content.to_string(),
            file_path: path.to_string(),
            start_line: 1,
            end_line: content.lines().count().max(1) as u32,
            language: None,
            definitions: None,
        },
        1.0,
        None,
    )
}

fn flags(results: &[SearchResult]) -> Vec<bool> {
    results.iter().map(|r| r.shape.location_only).collect()
}

#[test]
fn the_top_result_keeps_its_code_and_cuts_everything_below_ac007_ac016() {
    // Cost 20 over a budget of 10: kept; the rest are cut even though tiny.
    let mut results = vec![hit("a", &"x".repeat(20)), hit("b", "y"), hit("c", "z")];
    apply_snippet_budget(&mut results, 10, None);
    assert_eq!(flags(&results), vec![false, true, true]);
    assert_eq!(results[0].chunk.content.len(), 20);
    // Location-only keeps everything else.
    assert_eq!(results[1].chunk.content, "y");
    assert_eq!(results[1].chunk.file_path, "b");
    assert_eq!(results[1].score, 1.0);
}

#[test]
fn a_zero_budget_still_keeps_the_top_result() {
    let mut results = vec![hit("a", "abc"), hit("b", "d")];
    apply_snippet_budget(&mut results, 0, None);
    assert_eq!(flags(&results), vec![false, true]);
}

#[test]
fn no_backfill_after_a_result_that_does_not_fit_ac015() {
    // 5 + 4 fit in 10; the 8-byte one does not; the later 1-byte one would fit.
    let mut results = vec![
        hit("a", "aaaaa"),
        hit("b", "bbbb"),
        hit("c", "cccccccc"),
        hit("d", "d"),
    ];
    apply_snippet_budget(&mut results, 10, None);
    assert_eq!(flags(&results), vec![false, false, true, true]);
}

#[test]
fn a_budget_larger_than_everything_changes_nothing_ac008() {
    let original = vec![hit("a", "aaaaa"), hit("b", "bbbb"), hit("c", "c")];
    let mut results = original.clone();
    apply_snippet_budget(&mut results, 1_000_000, None);
    assert_eq!(results, original);
    // An exact fit also keeps everything.
    apply_snippet_budget(&mut results, 10, None);
    assert_eq!(results, original);
}

#[test]
fn the_cost_is_utf8_bytes_after_the_line_cap() {
    // Each is 2 lines of 3 chars; capped to the first line the cost is 3 (ascii)
    // or 6 bytes (two-byte chars).
    let mut ascii = vec![hit("a", "abc\ndef\n"), hit("b", "ghi\njkl\n")];
    apply_snippet_budget(&mut ascii, 6, Some(1));
    assert_eq!(flags(&ascii), vec![false, false]);
    // Uncapped, the second would not fit.
    apply_snippet_budget(&mut ascii, 6, None);
    assert_eq!(flags(&ascii), vec![false, true]);

    let mut wide = vec![hit("a", "ééé\nx\n"), hit("b", "é\n")];
    apply_snippet_budget(&mut wide, 6, Some(1));
    // 6 bytes for the first line of "a" leaves 0; "é" (2 bytes) is cut.
    assert_eq!(flags(&wide), vec![false, true]);
}

#[test]
fn a_zero_line_cap_costs_nothing() {
    let mut results = vec![hit("a", "aaaa"), hit("b", "bbbb")];
    apply_snippet_budget(&mut results, 1, Some(0));
    assert_eq!(flags(&results), vec![false, false]);
}

#[test]
fn the_budget_is_charged_for_merged_spans_not_their_members_ac009() {
    // Members are 3 lines each; the merged span (1..=12) is 12 lines of 7 bytes.
    let chunks: Vec<Chunk> = (0..4)
        .map(|i| {
            let content: String = (i * 3 + 1..=i * 3 + 3)
                .map(|n| format!("line {n:02}\n"))
                .collect();
            Chunk {
                content,
                file_path: "a.txt".into(),
                start_line: i * 3 + 1,
                end_line: i * 3 + 3,
                language: None,
                definitions: None,
            }
        })
        .collect();
    let hits = || {
        vec![
            SearchResult::new(chunks[0].clone(), 0.9, None),
            SearchResult::new(chunks[3].clone(), 0.8, None),
            hit("b.txt", "b\n"),
        ]
    };
    // Merged span is 12 * 8 = 96 bytes. Budget 40 covers each member (24) but
    // not the span, so only the (kept-regardless) top result keeps code and the
    // next result is cut.
    let shape = ShapeOptions {
        merge_spans: true,
        snippet_budget: Some(40),
        ..Default::default()
    };
    let out = apply(hits(), &chunks, &shape, None);
    assert_eq!(out.len(), 2);
    assert_eq!(out[0].chunk.content.len(), 96);
    assert!(!out[0].shape.location_only);
    assert!(out[1].shape.location_only);

    // Without the merge the same budget keeps the first member and cuts the
    // second (24 + 24 > 40).
    let unmerged = ShapeOptions {
        snippet_budget: Some(40),
        ..Default::default()
    };
    let out = apply(hits(), &chunks, &unmerged, None);
    assert_eq!(flags(&out), vec![false, true, true]);
}

#[test]
fn all_off_shape_leaves_results_untouched() {
    let original = vec![hit("a", "aaaaa"), hit("b", "bbbb")];
    let out = apply(original.clone(), &[], &ShapeOptions::default(), Some(3));
    assert_eq!(out, original);
}
