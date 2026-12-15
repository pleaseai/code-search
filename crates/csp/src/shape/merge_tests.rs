use super::*;
use crate::chunking::source::chunk_source;
use crate::graph::CoveringTest;
use crate::ranking::signals::Signal;

/// A chunk over `start..=end` whose line `n` reads `line n`.
fn numbered(file: &str, start: u32, end: u32) -> Chunk {
    let content: String = (start..=end).map(|n| format!("line {n}\n")).collect();
    chunk(file, start, end, &content)
}

fn chunk(file: &str, start: u32, end: u32, content: &str) -> Chunk {
    Chunk {
        content: content.to_string(),
        file_path: file.to_string(),
        start_line: start,
        end_line: end,
        language: None,
        definitions: None,
    }
}

fn hit(chunk: &Chunk, score: f64) -> SearchResult {
    SearchResult::new(chunk.clone(), score, None)
}

fn lines(start: u32, end: u32) -> String {
    (start..=end).map(|n| format!("line {n}\n")).collect()
}

/// Ten-line chunks `1-10, 11-20, ...` over `n` lines.
fn tens(file: &str, n: u32) -> Vec<Chunk> {
    (0..n / 10)
        .map(|i| numbered(file, i * 10 + 1, i * 10 + 10))
        .collect()
}

fn range(start_line: u32, end_line: u32) -> LineRange {
    LineRange {
        start_line,
        end_line,
    }
}

#[test]
fn hits_thirty_lines_apart_merge_into_one_span() {
    // AC-004
    let chunks = tens("a.txt", 100);
    let out = merge_spans(vec![hit(&chunks[0], 0.9), hit(&chunks[4], 0.5)], &chunks);
    assert_eq!(out.len(), 1);
    let merged = &out[0];
    assert_eq!((merged.chunk.start_line, merged.chunk.end_line), (1, 50));
    assert_eq!(merged.chunk.content, lines(1, 50));
    assert_eq!(merged.shape.merged_from, vec![range(1, 10), range(41, 50)]);
}

#[test]
fn a_span_over_eighty_lines_stays_separate() {
    // AC-005: gap 30 is fine, but 1..=90 is 90 lines.
    let chunks = tens("a.txt", 100);
    let a = numbered("a.txt", 1, 30);
    let b = numbered("a.txt", 60, 90);
    let input = vec![hit(&a, 0.9), hit(&b, 0.8)];
    assert_eq!(merge_spans(input.clone(), &chunks), input);

    // Exactly 80 lines still merges.
    let c = numbered("a.txt", 51, 80);
    let out = merge_spans(vec![hit(&a, 0.9), hit(&c, 0.8)], &chunks);
    assert_eq!(out.len(), 1);
    assert_eq!((out[0].chunk.start_line, out[0].chunk.end_line), (1, 80));
}

#[test]
fn a_gap_over_forty_lines_stays_separate() {
    // AC-006: last line 10, next first line 51 -> gap 41.
    let chunks = tens("a.txt", 100);
    let a = numbered("a.txt", 1, 10);
    let far = numbered("a.txt", 51, 55);
    let input = vec![hit(&a, 0.9), hit(&far, 0.8)];
    assert_eq!(merge_spans(input.clone(), &chunks), input);

    // Gap 40 (next first line 50) merges.
    let near = numbered("a.txt", 50, 55);
    assert_eq!(
        merge_spans(vec![hit(&a, 0.9), hit(&near, 0.8)], &chunks).len(),
        1
    );
}

#[test]
fn overlapping_hits_merge() {
    let chunks = tens("a.txt", 40);
    let a = numbered("a.txt", 5, 25);
    let b = numbered("a.txt", 15, 35);
    let out = merge_spans(vec![hit(&a, 0.9), hit(&b, 0.8)], &chunks);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].chunk.content, lines(5, 35));
}

#[test]
fn a_shared_boundary_line_appears_once() {
    let a = numbered("a.txt", 1, 5);
    let b = numbered("a.txt", 5, 10);
    let chunks = vec![a.clone(), b.clone()];
    let out = merge_spans(vec![hit(&a, 0.9), hit(&b, 0.8)], &chunks);
    assert_eq!(out[0].chunk.content, lines(1, 10));
    assert_eq!(out[0].chunk.content.matches("line 5\n").count(), 1);
}

