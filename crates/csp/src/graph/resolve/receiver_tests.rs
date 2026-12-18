//! Receiver narrowing (#275 step 3): `self`/`this` and bound receivers narrow
//! a method call to their type's member. Fact shapes as the supplements emit
//! them, built by hand so the tests run offline.

use super::narrow_tests::{caller_file, member, named_class, qcall, targets};
use super::tests::graph_of;
use super::*;
use crate::graph::{Binding, CallSite};

fn bind(name: &str, ty: &str, scope: Option<u32>) -> Binding {
    Binding {
        name: name.into(),
        ty: ty.into(),
        scope,
    }
}

/// Two types `A` and `B` in one file, each defining `save`, with `run` a
/// method of `A` (symbol 2) whose kind is `kind`.
fn two_classes(kind: &str, calls: Vec<CallSite>) -> FileGraph {
    FileGraph {
        symbols: vec![
            member("A", "class", (1, 20), None, None),
            member("save", kind, (2, 5), Some(0), None),
            member("run", kind, (6, 19), Some(0), None),
            member("B", "class", (21, 40), None, None),
            member("save", kind, (22, 25), Some(3), None),
        ],
        calls,
        ..FileGraph::default()
    }
}

#[test]
fn this_and_self_narrow_to_the_callers_class() {
    // AC-005: `this.save()` / `self.save()` from `A.run`.
    for (q, kind, path) in [
        ("this", "method", "A.java"),
        ("this", "method", "A.ts"),
        ("this", "method", "A.cs"),
        ("this", "function", "A.cpp"),
        ("self", "function", "A.py"),
    ] {
        let file = two_classes(kind, vec![qcall("save", 7, Some(2), q, false)]);
        let (graphs, chunks) = graph_of(vec![(path, file)]);
        let graph = resolve(&graphs, &chunks, false);
        assert_eq!(
            targets(&graph, path),
            vec![(path.into(), "save".into(), 1.0)],
            "{q} in {path}"
        );
    }
}

