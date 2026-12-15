use super::*;
use csp::types::Chunk;

fn chunk(start: u32, end: u32, lines: usize) -> Chunk {
    Chunk {
        content: (0..lines).map(|i| format!("l{i}\n")).collect(),
        file_path: "a.rs".into(),
        start_line: start,
        end_line: end,
        language: None,
        definitions: None,
    }
}

fn result(start: u32, end: u32, lines: usize) -> SearchResult {
    SearchResult::new(chunk(start, end, lines), 1.0, None)
}

fn target(path: &str, span: Option<(u32, u32)>) -> Target {
    Target {
        path: path.into(),
        start_line: span.map(|s| s.0),
        end_line: span.map(|s| s.1),
    }
}

#[test]
fn tokens_count_chars_not_bytes() {
    assert_eq!(tokens_of("abcdefgh"), 2);
    assert_eq!(tokens_of("abc"), 0);
    assert_eq!(tokens_of("\u{e9}\u{e9}\u{e9}\u{e9}"), 1);
}

#[test]
fn whole_file_target_is_contained_by_any_code_but_not_by_none() {
    let t = target("a.rs", None);
    let r = result(1, 5, 5);
    assert!(result_contains(&r, None, &[&t]));
    assert!(result_contains(&r, Some(3), &[&t]));
    assert!(!result_contains(&r, Some(0), &[&t]));
    let mut loc = r.clone();
    loc.shape.location_only = true;
    assert!(!result_contains(&loc, None, &[&t]));
}

#[test]
fn span_target_needs_the_returned_lines_to_cover_it() {
    let r = result(10, 29, 20);
    let inside = target("a.rs", Some((12, 25)));
    assert!(result_contains(&r, None, &[&inside]));
    // The 10-line cap returns lines 10..=19 only.
    assert!(!result_contains(&r, Some(10), &[&inside]));
    assert!(result_contains(
        &r,
        Some(10),
        &[&target("a.rs", Some((10, 19)))]
    ));
    assert!(!result_contains(
        &r,
        Some(10),
        &[&target("a.rs", Some((10, 20)))]
    ));
    // A target starting before the chunk is never covered.
    assert!(!result_contains(
        &r,
        None,
        &[&target("a.rs", Some((5, 15)))]
    ));
}

#[test]
fn a_short_chunk_under_a_large_cap_covers_its_own_end() {
    let r = result(1, 4, 4);
    assert!(result_contains(
        &r,
        Some(10),
        &[&target("a.rs", Some((2, 4)))]
    ));
}

#[test]
fn any_matching_target_may_be_covered() {
    let r = result(10, 29, 20);
    let (far, near) = (
        target("a.rs", Some((20, 28))),
        target("a.rs", Some((10, 12))),
    );
    assert!(result_contains(&r, Some(10), &[&far, &near]));
    let other = target("b.rs", None);
    assert!(!result_contains(&r, None, &[&other]));
}

#[test]
fn the_first_relevant_hit_decides_and_no_hit_is_not_contained() {
    let t = target("a.rs", Some((12, 25)));
    let mut first = result(10, 29, 20);
    let mut elsewhere = result(1, 3, 3);
    elsewhere.chunk.file_path = "z.rs".into();
    let second = result(10, 29, 20);
    // First relevant hit is capped short of the span: the later full hit
    // does not rescue it.
    assert!(!query_contained(
        &[elsewhere.clone(), first.clone(), second.clone()],
        Some(10),
        &[&t]
    ));
    // Location-only first hit: not contained.
    first.shape.location_only = true;
    assert!(!query_contained(&[first, second.clone()], None, &[&t]));
    assert!(query_contained(&[elsewhere.clone(), second], None, &[&t]));
    assert!(!query_contained(&[elsewhere], None, &[&t]));
    assert!(!query_contained(&[], None, &[&t]));
}

#[test]
fn content_bytes_count_capped_utf8_and_skip_location_only() {
    let mut a = result(1, 3, 3); // "l0\nl1\nl2\n"
    a.chunk.content = "\u{e9}\nxx\nyy\n".into();
    let mut b = result(1, 3, 3);
    b.shape.location_only = true;
    assert_eq!(content_bytes(&[a.clone(), b.clone()], None), 2 + 1 + 3 + 3);
    // Cap of 2 lines joins "\u{e9}" and "xx" with a newline: 2 + 1 + 2.
    assert_eq!(content_bytes(&[a, b], Some(2)), 5);
}

#[test]
fn rows_cover_baseline_options_and_every_budget() {
    let names: Vec<String> = row_specs(&[500, 900], false)
        .into_iter()
        .map(|r| r.name)
        .collect();
    assert_eq!(
        names,
        [
            "baseline",
            "signals",
            "merge",
            "budget=500",
            "budget=900",
            "all(budget=500)",
            "all(budget=900)"
        ]
    );
    assert_eq!(row_specs(&[500], true).len(), 1);
    let all = &row_specs(&[500], false)[4];
    assert!(all.shape.signals && all.shape.merge_spans);
    assert_eq!(all.shape.snippet_budget, Some(500));
}

fn setting(name: &str, rows: &[(&str, f64, f64)]) -> SettingReport {
    SettingReport {
        setting: name.into(),
        max_snippet_lines: None,
        rows: rows
            .iter()
            .map(|(r, t, c)| RowReport {
                row: r.to_string(),
                mean_tokens: *t,
                contained_share: *c,
                mean_content_bytes: 0.0,
            })
            .collect(),
        signals_added_tokens: None,
    }
}

#[test]
fn gate_needs_fewer_tokens_and_no_lost_containment_at_both_settings() {
    let full = setting(
        "full",
        &[
            ("baseline", 100.0, 0.5),
            ("merge", 90.0, 0.5),
            ("budget=1", 80.0, 0.4),
            ("budget=2", 95.0, 0.5),
        ],
    );
    let cap = setting(
        "cap10",
        &[
            ("baseline", 50.0, 0.3),
            ("merge", 50.0, 0.3),
            ("budget=1", 40.0, 0.4),
            ("budget=2", 45.0, 0.3),
        ],
    );
    let gate = evaluate_gate(&[full, cap], &[1, 2]).unwrap();
    // Equal tokens at the cap: merge fails.
    assert!(!gate.merge.pass);
    assert!(gate.merge.checks[0].pass && !gate.merge.checks[1].pass);
    // budget=1 loses containment at full; budget=2 passes both.
    assert!(!gate.budget_values[0].pass);
    assert!(gate.budget_values[1].pass);
    assert!(gate.budget_pass);
}

#[test]
fn gate_is_absent_without_the_rows() {
    let only = setting("full", &[("baseline", 1.0, 1.0)]);
    assert!(evaluate_gate(&[only], &[1]).is_none());
}

#[test]
fn budget_fails_when_no_value_passes() {
    let s = setting(
        "full",
        &[
            ("baseline", 10.0, 0.5),
            ("merge", 9.0, 0.5),
            ("budget=1", 10.0, 0.5),
        ],
    );
    assert!(!evaluate_gate(&[s], &[1]).unwrap().budget_pass);
}
