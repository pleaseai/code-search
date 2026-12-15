//! Fixtures shared by the MCP core's unit tests.

use std::cell::RefCell;

use crate::indexing::dense::make_stub_model;
use crate::indexing::dense::SelectableBasicBackend;
use crate::indexing::index::{CspIndex, CspIndexState};
use crate::indexing::lexical::LexicalIndex;
use crate::indexing::sparse::Bm25Index;
use crate::types::ContentType;
use crate::utils::is_git_url;

use super::LoadOrBuild;

pub(super) const CODE: &[ContentType] = &[ContentType::Code];

fn empty_index() -> CspIndex {
    CspIndex::new(CspIndexState {
        model: make_stub_model(4),
        sparse_index: LexicalIndex::Bm25(Bm25Index::build(&[])),
        sparse_model_id: None,
        semantic_index: SelectableBasicBackend::from_vectors(vec![]).unwrap(),
        chunks: vec![],
        model_path: "test".to_string(),
        root: None,
        content: vec![ContentType::Code],
        files: Default::default(),
        graph: Default::default(),
    })
}

/// Stub seam: counts git vs path builds, never touches disk. `fingerprint`
/// simulates a local source's live validity token (mutate it to fake a file
/// change); git URLs report `git_fingerprint`, `None` by default like the real
/// seam. Set it after the first build to fake a live git fingerprint: `get`
/// skips the comparison only because the entry stored `None` at build time.
pub(super) struct Stub {
    pub(super) git_calls: RefCell<usize>,
    pub(super) path_calls: RefCell<usize>,
    pub(super) fail: bool,
    pub(super) fingerprint: RefCell<Option<String>>,
    pub(super) git_fingerprint: RefCell<Option<String>>,
}
impl Stub {
    pub(super) fn new() -> Self {
        Self {
            git_calls: RefCell::new(0),
            path_calls: RefCell::new(0),
            fail: false,
            fingerprint: RefCell::new(Some("fp1".to_string())),
            git_fingerprint: RefCell::new(None),
        }
    }
}
impl LoadOrBuild for Stub {
    fn load_or_build(
        &self,
        source: &str,
        _c: &[ContentType],
        _r: Option<&str>,
    ) -> Result<CspIndex, String> {
        if self.fail {
            return Err("boom".to_string());
        }
        if is_git_url(source) {
            *self.git_calls.borrow_mut() += 1;
        } else {
            *self.path_calls.borrow_mut() += 1;
        }
        Ok(empty_index())
    }

    fn fingerprint(&self, source: &str, _c: &[ContentType]) -> Option<String> {
        if is_git_url(source) {
            self.git_fingerprint.borrow().clone()
        } else {
            self.fingerprint.borrow().clone()
        }
    }
}

/// Hand-built chunks of a tiny Python repo with one chunk per ranking case
/// (definition, test file, re-export barrel, declaration file, examples dir).
/// No file walk, grammar or model download, so the index is fully offline and
/// deterministic.
pub(crate) fn golden_chunks() -> Vec<crate::types::Chunk> {
    use crate::types::{Chunk, Definition};
    let def = |name: &str, kind: &str, line: u32| Definition {
        name: name.to_string(),
        kind: kind.to_string(),
        line,
    };
    let chunk = |file: &str, start: u32, language: &str, body: &str, defs: Vec<Definition>| {
        let end = start + body.lines().count() as u32 - 1;
        Chunk {
            content: body.to_string(),
            file_path: file.to_string(),
            start_line: start,
            end_line: end,
            language: Some(language.to_string()),
            definitions: Some(defs),
        }
    };
    vec![
        chunk(
            "src/greeter.py",
            1,
            "python",
            "class Greeter:\n    def greet(self, name):\n        return 'hello ' + name\n\n    def farewell(self, name):\n        return 'bye ' + name\n",
            vec![def("Greeter", "class", 1), def("greet", "method", 2)],
        ),
        chunk(
            "src/greeter.py",
            8,
            "python",
            "def make_greeter():\n    return Greeter()\n\n\ndef greet_all(names):\n    return [Greeter().greet(n) for n in names]\n",
            vec![def("make_greeter", "function", 8), def("greet_all", "function", 12)],
        ),
        chunk(
            "tests/test_greeter.py",
            1,
            "python",
            "from src.greeter import Greeter\n\n\ndef test_greet():\n    assert Greeter().greet('x') == 'hello x'\n",
            vec![def("test_greet", "function", 4)],
        ),
        chunk(
            "src/__init__.py",
            1,
            "python",
            "from .greeter import Greeter\n\n__all__ = ['Greeter']\n",
            vec![],
        ),
        chunk(
            "src/parser.py",
            1,
            "python",
            "def parse(text):\n    tokens = text.split()\n    return [t.strip() for t in tokens]\n",
            vec![def("parse", "function", 1)],
        ),
        chunk(
            "types/greeter.d.ts",
            1,
            "python",
            "declare class Greeter {\n  greet(name: string): string\n}\n",
            vec![],
        ),
        chunk(
            "examples/demo.py",
            1,
            "python",
            "from greeter import Greeter\n\nprint(Greeter().greet('world'))\n",
            vec![],
        ),
    ]
}

/// An index over [`golden_chunks`] with the deterministic stub embedder and the
/// BM25 sparse leg.
pub(crate) fn golden_index() -> CspIndex {
    let chunks = golden_chunks();
    let model = make_stub_model(16);
    let vectors = crate::indexing::dense::embed_chunks(&model, &chunks);
    let docs: Vec<Vec<String>> = chunks
        .iter()
        .map(|c| crate::tokens::tokenize(&crate::indexing::sparse::enrich_for_sparse(c)))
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

/// Seam that always serves [`golden_index`].
pub(super) struct GoldenSeam;
impl LoadOrBuild for GoldenSeam {
    fn load_or_build(
        &self,
        _s: &str,
        _c: &[ContentType],
        _r: Option<&str>,
    ) -> Result<CspIndex, String> {
        Ok(golden_index())
    }

    fn fingerprint(&self, _s: &str, _c: &[ContentType]) -> Option<String> {
        None
    }
}
