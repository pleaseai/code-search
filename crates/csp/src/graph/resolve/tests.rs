use super::*;
use crate::graph::CallSite;
use crate::types::Definition;

pub(super) fn sym(name: &str, start: u32, end: u32) -> GraphSymbol {
    GraphSymbol {
        name: name.into(),
        kind: "function".into(),
        line: start,
        start_line: start,
        end_line: end,
        parent: None,
        owner: None,
        declaration: false,
        signature: None,
    }
}

pub(super) fn call(name: &str, line: u32, caller: Option<u32>) -> CallSite {
    CallSite {
        name: name.into(),
        line,
        caller,
        qualifier: None,
        qualified_only: false,
    }
}

pub(super) fn file(symbols: Vec<GraphSymbol>, calls: Vec<CallSite>) -> FileGraph {
    FileGraph {
        symbols,
        calls,
        ..FileGraph::default()
    }
}

/// One chunk per file covering lines 1..=100, listing the file's symbols as
/// its definitions.
fn chunks_for(graphs: &FileGraphs) -> Vec<Chunk> {
    graphs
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
        .collect()
}

pub(super) fn graph_of(entries: Vec<(&str, FileGraph)>) -> (FileGraphs, Vec<Chunk>) {
    let graphs: FileGraphs = entries
        .into_iter()
        .map(|(p, g)| (p.to_string(), g))
        .collect();
    let chunks = chunks_for(&graphs);
    (graphs, chunks)
}

/// (caller file, caller symbol name or "<file>", callee file, callee name,
/// confidence) for every edge.
fn edges(graph: &CallGraph) -> Vec<(String, String, String, String, f64)> {
    graph
        .edges()
        .iter()
        .map(|e| {
            let caller = e
                .caller_symbol()
                .and_then(|id| graph.symbol(id))
                .map_or("<file>".to_string(), |s| s.name.clone());
            (
                graph.files[e.caller_file as usize].clone(),
                caller,
                graph.files[e.callee.file as usize].clone(),
                graph.symbol(e.callee).unwrap().name.clone(),
                e.confidence,
            )
        })
        .collect()
}

fn edge(
    caller_file: &str,
    caller: &str,
    file: &str,
    name: &str,
    confidence: f64,
) -> (String, String, String, String, f64) {
    (
        caller_file.into(),
        caller.into(),
        file.into(),
        name.into(),
        confidence,
    )
}

