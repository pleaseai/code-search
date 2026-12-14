use super::*;
use crate::graph::{resolve, CallSite, FileGraph, FileGraphs, GraphSymbol};
use crate::types::{Chunk, Definition};

fn sym(name: &str, start: u32, end: u32) -> GraphSymbol {
    GraphSymbol {
        name: name.into(),
        kind: "function".into(),
        line: start,
        start_line: start,
        end_line: end,
        parent: None,
    }
}

fn call(name: &str, line: u32, caller: Option<u32>) -> CallSite {
    CallSite {
        name: name.into(),
        line,
        caller,
    }
}

fn file(test: bool, symbols: Vec<GraphSymbol>, calls: Vec<CallSite>) -> FileGraph {
    FileGraph {
        test,
        symbols,
        calls,
        ..FileGraph::default()
    }
}

/// One chunk per file, listing the file's symbols as its definitions.
fn build(entries: Vec<(&str, FileGraph)>) -> (CallGraph, Vec<Chunk>) {
    let graphs: FileGraphs = entries
        .into_iter()
        .map(|(p, g)| (p.to_string(), g))
        .collect();
    let chunks: Vec<Chunk> = graphs
        .iter()
        .map(|(path, g)| Chunk {
            content: String::new(),
            file_path: path.clone(),
            start_line: 1,
            end_line: 100,
            language: Some("python".into()),
            definitions: Some(
                g.symbols
                    .iter()
                    .map(|s| Definition {
                        name: s.name.clone(),
                        kind: s.kind.clone(),
                        line: s.line,
                    })
                    .collect(),
            ),
        })
        .collect();
    (resolve(&graphs, &chunks, false), chunks)
}

fn chunk_of(chunks: &[Chunk], path: &str) -> usize {
    chunks.iter().position(|c| c.file_path == path).unwrap()
}

// --- seed expansion ---

fn expansion(follow: Follow) -> SeedExpansion {
    SeedExpansion {
        seeds: 1,
        share: 0.5,
        miss_factor: 0.5,
        follow,
        min_confidence: 0.8,
    }
}

/// `seed.py::handle_invoice` calls `parse_invoice` (a.py) and `flush` (b.py);
/// `caller.py::route` calls `handle_invoice`.
fn expansion_graph() -> (CallGraph, Vec<Chunk>) {
    build(vec![
        (
            "seed.py",
            file(
                false,
                vec![sym("handle_invoice", 1, 9)],
                vec![call("parse_invoice", 2, Some(0)), call("flush", 3, Some(0))],
            ),
        ),
        (
            "a.py",
            file(false, vec![sym("parse_invoice", 1, 5)], vec![]),
        ),
        ("b.py", file(false, vec![sym("flush", 1, 5)], vec![])),
        (
            "caller.py",
            file(
                false,
                vec![sym("route", 1, 5)],
                vec![call("handle_invoice", 2, Some(0))],
            ),
        ),
    ])
}

#[test]
fn a_neighbour_never_outranks_the_seed_that_reached_it() {
    // AC-004
    let (graph, chunks) = expansion_graph();
    let seed = chunk_of(&chunks, "seed.py");
    let mut scores = Scores::new();
    scores.insert(seed, 0.8);
    expand_seeds(
        &mut scores,
        &graph,
        "invoice handling",
        &chunks,
        &SeedExpansion {
            share: 1.0,
            ..expansion(Follow::Both)
        },
    );
    for path in ["a.py", "b.py", "caller.py"] {
        let score = scores[&chunk_of(&chunks, path)];
        assert!(score > 0.0 && score < scores[&seed], "{path}: {score}");
    }
}

#[test]
fn a_neighbour_matching_the_query_inherits_more() {
    // AC-005: parse_invoice matches "invoice", flush matches nothing.
    let (graph, chunks) = expansion_graph();
    let seed = chunk_of(&chunks, "seed.py");
    let mut scores = Scores::new();
    scores.insert(seed, 0.8);
    expand_seeds(
        &mut scores,
        &graph,
        "invoice handling",
        &chunks,
        &expansion(Follow::Callees),
    );
    let matching = scores[&chunk_of(&chunks, "a.py")];
    let other = scores[&chunk_of(&chunks, "b.py")];
    assert!((matching - 0.4).abs() < 1e-12);
    assert!((other - 0.2).abs() < 1e-12);
    assert!(
        !scores.contains_key(&chunk_of(&chunks, "caller.py")),
        "callers not followed"
    );
}

#[test]
fn expansion_keeps_higher_scores_and_follows_only_the_top_seeds() {
    let (graph, chunks) = expansion_graph();
    let seed = chunk_of(&chunks, "seed.py");
    let a = chunk_of(&chunks, "a.py");
    let caller = chunk_of(&chunks, "caller.py");
    let mut scores = Scores::new();
    scores.insert(caller, 0.9); // top seed: reaches seed.py as callee only
    scores.insert(seed, 0.8);
    scores.insert(a, 0.7);
    expand_seeds(
        &mut scores,
        &graph,
        "zzz",
        &chunks,
        &expansion(Follow::Callees),
    );
    // caller.py → handle_invoice inherits 0.9 * 0.5 * 0.5 = 0.225 < 0.8: kept.
    assert_eq!(scores[&seed], 0.8);
    assert_eq!(scores[&a], 0.7);
    // seed.py is not a seed (only the top one is), so b.py is not reached.
    assert!(!scores.contains_key(&chunk_of(&chunks, "b.py")));
}

#[test]
fn test_callers_are_never_pulled_in() {
    let (graph, chunks) = build(vec![
        ("lib.py", file(false, vec![sym("target", 1, 5)], vec![])),
        (
            "tests/test_lib.py",
            file(
                true,
                vec![sym("test_target", 1, 5)],
                vec![call("target", 2, Some(0))],
            ),
        ),
    ]);
    let lib = chunk_of(&chunks, "lib.py");
    let mut scores = Scores::new();
    scores.insert(lib, 0.8);
    expand_seeds(
        &mut scores,
        &graph,
        "target",
        &chunks,
        &expansion(Follow::Both),
    );
    assert_eq!(scores.len(), 1);
}
