//! Golden tests pinning the default MCP `search` / `find_related` output on a
//! deterministic offline fixture (#133). Later output-shaping work must leave
//! every string here byte-identical when no shaping option is passed.

use super::*;
use crate::mcp::test_support::{GoldenSeam, CODE};

fn cache() -> IndexCache<GoldenSeam> {
    IndexCache::with_seam(GoldenSeam)
}

fn search(query: &str, max_snippet_lines: Option<usize>) -> String {
    search_tool(
        &mut cache(),
        Some("/tmp/repo"),
        None,
        query,
        None,
        CODE,
        5,
        &ShapeOptions::default(),
        max_snippet_lines,
        None,
    )
}

fn related(file: &str, line: i64, max_snippet_lines: Option<usize>) -> String {
    find_related_tool(
        &mut cache(),
        Some("/tmp/repo"),
        None,
        file,
        line,
        None,
        CODE,
        3,
        &ShapeOptions::default(),
        max_snippet_lines,
        None,
    )
}

#[test]
fn golden_search_symbol_query() {
    assert_eq!(search("Greeter", None), GOLDEN_SEARCH_SYMBOL);
}

#[test]
fn golden_search_natural_language_query() {
    assert_eq!(search("how do I greet a user", None), GOLDEN_SEARCH_NL);
}

#[test]
fn golden_search_with_snippet_cap() {
    assert_eq!(search("Greeter", Some(2)), GOLDEN_SEARCH_CAPPED);
}

#[test]
fn golden_find_related() {
    assert_eq!(related("src/greeter.py", 1, None), GOLDEN_RELATED);
}

#[test]
fn golden_find_related_with_snippet_cap() {
    assert_eq!(related("src/greeter.py", 1, Some(1)), GOLDEN_RELATED_CAPPED);
}

const GOLDEN_SEARCH_SYMBOL: &str = r##"{"query":"Greeter","results":[{"file_path":"src/greeter.py","start_line":1,"end_line":6,"score":0.11126960471222767,"content":"class Greeter:\n    def greet(self, name):\n        return 'hello ' + name\n\n    def farewell(self, name):\n        return 'bye ' + name\n"},{"file_path":"types/greeter.d.ts","start_line":1,"end_line":3,"score":0.012746642542743412,"content":"declare class Greeter {\n  greet(name: string): string\n}\n"},{"file_path":"src/__init__.py","start_line":1,"end_line":3,"score":0.00898057023065751,"content":"from .greeter import Greeter\n\n__all__ = ['Greeter']\n"},{"file_path":"src/greeter.py","start_line":8,"end_line":13,"score":0.00639344262295082,"content":"def make_greeter():\n    return Greeter()\n\n\ndef greet_all(names):\n    return [Greeter().greet(n) for n in names]\n"},{"file_path":"src/parser.py","start_line":1,"end_line":3,"score":0.005587950165957308,"content":"def parse(text):\n    tokens = text.split()\n    return [t.strip() for t in tokens]\n"}]}"##;
const GOLDEN_SEARCH_NL: &str = r##"{"query":"how do I greet a user","results":[{"file_path":"src/greeter.py","start_line":8,"end_line":13,"score":0.03098360655737705,"content":"def make_greeter():\n    return Greeter()\n\n\ndef greet_all(names):\n    return [Greeter().greet(n) for n in names]\n"},{"file_path":"types/greeter.d.ts","start_line":1,"end_line":3,"score":0.019914367933136817,"content":"declare class Greeter {\n  greet(name: string): string\n}\n"},{"file_path":"src/parser.py","start_line":1,"end_line":3,"score":0.009431365958661847,"content":"def parse(text):\n    tokens = text.split()\n    return [t.strip() for t in tokens]\n"},{"file_path":"tests/test_greeter.py","start_line":1,"end_line":5,"score":0.00857891600540567,"content":"from src.greeter import Greeter\n\n\ndef test_greet():\n    assert Greeter().greet('x') == 'hello x'\n"},{"file_path":"src/greeter.py","start_line":1,"end_line":6,"score":0.00782540780213969,"content":"class Greeter:\n    def greet(self, name):\n        return 'hello ' + name\n\n    def farewell(self, name):\n        return 'bye ' + name\n"}]}"##;
const GOLDEN_SEARCH_CAPPED: &str = r##"{"query":"Greeter","results":[{"file_path":"src/greeter.py","start_line":1,"end_line":6,"score":0.11126960471222767,"content":"class Greeter:\n    def greet(self, name):"},{"file_path":"types/greeter.d.ts","start_line":1,"end_line":3,"score":0.012746642542743412,"content":"declare class Greeter {\n  greet(name: string): string"},{"file_path":"src/__init__.py","start_line":1,"end_line":3,"score":0.00898057023065751,"content":"from .greeter import Greeter\n"},{"file_path":"src/greeter.py","start_line":8,"end_line":13,"score":0.00639344262295082,"content":"def make_greeter():\n    return Greeter()"},{"file_path":"src/parser.py","start_line":1,"end_line":3,"score":0.005587950165957308,"content":"def parse(text):\n    tokens = text.split()"}]}"##;
const GOLDEN_RELATED: &str = r##"{"query":"Chunks related to src/greeter.py:1","results":[{"file_path":"src/parser.py","start_line":1,"end_line":3,"score":0.31586228750449596,"content":"def parse(text):\n    tokens = text.split()\n    return [t.strip() for t in tokens]\n"},{"file_path":"examples/demo.py","start_line":1,"end_line":3,"score":0.15176124918173306,"content":"from greeter import Greeter\n\nprint(Greeter().greet('world'))\n"},{"file_path":"types/greeter.d.ts","start_line":1,"end_line":3,"score":0.08399361219889367,"content":"declare class Greeter {\n  greet(name: string): string\n}\n"}]}"##;
const GOLDEN_RELATED_CAPPED: &str = r##"{"query":"Chunks related to src/greeter.py:1","results":[{"file_path":"src/parser.py","start_line":1,"end_line":3,"score":0.31586228750449596,"content":"def parse(text):"},{"file_path":"examples/demo.py","start_line":1,"end_line":3,"score":0.15176124918173306,"content":"from greeter import Greeter"},{"file_path":"types/greeter.d.ts","start_line":1,"end_line":3,"score":0.08399361219889367,"content":"declare class Greeter {"}]}"##;
