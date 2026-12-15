//! Golden tests pinning the default CLI `search` / `find-related` output on a
//! deterministic offline fixture (#133). Later output-shaping work must leave
//! every string here byte-identical when no shaping option is passed. The
//! fixture mirrors `mcp::test_support::golden_index` in the library, so the
//! expected strings match the MCP goldens.

use csp::indexing::dense::{embed_chunks, make_stub_model, SelectableBasicBackend};
use csp::indexing::index::{CspIndex, CspIndexState};
use csp::indexing::lexical::LexicalIndex;
use csp::indexing::sparse::{enrich_for_sparse, Bm25Index};
use csp::mcp::{find_related_tool, search_tool, IndexCache, LoadOrBuild};
use csp::shape::ShapeOptions;
use csp::tokens::tokenize;
use csp::types::{Chunk, ContentType, Definition};

use super::{find_related_output, search_output};

fn golden_index() -> CspIndex {
    let def = |name: &str, kind: &str, line: u32| Definition {
        name: name.to_string(),
        kind: kind.to_string(),
        line,
    };
    let chunk = |file: &str, start: u32, body: &str, defs: Vec<Definition>| Chunk {
        content: body.to_string(),
        file_path: file.to_string(),
        start_line: start,
        end_line: start + body.lines().count() as u32 - 1,
        language: Some("python".to_string()),
        definitions: Some(defs),
    };
    let chunks = vec![
        chunk(
            "src/greeter.py",
            1,
            "class Greeter:\n    def greet(self, name):\n        return 'hello ' + name\n\n    def farewell(self, name):\n        return 'bye ' + name\n",
            vec![def("Greeter", "class", 1), def("greet", "method", 2)],
        ),
        chunk(
            "src/greeter.py",
            8,
            "def make_greeter():\n    return Greeter()\n\n\ndef greet_all(names):\n    return [Greeter().greet(n) for n in names]\n",
            vec![def("make_greeter", "function", 8), def("greet_all", "function", 12)],
        ),
        chunk(
            "tests/test_greeter.py",
            1,
            "from src.greeter import Greeter\n\n\ndef test_greet():\n    assert Greeter().greet('x') == 'hello x'\n",
            vec![def("test_greet", "function", 4)],
        ),
        chunk(
            "src/__init__.py",
            1,
            "from .greeter import Greeter\n\n__all__ = ['Greeter']\n",
            vec![],
        ),
        chunk(
            "src/parser.py",
            1,
            "def parse(text):\n    tokens = text.split()\n    return [t.strip() for t in tokens]\n",
            vec![def("parse", "function", 1)],
        ),
        chunk(
            "types/greeter.d.ts",
            1,
            "declare class Greeter {\n  greet(name: string): string\n}\n",
            vec![],
        ),
        chunk(
            "examples/demo.py",
            1,
            "from greeter import Greeter\n\nprint(Greeter().greet('world'))\n",
            vec![],
        ),
    ];
    let model = make_stub_model(16);
    let vectors = embed_chunks(&model, &chunks);
    let docs: Vec<Vec<String>> = chunks
        .iter()
        .map(|c| tokenize(&enrich_for_sparse(c)))
        .collect();
    CspIndex::new(CspIndexState {
        model,
        sparse_index: LexicalIndex::Bm25(Bm25Index::build(&docs)),
        sparse_model_id: None,
        semantic_index: SelectableBasicBackend::from_vectors(vectors).unwrap(),
        chunks,
        model_path: "test".to_string(),
        root: None,
        content: vec![ContentType::Code],
        files: Default::default(),
        graph: Default::default(),
    })
}

fn related(max_snippet_lines: Option<usize>) -> String {
    find_related_output(
        &golden_index(),
        "src/greeter.py",
        "1",
        3,
        &ShapeOptions::default(),
        max_snippet_lines,
        None,
    )
    .unwrap()
}

