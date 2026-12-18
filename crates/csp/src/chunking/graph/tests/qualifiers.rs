//! Qualifier, owner and alias extraction tests (ADR 0013).

use super::*;

#[test]
fn only_plain_paths_are_qualifiers() {
    for (text, want) in [
        ("Foo", Some("Foo")),
        ("obj", Some("obj")),
        ("this", Some("this")),
        ("a.b.c", Some("a.b.c")),
        ("ns::Foo", Some("ns::Foo")),
        ("a()", None),
        ("super", None),
        ("base", None),
        ("List<A>", None),
        ("a[0]", None),
        ("a->b", None),
        ("this->x", Some("this.x")),
        ("this->x.y", Some("this.x.y")),
        ("this -> x", Some("this.x")),
        ("this->\n    x", Some("this.x")),
        ("thisx->y", None),
        ("this->x->y", None),
        ("this->", None),
        ("p->x", None),
        ("p->this->x", None),
        ("$this->x", None),
        ("\"s\"", None),
        ("1", None),
        ("", None),
    ] {
        assert_eq!(plain_qualifier(text).as_deref(), want, "{text}");
    }
}

#[test]
fn owner_is_the_outer_type_not_a_path_in_its_generic_arguments() {
    for (text, want) in [
        ("Foo", Some("Foo")),
        ("a::b::Foo", Some("Foo")),
        ("Foo<T>", Some("Foo")),
        ("Foo<crate::Bar>", Some("Foo")),
        ("a::Foo<b::Bar<c::Baz>>", Some("Foo")),
        ("ns::A", Some("A")),
        ("<Foo as Tr>::Assoc", Some("Assoc")),
        ("<Foo<T> as a::Tr>::Assoc<U>", Some("Assoc")),
        ("&Foo", None),
        ("", None),
    ] {
        assert_eq!(owner_name(text).as_deref(), want, "{text}");
    }
}

#[test]
#[ignore = "downloads tree-sitter grammars from GitHub releases"]
fn java_csharp_and_cpp_calls_carry_qualifiers_and_owners() {
    // Each name node still yields one call; the qualifier is only attached.
    type Wanted<'a> = &'a [(&'a str, Option<&'a str>)];
    let cases: [(&str, &str, Wanted); 3] = [
        (
            "java",
            "class C { void f() { Foo.bar(); obj.bar(); this.bar(); a().b(); super.f(); g(); } }\n",
            &[
                ("bar", Some("Foo")),
                ("bar", Some("obj")),
                ("bar", Some("this")),
                ("b", None),
                ("a", None),
                ("f", None),
                ("g", None),
            ],
        ),
        (
            "csharp",
            "class C { void F() { Foo.Bar(); obj.Bar(); this.Bar(); A().B(); base.F(); G(); List<A>.Of(); obj?.Baz(); } }\n",
            &[
                ("Bar", Some("Foo")),
                ("Bar", Some("obj")),
                ("Bar", Some("this")),
                ("B", None),
                ("A", None),
                ("F", None),
                ("G", None),
                ("Of", None),
                ("Baz", Some("obj")),
            ],
        ),
        (
            "cpp",
            "void A::f() {}\nvoid g() { r = ns::Foo::bar(); obj.bar(); this->bar(); a().b(); k(); ns::Foo::make<T>(); }\n",
            &[
                ("bar", Some("ns::Foo")),
                ("bar", Some("obj")),
                ("bar", Some("this")),
                ("b", None),
                ("a", None),
                ("k", None),
                ("make", Some("Foo")),
            ],
        ),
    ];
    for (language, src, wanted) in cases {
        let ast = crate::chunking::core::try_chunk_with_definitions(src, language, 750)
            .unwrap_or_else(|e| panic!("{language}: {e:?}"));
        let graph = ast.graph.unwrap_or_else(|| panic!("{language}: no graph"));
        // Exactly the wanted calls: an over-broad pattern adds a call site.
        assert_eq!(
            graph.calls.len(),
            wanted.len(),
            "{language}: {:?}",
            graph.calls
        );
        for (name, qualifier) in wanted {
            assert!(
                graph
                    .calls
                    .iter()
                    .any(|c| c.name == *name && c.qualifier.as_deref() == *qualifier),
                "{language}: {name} / {qualifier:?} not in {:?}",
                graph.calls
            );
        }
        // One call per name node: no name is listed twice on a line.
        let mut seen = HashSet::new();
        for c in &graph.calls {
            let key = (c.line, c.name.clone(), c.qualifier.clone());
            assert!(seen.insert(key), "{language}: duplicate call {c:?}");
        }
        // Provenance: only calls no pattern without `@qualifier` captured.
        let only: Vec<(&str, bool)> = graph
            .calls
            .iter()
            .map(|c| (c.name.as_str(), c.qualified_only))
            .collect();
        match language {
            "java" => assert!(only.contains(&("bar", false)), "{only:?}"),
            "csharp" => {
                assert!(only.contains(&("Bar", false)), "{only:?}");
                // `obj?.Baz()` was a call before qualifiers were captured.
                assert!(only.contains(&("Baz", false)), "{only:?}");
            }
            _ => {
                assert!(graph.calls.iter().any(|c| c.name == "bar"
                    && c.qualifier.as_deref() == Some("ns::Foo")
                    && c.qualified_only));
                assert!(graph.calls.iter().any(|c| c.name == "bar"
                    && c.qualifier.as_deref() == Some("obj")
                    && !c.qualified_only));
                assert!(graph
                    .calls
                    .iter()
                    .any(|c| c.name == "make" && c.qualified_only));
            }
        }
        if language == "cpp" {
            let owners: Vec<(&str, Option<&str>)> = graph
                .symbols
                .iter()
                .map(|s| (s.name.as_str(), s.owner.as_deref()))
                .collect();
            assert!(owners.contains(&("f", Some("A"))), "{owners:?}");
        }
    }
}

