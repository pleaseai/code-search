//! Graph-fact extraction tests. The offline ones drive the bundled Python
//! tags query plus csp's supplement on the `tree-sitter-python` grammar linked
//! into the test binary; the `#[ignore]`d ones download real grammars.

use tree_sitter::{Language, Parser};

use super::*;
use crate::chunking::core::{
    compile_tags_source, extract_symbols, tags_query_source, ChunkBoundary,
};

fn python() -> Language {
    tree_sitter_python::LANGUAGE.into()
}

/// Symbols, calls and imports of `src` as the chunker extracts them, with one
/// chunk covering the whole file.
fn facts(src: &str) -> (Vec<GraphSymbol>, Vec<CallSite>, Vec<String>) {
    let f = graph_facts(src);
    (f.symbols, f.calls, f.imports)
}

fn graph_facts(src: &str) -> GraphFacts {
    let mut parser = Parser::new();
    parser.set_language(&python()).unwrap();
    let tree = parser.parse(src, None).unwrap();
    let tags_source = tags_query_source("python", "python").unwrap();
    let tags = compile_tags_source("python", &tags_source, &python()).unwrap();
    let bundled = tree_sitter_language_pack::get_tags_query("python");
    let graph_source = graph_query_source("python", "python", bundled).unwrap();
    let graph = compile_graph_source("python", &graph_source, &python()).expect("compiles");
    let whole = [ChunkBoundary {
        start: 0,
        end: src.len(),
    }];
    let (_, spans) = extract_symbols(&tags, &tree, src, &whole);
    extract_graph(Some(&graph), &tree, src, spans)
}

fn symbol(name: &str, kind: &str, lines: (u32, u32, u32), parent: Option<u32>) -> GraphSymbol {
    GraphSymbol {
        name: name.into(),
        kind: kind.into(),
        line: lines.0,
        start_line: lines.1,
        end_line: lines.2,
        parent,
        owner: None,
    }
}

fn call(name: &str, line: u32, caller: Option<u32>) -> CallSite {
    CallSite {
        name: name.into(),
        line,
        caller,
        qualifier: None,
        qualified_only: false,
    }
}

#[test]
fn offline_python_facts_list_symbols_calls_and_imports() {
    let src = "\
import os.path
from .util import helper
from pkg import (a, b)

class Store:
    def get(self, key):
        return helper(key)

def main():
    s = Store()
    s.get('x')

main()
";
    let (symbols, calls, imports) = facts(src);
    assert_eq!(
        symbols,
        vec![
            symbol("Store", "class", (5, 5, 7), None),
            symbol("get", "function", (6, 6, 7), Some(0)),
            symbol("main", "function", (9, 9, 11), None),
        ]
    );
    assert_eq!(
        calls,
        vec![
            call("helper", 7, Some(1)),
            call("Store", 10, Some(2)),
            CallSite {
                qualifier: Some("s".into()),
                ..call("get", 11, Some(2))
            },
            call("main", 13, None),
        ]
    );
    assert_eq!(imports, ["os.path", ".util", "pkg"]);
}

#[test]
fn calls_in_strings_and_comments_are_not_call_sites() {
    let src = "def f():\n    # g()\n    s = \"h()\"\n    return '''k(1)'''\n";
    let (_, calls, _) = facts(src);
    assert!(calls.is_empty(), "{calls:?}");
}

#[test]
fn repeated_imports_are_listed_once() {
    let (_, _, imports) = facts("import a\nimport a\nfrom a import b\n");
    assert_eq!(imports, ["a"]);
}

#[test]
fn lines_count_newlines_only_after_multibyte_text_and_crlf() {
    // Chunk lines count `\n` only; graph lines must agree.
    let src = "# café ☕\r\ndef f():\r\n    g()\r\n\r\ndef g():\r\n    pass\r\n";
    let (symbols, calls, _) = facts(src);
    assert_eq!(
        symbols,
        vec![
            symbol("f", "function", (2, 2, 3), None),
            symbol("g", "function", (5, 5, 6), None),
        ]
    );
    assert_eq!(calls, vec![call("g", 3, Some(0))]);
}

