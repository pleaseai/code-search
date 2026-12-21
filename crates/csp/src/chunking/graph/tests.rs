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
        declaration: false,
        signature: None,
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

mod headers;
mod overloads;
mod qualifiers;
mod receivers;

#[test]
#[ignore = "downloads tree-sitter grammars from GitHub releases"]
fn c_and_cpp_body_calls_belong_to_their_function() {
    // (language, source, call, expected caller symbol name) (AC-001, AC-002,
    // AC-012, AC-013).
    let cases: [(&str, &str, &str, &str); 8] = [
        ("cpp", "void run() {\n  save();\n}\n", "save", "run"),
        (
            "cpp",
            "class A {\n  void g() {\n    h();\n  }\n};\n",
            "h",
            "g",
        ),
        ("cpp", "void A::f() {\n  h();\n}\n", "h", "f"),
        ("cpp", "int* make() {\n  return mk();\n}\n", "mk", "make"),
        ("cpp", "int& pick() {\n  return pk();\n}\n", "pk", "pick"),
        ("c", "void run(void) {\n  save();\n}\n", "save", "run"),
        (
            "c",
            "int (*getf(void))(int) {\n  return gf();\n}\n",
            "gf",
            "getf",
        ),
        (
            "cpp",
            "int (*getf(void))(int) {\n  return gf();\n}\n",
            "gf",
            "getf",
        ),
    ];
    for (language, src, call, caller) in cases {
        let ast = crate::chunking::core::try_chunk_with_definitions(src, language, 750)
            .unwrap_or_else(|e| panic!("{language}: {e:?}"));
        let graph = ast.graph.unwrap_or_else(|| panic!("{language}: no graph"));
        let site = graph
            .calls
            .iter()
            .find(|c| c.name == call)
            .unwrap_or_else(|| panic!("{language}: no call {call} in {:?}", graph.calls));
        let owner = site.caller.map(|i| graph.symbols[i as usize].name.as_str());
        assert_eq!(owner, Some(caller), "{language}: {call}");
    }
}

#[test]
#[ignore = "downloads tree-sitter grammars from GitHub releases"]
fn a_cpp_function_span_covers_its_body_but_a_prototype_keeps_its_declarator() {
    let src = "void run() {\n  save();\n}\nvoid proto(int x);\nvoid takes(int cb(int)) {\n}\n";
    let ast = crate::chunking::core::try_chunk_with_definitions(src, "cpp", 750).unwrap();
    let graph = ast.graph.unwrap();
    let span = |name: &str| {
        let s = graph.symbols.iter().find(|s| s.name == name).unwrap();
        (s.line, s.start_line, s.end_line)
    };
    // `line` stays the name's line; the span covers the whole body.
    assert_eq!(span("run"), (1, 1, 3));
    assert_eq!(span("proto"), (4, 4, 4));
    assert_eq!(span("takes"), (5, 5, 6));
    // The function-pointer parameter's declarator is no function definition.
    assert!(graph
        .symbols
        .iter()
        .all(|s| s.name != "cb" || s.end_line == 5));
}

#[test]
#[ignore = "downloads tree-sitter grammars from GitHub releases"]
fn a_function_returning_a_function_pointer_spans_its_body_but_its_prototype_does_not() {
    let src = "int (*getf(void))(int) {\n  return gf();\n}\nint (*protof(void))(int);\n";
    for language in ["c", "cpp"] {
        let ast = crate::chunking::core::try_chunk_with_definitions(src, language, 750).unwrap();
        let graph = ast.graph.unwrap();
        let span = |name: &str| {
            let s = graph.symbols.iter().find(|s| s.name == name).unwrap();
            (s.line, s.start_line, s.end_line)
        };
        assert_eq!(span("getf"), (1, 1, 3), "{language}");
        assert_eq!(span("protof"), (4, 4, 4), "{language}");
    }
}

#[test]
#[ignore = "downloads tree-sitter grammars from GitHub releases"]
fn swift_body_calls_belong_to_their_member() {
    // (source, call, expected caller symbol name) (#293: AC-001 to AC-006,
    // AC-010, AC-011). Each type has a later member, which used to take every
    // call in the type.
    let cases: [(&str, &str, Option<&str>); 11] = [
        (
            "class C {\n  func a() {\n    self.b()\n  }\n  func b() {}\n}\n",
            "b",
            Some("a"),
        ),
        (
            "struct S {\n  func s() {\n    self.t()\n  }\n  func t() {}\n}\n",
            "t",
            Some("s"),
        ),
        (
            "class C {\n  init() {\n    setup()\n  }\n  func z() {}\n}\n",
            "setup",
            Some("init"),
        ),
        (
            "class C {\n  deinit {\n    teardown()\n  }\n  func z() {}\n}\n",
            "teardown",
            Some("deinit"),
        ),
        (
            "class C {\n  subscript(i: Int) -> Int {\n    return look(i)\n  }\n  func z() {}\n}\n",
            "look",
            Some("i"),
        ),
        (
            "extension C {\n  func e() {\n    self.f()\n  }\n  func f() {\n    g()\n  }\n}\n",
            "f",
            Some("e"),
        ),
        (
            "class O {\n  class I {\n    func m() {\n      n()\n    }\n    func k() {}\n  }\n  func o() {}\n}\n",
            "n",
            Some("m"),
        ),
        (
            "class C {\n  var p: Int {\n    return calc()\n  }\n  func z() {}\n}\n",
            "calc",
            Some("C"),
        ),
        (
            "extension C {\n  var p: Int {\n    return calc()\n  }\n  func z() {}\n}\n",
            "calc",
            None,
        ),
        (
            "var g: Int {\n  return calc()\n}\nfunc z() {}\n",
            "calc",
            None,
        ),
        (
            "enum E {\n  case a\n  func x() {\n    self.y()\n  }\n  func y() {}\n}\n",
            "y",
            Some("x"),
        ),
    ];
    for (src, call, caller) in cases {
        let ast = crate::chunking::core::try_chunk_with_definitions(src, "swift", 750)
            .unwrap_or_else(|e| panic!("{src}: {e:?}"));
        let graph = ast.graph.unwrap_or_else(|| panic!("{src}: no graph"));
        let site = graph
            .calls
            .iter()
            .find(|c| c.name == call)
            .unwrap_or_else(|| panic!("{src}: no call {call} in {:?}", graph.calls));
        let owner = site.caller.map(|i| graph.symbols[i as usize].name.as_str());
        assert_eq!(owner, caller, "{src}");
    }
}

#[test]
#[ignore = "downloads tree-sitter grammars from GitHub releases"]
fn swift_members_span_their_own_declaration() {
    // Each member spans its own lines, not its type's (#293: AC-007).
    let src = "protocol P {\n  func q()\n  func r()\n}\nclass C {\n  func a() {\n    b()\n  }\n  init() {}\n}\n";
    let ast = crate::chunking::core::try_chunk_with_definitions(src, "swift", 750).unwrap();
    let graph = ast.graph.unwrap();
    for (name, start, end) in [("q", 2, 2), ("r", 3, 3), ("a", 6, 8), ("init", 9, 9)] {
        let symbol = graph
            .symbols
            .iter()
            .find(|s| s.name == name)
            .unwrap_or_else(|| panic!("no symbol {name} in {:?}", graph.symbols));
        assert_eq!((symbol.start_line, symbol.end_line), (start, end), "{name}");
    }
}