#[test]
fn a_boundary_line_seen_without_indentation_appears_once() {
    // An AST chunk starting mid-line loses its first line's indentation.
    let a = chunk("a.py", 1, 2, "def f():\n    return 1\n");
    let b = chunk("a.py", 2, 3, "return 1\nx = 2\n");
    let chunks = vec![a.clone(), b.clone()];
    let out = merge_spans(vec![hit(&b, 0.9), hit(&a, 0.8)], &chunks);
    assert_eq!(out[0].chunk.content, "def f():\n    return 1\nx = 2\n");
}

#[test]
fn minified_chunks_sharing_one_line_are_all_kept() {
    // The chunker splits one long line into several chunks with the same range.
    let p1 = chunk("m.js", 3, 3, "aaa");
    let p2 = chunk("m.js", 3, 3, "bbb");
    let p3 = chunk("m.js", 3, 4, "ccc\nnext\n");
    let head = chunk("m.js", 1, 2, "one\ntwo\n");
    let chunks = vec![head.clone(), p1.clone(), p2.clone(), p3.clone()];
    let out = merge_spans(vec![hit(&head, 0.9), hit(&p3, 0.8)], &chunks);
    assert_eq!(out[0].chunk.content, "one\ntwo\naaabbbccc\nnext\n");
}

#[test]
fn lines_no_chunk_covers_are_blank() {
    let a = numbered("a.txt", 1, 10);
    let b = numbered("a.txt", 20, 22);
    let chunks = vec![a.clone(), b.clone()];
    let out = merge_spans(vec![hit(&a, 0.9), hit(&b, 0.8)], &chunks);
    let expected = format!("{}{}{}", lines(1, 10), "\n".repeat(9), lines(20, 22));
    assert_eq!(out[0].chunk.content, expected);
    assert_eq!(out[0].chunk.content.lines().count(), 22);
}

#[test]
fn the_merged_result_sits_at_its_best_members_rank_and_takes_its_data() {
    let chunks = tens("a.txt", 60);
    let other = numbered("b.txt", 1, 5);
    let test = CoveringTest {
        file_path: "tests/a_test.txt".into(),
        start_line: 1,
        end_line: 3,
    };
    let mut best = hit(&chunks[4], 0.9);
    best.covering_test = Some(test.clone());
    best.shape.signals = Some(vec![Signal::Definition]);
    let mut weak = hit(&chunks[0], 0.2);
    weak.shape.signals = Some(vec![]);
    let tail = hit(&chunks[5], 0.1);
    // Ranks: other(0), best(1), other file(2), weak(3), tail(4).
    let first = hit(&other, 1.0);
    let third = hit(&numbered("c.txt", 1, 2), 0.5);
    let out = merge_spans(
        vec![first.clone(), best, third.clone(), weak, tail],
        &chunks,
    );
    // best, weak and tail merge (gaps within 40, span 1..=60); the list shrinks.
    assert_eq!(out.len(), 3);
    assert_eq!(out[0], first);
    assert_eq!(out[2], third);
    let merged = &out[1];
    assert_eq!(merged.score, 0.9);
    assert_eq!(merged.covering_test, Some(test));
    assert_eq!(merged.shape.signals, Some(vec![Signal::Definition]));
    assert_eq!(
        merged.shape.merged_from,
        vec![range(1, 10), range(41, 50), range(51, 60)]
    );
    assert_eq!(merged.chunk.language, None);
    assert_eq!(merged.chunk.content, lines(1, 60));
}