#[test]
fn a_unique_name_resolves_with_full_confidence() {
    let (graphs, chunks) = graph_of(vec![
        (
            "a.py",
            file(vec![sym("main", 1, 3)], vec![call("helper", 2, Some(0))]),
        ),
        ("b.py", file(vec![sym("helper", 1, 2)], vec![])),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(
        edges(&graph),
        vec![edge("a.py", "main", "b.py", "helper", 1.0)]
    );
    assert_eq!(graph.edges()[0].kind, EdgeKind::Calls);
}

#[test]
fn an_ambiguous_name_scores_lower_than_a_unique_one() {
    // AC-001: two `get` definitions, neither local nor imported.
    let (graphs, chunks) = graph_of(vec![
        (
            "a.py",
            file(
                vec![sym("main", 1, 5)],
                vec![call("get", 2, Some(0)), call("only", 3, Some(0))],
            ),
        ),
        (
            "b.py",
            file(vec![sym("get", 1, 2), sym("only", 3, 4)], vec![]),
        ),
        ("c.py", file(vec![sym("get", 1, 2)], vec![])),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(
        edges(&graph),
        vec![
            edge("a.py", "main", "b.py", "get", 0.5),
            edge("a.py", "main", "c.py", "get", 0.5),
            edge("a.py", "main", "b.py", "only", 1.0),
        ]
    );
    let stats = &graph.stats["python"];
    assert_eq!((stats.edges, stats.ambiguous_edges), (3, 2));
}

#[test]
fn among_several_the_local_or_imported_candidate_wins() {
    let (graphs, chunks) = graph_of(vec![
        (
            "pkg/a.py",
            FileGraph {
                imports: vec!["pkg.c".into()],
                ..file(
                    vec![sym("main", 1, 5), sym("get", 6, 7)],
                    vec![call("get", 2, Some(0)), call("put", 3, Some(0))],
                )
            },
        ),
        (
            "pkg/b.py",
            file(vec![sym("get", 1, 2), sym("put", 3, 4)], vec![]),
        ),
        (
            "pkg/c.py",
            file(vec![sym("get", 1, 2), sym("put", 3, 4)], vec![]),
        ),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(
        edges(&graph),
        vec![
            edge(
                "pkg/a.py",
                "main",
                "pkg/a.py",
                "get",
                AMBIGUOUS_LOCAL_CONFIDENCE
            ),
            edge(
                "pkg/a.py",
                "main",
                "pkg/c.py",
                "put",
                AMBIGUOUS_LOCAL_CONFIDENCE
            ),
        ]
    );
}

#[test]
fn a_call_prefers_its_own_files_definitions_and_recursion_stays_home() {
    // Two `get`s in the caller's file stay ambiguous rather than falling back
    // to the single imported one; a recursive `fib` never points at another
    // file's `fib`; a wrapper calling the imported `load` it shares a name with
    // keeps that edge.
    let (graphs, chunks) = graph_of(vec![
        (
            "pkg/a.py",
            FileGraph {
                imports: vec!["pkg.c".into()],
                ..file(
                    vec![
                        sym("main", 1, 5),
                        sym("get", 6, 7),
                        sym("get", 8, 9),
                        sym("fib", 10, 12),
                    ],
                    vec![call("get", 2, Some(0)), call("fib", 11, Some(3))],
                )
            },
        ),
        ("pkg/b.py", file(vec![sym("fib", 1, 3)], vec![])),
        (
            "pkg/c.py",
            file(vec![sym("get", 1, 2), sym("load", 3, 4)], vec![]),
        ),
        // A same-named wrapper delegating to an imported definition keeps
        // its edge.
        (
            "pkg/d.py",
            FileGraph {
                imports: vec!["pkg.c".into()],
                ..file(vec![sym("load", 1, 3)], vec![call("load", 2, Some(0))])
            },
        ),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    let third = 1.0 / 3.0;
    assert_eq!(
        edges(&graph),
        vec![
            edge("pkg/a.py", "main", "pkg/a.py", "get", third),
            edge("pkg/a.py", "main", "pkg/a.py", "get", third),
            edge("pkg/a.py", "main", "pkg/c.py", "get", third),
            edge(
                "pkg/d.py",
                "load",
                "pkg/c.py",
                "load",
                AMBIGUOUS_LOCAL_CONFIDENCE
            ),
        ]
    );
}

#[test]
fn unmatched_and_self_calls_yield_no_edge() {
    let (graphs, chunks) = graph_of(vec![(
        "a.py",
        file(
            vec![sym("fib", 1, 3)],
            vec![call("fib", 2, Some(0)), call("print", 3, Some(0))],
        ),
    )]);
    let graph = resolve(&graphs, &chunks, false);
    assert!(graph.is_empty());
    assert_eq!(graph.stats["python"].unresolved_calls, 2);
}

#[test]
fn mutual_recursion_is_two_edges_and_duplicates_collapse() {
    let (graphs, chunks) = graph_of(vec![(
        "a.py",
        file(
            vec![sym("even", 1, 3), sym("odd", 4, 6)],
            vec![
                call("odd", 2, Some(0)),
                call("odd", 3, Some(0)),
                call("even", 5, Some(1)),
            ],
        ),
    )]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(
        edges(&graph),
        vec![
            edge("a.py", "even", "a.py", "odd", 1.0),
            edge("a.py", "odd", "a.py", "even", 1.0),
        ]
    );
    assert_eq!(graph.edges()[0].line, 2);
}

#[test]
fn calls_from_test_files_are_test_edges() {
    let (graphs, chunks) = graph_of(vec![
        ("src/a.py", file(vec![sym("f", 1, 2)], vec![])),
        (
            "tests/test_a.py",
            FileGraph {
                test: true,
                ..file(vec![sym("test_f", 1, 2)], vec![call("f", 2, Some(0))])
            },
        ),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(graph.edges()[0].kind, EdgeKind::Tests);
    assert!(graph.is_test_file(1) && !graph.is_test_file(0));
}

#[test]
fn a_merged_index_resolves_each_repo_separately() {
    let (graphs, chunks) = graph_of(vec![
        (
            "one/a.py",
            file(vec![sym("main", 1, 2)], vec![call("helper", 2, Some(0))]),
        ),
        ("one/b.py", file(vec![sym("helper", 1, 2)], vec![])),
        (
            "two/a.py",
            file(vec![sym("main", 1, 2)], vec![call("helper", 2, Some(0))]),
        ),
        ("two/c.py", file(vec![sym("other", 1, 2)], vec![])),
    ]);
    let merged = resolve(&graphs, &chunks, true);
    assert_eq!(
        edges(&merged),
        vec![edge("one/a.py", "main", "one/b.py", "helper", 1.0)]
    );
    // Unpartitioned, `two/a.py` would reach `one/b.py`.
    assert_eq!(resolve(&graphs, &chunks, false).edges().len(), 2);
}

#[test]
fn symbols_map_to_the_chunk_holding_their_name() {
    let graphs: FileGraphs = [(
        "a.py".to_string(),
        file(
            vec![sym("f", 2, 3), sym("g", 12, 13)],
            vec![call("g", 3, Some(0)), call("f", 20, None)],
        ),
    )]
    .into();
    let chunk = |start, end, defs: Vec<(&str, u32)>| Chunk {
        content: String::new(),
        file_path: "a.py".into(),
        start_line: start,
        end_line: end,
        language: Some("python".into()),
        definitions: Some(
            defs.into_iter()
                .map(|(n, l)| Definition {
                    name: n.into(),
                    kind: "function".into(),
                    line: l,
                })
                .collect(),
        ),
    };
    let chunks = vec![
        chunk(1, 10, vec![("f", 2)]),
        chunk(11, 15, vec![("g", 12)]),
        chunk(16, 25, vec![]),
    ];
    let graph = resolve(&graphs, &chunks, false);
    let f = SymbolId { file: 0, symbol: 0 };
    let g = SymbolId { file: 0, symbol: 1 };
    assert_eq!(graph.symbol_chunk(f), Some(0));
    assert_eq!(graph.symbol_chunk(g), Some(1));
    assert_eq!(graph.chunk_symbols(1), &[g]);
    assert!(graph.chunk_symbols(2).is_empty());
    let file_level = graph.callers(f).next().unwrap();
    assert_eq!(graph.caller_chunk(file_level, &chunks), Some(2));
    let from_f = graph.callees(f).next().unwrap();
    assert_eq!(graph.caller_chunk(from_f, &chunks), Some(0));
}

// --- covering tests (FR-6) ---

fn test_file(symbols: Vec<GraphSymbol>, calls: Vec<CallSite>) -> FileGraph {
    FileGraph {
        test: true,
        ..file(symbols, calls)
    }
}

fn chunk_of(chunks: &[Chunk], path: &str) -> usize {
    chunks.iter().position(|c| c.file_path == path).unwrap()
}

fn covering(entries: Vec<(&str, FileGraph)>, path: &str) -> Option<(String, u32, u32)> {
    let (graphs, chunks) = graph_of(entries);
    let graph = resolve(&graphs, &chunks, false);
    graph
        .covering_test(chunk_of(&chunks, path), &chunks)
        .map(|t| (t.file_path, t.start_line, t.end_line))
}

#[test]
fn a_test_calling_the_result_is_its_covering_test() {
    // AC-008: the test's file and its function's line range.
    let found = covering(
        vec![
            ("a.py", file(vec![sym("helper", 1, 3)], vec![])),
            (
                "tests/test_a.py",
                test_file(
                    vec![sym("test_helper", 5, 9)],
                    vec![call("helper", 6, Some(0))],
                ),
            ),
        ],
        "a.py",
    );
    assert_eq!(found, Some(("tests/test_a.py".into(), 5, 9)));
}

#[test]
fn no_reaching_test_means_no_covering_test() {
    // AC-009, plus: an ambiguous (1/k) edge and a third hop do not count,
    // and a result in a test file gets none of its own.
    let entries = || {
        vec![
            ("a.py", file(vec![sym("lonely", 1, 3)], vec![])),
            ("b.py", file(vec![sym("dup", 1, 3)], vec![])),
            ("c.py", file(vec![sym("dup", 1, 3)], vec![])),
            ("d.py", file(vec![sym("deep", 1, 3)], vec![])),
            (
                "e.py",
                file(vec![sym("mid", 1, 3)], vec![call("deep", 2, Some(0))]),
            ),
            (
                "f.py",
                file(vec![sym("top", 1, 3)], vec![call("mid", 2, Some(0))]),
            ),
            (
                "tests/test_x.py",
                test_file(
                    vec![sym("test_x", 1, 4)],
                    vec![call("dup", 2, Some(0)), call("top", 3, Some(0))],
                ),
            ),
        ]
    };
    for path in ["a.py", "b.py", "d.py", "tests/test_x.py"] {
        assert_eq!(covering(entries(), path), None, "{path}");
    }
    // Two hops (test → top → mid) still reach `mid`.
    assert_eq!(
        covering(entries(), "e.py"),
        Some(("tests/test_x.py".into(), 1, 4))
    );
}

#[test]
fn the_nearest_then_first_test_wins_deterministically() {
    // AC-010: fewer hops first, then path order, whatever the file order.
    let entries = || {
        vec![
            ("a.py", file(vec![sym("target", 1, 3)], vec![])),
            (
                "b.py",
                file(vec![sym("wrapper", 1, 3)], vec![call("target", 2, Some(0))]),
            ),
            (
                "tests/test_a.py",
                test_file(
                    vec![sym("test_wrapper", 1, 3)],
                    vec![call("wrapper", 2, Some(0))],
                ),
            ),
            (
                "tests/test_z.py",
                test_file(
                    vec![sym("test_target", 1, 3)],
                    vec![call("target", 2, Some(0))],
                ),
            ),
            (
                "tests/test_y.py",
                test_file(
                    vec![sym("test_target_too", 7, 8)],
                    vec![call("target", 7, Some(0))],
                ),
            ),
        ]
    };
    let first = covering(entries(), "a.py");
    assert_eq!(first, Some(("tests/test_y.py".into(), 7, 8)));
    for _ in 0..5 {
        assert_eq!(covering(entries(), "a.py"), first);
    }
}

#[test]
fn the_strongest_path_through_a_caller_counts() {
    // `w` reaches the result through `f` at 0.8 and through `g` at 1.0, `v`
    // only through `f` at 0.8. Both tests are two hops away, so the stronger
    // path wins over path order.
    let found = covering(
        vec![
            ("a.py", file(vec![sym("f", 1, 3), sym("g", 4, 6)], vec![])),
            ("other.py", file(vec![sym("f", 1, 3)], vec![])),
            (
                "v.py",
                FileGraph {
                    imports: vec!["a".into()],
                    ..file(vec![sym("v", 1, 3)], vec![call("f", 2, Some(0))])
                },
            ),
            (
                "w.py",
                FileGraph {
                    imports: vec!["a".into()],
                    ..file(
                        vec![sym("w", 1, 4)],
                        vec![call("f", 2, Some(0)), call("g", 3, Some(0))],
                    )
                },
            ),
            (
                "tests/test_a.py",
                test_file(vec![sym("test_v", 1, 3)], vec![call("v", 2, Some(0))]),
            ),
            (
                "tests/test_z.py",
                test_file(vec![sym("test_w", 1, 3)], vec![call("w", 2, Some(0))]),
            ),
        ],
        "a.py",
    );
    assert_eq!(found, Some(("tests/test_z.py".into(), 1, 3)));
}

#[test]
fn a_body_chunk_and_a_file_level_test_call_are_covered() {
    // A chunk without a symbol name stands for the innermost symbol spanning
    // it; a file-level test call (an `it(...)` block) reports its chunk.
    let graphs: FileGraphs = [
        ("a.ts".to_string(), file(vec![sym("big", 1, 40)], vec![])),
        (
            "a.test.ts".to_string(),
            test_file(vec![], vec![call("big", 12, None)]),
        ),
    ]
    .into();
    let chunk = |path: &str, start: u32, end: u32, defs: Option<Vec<Definition>>| Chunk {
        content: String::new(),
        file_path: path.into(),
        start_line: start,
        end_line: end,
        language: Some("typescript".into()),
        definitions: defs,
    };
    let chunks = vec![
        chunk("a.test.ts", 1, 9, None),
        chunk("a.test.ts", 10, 20, None),
        chunk(
            "a.ts",
            1,
            20,
            Some(vec![Definition {
                name: "big".into(),
                kind: "function".into(),
                line: 1,
            }]),
        ),
        chunk("a.ts", 21, 40, None),
    ];
    let graph = resolve(&graphs, &chunks, false);
    let found = graph.covering_test(3, &chunks).unwrap();
    assert_eq!(
        (found.file_path.as_str(), found.start_line, found.end_line),
        ("a.test.ts", 10, 20)
    );
}

#[test]
fn every_call_line_is_kept_on_one_edge() {
    let (graphs, chunks) = graph_of(vec![(
        "a.py",
        file(
            vec![sym("f", 1, 20), sym("g", 21, 30)],
            vec![
                call("g", 12, Some(0)),
                call("g", 5, Some(0)),
                call("g", 9, Some(0)),
                call("g", 9, Some(0)),
            ],
        ),
    )]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(graph.edges().len(), 1);
    assert_eq!(graph.edges()[0].lines, vec![5, 9, 12]);
    assert_eq!(graph.edges()[0].line, 5);
}
