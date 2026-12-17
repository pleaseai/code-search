//! Qualifier narrowing (ADR 0013): fact shapes as the tree-sitter supplements
//! emit them, built by hand so the tests run offline.

use super::tests::{graph_of, sym};
use super::*;
use crate::graph::CallSite;

/// A type-like or member symbol with an explicit kind, parent and owner.
pub(super) fn member(
    name: &str,
    kind: &str,
    lines: (u32, u32),
    parent: Option<u32>,
    owner: Option<&str>,
) -> GraphSymbol {
    GraphSymbol {
        kind: kind.into(),
        parent,
        owner: owner.map(Into::into),
        ..sym(name, lines.0, lines.1)
    }
}

pub(super) fn qcall(
    name: &str,
    line: u32,
    caller: Option<u32>,
    qualifier: &str,
    only: bool,
) -> CallSite {
    CallSite {
        name: name.into(),
        line,
        caller,
        qualifier: Some(qualifier.into()),
        qualified_only: only,
    }
}

fn caller_fn() -> GraphSymbol {
    sym("main", 1, 50)
}

/// Callee `file::name` edges of every call from "main" in `caller_path`, with
/// confidence.
pub(super) fn targets(graph: &CallGraph, caller_path: &str) -> Vec<(String, String, f64)> {
    graph
        .edges()
        .iter()
        .filter(|e| graph.files[e.caller_file as usize] == caller_path)
        .map(|e| {
            (
                graph.files[e.callee.file as usize].clone(),
                graph.symbol(e.callee).unwrap().name.clone(),
                e.confidence,
            )
        })
        .collect()
}

pub(super) fn named_class(class: &str, method: &str) -> FileGraph {
    FileGraph {
        symbols: vec![
            member(class, "class", (1, 20), None, None),
            member(method, "method", (2, 5), Some(0), None),
        ],
        ..FileGraph::default()
    }
}

pub(super) fn caller_file(calls: Vec<CallSite>) -> FileGraph {
    FileGraph {
        symbols: vec![caller_fn()],
        calls,
        ..FileGraph::default()
    }
}

