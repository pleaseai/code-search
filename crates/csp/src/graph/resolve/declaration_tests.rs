//! A C++ declaration yields to its definition (#297, AC-012): fact shapes as
//! the C++ graph query emits them, built by hand so the tests run offline.

use super::narrow_tests::{caller_file, member, qcall, targets};
use super::tests::{call, file, graph_of, sym};
use super::*;

mod signatures;

/// `class <class>` with the member `<method>` declared, not defined.
fn declaring_class(class: &str, method: &str) -> FileGraph {
    FileGraph {
        symbols: vec![
            member(class, "class", (1, 5), None, None),
            GraphSymbol {
                declaration: true,
                ..member(method, "function", (3, 3), Some(0), None)
            },
        ],
        ..FileGraph::default()
    }
}

/// An out-of-line definition `<owner>::<method>() { ... }`.
fn out_of_line(owner: &str, method: &str) -> FileGraph {
    FileGraph {
        symbols: vec![member(method, "function", (2, 4), None, Some(owner))],
        ..FileGraph::default()
    }
}

#[test]
fn a_call_links_to_the_definition_over_its_declaration() {
    let (graphs, chunks) = graph_of(vec![
        ("flag.h", declaring_class("Flag", "Name")),
        ("flag.cc", out_of_line("Flag", "Name")),
        (
            "use.cc",
            caller_file(vec![qcall("Name", 5, Some(0), "Flag", false)]),
        ),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(
        targets(&graph, "use.cc"),
        vec![("flag.cc".into(), "Name".into(), 1.0)]
    );
}

#[test]
fn an_unqualified_call_also_prefers_the_definition() {
    // A free prototype `int helper(int);` and its definition, no owner.
    let declared = FileGraph {
        symbols: vec![GraphSymbol {
            declaration: true,
            ..sym("helper", 1, 1)
        }],
        ..FileGraph::default()
    };
    let (graphs, chunks) = graph_of(vec![
        ("util.h", declared),
        ("util.cc", file(vec![sym("helper", 1, 3)], vec![])),
        ("use.cc", caller_file(vec![call("helper", 5, Some(0))])),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(
        targets(&graph, "use.cc"),
        vec![("util.cc".into(), "helper".into(), 1.0)]
    );
}

#[test]
fn a_declaration_without_a_definition_stays_a_target() {
    let (graphs, chunks) = graph_of(vec![
        ("flag.h", declaring_class("Flag", "Name")),
        (
            "use.cc",
            caller_file(vec![qcall("Name", 5, Some(0), "Flag", false)]),
        ),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(
        targets(&graph, "use.cc"),
        vec![("flag.h".into(), "Name".into(), 1.0)]
    );
}

#[test]
fn a_definition_of_another_owner_keeps_the_declaration() {
    // `Other::Name` is defined, `Flag::Name` only declared: both stay, and
    // an unqualified call splits between them as before.
    let (graphs, chunks) = graph_of(vec![
        ("flag.h", declaring_class("Flag", "Name")),
        ("other.cc", out_of_line("Other", "Name")),
        ("use.cc", caller_file(vec![call("Name", 5, Some(0))])),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    let mut got = targets(&graph, "use.cc");
    got.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        got,
        vec![
            ("flag.h".into(), "Name".into(), 0.5),
            ("other.cc".into(), "Name".into(), 0.5),
        ]
    );
}

#[test]
fn a_type_named_like_the_declaration_never_replaces_it() {
    // Only a function or method definition takes over a declaration.
    let declared = FileGraph {
        symbols: vec![GraphSymbol {
            declaration: true,
            ..sym("make", 1, 1)
        }],
        ..FileGraph::default()
    };
    let (graphs, chunks) = graph_of(vec![
        ("a.h", declared),
        (
            "b.h",
            file(vec![member("make", "struct", (1, 3), None, None)], vec![]),
        ),
        ("use.cc", caller_file(vec![call("make", 5, Some(0))])),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    let got = targets(&graph, "use.cc");
    assert!(
        got.iter().any(|(f, _, _)| f == "a.h"),
        "declaration dropped: {got:?}"
    );
}

#[test]
fn the_declaration_mark_is_stored_only_when_set() {
    let plain = sym("f", 1, 2);
    let json = serde_json::to_string(&plain).unwrap();
    assert!(!json.contains("decl"), "{json}");
    assert_eq!(serde_json::from_str::<GraphSymbol>(&json).unwrap(), plain);
    let declared = GraphSymbol {
        declaration: true,
        ..plain
    };
    let json = serde_json::to_string(&declared).unwrap();
    assert!(json.contains("\"decl\":true"), "{json}");
    assert_eq!(
        serde_json::from_str::<GraphSymbol>(&json).unwrap(),
        declared
    );
}

#[test]
fn the_signature_is_stored_as_sig_only_when_set() {
    let plain = sym("f", 1, 2);
    let json = serde_json::to_string(&plain).unwrap();
    assert!(!json.contains("sig"), "{json}");
    assert_eq!(serde_json::from_str::<GraphSymbol>(&json).unwrap(), plain);
    let signed = GraphSymbol {
        signature: Some("(int)".to_string()),
        ..plain
    };
    let json = serde_json::to_string(&signed).unwrap();
    assert!(json.contains("\"sig\":\"(int)\""), "{json}");
    assert_eq!(serde_json::from_str::<GraphSymbol>(&json).unwrap(), signed);
}

#[test]
fn a_definition_in_another_language_keeps_the_declaration() {
    let declared = FileGraph {
        symbols: vec![GraphSymbol {
            declaration: true,
            ..sym("helper", 1, 1)
        }],
        ..FileGraph::default()
    };
    let (graphs, chunks) = graph_of(vec![
        ("util.hpp", declared),
        ("script.py", file(vec![sym("helper", 1, 3)], vec![])),
        ("use.cc", caller_file(vec![call("helper", 5, Some(0))])),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    let got = targets(&graph, "use.cc");
    assert!(got.iter().any(|(f, _, _)| f == "util.hpp"), "{got:?}");
}

#[test]
fn a_c_header_prototype_never_replaces_a_declaration() {
    let declared = FileGraph {
        symbols: vec![GraphSymbol {
            declaration: true,
            ..sym("helper", 1, 1)
        }],
        ..FileGraph::default()
    };
    let (graphs, chunks) = graph_of(vec![
        ("util.hpp", declared),
        ("c_api.h", file(vec![sym("helper", 1, 1)], vec![])),
        ("use.cc", caller_file(vec![call("helper", 5, Some(0))])),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    let got = targets(&graph, "use.cc");
    assert!(got.iter().any(|(f, _, _)| f == "util.hpp"), "{got:?}");
}

#[test]
fn a_c_source_prototype_never_replaces_a_declaration() {
    let declared = FileGraph {
        symbols: vec![GraphSymbol {
            declaration: true,
            ..sym("helper", 1, 1)
        }],
        ..FileGraph::default()
    };
    let (graphs, chunks) = graph_of(vec![
        ("a.cpp", declared),
        ("b.c", file(vec![sym("helper", 1, 1)], vec![])),
        ("use.cc", caller_file(vec![call("helper", 5, Some(0))])),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    let got = targets(&graph, "use.cc");
    assert!(got.iter().any(|(f, _, _)| f == "a.cpp"), "{got:?}");
}

#[test]
fn a_definition_in_a_cpp_header_replaces_a_declaration() {
    // `flag_inl.h` holds C++, so its graph came from the C++ pass and its
    // out-of-line `Flag::Name() { ... }` is a definition.
    let defined = FileGraph {
        cpp: true,
        ..out_of_line("Flag", "Name")
    };
    let (graphs, chunks) = graph_of(vec![
        ("flag.h", declaring_class("Flag", "Name")),
        ("flag_inl.h", defined),
        (
            "use.cc",
            caller_file(vec![qcall("Name", 5, Some(0), "Flag", false)]),
        ),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(
        targets(&graph, "use.cc"),
        vec![("flag_inl.h".into(), "Name".into(), 1.0)]
    );
}

#[test]
fn the_cpp_pass_mark_is_stored_only_when_set() {
    let plain = FileGraph::default();
    let json = serde_json::to_string(&plain).unwrap();
    assert!(!json.contains("cpp"), "{json}");
    let marked = FileGraph {
        cpp: true,
        ..FileGraph::default()
    };
    let json = serde_json::to_string(&marked).unwrap();
    assert!(json.contains("\"cpp\":true"), "{json}");
    assert_eq!(serde_json::from_str::<FileGraph>(&json).unwrap(), marked);
}
