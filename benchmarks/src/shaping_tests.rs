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
    let first = result(10, 29, 20);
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
    assert!(query_contained(&[first, second.clone()], None, &[&t]));
    assert!(query_contained(&[elsewhere.clone(), second], None, &[&t]));
    assert!(!query_contained(&[elsewhere], None, &[&t]));
    assert!(!query_contained(&[], None, &[&t]));
}

#[test]
fn content_bytes_count_capped_utf8() {
    let mut a = result(1, 3, 3); // "l0\nl1\nl2\n"
    a.chunk.content = "\u{e9}\nxx\nyy\n".into();
    let b = result(1, 3, 3); // "l0\nl1\nl2\n": 9 bytes
    assert_eq!(
        content_bytes(&[a.clone(), b.clone()], None),
        2 + 1 + 3 + 3 + 9
    );
    // Cap of 2 lines joins "\u{e9}" and "xx" with a newline (5 bytes); b gives "l0\nl1" (5).
    assert_eq!(content_bytes(&[a, b], Some(2)), 10);
}

#[test]
fn rows_are_the_baseline_and_signals() {
    let names: Vec<String> = row_specs(false).into_iter().map(|r| r.name).collect();
    assert_eq!(names, ["baseline", "signals"]);
    assert_eq!(row_specs(true).len(), 1);
    assert!(row_specs(false)[1].shape.signals);
    assert!(!row_specs(false)[0].shape.signals);
}
