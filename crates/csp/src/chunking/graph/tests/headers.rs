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
fn cpp_function_symbols_carry_a_signature_for_declarations_and_definitions() {
    // #301: a prototype and an out-of-line definition both get a signature,
    // and the two spellings of one overload agree.
    let src = "class A {\n public:\n  void f(int n) const;\n};\nvoid g(int);\n\
               void A::f(int) const {}\nvoid g(int x) {}\nint plain;\n";
    let graph = chunk_source_detailed(src, "a.cc", Some("cpp"))
        .graph
        .expect("cpp graph");
    let sig = |name: &str, declaration: bool| {
        let found: Vec<_> = graph
            .symbols
            .iter()
            .filter(|s| s.name == name && s.declaration == declaration)
            .collect();
        assert_eq!(found.len(), 1, "{name} declaration={declaration}");
        found[0].signature.clone()
    };
    assert!(sig("f", true).is_some());
    assert_eq!(sig("f", true), sig("f", false));
    assert!(sig("g", true).is_some());
    assert_eq!(sig("g", true), sig("g", false));
    assert_ne!(sig("f", true), sig("g", true));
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

/// Edges into `Name` from `use.cc`, as (callee file, confidence), with
/// `Flag` declared in `header` and defined out of line in `flag.cc` (AC-012).
fn name_targets(header: &str) -> Vec<(String, f64)> {
    let decl = "#include <string>\nclass Flag {\n public:\n  std::string Name() const;\n};\n";
    let def = "#include \"flag.h\"\nstd::string Flag::Name() const {\n  return name_;\n}\n";
    let user = "#include \"flag.h\"\nvoid Print(const Flag& flag) {\n  flag.Name();\n}\n";
    let language = if header.ends_with(".h") { "c" } else { "cpp" };
    let cpp = |src: &str, path: &str| {
        chunk_source_detailed(src, path, Some("cpp"))
            .graph
            .expect("cpp graph")
    };
    let graphs = FileGraphs::from([
        (
            header.to_string(),
            chunk_source_detailed(decl, header, Some(language))
                .graph
                .expect("header graph"),
        ),
        ("flag.cc".to_string(), cpp(def, "flag.cc")),
        ("use.cc".to_string(), cpp(user, "use.cc")),
    ]);
    let graph = crate::graph::resolve(&graphs, &[], false);
    graph
        .edges()
        .iter()
        .filter(|e| graph.symbol(e.callee).is_some_and(|s| s.name == "Name"))
        .map(|e| (graph.files[e.callee.file as usize].clone(), e.confidence))
        .collect()
}

#[test]
#[ignore = "downloads tree-sitter grammars from GitHub releases"]
fn a_call_links_to_the_out_of_line_definition_over_the_header_declaration() {
    // AC-012, for a `.h` header read by the C++ pass and for a `.hpp` one.
    for header in ["flag.h", "flag.hpp"] {
        assert_eq!(
            name_targets(header),
            vec![("flag.cc".to_string(), 1.0)],
            "{header}"
        );
    }
}

#[test]
#[ignore = "downloads tree-sitter grammars from GitHub releases"]
fn only_bodiless_cpp_functions_are_declarations() {
    let src = "int proto(int x);\nvoid inline_free() {}\nclass A {\n public:\n  void f() {}\n  void g();\n  virtual void h() = 0;\n};\nvoid A::g() {}\n";
    let file = chunk_source_detailed(src, "a.hpp", Some("cpp"))
        .graph
        .expect("cpp graph");
    let mut declared: Vec<(&str, u32)> = file
        .symbols
        .iter()
        .filter(|s| s.declaration)
        .map(|s| (s.name.as_str(), s.line))
        .collect();
    declared.sort_unstable();
    assert_eq!(declared, vec![("g", 6), ("h", 7), ("proto", 1)], "{file:?}");
    // C prototypes stay unmarked.
    let c = chunk_source_detailed(
        "int proto(int x);\nint proto(int x) { return x; }\n",
        "a.c",
        Some("c"),
    )
    .graph
    .expect("c graph");
    assert!(c.symbols.iter().all(|s| !s.declaration), "{c:?}");
}
