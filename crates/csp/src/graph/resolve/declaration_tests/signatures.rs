//! A C++ declaration yields only to the definition of its own overload
//! (#301): facts as the C++ graph query emits them, with the normalized
//! parameter signature on each function symbol.

use super::super::narrow_tests::{caller_file, member, qcall, targets};
use super::super::tests::{call, graph_of, sym};
use super::*;

/// A declaration `name` with the signature `sig`.
fn declared(name: &str, line: u32, sig: Option<&str>) -> GraphSymbol {
    GraphSymbol {
        declaration: true,
        signature: sig.map(Into::into),
        ..member(name, "function", (line, line), Some(0), None)
    }
}

/// `<kind> <class>` (lines 1-10) declaring each `(name, line, signature)`.
fn class_declaring(kind: &str, class: &str, decls: &[(&str, u32, Option<&str>)]) -> FileGraph {
    let mut symbols = vec![member(class, kind, (1, 10), None, None)];
    symbols.extend(decls.iter().map(|(n, l, s)| declared(n, *l, *s)));
    FileGraph {
        symbols,
        ..FileGraph::default()
    }
}

fn class_with(class: &str, decls: &[(&str, u32, Option<&str>)]) -> FileGraph {
    class_declaring("class", class, decls)
}

/// An out-of-line `<owner>::<name>` definition with the signature `sig`.
fn defined(owner: &str, name: &str, sig: Option<&str>) -> FileGraph {
    FileGraph {
        symbols: vec![GraphSymbol {
            signature: sig.map(Into::into),
            ..member(name, "function", (2, 4), None, Some(owner))
        }],
        ..FileGraph::default()
    }
}

/// A free prototype with the signature `sig`.
fn prototype(name: &str, line: u32, sig: Option<&str>) -> FileGraph {
    FileGraph {
        symbols: vec![GraphSymbol {
            declaration: true,
            signature: sig.map(Into::into),
            ..sym(name, line, line)
        }],
        ..FileGraph::default()
    }
}

/// A free definition with the signature `sig`.
fn free_definition(name: &str, sig: Option<&str>) -> FileGraph {
    FileGraph {
        symbols: vec![GraphSymbol {
            signature: sig.map(Into::into),
            ..sym(name, 1, 3)
        }],
        ..FileGraph::default()
    }
}

/// The `(file, line)` of each target of the calls in `use.cc`, sorted.
fn hits(graph: &CallGraph) -> Vec<(String, u32)> {
    let mut got: Vec<(String, u32)> = graph
        .edges()
        .iter()
        .filter(|e| graph.files[e.caller_file as usize] == "use.cc")
        .map(|e| {
            (
                graph.files[e.callee.file as usize].clone(),
                graph.symbol(e.callee).unwrap().line,
            )
        })
        .collect();
    got.sort();
    got
}

fn at(file: &str, line: u32) -> (String, u32) {
    (file.to_string(), line)
}

fn member_call(owner: &str, name: &str) -> FileGraph {
    caller_file(vec![qcall(name, 5, Some(0), owner, false)])
}

