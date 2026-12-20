//! A C++ declaration links to the definition of its own overload only
//! (#301): the investigation's fixtures, parsed and resolved end to end.

use crate::chunking::source::chunk_source_detailed;
use crate::graph::{CallGraph, FileGraph, FileGraphs};

/// The graph facts of `src` chunked as `path`. A `.h` header goes through the
/// C grammar first, as indexing chunks it.
fn graph_of(path: &str, src: &str) -> FileGraph {
    let language = if path.ends_with(".h") { "c" } else { "cpp" };
    chunk_source_detailed(src, path, Some(language))
        .graph
        .unwrap_or_else(|| panic!("{path}: no graph"))
}

/// The (file, line, confidence) of each edge out of `caller`, sorted.
fn callees(graph: &CallGraph, caller: &str) -> Vec<(String, u32, f64)> {
    let mut found: Vec<(String, u32, f64)> = graph
        .edges()
        .iter()
        .filter(|e| {
            e.caller
                .and_then(|symbol| {
                    graph.symbol(crate::graph::SymbolId {
                        file: e.caller_file,
                        symbol,
                    })
                })
                .is_some_and(|s| s.name == caller)
        })
        .map(|e| {
            (
                graph.files[e.callee.file as usize].clone(),
                graph.symbol(e.callee).unwrap().line,
                e.confidence,
            )
        })
        .collect();
    found.sort_by(|a, b| a.partial_cmp(b).unwrap());
    found
}

fn resolve(files: &[(&str, &str)]) -> CallGraph {
    let graphs: FileGraphs = files
        .iter()
        .map(|(path, src)| (path.to_string(), graph_of(path, src)))
        .collect();
    crate::graph::resolve(&graphs, &[], false)
}

#[test]
#[ignore = "downloads tree-sitter grammars from GitHub releases"]
fn a_call_keeps_the_declaration_of_an_overload_that_has_no_definition() {
    let graph = resolve(&[
        ("util.hpp", "int helper(int x);\n"),
        ("other.cc", "int helper(const char* s) { return 0; }\n"),
        (
            "use.cc",
            "#include \"util.hpp\"\nvoid run() { helper(1); }\n",
        ),
        (
            "a.hpp",
            "class A {\n public:\n  void f(int x);\n  void f(const char* s);\n};\n",
        ),
        ("a.cc", "#include \"a.hpp\"\nvoid A::f(const char* s) {}\n"),
        ("go.cc", "#include \"a.hpp\"\nvoid go(A a) { a.f(1); }\n"),
        ("s.hpp", "int same(int a);\n"),
        ("s.cc", "int same(int b) { return b; }\n"),
        ("k.cc", "#include \"s.hpp\"\nvoid keep() { same(1); }\n"),
    ]);
    // AC-001: `helper(1)` reaches the `helper(int)` declaration.
    let run = callees(&graph, "run");
    assert!(
        run.iter().any(|(f, l, _)| f == "util.hpp" && *l == 1),
        "{run:?}"
    );
    // AC-002: `f(int)` (a.hpp line 3) stays a target.
    let go = callees(&graph, "go");
    assert!(go.iter().any(|(f, l, _)| f == "a.hpp" && *l == 3), "{go:?}");
    // `f(const char*)` (a.hpp line 4) yields to its matching definition in a.cc.
    assert!(
        !go.iter().any(|(f, l, _)| f == "a.hpp" && *l == 4),
        "{go:?}"
    );
    // AC-003: an equal signature still links only to the definition.
    assert_eq!(callees(&graph, "keep"), vec![("s.cc".to_string(), 1, 1.0)]);
}

#[test]
#[ignore = "downloads tree-sitter grammars from GitHub releases"]
fn a_friend_declaration_is_a_signed_declaration_and_keeps_its_targets() {
    // The friend declaration's owner is the class, the free definition has
    // none, so the two never pair: the call keeps both targets, as in #297.
    let header = "class X {\n  friend void g(int);\n};\n";
    let definition = "void g(int n) {}\n";
    let facts = graph_of("x.hpp", header);
    let friend = facts
        .symbols
        .iter()
        .find(|s| s.name == "g")
        .expect("the friend declaration is a symbol");
    assert!(friend.declaration);
    assert!(friend.signature.is_some());

    let graph = resolve(&[
        ("x.hpp", header),
        ("g.cc", definition),
        ("use.cc", "void caller() { g(1); }\n"),
    ]);
    assert_eq!(
        callees(&graph, "caller"),
        vec![("g.cc".to_string(), 1, 0.5), ("x.hpp".to_string(), 2, 0.5)]
    );
}