/// Supplements with no `@qualifier` pattern: their call syntax does not expose
/// the receiver cheaply (Scala, Lua, Elixir) or the language has no
/// qualified call to narrow. A new supplement must either capture qualifiers or
/// be added here on purpose.
const WITHOUT_QUALIFIERS: [&str; 3] = ["elixir", "lua", "scala"];

#[test]
#[ignore = "downloads tree-sitter grammars from GitHub releases"]
fn kotlin_calls_carry_qualifiers_and_companion_owners() {
    let src = "class Service {\n    fun run() {\n        x.f()\n        this.x.f()\n        A.f()\n        pkg.A.f()\n        q!!.f()\n        super.f()\n        a().f()\n        this@Service.f()\n        plain()\n    }\n    companion object Named {\n        fun make() {}\n    }\n    companion object {\n        fun make2() {}\n    }\n}\n";
    let ast = crate::chunking::core::try_chunk_with_definitions(src, "kotlin", 750).unwrap();
    let g = ast.graph.unwrap();
    // One call per name node, with the receiver's plain path as qualifier.
    let mut got: Vec<(u32, Option<String>)> = g
        .calls
        .iter()
        .filter(|c| c.name == "f")
        .map(|c| (c.line, c.qualifier.clone()))
        .collect();
    got.sort();
    let want: Vec<(u32, Option<&str>)> = vec![
        (3, Some("x")),
        (4, Some("this.x")),
        (5, Some("A")),
        (6, Some("pkg.A")),
        (7, None),
        (8, None),
        (9, None),
        (10, None),
    ];
    let got: Vec<(u32, Option<&str>)> = got.iter().map(|(l, q)| (*l, q.as_deref())).collect();
    assert_eq!(got, want);
    assert!(g
        .calls
        .iter()
        .any(|c| c.name == "plain" && c.qualifier.is_none()));
    assert!(g.calls.iter().all(|c| !c.qualified_only));
    let owner = |name: &str| {
        g.symbols
            .iter()
            .find(|s| s.name == name)
            .unwrap_or_else(|| panic!("{name}"))
            .owner
            .clone()
    };
    assert_eq!(owner("make").as_deref(), Some("Service"));
    assert_eq!(owner("make2"), None);
    assert_eq!(owner("run"), None);
}

#[test]
fn every_supplement_captures_qualifiers_or_is_listed_without() {
    for (language, source) in GRAPH_SUPPLEMENTS {
        assert_eq!(
            source.contains("@qualifier"),
            !WITHOUT_QUALIFIERS.contains(&language),
            "{language}: capture `@qualifier` or list it in WITHOUT_QUALIFIERS"
        );
    }
    for language in WITHOUT_QUALIFIERS {
        assert!(
            GRAPH_SUPPLEMENTS.iter().any(|(name, _)| *name == language),
            "{language} is listed but has no supplement"
        );
    }
}

#[test]
fn offline_python_facts_carry_qualifiers_and_aliases() {
    let src = "import x as y\nfrom m import a as b, c\nfrom .p import q as w\n\ndef f(self):\n    y.g()\n    self.h()\n    k().z()\n    plain()\n";
    let f = graph_facts(src);
    let q = |name: &str| {
        f.calls
            .iter()
            .find(|c| c.name == name)
            .unwrap_or_else(|| panic!("{name}"))
            .clone()
    };
    assert_eq!(q("g").qualifier.as_deref(), Some("y"));
    assert_eq!(q("h").qualifier.as_deref(), Some("self"));
    assert_eq!(q("z").qualifier, None);
    assert_eq!(q("plain").qualifier, None);
    assert!(f.calls.iter().all(|c| !c.qualified_only));
    assert_eq!(f.aliases.get("y").map(String::as_str), Some("x"));
    // A `from` import's alias names the imported item within its module.
    assert_eq!(f.aliases.get("b").map(String::as_str), Some("m.a"));
    assert_eq!(f.aliases.get("w").map(String::as_str), Some(".p.q"));
    assert_eq!(f.aliases.len(), 3);
    // The import specifiers are unchanged by the alias captures.
    assert_eq!(f.imports, ["x", "m", ".p"]);
}