#[test]
fn a_language_without_a_graph_query_records_symbols_only() {
    let src = "def f():\n    g()\n";
    let mut parser = Parser::new();
    parser.set_language(&python()).unwrap();
    let tree = parser.parse(src, None).unwrap();
    let tags_source = tags_query_source("python", "python").unwrap();
    let tags = compile_tags_source("python", &tags_source, &python()).unwrap();
    let whole = [ChunkBoundary {
        start: 0,
        end: src.len(),
    }];
    let (_, spans) = extract_symbols(&tags, &tree, src, &whole);
    let GraphFacts {
        symbols,
        calls,
        imports,
        ..
    } = extract_graph(None, &tree, src, spans);
    assert_eq!(symbols.len(), 1);
    assert!(calls.is_empty() && imports.is_empty());
}

#[test]
fn graph_query_keeps_only_call_and_import_patterns() {
    let source = "(function_definition name: (identifier) @name) @definition.function\n";
    assert!(compile_graph_source("python", source, &python()).is_none());
    assert!(compile_graph_source("python", "(((", &python()).is_none());
    assert!(graph_query_source("not-a-language", "nope", None).is_none());
}

#[test]
#[ignore = "downloads tree-sitter grammars from GitHub releases"]
fn graph_supplements_compile_and_capture_calls_and_imports() {
    // A supplement that failed to compile would silently drop the language's
    // call edges, so each one is checked against real code.
    let cases: [(&str, &str, &[&str], &[&str]); 16] = [
        (
            "c",
            "#include \"a/b.h\"\n#include <c/d.h>\nint f(){ g(1); s->h(2); }\n",
            &["g", "h"],
            &["a/b.h", "<c/d.h>"],
        ),
        (
            "cpp",
            "#include \"x.h\"\n#include <vector>\nvoid f(){ g(); o.m(); ns::q(); t<int>(); }\n",
            &["g", "m", "q", "t"],
            &["x.h", "<vector>"],
        ),
        (
            "csharp",
            "using System.Text;\nclass A { void F(){ G(); o.M(); new Foo(); H<int>(); o?.N(); o?.P<int>(); new NS.Bar(); new List<int>(); } }\n",
            &["G", "M", "Foo", "H", "N", "P", "Bar", "List"],
            &["System.Text"],
        ),
        (
            "swift",
            "import Foundation\nfunc f() { g(); o.m() }\n",
            &["g", "m"],
            &["Foundation"],
        ),
        (
            "python",
            "import a.b\ndef f():\n    g()\n",
            &["g"],
            &["a.b"],
        ),
        (
            "javascript",
            "import x from './a';\nfunction f() { g(); import('./e'); }\n",
            &["g"],
            &["./a", "./e"],
        ),
        (
            "typescript",
            "import {y} from '../c';\nfunction f() { g(); import('./e'); }\n",
            &["g"],
            &["../c", "./e"],
        ),
        (
            "tsx",
            "import z from './d';\nfunction f() { g(); }\n",
            &["g"],
            &["./d"],
        ),
        (
            "go",
            "package p\nimport (\n\t\"net/http\"\n\t`raw/p`\n)\nfunc f() { g() }\n",
            &["g"],
            &["net/http", "raw/p"],
        ),
        (
            "rust",
            "use crate::a::b;\nuse crate::c as d;\nfn f() { g(); }\n",
            &["g"],
            &["crate::a::b", "crate::c"],
        ),
        (
            "java",
            "import com.a.B;\nimport com.d.*;\nclass C { void f() { g(); } }\n",
            &["g"],
            &["com.a.B", "import com.d.*;"],
        ),
        (
            "kotlin",
            "import io.a.B\nfun f() { g() }\n",
            &["g"],
            &["io.a.B"],
        ),
        (
            "scala",
            "import cats.data.K\nobject O { def f = g(1) }\n",
            &["g"],
            &["import cats.data.K"],
        ),
        (
            "ruby",
            "require \"a/b\"\ndef f\n  g(1)\nend\n",
            &["g"],
            &["a/b"],
        ),
        (
            "lua",
            "local a = require(\"t.b\")\nlocal function f() g() end\n",
            &["g"],
            &["t.b"],
        ),
        (
            "elixir",
            "defmodule M do\n  alias Plug.Conn\n  def f, do: g(1)\nend\n",
            &["g"],
            &["Plug.Conn"],
        ),
    ];
    for (language, src, wanted_calls, wanted_imports) in cases {
        let ast = crate::chunking::core::try_chunk_with_definitions(src, language, 750)
            .unwrap_or_else(|e| panic!("{language}: {e:?}"));
        let graph = ast.graph.unwrap_or_else(|| panic!("{language}: no graph"));
        let names: Vec<&str> = graph.calls.iter().map(|c| c.name.as_str()).collect();
        for want in wanted_calls {
            assert!(names.contains(want), "{language}: {want} not in {names:?}");
        }
        assert_eq!(graph.imports, *wanted_imports, "{language}");
    }
}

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
        ("\"s\"", None),
        ("1", None),
        ("", None),
    ] {
        assert_eq!(plain_qualifier(text).as_deref(), want, "{text}");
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
            "class C { void F() { Foo.Bar(); obj.Bar(); this.Bar(); A().B(); base.F(); G(); List<A>.Of(); } }\n",
            &[
                ("Bar", Some("Foo")),
                ("Bar", Some("obj")),
                ("Bar", Some("this")),
                ("B", None),
                ("A", None),
                ("F", None),
                ("G", None),
                ("Of", None),
            ],
        ),
        (
            "cpp",
            "void A::f() {}\nvoid g() { r = ns::Foo::bar(); obj.bar(); this->bar(); a().b(); k(); }\n",
            &[
                ("bar", Some("ns::Foo")),
                ("bar", Some("obj")),
                ("bar", Some("this")),
                ("b", None),
                ("a", None),
                ("k", None),
            ],
        ),
    ];
    for (language, src, wanted) in cases {
        let ast = crate::chunking::core::try_chunk_with_definitions(src, language, 750)
            .unwrap_or_else(|e| panic!("{language}: {e:?}"));
        let graph = ast.graph.unwrap_or_else(|| panic!("{language}: no graph"));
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
            "csharp" => assert!(only.contains(&("Bar", false)), "{only:?}"),
            _ => {
                assert!(graph.calls.iter().any(|c| c.name == "bar"
                    && c.qualifier.as_deref() == Some("ns::Foo")
                    && c.qualified_only));
                assert!(graph.calls.iter().any(|c| c.name == "bar"
                    && c.qualifier.as_deref() == Some("obj")
                    && !c.qualified_only));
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
/// the receiver cheaply (Kotlin, Scala, Lua, Elixir) or the language has no
/// qualified call to narrow. A new supplement must either capture qualifiers or
/// be added here on purpose.
const WITHOUT_QUALIFIERS: [&str; 4] = ["elixir", "kotlin", "lua", "scala"];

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
    let src = "import x as y\nfrom m import a as b, c\n\ndef f(self):\n    y.g()\n    self.h()\n    k().z()\n    plain()\n";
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
    assert_eq!(f.aliases.get("b").map(String::as_str), Some("m"));
    assert_eq!(f.aliases.len(), 2);
    // The import specifiers are unchanged by the alias captures.
    assert_eq!(f.imports, ["x", "m"]);
}

#[test]
#[ignore = "downloads tree-sitter grammars from GitHub releases"]
fn rust_typescript_and_cheap_languages_carry_qualifiers_owners_and_aliases() {
    let rust = "use a::b as c;\nuse d::e;\nstruct Foo;\nimpl Foo { fn m(&self) { y.f(); self.f(); Foo::bar(); A::new(); k().z(); } }\nimpl<T> Tr for Wrap<T> { fn t(&self) {} }\nfn free() {}\n";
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
    assert_eq!(g.aliases.len(), 1);
    assert_eq!(g.imports, ["a::b", "d::e"]);

    let ts = "import { x as y } from 'm';\nimport * as ns from 'n';\nimport z from 'o';\nfunction f() { y.g(); this.h(); a().b(); k(); }\n";
    let ast = crate::chunking::core::try_chunk_with_definitions(ts, "typescript", 750).unwrap();
    let g = ast.graph.unwrap();
    let find = |name: &str| g.calls.iter().find(|c| c.name == name).unwrap().clone();
    assert_eq!(find("g").qualifier.as_deref(), Some("y"));
    assert_eq!(find("h").qualifier.as_deref(), Some("this"));
    assert_eq!(find("b").qualifier, None);
    assert!(g.calls.iter().all(|c| !c.qualified_only));
    assert_eq!(g.aliases.get("y").map(String::as_str), Some("m"));
    assert_eq!(g.aliases.get("ns").map(String::as_str), Some("n"));
    assert_eq!(g.aliases.len(), 2);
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