#[test]
fn merged_index_paths_merge_per_repo() {
    // A merged index prefixes every path with `label/`; files with the same
    // tail in different repos never mix.
    let api = tens("api/src/x.ts", 30);
    let web = tens("web/src/x.ts", 30);
    let chunks: Vec<Chunk> = api.iter().chain(&web).cloned().collect();
    let out = merge_spans(
        vec![hit(&api[0], 0.9), hit(&web[0], 0.8), hit(&api[2], 0.7)],
        &chunks,
    );
    assert_eq!(out.len(), 2);
    assert_eq!(out[0].chunk.file_path, "api/src/x.ts");
    assert_eq!(out[0].chunk.content, lines(1, 30));
    assert_eq!(out[1].chunk.file_path, "web/src/x.ts");
    assert!(out[1].shape.merged_from.is_empty());
}

#[test]
fn crlf_and_bare_cr_survive() {
    let a = chunk("w.txt", 1, 2, "a\r\nb\r\n");
    let b = chunk("w.txt", 3, 3, "c\rd\n");
    let d = chunk("w.txt", 6, 6, "f\r\n");
    let chunks = vec![a.clone(), b.clone(), d.clone()];
    let out = merge_spans(vec![hit(&a, 0.9), hit(&b, 0.8), hit(&d, 0.7)], &chunks);
    // Lines 4 and 5 are blank gap lines; after a `\r\n` line they are `\r\n`.
    assert_eq!(out[0].chunk.content, "a\r\nb\r\nc\rd\n\n\nf\r\n");
    let crlf_gap = chunk("w.txt", 1, 1, "a\r\n");
    let after = chunk("w.txt", 3, 3, "c\r\n");
    let out = merge_spans(
        vec![hit(&crlf_gap, 0.9), hit(&after, 0.8)],
        &[crlf_gap.clone(), after.clone()],
    );
    assert_eq!(out[0].chunk.content, "a\r\n\r\nc\r\n");
}

#[test]
fn a_chunk_ending_without_a_newline_does_not_run_into_the_next_line() {
    let a = chunk("a.py", 1, 1, "def f():");
    let b = chunk("a.py", 2, 2, "    pass");
    let chunks = vec![a.clone(), b.clone()];
    let out = merge_spans(vec![hit(&a, 0.9), hit(&b, 0.8)], &chunks);
    assert_eq!(out[0].chunk.content, "def f():\n    pass");
}

#[test]
fn merging_is_deterministic_and_leaves_unmergeable_lists_equal() {
    let chunks: Vec<Chunk> = ["a.txt", "b.txt", "c.txt"]
        .iter()
        .flat_map(|f| tens(f, 100))
        .collect();
    let far: Vec<SearchResult> = vec![
        hit(&chunks[0], 0.9),
        hit(&chunks[10], 0.8),
        hit(&chunks[20], 0.7),
        hit(&chunks[9], 0.6),
    ];
    assert_eq!(merge_spans(far.clone(), &chunks), far);

    let close = vec![
        hit(&chunks[0], 0.9),
        hit(&chunks[10], 0.8),
        hit(&chunks[2], 0.7),
        hit(&chunks[11], 0.6),
        hit(&chunks[20], 0.5),
    ];
    let first = merge_spans(close.clone(), &chunks);
    for _ in 0..10 {
        assert_eq!(merge_spans(close.clone(), &chunks), first);
    }
    assert_eq!(first.len(), 3);
    assert!(merge_spans(Vec::new(), &chunks).is_empty());
}

#[test]
fn rebuilds_a_real_chunked_file_verbatim() {
    // Line-chunked plain text: merged lines equal the source's lines.
    let source: String = (1..=120)
        .map(|n| format!("row {n:03} {}\n", "x".repeat(30)))
        .collect();
    let chunks = chunk_source(&source, "notes/big.txt", None);
    assert!(chunks.len() >= 4, "{} chunks", chunks.len());
    let first = &chunks[0];
    let third = &chunks[2];
    let out = merge_spans(vec![hit(third, 0.9), hit(first, 0.8)], &chunks);
    assert_eq!(out.len(), 1);
    let merged = &out[0].chunk;
    let expected: String = source
        .split_inclusive('\n')
        .skip(merged.start_line as usize - 1)
        .take((merged.end_line - merged.start_line + 1) as usize)
        .collect();
    assert_eq!(merged.content, expected);
    assert_eq!(merged.start_line, first.start_line);
    assert_eq!(merged.end_line, third.end_line);
}
