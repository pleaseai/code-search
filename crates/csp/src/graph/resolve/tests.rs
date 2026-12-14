use super::*;
use crate::graph::CallSite;
use crate::types::Definition;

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

fn file(symbols: Vec<GraphSymbol>, calls: Vec<CallSite>) -> FileGraph {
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

fn graph_of(entries: Vec<(&str, FileGraph)>) -> (FileGraphs, Vec<Chunk>) {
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