#[test]
fn golden_search_symbol_query() {
    assert_eq!(
        search_output(
            &golden_index(),
            "Greeter",
            5,
            &ShapeOptions::default(),
            None,
            None
        ),
        GOLDEN_SEARCH_SYMBOL
    );
}

#[test]
fn golden_search_natural_language_query() {
    assert_eq!(
        search_output(
            &golden_index(),
            "how do I greet a user",
            5,
            &ShapeOptions::default(),
            None,
            None
        ),
        GOLDEN_SEARCH_NL
    );
}

#[test]
fn golden_search_with_snippet_cap() {
    assert_eq!(
        search_output(
            &golden_index(),
            "Greeter",
            5,
            &ShapeOptions::default(),
            Some(2),
            None
        ),
        GOLDEN_SEARCH_CAPPED
    );
}

#[test]
fn golden_find_related() {
    assert_eq!(related(None), GOLDEN_RELATED);
}

#[test]
fn golden_find_related_with_snippet_cap() {
    assert_eq!(related(Some(1)), GOLDEN_RELATED_CAPPED);
}

/// The MCP side: the same golden index behind the cache seam.
struct GoldenSeam;
impl LoadOrBuild for GoldenSeam {
    fn load_or_build(
        &self,
        _source: &str,
        _content: &[ContentType],
        _git_ref: Option<&str>,
    ) -> Result<CspIndex, String> {
        Ok(golden_index())
    }

    fn fingerprint(&self, _source: &str, _content: &[ContentType]) -> Option<String> {
        None
    }
}

fn every_option_on() -> ShapeOptions {
    ShapeOptions {
        signals: true,
        merge_spans: true,
        snippet_budget: Some(120),
    }
}

#[test]
fn cli_and_mcp_give_identical_text_ac011() {
    let index = golden_index();
    let code = [ContentType::Code];
    for shape in [ShapeOptions::default(), every_option_on()] {
        for cap in [None, Some(2)] {
            for query in ["Greeter", "how do I greet a user"] {
                let cli = search_output(&index, query, 5, &shape, cap, None);
                let mcp = search_tool(
                    &mut IndexCache::with_seam(GoldenSeam),
                    Some("/tmp/repo"),
                    None,
                    query,
                    None,
                    &code,
                    5,
                    &shape,
                    cap,
                    None,
                );
                assert_eq!(cli, mcp, "search {query:?} {shape:?} {cap:?}");
            }
            let cli =
                find_related_output(&index, "src/greeter.py", "1", 3, &shape, cap, None).unwrap();
            let mcp = find_related_tool(
                &mut IndexCache::with_seam(GoldenSeam),
                Some("/tmp/repo"),
                None,
                "src/greeter.py",
                1,
                None,
                &code,
                3,
                &shape,
                cap,
                None,
            );
            assert_eq!(cli, mcp, "find_related {shape:?} {cap:?}");
        }
    }
}

#[test]
fn every_option_on_changes_the_text_but_the_default_does_not() {
    let index = golden_index();
    let default = search_output(&index, "Greeter", 5, &ShapeOptions::default(), None, None);
    assert_eq!(default, GOLDEN_SEARCH_SYMBOL);
    let shaped = search_output(&index, "Greeter", 5, &every_option_on(), None, None);
    assert_ne!(shaped, default);
    assert!(shaped.contains("\"signals\":"));
    assert!(shaped.contains("\"merged_from\":"));
}