#[test]
fn a_type_qualifier_keeps_only_that_types_member_java_csharp_ts() {
    // `Foo.bar()` with `bar` in both `Foo` and `Baz`: AC-003.
    let (graphs, chunks) = graph_of(vec![
        ("A.java", named_class("Foo", "bar")),
        ("B.java", named_class("Baz", "bar")),
        (
            "M.java",
            caller_file(vec![qcall("bar", 5, Some(0), "Foo", false)]),
        ),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(
        targets(&graph, "M.java"),
        vec![("A.java".into(), "bar".into(), 1.0)]
    );
}

#[test]
fn only_the_last_qualifier_segment_names_the_type() {
    let (graphs, chunks) = graph_of(vec![
        ("A.cs", named_class("Foo", "bar")),
        ("B.cs", named_class("Baz", "bar")),
        (
            "M.cs",
            caller_file(vec![qcall("bar", 5, Some(0), "NS.Foo", false)]),
        ),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(
        targets(&graph, "M.cs"),
        vec![("A.cs".into(), "bar".into(), 1.0)]
    );
}

#[test]
fn cpp_scope_and_namespace_qualifiers() {
    // `ns::Foo::bar()`: Q = Foo, an out-of-line owner.
    let out_of_line = |owner: &str| FileGraph {
        symbols: vec![member("bar", "function", (1, 5), None, Some(owner))],
        ..FileGraph::default()
    };
    let (graphs, chunks) = graph_of(vec![
        ("a.cpp", out_of_line("Foo")),
        ("b.cpp", out_of_line("Baz")),
        (
            "m.cpp",
            caller_file(vec![qcall("bar", 5, Some(0), "ns::Foo", false)]),
        ),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(
        targets(&graph, "m.cpp"),
        vec![("a.cpp".into(), "bar".into(), 1.0)]
    );
}

#[test]
fn a_namespace_without_a_symbol_never_drops_an_existing_link() {
    // `ns::bar()` where `ns` defines nothing: bare-name resolution, as today.
    let (graphs, chunks) = graph_of(vec![
        ("a.cpp", file_with(sym("bar", 1, 5))),
        (
            "m.cpp",
            caller_file(vec![qcall("bar", 5, Some(0), "ns", false)]),
        ),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(
        targets(&graph, "m.cpp"),
        vec![("a.cpp".into(), "bar".into(), 1.0)]
    );
}

pub(super) fn file_with(symbol: GraphSymbol) -> FileGraph {
    FileGraph {
        symbols: vec![symbol],
        ..FileGraph::default()
    }
}

#[test]
fn a_namespace_symbol_owns_its_functions() {
    let ns = |name: &str| FileGraph {
        symbols: vec![
            member(name, "module", (1, 20), None, None),
            member("bar", "function", (2, 5), Some(0), None),
        ],
        ..FileGraph::default()
    };
    let (graphs, chunks) = graph_of(vec![
        ("a.cpp", ns("one")),
        ("b.cpp", ns("two")),
        (
            "m.cpp",
            caller_file(vec![qcall("bar", 5, Some(0), "one", false)]),
        ),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(
        targets(&graph, "m.cpp"),
        vec![("a.cpp".into(), "bar".into(), 1.0)]
    );
}

#[test]
fn python_alias_links_to_the_module_it_imports() {
    // `import helpers as y; y.f()`: AC-004.
    let mut main = caller_file(vec![qcall("f", 5, Some(0), "y", false)]);
    main.imports = vec!["helpers".into()];
    main.aliases.insert("y".into(), "helpers".into());
    let (graphs, chunks) = graph_of(vec![
        ("helpers.py", file_with(sym("f", 1, 5))),
        ("other.py", file_with(sym("f", 1, 5))),
        ("main.py", main),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(
        targets(&graph, "main.py"),
        vec![("helpers.py".into(), "f".into(), 1.0)]
    );
}

#[test]
fn a_relative_alias_of_an_item_links_to_its_module() {
    // `from .helpers import Foo as F; F.run()`: the alias is `.helpers.Foo`,
    // which names no file, so it falls back to `.helpers`.
    let mut main = caller_file(vec![qcall("run", 5, Some(0), "F", false)]);
    main.imports = vec![".helpers".into(), ".other".into()];
    main.aliases.insert("F".into(), ".helpers.Foo".into());
    let (graphs, chunks) = graph_of(vec![
        ("pkg/helpers.py", file_with(sym("run", 1, 5))),
        ("pkg/other.py", file_with(sym("run", 1, 5))),
        ("pkg/main.py", main),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(
        targets(&graph, "pkg/main.py"),
        vec![("pkg/helpers.py".into(), "run".into(), 1.0)]
    );
}

#[test]
fn a_package_relative_alias_links_to_the_package() {
    // `from . import Foo as F; F.run()`: `.Foo` falls back to the package `.`.
    let mut main = caller_file(vec![qcall("run", 5, Some(0), "F", false)]);
    main.imports = vec![".".into(), ".other".into()];
    main.aliases.insert("F".into(), ".Foo".into());
    let (graphs, chunks) = graph_of(vec![
        ("pkg/__init__.py", file_with(sym("run", 1, 5))),
        ("pkg/other.py", file_with(sym("run", 1, 5))),
        ("pkg/main.py", main),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(
        targets(&graph, "pkg/main.py"),
        vec![("pkg/__init__.py".into(), "run".into(), 1.0)]
    );
}

#[test]
fn an_imported_file_stem_narrows_like_a_module() {
    let mut main = caller_file(vec![qcall("f", 5, Some(0), "helpers", false)]);
    main.imports = vec!["helpers".into()];
    let (graphs, chunks) = graph_of(vec![
        ("helpers.py", file_with(sym("f", 1, 5))),
        ("other.py", file_with(sym("f", 1, 5))),
        ("main.py", main),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(
        targets(&graph, "main.py"),
        vec![("helpers.py".into(), "f".into(), 1.0)]
    );
}

#[test]
fn typescript_aliases_narrow_to_the_aliased_module() {
    // `import * as ns from './util'; ns.f()`.
    let mut main = caller_file(vec![qcall("f", 5, Some(0), "ns", false)]);
    main.imports = vec!["./util".into()];
    main.aliases.insert("ns".into(), "./util".into());
    let (graphs, chunks) = graph_of(vec![
        ("src/util.ts", file_with(sym("f", 1, 5))),
        ("src/other.ts", file_with(sym("f", 1, 5))),
        ("src/main.ts", main),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(
        targets(&graph, "src/main.ts"),
        vec![("src/util.ts".into(), "f".into(), 1.0)]
    );
}

#[test]
fn an_alias_wins_over_an_imported_file_with_its_name() {
    // `import * as util from './helpers'; import {x} from './util'; util.f()`.
    let mut main = caller_file(vec![qcall("f", 5, Some(0), "util", false)]);
    main.imports = vec!["./helpers".into(), "./util".into()];
    main.aliases.insert("util".into(), "./helpers".into());
    let (graphs, chunks) = graph_of(vec![
        ("src/helpers.ts", file_with(sym("f", 1, 5))),
        ("src/util.ts", file_with(sym("f", 1, 5))),
        ("src/main.ts", main),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(
        targets(&graph, "src/main.ts"),
        vec![("src/helpers.ts".into(), "f".into(), 1.0)]
    );
}

#[test]
fn an_alias_shadows_a_same_named_import_even_without_candidates() {
    // `util` is `./helpers`, which has no `g`: `./util`'s `g` is not the target,
    // so a call form new to qualifiers gets no edge.
    let mut main = caller_file(vec![qcall("g", 5, Some(0), "util", true)]);
    main.imports = vec!["./helpers".into(), "./util".into()];
    main.aliases.insert("util".into(), "./helpers".into());
    let (graphs, chunks) = graph_of(vec![
        ("src/helpers.ts", file_with(sym("f", 1, 5))),
        ("src/util.ts", file_with(sym("g", 1, 5))),
        ("src/main.ts", main),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(targets(&graph, "src/main.ts"), vec![]);
}

#[test]
fn rust_scoped_calls_narrow_by_impl_owner_then_module() {
    // `Foo::bar()`: impl methods carry owner `Foo`; a `mod` file is rule 2.
    let imp = |ty: &str| FileGraph {
        symbols: vec![member("bar", "function", (1, 5), None, Some(ty))],
        ..FileGraph::default()
    };
    let (graphs, chunks) = graph_of(vec![
        ("src/a.rs", imp("Foo")),
        ("src/b.rs", imp("Baz")),
        (
            "src/main.rs",
            caller_file(vec![qcall("bar", 5, Some(0), "Foo", true)]),
        ),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(
        targets(&graph, "src/main.rs"),
        vec![("src/a.rs".into(), "bar".into(), 1.0)]
    );

    let mut main = caller_file(vec![qcall("bar", 5, Some(0), "util", true)]);
    main.imports = vec!["crate::util".into()];
    let (graphs, chunks) = graph_of(vec![
        ("src/util.rs", file_with(sym("bar", 1, 5))),
        ("src/other.rs", file_with(sym("bar", 1, 5))),
        ("src/main.rs", main),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(
        targets(&graph, "src/main.rs"),
        vec![("src/util.rs".into(), "bar".into(), 1.0)]
    );
}

#[test]
fn an_unnarrowed_new_call_form_gets_no_edge() {
    // `HashMap::new()`: first captured in step 2, no rule applies.
    let (graphs, chunks) = graph_of(vec![
        ("src/a.rs", file_with(sym("new", 1, 5))),
        ("src/b.rs", file_with(sym("new", 1, 5))),
        (
            "src/main.rs",
            caller_file(vec![qcall("new", 5, Some(0), "HashMap", true)]),
        ),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert!(targets(&graph, "src/main.rs").is_empty());
    assert_eq!(
        graph
            .stats
            .values()
            .map(|s| s.unresolved_calls)
            .sum::<usize>(),
        1
    );
}

#[test]
fn an_unknown_qualifier_resolves_by_bare_name_as_today() {
    // AC-007: a library object names nothing the index defines.
    let (graphs, chunks) = graph_of(vec![
        ("A.java", named_class("Foo", "bar")),
        ("B.java", named_class("Baz", "bar")),
        (
            "M.java",
            caller_file(vec![qcall("bar", 5, Some(0), "lib", false)]),
        ),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    let t = targets(&graph, "M.java");
    assert_eq!(t.len(), 2);
    assert!(t.iter().all(|(_, _, c)| (*c - 0.5).abs() < 1e-9));
}

#[test]
fn a_type_without_the_member_falls_back_to_the_bare_name() {
    // AC-013: `Foo` is defined, `bar` is inherited from elsewhere.
    let (graphs, chunks) = graph_of(vec![
        (
            "F.java",
            file_with(member("Foo", "class", (1, 3), None, None)),
        ),
        ("A.java", named_class("Base", "bar")),
        ("B.java", named_class("Baz", "bar")),
        (
            "M.java",
            caller_file(vec![qcall("bar", 5, Some(0), "Foo", false)]),
        ),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(targets(&graph, "M.java").len(), 2);
}

#[test]
fn a_type_defined_in_two_files_still_splits() {
    let (graphs, chunks) = graph_of(vec![
        ("a/Foo.java", named_class("Foo", "bar")),
        ("b/Foo.java", named_class("Foo", "bar")),
        ("c/Baz.java", named_class("Baz", "bar")),
        (
            "M.java",
            caller_file(vec![qcall("bar", 5, Some(0), "Foo", false)]),
        ),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    let t = targets(&graph, "M.java");
    assert_eq!(t.len(), 2);
    assert!(t
        .iter()
        .all(|(f, _, c)| f.ends_with("Foo.java") && (*c - 0.5).abs() < 1e-9));
}

#[test]
fn lookups_stay_in_the_callers_partition() {
    // `Foo` exists only in repo `other`: it must not narrow repo `r1`.
    let (graphs, chunks) = graph_of(vec![
        ("other/A.java", named_class("Foo", "bar")),
        ("r1/B.java", named_class("Baz", "bar")),
        ("r1/C.java", named_class("Qux", "bar")),
        (
            "r1/M.java",
            caller_file(vec![qcall("bar", 5, Some(0), "Foo", false)]),
        ),
    ]);
    let graph = resolve(&graphs, &chunks, true);
    let t = targets(&graph, "r1/M.java");
    assert_eq!(t.len(), 2);
    assert!(t.iter().all(|(f, _, _)| f.starts_with("r1/")));
}

#[test]
fn self_like_qualifiers_fall_through_to_the_bare_name_list() {
    for q in ["self", "this", "Self", "cls"] {
        let (graphs, chunks) = graph_of(vec![
            ("A.py", named_class(q, "bar")),
            ("B.py", named_class("Baz", "bar")),
            (
                "M.py",
                caller_file(vec![qcall("bar", 5, Some(0), q, false)]),
            ),
        ]);
        let graph = resolve(&graphs, &chunks, false);
        assert_eq!(targets(&graph, "M.py").len(), 2, "{q}");
    }
}

#[test]
fn a_call_narrowed_to_its_own_caller_is_still_not_an_edge() {
    let rec = FileGraph {
        symbols: vec![
            member("Foo", "class", (1, 20), None, None),
            member("bar", "method", (2, 10), Some(0), None),
        ],
        calls: vec![qcall("bar", 5, Some(1), "Foo", false)],
        ..FileGraph::default()
    };
    let (graphs, chunks) = graph_of(vec![("A.java", rec), ("B.java", named_class("Baz", "bar"))]);
    let graph = resolve(&graphs, &chunks, false);
    assert!(targets(&graph, "A.java").is_empty());
}

#[test]
fn unqualified_calls_resolve_as_before() {
    let mut plain = caller_file(vec![CallSite {
        name: "bar".into(),
        line: 5,
        caller: Some(0),
        qualifier: None,
        qualified_only: false,
    }]);
    plain.imports = vec![];
    let (graphs, chunks) = graph_of(vec![
        ("A.java", named_class("Foo", "bar")),
        ("B.java", named_class("Baz", "bar")),
        ("M.java", plain),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(targets(&graph, "M.java").len(), 2);
}