#[test]
#[ignore = "downloads tree-sitter grammars from GitHub releases"]
fn rust_typescript_and_cheap_languages_carry_qualifiers_owners_and_aliases() {
    let rust = "use a::b as c;\nuse d::e;\nuse g::{h as i, j::{k as l}};\nstruct Foo;\nimpl Foo { fn m(&self) { y.f(); self.f(); Foo::bar(); A::new(); k().z(); } }\nimpl<T> Tr for Wrap<T> { fn t(&self) {} }\nfn free() {}\n";
    let ast = crate::chunking::core::try_chunk_with_definitions(rust, "rust", 750).unwrap();
    let g = ast.graph.unwrap();
    let call = |name: &str, q: Option<&str>| {
        g.calls
            .iter()
            .find(|c| c.name == name && c.qualifier.as_deref() == q)
            .unwrap_or_else(|| panic!("rust: {name} {q:?} in {:?}", g.calls))
            .clone()
    };
    assert!(!call("f", Some("y")).qualified_only);
    assert!(!call("f", Some("self")).qualified_only);
    assert!(call("bar", Some("Foo")).qualified_only);
    assert!(call("new", Some("A")).qualified_only);
    assert_eq!(call("z", None).qualifier, None);
    let owner = |name: &str| {
        g.symbols
            .iter()
            .find(|s| s.name == name)
            .unwrap_or_else(|| panic!("rust symbol {name}"))
            .owner
            .clone()
    };
    assert_eq!(owner("m").as_deref(), Some("Foo"));
    assert_eq!(owner("t").as_deref(), Some("Wrap"));
    assert_eq!(owner("free"), None);
    assert_eq!(g.aliases.get("c").map(String::as_str), Some("a::b"));
    // A nested alias names its full path.
    assert_eq!(g.aliases.get("i").map(String::as_str), Some("g::h"));
    assert_eq!(g.aliases.get("l").map(String::as_str), Some("g::j::k"));
    assert_eq!(g.aliases.len(), 3);
    assert_eq!(g.imports, ["a::b", "d::e", "g::{h as i, j::{k as l}}"]);

    let ts = "import { x as y } from 'm';\nimport * as ns from 'n';\nimport z from 'o';\nfunction f() { y.g(); this.h(); a().b(); k(); z.d(); }\n";
    let ast = crate::chunking::core::try_chunk_with_definitions(ts, "typescript", 750).unwrap();
    let g = ast.graph.unwrap();
    let find = |name: &str| g.calls.iter().find(|c| c.name == name).unwrap().clone();
    assert_eq!(find("g").qualifier.as_deref(), Some("y"));
    assert_eq!(find("h").qualifier.as_deref(), Some("this"));
    assert_eq!(find("b").qualifier, None);
    assert!(g.calls.iter().all(|c| !c.qualified_only));
    assert_eq!(g.aliases.get("y").map(String::as_str), Some("m"));
    assert_eq!(g.aliases.get("ns").map(String::as_str), Some("n"));
    // A default import binds its name to the module.
    assert_eq!(find("d").qualifier.as_deref(), Some("z"));
    assert_eq!(g.aliases.get("z").map(String::as_str), Some("o"));
    assert_eq!(g.aliases.len(), 3);
    assert_eq!(g.imports, ["m", "n", "o"]);

    let cheap: [(&str, &str, &str, &str); 6] = [
        ("javascript", "function f() { y.g(); }\n", "g", "y"),
        ("c", "void f(){ s.h(); }\n", "h", "s"),
        ("go", "package p\nfunc f() { pkg.G() }\n", "G", "pkg"),
        ("ruby", "def f\n  recv.m(1)\nend\n", "m", "recv"),
        ("swift", "func f() { obj.m() }\n", "m", "obj"),
        ("python", "def f():\n    y.g()\n", "g", "y"),
    ];
    for (language, src, name, qualifier) in cheap {
        let ast = crate::chunking::core::try_chunk_with_definitions(src, language, 750)
            .unwrap_or_else(|e| panic!("{language}: {e:?}"));
        let g = ast.graph.unwrap_or_else(|| panic!("{language}: no graph"));
        let n = g.calls.iter().filter(|c| c.name == name).count();
        assert_eq!(n, 1, "{language}: one call per name node: {:?}", g.calls);
        assert!(
            g.calls
                .iter()
                .any(|c| c.name == name && c.qualifier.as_deref() == Some(qualifier)),
            "{language}: {:?}",
            g.calls
        );
    }
}
