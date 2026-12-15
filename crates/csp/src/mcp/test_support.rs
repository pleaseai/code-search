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