#[test]
fn a_free_declaration_of_another_overload_stays_a_target() {
    // AC-001
    let (graphs, chunks) = graph_of(vec![
        ("util.hpp", prototype("helper", 1, Some("(int)"))),
        ("other.cc", free_definition("helper", Some("(const char*)"))),
        ("use.cc", caller_file(vec![call("helper", 5, Some(0))])),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    let got = hits(&graph);
    assert!(got.contains(&at("util.hpp", 1)), "{got:?}");
}

#[test]
fn a_member_declaration_of_another_overload_stays_a_target() {
    // AC-002 and AC-010: `f(int)` stays, `f(const char*)` yields to its
    // definition. The class declares two overloads, so the fallback is off.
    let (graphs, chunks) = graph_of(vec![
        (
            "a.h",
            class_with(
                "A",
                &[("f", 3, Some("(int)")), ("f", 4, Some("(const char*)"))],
            ),
        ),
        ("a.cc", defined("A", "f", Some("(const char*)"))),
        ("use.cc", member_call("A", "f")),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(hits(&graph), vec![at("a.cc", 2), at("a.h", 3)]);
}

#[test]
fn equal_signatures_link_only_to_the_definition() {
    // AC-003, AC-004 and AC-005: names, defaults and `(void)` are already
    // normalized away in the signature, so the two sides arrive equal.
    let (graphs, chunks) = graph_of(vec![
        ("util.hpp", prototype("same", 1, Some("(int)"))),
        ("util.cc", free_definition("same", Some("(int)"))),
        ("use.cc", caller_file(vec![call("same", 5, Some(0))])),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(
        targets(&graph, "use.cc"),
        vec![("util.cc".into(), "same".into(), 1.0)]
    );
}

#[test]
fn a_class_member_with_one_declaration_and_one_definition_pairs_across_spellings() {
    // AC-006: `k(size_t)` declared, `B::k(std::size_t)` defined.
    let (graphs, chunks) = graph_of(vec![
        ("b.h", class_with("B", &[("k", 3, Some("(size_t)"))])),
        ("b.cc", defined("B", "k", Some("(std::size_t)"))),
        ("use.cc", member_call("B", "k")),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(hits(&graph), vec![at("b.cc", 2)]);
}

#[test]
fn a_struct_and_a_union_member_also_take_the_fallback() {
    for kind in ["struct", "union"] {
        let (graphs, chunks) = graph_of(vec![
            ("b.h", class_declaring(kind, "B", &[("k", 3, Some("(a)"))])),
            ("b.cc", defined("B", "k", Some("(b)"))),
            ("use.cc", member_call("B", "k")),
        ]);
        let graph = resolve(&graphs, &chunks, false);
        assert_eq!(hits(&graph), vec![at("b.cc", 2)], "{kind}");
    }
}

#[test]
fn a_free_declaration_with_a_differently_spelled_definition_stays() {
    // AC-007: `m(size_t)` vs `m(std::size_t)` with no class around them.
    let (graphs, chunks) = graph_of(vec![
        ("m.hpp", prototype("m", 1, Some("(size_t)"))),
        ("m.cc", free_definition("m", Some("(std::size_t)"))),
        ("use.cc", caller_file(vec![call("m", 5, Some(0))])),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert!(hits(&graph).contains(&at("m.hpp", 1)));
}

#[test]
fn a_member_overload_differing_only_in_a_qualifier_stays() {
    // AC-008: `p(int) const` is defined, the non-const `p(int)` is not.
    let (graphs, chunks) = graph_of(vec![
        (
            "c.h",
            class_with(
                "C",
                &[("p", 3, Some("(int) const")), ("p", 4, Some("(int)"))],
            ),
        ),
        ("c.cc", defined("C", "p", Some("(int) const"))),
        ("use.cc", member_call("C", "p")),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(hits(&graph), vec![at("c.cc", 2), at("c.h", 4)]);
}

#[test]
fn an_in_class_definition_never_takes_the_fallback() {
    // AC-011: `q(int)` declared, `q(const char*)` defined in the class body
    // (so no `owner`), and no other definition.
    let in_class = FileGraph {
        symbols: vec![
            member("D", "class", (1, 10), None, None),
            declared("q", 2, Some("(int)")),
            GraphSymbol {
                signature: Some("(const char*)".into()),
                ..member("q", "function", (3, 3), Some(0), None)
            },
        ],
        ..FileGraph::default()
    };
    let (graphs, chunks) = graph_of(vec![("d.hpp", in_class), ("use.cc", member_call("D", "q"))]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(hits(&graph), vec![at("d.hpp", 2), at("d.hpp", 3)]);
}

#[test]
fn a_missing_signature_keeps_the_owner_only_rule() {
    // A symbol with no signature (an unreadable list, or an index built
    // before signatures) behaves as in #297, whichever side lacks it.
    for (decl, def) in [
        (None, Some("(const char*)")),
        (Some("(int)"), None),
        (None, None),
    ] {
        let (graphs, chunks) = graph_of(vec![
            ("util.hpp", prototype("helper", 1, decl)),
            ("other.cc", free_definition("helper", def)),
            ("use.cc", caller_file(vec![call("helper", 5, Some(0))])),
        ]);
        let graph = resolve(&graphs, &chunks, false);
        assert_eq!(
            targets(&graph, "use.cc"),
            vec![("other.cc".into(), "helper".into(), 1.0)],
            "{decl:?} / {def:?}"
        );
    }
}

#[test]
fn the_fallback_is_off_when_the_class_declares_the_name_twice() {
    // Two declarations of `k`, one definition whose spelling matches neither:
    // nothing says which one it defines, so both stay.
    let (graphs, chunks) = graph_of(vec![
        (
            "b.h",
            class_with("B", &[("k", 3, Some("(size_t)")), ("k", 4, Some("(long)"))]),
        ),
        ("b.cc", defined("B", "k", Some("(std::size_t)"))),
        ("use.cc", member_call("B", "k")),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(
        hits(&graph),
        vec![at("b.cc", 2), at("b.h", 3), at("b.h", 4)]
    );
}

#[test]
fn the_fallback_is_off_when_the_class_has_two_definitions() {
    let (graphs, chunks) = graph_of(vec![
        ("b.h", class_with("B", &[("k", 3, Some("(size_t)"))])),
        ("b1.cc", defined("B", "k", Some("(int)"))),
        ("b2.cc", defined("B", "k", Some("(char)"))),
        ("use.cc", member_call("B", "k")),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(
        hits(&graph),
        vec![at("b.h", 3), at("b1.cc", 2), at("b2.cc", 2)]
    );
}

#[test]
fn a_namespace_parent_never_takes_the_fallback() {
    // Review focus: `ns::f(int)` declared in `namespace ns { }`, only the
    // other overload `ns::f(char)` defined. The declaration keeps its link.
    let declared_in_ns = class_declaring("namespace", "ns", &[("f", 3, Some("(int)"))]);
    let (graphs, chunks) = graph_of(vec![
        ("ns.h", declared_in_ns),
        ("ns.cc", defined("ns", "f", Some("(char)"))),
        ("use.cc", caller_file(vec![call("f", 5, Some(0))])),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert!(hits(&graph).contains(&at("ns.h", 3)), "{:?}", hits(&graph));
}

#[test]
fn a_definition_of_another_class_keeps_the_declaration() {
    // `A::f(int)` declared, only `B::f(char)` defined: the owners differ, so
    // the fallback never pairs them and the declaration keeps its link.
    let (graphs, chunks) = graph_of(vec![
        ("a.h", class_with("A", &[("f", 3, Some("(int)"))])),
        ("a.cc", defined("B", "f", Some("(char)"))),
        ("use.cc", caller_file(vec![call("f", 5, Some(0))])),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert!(hits(&graph).contains(&at("a.h", 3)), "{:?}", hits(&graph));
}

/// `class A` declaring `f(size_t)` inside the nested `namespaces` blocks
/// (outermost first; one entry may be `a::b`).
fn namespaced_header(namespaces: &[&str]) -> FileGraph {
    let mut symbols: Vec<GraphSymbol> = namespaces
        .iter()
        .enumerate()
        .map(|(i, n)| {
            member(
                n,
                "namespace",
                (1, 20),
                i.checked_sub(1).map(|p| p as u32),
                None,
            )
        })
        .collect();
    let depth = symbols.len() as u32;
    symbols.push(member("A", "class", (2, 10), depth.checked_sub(1), None));
    symbols.push(GraphSymbol {
        declaration: true,
        signature: Some("(size_t)".into()),
        ..member("f", "function", (3, 3), Some(depth), None)
    });
    FileGraph {
        symbols,
        ..FileGraph::default()
    }
}

/// An out-of-line `A::f(std::size_t)` inside the nested `namespaces` blocks.
fn namespaced_definition(namespaces: &[&str]) -> FileGraph {
    let mut symbols: Vec<GraphSymbol> = namespaces
        .iter()
        .enumerate()
        .map(|(i, n)| {
            member(
                n,
                "namespace",
                (1, 20),
                i.checked_sub(1).map(|p| p as u32),
                None,
            )
        })
        .collect();
    let depth = symbols.len() as u32;
    symbols.push(GraphSymbol {
        signature: Some("(std::size_t)".into()),
        ..member("f", "function", (2, 4), depth.checked_sub(1), Some("A"))
    });
    FileGraph {
        symbols,
        ..FileGraph::default()
    }
}

fn fallback_hits(header: &[&str], definition: &[&str]) -> Vec<(String, u32)> {
    let (graphs, chunks) = graph_of(vec![
        ("a.h", namespaced_header(header)),
        ("b.cc", namespaced_definition(definition)),
        ("use.cc", member_call("A", "f")),
    ]);
    hits(&resolve(&graphs, &chunks, false))
}

#[test]
fn the_fallback_is_off_for_a_same_named_class_in_another_namespace() {
    // `ns1::A::f(size_t)` is declared; only `ns2::A::f(std::size_t)` is
    // defined, inside `namespace ns2 { }`. Both owners read `A`, so the
    // namespaces decide: the declaration stays a target.
    let hits = fallback_hits(&["ns1"], &["ns2"]);
    assert!(hits.contains(&at("a.h", 3)), "{hits:?}");
}

#[test]
fn the_fallback_pairs_inside_the_same_namespace() {
    assert_eq!(fallback_hits(&["ns1"], &["ns1"]), vec![at("b.cc", 2)]);
}

#[test]
fn the_fallback_pairs_a_file_scope_definition() {
    // `void ns1::A::f(std::size_t) {}`, or `A::f` after `using namespace ns1;`:
    // no namespace block around the definition.
    assert_eq!(fallback_hits(&["ns1"], &[]), vec![at("b.cc", 2)]);
}

#[test]
fn the_fallback_pairs_across_nested_namespace_spellings() {
    // `namespace a::b { }` in the header, `namespace a { namespace b { } }`
    // around the definition, and the other way round.
    assert_eq!(fallback_hits(&["a::b"], &["a", "b"]), vec![at("b.cc", 2)]);
    assert_eq!(fallback_hits(&["a", "b"], &["a::b"]), vec![at("b.cc", 2)]);
    // Spacing around `::` in the namespace name does not matter.
    assert_eq!(fallback_hits(&["a :: b"], &["a", "b"]), vec![at("b.cc", 2)]);
    // An outer part of the class's namespaces still pairs: `namespace a {
    // void b::A::f() }`.
    assert_eq!(fallback_hits(&["a", "b"], &["a"]), vec![at("b.cc", 2)]);
}