const GOLDEN_SEARCH_SYMBOL: &str = r##"{"query":"Greeter","results":[{"file_path":"src/greeter.py","start_line":1,"end_line":6,"score":0.11126960471222767,"content":"class Greeter:\n    def greet(self, name):\n        return 'hello ' + name\n\n    def farewell(self, name):\n        return 'bye ' + name\n"},{"file_path":"types/greeter.d.ts","start_line":1,"end_line":3,"score":0.012746642542743412,"content":"declare class Greeter {\n  greet(name: string): string\n}\n"},{"file_path":"src/__init__.py","start_line":1,"end_line":3,"score":0.00898057023065751,"content":"from .greeter import Greeter\n\n__all__ = ['Greeter']\n"},{"file_path":"src/greeter.py","start_line":8,"end_line":13,"score":0.00639344262295082,"content":"def make_greeter():\n    return Greeter()\n\n\ndef greet_all(names):\n    return [Greeter().greet(n) for n in names]\n"},{"file_path":"src/parser.py","start_line":1,"end_line":3,"score":0.005587950165957308,"content":"def parse(text):\n    tokens = text.split()\n    return [t.strip() for t in tokens]\n"}]}"##;
const GOLDEN_SEARCH_NL: &str = r##"{"query":"how do I greet a user","results":[{"file_path":"src/greeter.py","start_line":8,"end_line":13,"score":0.03098360655737705,"content":"def make_greeter():\n    return Greeter()\n\n\ndef greet_all(names):\n    return [Greeter().greet(n) for n in names]\n"},{"file_path":"types/greeter.d.ts","start_line":1,"end_line":3,"score":0.019914367933136817,"content":"declare class Greeter {\n  greet(name: string): string\n}\n"},{"file_path":"src/parser.py","start_line":1,"end_line":3,"score":0.009431365958661847,"content":"def parse(text):\n    tokens = text.split()\n    return [t.strip() for t in tokens]\n"},{"file_path":"tests/test_greeter.py","start_line":1,"end_line":5,"score":0.00857891600540567,"content":"from src.greeter import Greeter\n\n\ndef test_greet():\n    assert Greeter().greet('x') == 'hello x'\n"},{"file_path":"src/greeter.py","start_line":1,"end_line":6,"score":0.00782540780213969,"content":"class Greeter:\n    def greet(self, name):\n        return 'hello ' + name\n\n    def farewell(self, name):\n        return 'bye ' + name\n"}]}"##;
const GOLDEN_SEARCH_CAPPED: &str = r##"{"query":"Greeter","results":[{"file_path":"src/greeter.py","start_line":1,"end_line":6,"score":0.11126960471222767,"content":"class Greeter:\n    def greet(self, name):"},{"file_path":"types/greeter.d.ts","start_line":1,"end_line":3,"score":0.012746642542743412,"content":"declare class Greeter {\n  greet(name: string): string"},{"file_path":"src/__init__.py","start_line":1,"end_line":3,"score":0.00898057023065751,"content":"from .greeter import Greeter\n"},{"file_path":"src/greeter.py","start_line":8,"end_line":13,"score":0.00639344262295082,"content":"def make_greeter():\n    return Greeter()"},{"file_path":"src/parser.py","start_line":1,"end_line":3,"score":0.005587950165957308,"content":"def parse(text):\n    tokens = text.split()"}]}"##;
const GOLDEN_RELATED: &str = r##"{"query":"Chunks related to src/greeter.py:1","results":[{"file_path":"src/parser.py","start_line":1,"end_line":3,"score":0.31586228750449596,"content":"def parse(text):\n    tokens = text.split()\n    return [t.strip() for t in tokens]\n"},{"file_path":"examples/demo.py","start_line":1,"end_line":3,"score":0.15176124918173306,"content":"from greeter import Greeter\n\nprint(Greeter().greet('world'))\n"},{"file_path":"types/greeter.d.ts","start_line":1,"end_line":3,"score":0.08399361219889367,"content":"declare class Greeter {\n  greet(name: string): string\n}\n"}]}"##;
const GOLDEN_RELATED_CAPPED: &str = r##"{"query":"Chunks related to src/greeter.py:1","results":[{"file_path":"src/parser.py","start_line":1,"end_line":3,"score":0.31586228750449596,"content":"def parse(text):"},{"file_path":"examples/demo.py","start_line":1,"end_line":3,"score":0.15176124918173306,"content":"from greeter import Greeter"},{"file_path":"types/greeter.d.ts","start_line":1,"end_line":3,"score":0.08399361219889367,"content":"declare class Greeter {"}]}"##;