#[test]
fn a_constructor_assigned_local_narrows_to_its_type() {
    // AC-006: `x = new A(); x.save()`.
    let mut main = caller_file(vec![qcall("save", 5, Some(0), "x", false)]);
    main.bindings = vec![bind("x", "A", Some(0))];
    let (graphs, chunks) = graph_of(vec![
        ("A.java", named_class("A", "save")),
        ("B.java", named_class("B", "save")),
        ("M.java", main),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(
        targets(&graph, "M.java"),
        vec![("A.java".into(), "save".into(), 1.0)]
    );
}

#[test]
fn typed_parameters_and_fields_narrow_to_their_type() {
    // AC-014: `void f(A a) { a.save(); }`, a field `A repo` used as
    // `repo.save()` and as `this.repo.save()`.
    let service = |calls: Vec<CallSite>| FileGraph {
        symbols: vec![
            member("S", "class", (1, 30), None, None),
            member("f", "method", (2, 20), Some(0), None),
        ],
        calls,
        bindings: vec![bind("a", "A", Some(1)), bind("repo", "A", Some(0))],
        ..FileGraph::default()
    };
    for q in ["a", "repo", "this.repo", "self.repo"] {
        let (graphs, chunks) = graph_of(vec![
            ("A.java", named_class("A", "save")),
            ("B.java", named_class("B", "save")),
            ("S.java", service(vec![qcall("save", 5, Some(1), q, false)])),
        ]);
        let graph = resolve(&graphs, &chunks, false);
        assert_eq!(
            targets(&graph, "S.java"),
            vec![("A.java".into(), "save".into(), 1.0)],
            "{q}"
        );
    }
}

#[test]
fn rust_self_field_and_self_type_use_the_impl_owner() {
    // `struct S { repo: A }` and `impl S { fn f(&self) { self.repo.save();
    // Self::make(); } }`: the method has owner `S`, not a parent.
    let file = FileGraph {
        symbols: vec![
            member("S", "class", (1, 3), None, None),
            member("f", "method", (5, 9), None, Some("S")),
            member("make", "method", (10, 12), None, Some("S")),
        ],
        calls: vec![
            qcall("save", 6, Some(1), "self.repo", false),
            qcall("make", 7, Some(1), "Self", true),
        ],
        bindings: vec![bind("repo", "A", Some(0))],
        ..FileGraph::default()
    };
    let other = FileGraph {
        symbols: vec![
            member("save", "method", (1, 3), None, Some("A")),
            member("save", "method", (4, 6), None, Some("B")),
            member("make", "method", (7, 9), None, Some("B")),
        ],
        ..FileGraph::default()
    };
    let (graphs, chunks) = graph_of(vec![("src/s.rs", file), ("src/o.rs", other)]);
    let graph = resolve(&graphs, &chunks, false);
    let mut got: Vec<(u32, String, f64)> = graph
        .edges()
        .iter()
        .filter(|e| e.caller_file == 1)
        .map(|e| {
            let callee = graph.symbol(e.callee).unwrap();
            (e.callee.file, callee.owner.clone().unwrap(), e.confidence)
        })
        .collect();
    got.sort_by(|a, b| a.1.cmp(&b.1));
    // `self.repo.save()` → `A::save`; `Self::make()` → `S::make`, which a
    // call form new to qualifiers only reaches through narrowing.
    assert_eq!(got, vec![(0, "A".into(), 1.0), (1, "S".into(), 1.0)]);
}

#[test]
fn a_type_without_the_member_falls_back_to_the_bare_name() {
    // AC-013: `x: A` where `A` does not define `save` (inherited).
    let mut main = caller_file(vec![qcall("save", 5, Some(0), "x", false)]);
    main.bindings = vec![bind("x", "A", Some(0))];
    let (graphs, chunks) = graph_of(vec![
        ("A.java", named_class("A", "other")),
        ("B.java", named_class("B", "save")),
        ("C.java", named_class("C", "save")),
        ("M.java", main),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(targets(&graph, "M.java").len(), 2);
}

#[test]
fn a_binding_shadows_a_same_named_type() {
    // `repo.save()` with a local `repo: A` and a type named `repo`.
    let mut main = caller_file(vec![qcall("save", 5, Some(0), "repo", false)]);
    main.bindings = vec![bind("repo", "A", Some(0))];
    let (graphs, chunks) = graph_of(vec![
        ("A.java", named_class("A", "save")),
        ("R.java", named_class("repo", "save")),
        ("M.java", main),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(
        targets(&graph, "M.java"),
        vec![("A.java".into(), "save".into(), 1.0)]
    );
}

#[test]
fn the_nearest_scope_binding_wins() {
    // A local `x: A` in `f` shadows a field `x: B` of the class.
    let file = FileGraph {
        symbols: vec![
            member("S", "class", (1, 30), None, None),
            member("f", "method", (2, 20), Some(0), None),
        ],
        calls: vec![qcall("save", 5, Some(1), "x", false)],
        bindings: vec![bind("x", "B", Some(0)), bind("x", "A", Some(1))],
        ..FileGraph::default()
    };
    let (graphs, chunks) = graph_of(vec![
        ("A.java", named_class("A", "save")),
        ("B.java", named_class("B", "save")),
        ("S.java", file),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(
        targets(&graph, "S.java"),
        vec![("A.java".into(), "save".into(), 1.0)]
    );
}

#[test]
fn cls_and_a_nested_function_find_the_enclosing_class() {
    // `cls.save()` in a classmethod, and `self.save()` from a function nested
    // in a method.
    let file = |caller: u32, q: &str| FileGraph {
        symbols: vec![
            member("A", "class", (1, 30), None, None),
            member("save", "function", (2, 4), Some(0), None),
            member("run", "function", (5, 20), Some(0), None),
            member("inner", "function", (6, 10), Some(2), None),
        ],
        calls: vec![qcall("save", 7, Some(caller), q, false)],
        ..FileGraph::default()
    };
    for (caller, q) in [(2, "cls"), (3, "self")] {
        let (graphs, chunks) = graph_of(vec![
            ("a.py", file(caller, q)),
            ("b.py", named_class("B", "save")),
        ]);
        let graph = resolve(&graphs, &chunks, false);
        assert_eq!(
            targets(&graph, "a.py"),
            vec![("a.py".into(), "save".into(), 1.0)],
            "{q}"
        );
    }
}

#[test]
fn an_unknown_receiver_resolves_as_before() {
    // No binding for `obj`: the bare-name list, as in step 2.
    let (graphs, chunks) = graph_of(vec![
        ("A.java", named_class("A", "save")),
        ("B.java", named_class("B", "save")),
        (
            "M.java",
            caller_file(vec![qcall("save", 5, Some(0), "obj", false)]),
        ),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(targets(&graph, "M.java").len(), 2);
    // A call form new to qualifiers that nothing narrows still gets no edge.
    let (graphs, chunks) = graph_of(vec![
        ("a.rs", named_class("A", "save")),
        ("b.rs", named_class("B", "save")),
        (
            "m.rs",
            caller_file(vec![qcall("save", 5, Some(0), "obj", true)]),
        ),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert!(targets(&graph, "m.rs").is_empty());
}

#[test]
fn a_binding_in_another_file_is_not_read() {
    // Lookups stay in the caller's file: `x` bound in `O.java` is unknown here.
    let mut other = named_class("O", "g");
    other.bindings = vec![bind("x", "A", None)];
    let (graphs, chunks) = graph_of(vec![
        ("A.java", named_class("A", "save")),
        ("B.java", named_class("B", "save")),
        ("O.java", other),
        (
            "M.java",
            caller_file(vec![qcall("save", 5, Some(0), "x", false)]),
        ),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(targets(&graph, "M.java").len(), 2);
}

#[test]
fn a_field_is_read_from_the_callers_own_class_not_a_same_named_one() {
    // `Left.Service` and `Right.Service` both have a `repo` field;
    // `self.repo.save()` in `Right.Service.run` reads `Right.Service`'s.
    let file = FileGraph {
        symbols: vec![
            member("Left", "class", (1, 10), None, None),
            member("Service", "class", (2, 10), Some(0), None),
            member("Right", "class", (11, 30), None, None),
            member("Service", "class", (12, 30), Some(2), None),
            member("run", "function", (13, 20), Some(3), None),
        ],
        calls: vec![qcall("save", 14, Some(4), "self.repo", false)],
        bindings: vec![bind("repo", "A", Some(1)), bind("repo", "B", Some(3))],
        ..FileGraph::default()
    };
    let (graphs, chunks) = graph_of(vec![
        ("a.py", named_class("A", "save")),
        ("b.py", named_class("B", "save")),
        ("svc.py", file),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(
        targets(&graph, "svc.py"),
        vec![("b.py".into(), "save".into(), 1.0)]
    );
}

/// A class `S` (symbol 0) with a field `repo: Repo` and a method `f`
/// (symbol 1), a file-level `repo: Cache`, and `repo.save()` called from
/// `caller`.
fn field_and_global(caller: u32) -> FileGraph {
    FileGraph {
        symbols: vec![
            member("S", "class", (1, 30), None, None),
            member("f", "method", (2, 20), Some(0), None),
        ],
        calls: vec![qcall("save", 5, Some(caller), "repo", false)],
        bindings: vec![bind("repo", "Repo", Some(0)), bind("repo", "Cache", None)],
        ..FileGraph::default()
    }
}

#[test]
fn a_bare_name_reads_fields_only_with_an_implicit_this() {
    // Python, Rust and TypeScript never read a field through a bare name, so
    // `repo` in `S.f` is the file's `repo`; Java, C#, C++ and Kotlin read the field.
    for (path, want) in [
        ("s.py", "cache.py"),
        ("s.rs", "cache.rs"),
        ("s.ts", "cache.ts"),
        ("S.java", "repo.java"),
        ("S.cs", "repo.cs"),
        ("s.cpp", "repo.cpp"),
        ("S.kt", "repo.kt"),
    ] {
        let ext = path.rsplit('.').next().unwrap();
        let repo = format!("repo.{ext}");
        let cache = format!("cache.{ext}");
        let (graphs, chunks) = graph_of(vec![
            (repo.as_str(), named_class("Repo", "save")),
            (cache.as_str(), named_class("Cache", "save")),
            (path, field_and_global(1)),
        ]);
        let graph = resolve(&graphs, &chunks, false);
        assert_eq!(
            targets(&graph, path),
            vec![(want.into(), "save".into(), 1.0)],
            "{path}"
        );
    }
}

#[test]
fn a_call_in_a_class_body_sees_that_class_bindings() {
    // A call made directly in the class body (its caller is the class).
    let (graphs, chunks) = graph_of(vec![
        ("repo.py", named_class("Repo", "save")),
        ("cache.py", named_class("Cache", "save")),
        ("s.py", field_and_global(0)),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(
        targets(&graph, "s.py"),
        vec![("repo.py".into(), "save".into(), 1.0)]
    );
}

#[test]
fn a_name_declared_without_a_type_stops_the_lookup() {
    // `x = A()` at file level and `def run(x): x.save()`: the untyped
    // parameter shadows the file's `x`, so nothing narrows by type.
    let mut main = caller_file(vec![qcall("save", 5, Some(0), "x", false)]);
    main.bindings = vec![bind("x", "A", None), bind("x", "", Some(0))];
    let (graphs, chunks) = graph_of(vec![
        ("a.py", named_class("A", "save")),
        ("b.py", named_class("B", "save")),
        ("m.py", main),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(targets(&graph, "m.py").len(), 2);
}

#[test]
fn an_untyped_lambda_parameter_keeps_a_same_scope_typed_binding() {
    // `def run(x: A): f = lambda x: x; x.save()`: the lambda owns no scope,
    // so its untyped `x` lands next to the typed parameter in `run`, and the
    // typed one still narrows a call outside the lambda.
    let mut main = caller_file(vec![qcall("save", 5, Some(0), "x", false)]);
    main.bindings = vec![bind("x", "A", Some(0)), bind("x", "", Some(0))];
    let (graphs, chunks) = graph_of(vec![
        ("a.py", named_class("A", "save")),
        ("b.py", named_class("B", "save")),
        ("m.py", main),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(
        targets(&graph, "m.py"),
        vec![("a.py".into(), "save".into(), 1.0)]
    );
}

#[test]
fn a_bare_name_reads_an_enclosing_namespace_binding() {
    // `namespace N { const repo = new Repo(); function f() { repo.save() } }`
    // with a file-level `repo: Cache`: the namespace binding is nearer.
    let file = FileGraph {
        symbols: vec![
            member("N", "namespace", (1, 30), None, None),
            member("f", "function", (2, 20), Some(0), None),
        ],
        calls: vec![qcall("save", 5, Some(1), "repo", false)],
        bindings: vec![bind("repo", "Repo", Some(0)), bind("repo", "Cache", None)],
        ..FileGraph::default()
    };
    let (graphs, chunks) = graph_of(vec![
        ("repo.ts", named_class("Repo", "save")),
        ("cache.ts", named_class("Cache", "save")),
        ("n.ts", file),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(
        targets(&graph, "n.ts"),
        vec![("repo.ts".into(), "save".into(), 1.0)]
    );
}
