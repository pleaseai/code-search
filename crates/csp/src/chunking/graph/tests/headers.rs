//! C++ in `.h` headers read with the C++ graph rules (#297, T002). The `.h`
//! files go through `chunk_source_detailed` as C, as indexing chunks them.

use crate::chunking::source::chunk_source_detailed;
use crate::graph::{CallGraph, FileGraph, FileGraphs, SymbolId};

/// The graph facts of `src` chunked as the C file `path`.
fn header_graph(path: &str, src: &str) -> FileGraph {
    chunk_source_detailed(src, path, Some("c"))
        .graph
        .unwrap_or_else(|| panic!("{path}: no graph"))
}

/// Each edge into a symbol named `name`, as (callee line, the callee's owning
/// type, confidence). The owner is the enclosing symbol's name, or the
/// recorded owner of an out-of-line definition.
fn callees(graph: &CallGraph, name: &str) -> Vec<(u32, Option<String>, f64)> {
    graph
        .edges()
        .iter()
        .filter_map(|e| {
            let callee = graph.symbol(e.callee)?;
            let parent = callee.parent.and_then(|symbol| {
                graph.symbol(SymbolId {
                    file: e.callee.file,
                    symbol,
                })
            });
            let owner = callee
                .owner
                .clone()
                .or_else(|| parent.map(|p| p.name.clone()));
            (callee.name == name).then_some((callee.line, owner, e.confidence))
        })
        .collect()
}

#[test]
#[ignore = "downloads tree-sitter grammars from GitHub releases"]
fn header_method_called_on_a_typed_parameter_links_to_its_class() {
    // AC-005: `Flag` and `Other` both declare `Name`; the `.cc` caller calls
    // it on a `const Flag&` parameter.
    let flag = "#include <string>\nclass Flag {\n public:\n  std::string Name() const;\n};\n";
    let other = "#include <string>\nclass Other {\n public:\n  std::string Name() const;\n};\n";
    let user = "#include \"flag.h\"\nvoid Print(const Flag& flag) {\n  flag.Name();\n}\n";
    let caller = chunk_source_detailed(user, "use.cc", Some("cpp"))
        .graph
        .expect("cpp graph");
    let graphs = FileGraphs::from([
        ("flag.h".to_string(), header_graph("flag.h", flag)),
        ("other.h".to_string(), header_graph("other.h", other)),
        ("use.cc".to_string(), caller),
    ]);
    let graph = crate::graph::resolve(&graphs, &[], false);
    let names = callees(&graph, "Name");
    assert_eq!(names, vec![(4, Some("Flag".to_string()), 1.0)]);
}

#[test]
#[ignore = "downloads tree-sitter grammars from GitHub releases"]
fn header_inline_method_is_the_caller_of_its_calls() {
    // AC-006
    let src = "void h(void);\nclass A {\n public:\n  void g() { h(); }\n};\n";
    let file = header_graph("a.h", src);
    let call = file
        .calls
        .iter()
        .find(|c| c.name == "h")
        .unwrap_or_else(|| panic!("no call to h: {:?}", file.calls));
    let caller = call.caller.map(|i| &file.symbols[i as usize]);
    assert_eq!(caller.map(|s| s.name.as_str()), Some("g"), "{file:?}");
    let owner = caller
        .and_then(|s| s.parent)
        .map(|i| &file.symbols[i as usize]);
    assert_eq!(owner.map(|s| s.name.as_str()), Some("A"), "{file:?}");
}

#[test]
#[ignore = "downloads tree-sitter grammars from GitHub releases"]
fn header_field_receiver_narrows_to_its_type() {
    // AC-007: `Repo` (line 1) and `Cache` both define `save`; `Store`'s inline
    // method calls it on its `Repo repo` field.
    let src = "class Repo { public: void save() {} };\nclass Cache { public: void save() {} };\nclass Store {\n  Repo repo;\n public:\n  void flush() { repo.save(); }\n};\n";
    let graphs = FileGraphs::from([("store.h".to_string(), header_graph("store.h", src))]);
    let graph = crate::graph::resolve(&graphs, &[], false);
    let saves = callees(&graph, "save");
    assert_eq!(saves, vec![(1, Some("Repo".to_string()), 1.0)]);
}
