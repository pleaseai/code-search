//! A session entry with a file line-chunked for a missing grammar is rebuilt
//! once that grammar loads (#94). Offline: the grammar check is the seam's.

use std::cell::Cell;
use std::time::Instant;

use super::*;
use crate::indexing::dense::{make_stub_model, SelectableBasicBackend};
use crate::indexing::index::CspIndexState;
use crate::indexing::lexical::Retriever;
use crate::indexing::types::{FileManifest, FileManifestEntry};
use crate::mcp::IndexCache;
use crate::types::ContentType;

const CODE: &[ContentType] = &[ContentType::Code];
const LOCAL: &str = "/tmp/csp-test-grammars-repo";

/// Builds an index whose `a.ts` was line-chunked for a missing `fakelang`
/// grammar, and reports that grammar as loadable once `grammar_loads` is set.
struct GrammarSeam {
    grammar_loads: Cell<bool>,
    builds: Cell<usize>,
}

impl LoadOrBuild for GrammarSeam {
    fn load_or_build(
        &self,
        _source: &str,
        _content: &[ContentType],
        _git_ref: Option<&str>,
    ) -> Result<CspIndex, String> {
        self.builds.set(self.builds.get() + 1);
        let entry = FileManifestEntry {
            hash: "h".to_string(),
            start: 0,
            count: 0,
            missing_grammar: Some("fakelang".to_string()),
            chars: None,
        };
        let files: FileManifest = [("a.ts".to_string(), entry)].into_iter().collect();
        Ok(CspIndex::new(CspIndexState {
            model: make_stub_model(4),
            sparse_index: Retriever::Bm25.empty_index(),
            sparse_model_id: None,
            semantic_index: SelectableBasicBackend::from_vectors(vec![]).unwrap(),
            chunks: vec![],
            model_path: "test".to_string(),
            root: None,
            content: CODE.to_vec(),
            files,
            graph: Default::default(),
        }))
    }

    fn fingerprint(&self, _source: &str, _content: &[ContentType]) -> Option<String> {
        Some("fp".to_string())
    }

    fn grammar_available(&self, language: &str) -> bool {
        self.grammar_loads.get() && language == "fakelang"
    }
}

#[test]
fn entry_is_rebuilt_once_a_missing_grammar_loads() {
    let mut cache = IndexCache::with_seam(GrammarSeam {
        grammar_loads: Cell::new(false),
        builds: Cell::new(0),
    });
    let expire = |cache: &mut IndexCache<GrammarSeam>| {
        let key = cache.compute_key(LOCAL, None, CODE);
        cache.tasks.get_mut(&key).unwrap().revalidate_after = Instant::now();
    };

    cache.get(LOCAL, None, CODE).unwrap();
    expire(&mut cache);
    cache.get(LOCAL, None, CODE).unwrap();
    assert_eq!(cache.seam.builds.get(), 1, "grammar still missing: reused");

    cache.seam.grammar_loads.set(true);
    expire(&mut cache);
    cache.get(LOCAL, None, CODE).unwrap();
    assert_eq!(cache.seam.builds.get(), 2, "grammar loads: rebuilt");
}
