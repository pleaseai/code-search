//! The lexical leg of hybrid search: Shimmer by default, BM25 as the offline
//! fallback.
//!
//! Upstream semble #341 replaced BM25 with the Shimmer learned sparse model and
//! fails hard when it can't be downloaded. csp diverges (ADR-0006): when the
//! sparse model can't be loaded it indexes and scores with [`Bm25Index`]
//! instead, the way the dense side falls back to its stub embedder. The
//! retriever an index was built with is recorded in its manifest, so a cache
//! built with one is never served as the other.

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use crate::indexing::shimmer::{
    load_sparse_model, load_sparse_model_with, resolve_sparse_model_name, ShimmerModel,
    SparseVector,
};
use crate::indexing::sparse::Bm25Index;
use crate::indexing::sparse_index::{SparseIndex, SPARSE_INDEX_FILE};
use crate::tokens::tokenize;

/// Retriever kind recorded for a Shimmer index.
pub const SHIMMER: &str = "shimmer";
/// Retriever kind recorded for a BM25 index.
pub const BM25: &str = "bm25";

/// Which lexical retriever builds and scores an index.
#[derive(Clone)]
pub enum Retriever {
    /// Shimmer, with the model name it was loaded from.
    Shimmer {
        model: Arc<ShimmerModel>,
        model_id: String,
    },
    /// BM25 over identifier-aware tokens (the offline fallback).
    Bm25,
}

impl std::fmt::Debug for Retriever {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Retriever::Shimmer { model_id, .. } => write!(f, "Retriever::Shimmer({model_id})"),
            Retriever::Bm25 => write!(f, "Retriever::Bm25"),
        }
    }
}

impl Retriever {
    /// `"shimmer"` or `"bm25"`.
    pub fn kind(&self) -> &'static str {
        match self {
            Retriever::Shimmer { .. } => SHIMMER,
            Retriever::Bm25 => BM25,
        }
    }

    /// The sparse model name, or `None` for BM25.
    pub fn model_id(&self) -> Option<&str> {
        match self {
            Retriever::Shimmer { model_id, .. } => Some(model_id),
            Retriever::Bm25 => None,
        }
    }

    /// Whether `index` can take this retriever's documents: the same kind and,
    /// for Shimmer, the same loaded model (two models' weights can't be mixed).
    pub fn matches(&self, index: &LexicalIndex) -> bool {
        match (self, index) {
            (Retriever::Shimmer { model, .. }, LexicalIndex::Shimmer(index)) => {
                Arc::ptr_eq(model, index.model())
            }
            (Retriever::Bm25, LexicalIndex::Bm25(_)) => true,
            _ => false,
        }
    }

    /// Prepare one document's text for [`LexicalIndex::add_document`]. Pure, so
    /// callers can run it on any thread.
    pub fn encode_document(&self, text: &str) -> LexicalDoc {
        match self {
            Retriever::Shimmer { model, .. } => LexicalDoc::Weights(model.encode_document(text)),
            Retriever::Bm25 => LexicalDoc::Tokens(tokenize(text)),
        }
    }

    /// An empty index for this retriever.
    pub fn empty_index(&self) -> LexicalIndex {
        match self {
            Retriever::Shimmer { model, .. } => {
                LexicalIndex::Shimmer(SparseIndex::new(model.clone()))
            }
            Retriever::Bm25 => LexicalIndex::Bm25(Bm25Index::new()),
        }
    }
}

/// The retriever for the sparse model set by `CSP_SPARSE_MODEL_NAME` (default
/// `minishlab/shimmer`), falling back to BM25 with a warning when it can't be
/// loaded. A failed load is retried after
/// five minutes (`model_cache::RETRY_INTERVAL`); until then
/// lookups return BM25 without warning again.
pub fn load_retriever() -> Retriever {
    load_retriever_with(&resolve_sparse_model_name(), Instant::now, |name| {
        ShimmerModel::from_pretrained(name).map(Arc::new)
    })
}

/// Fallback orchestration over the sparse model cache, with an injectable clock
/// and loader (the seams unit tests use to stay offline and not sleep).
pub(crate) fn load_retriever_with(
    model_id: &str,
    now: impl Fn() -> Instant,
    load: impl FnOnce(&str) -> Result<Arc<ShimmerModel>, String>,
) -> Retriever {
    match load_sparse_model_with(model_id, now, load) {
        Ok(model) => Retriever::Shimmer {
            model,
            model_id: model_id.to_string(),
        },
        Err(e) => {
            if e.fresh {
                eprintln!(
                    "csp: could not load sparse model '{model_id}': {}. \
                     Falling back to BM25 for the lexical leg — set CSP_SPARSE_MODEL_NAME to a \
                     valid Shimmer id/path (and ensure network/HF cache) for learned sparse retrieval.",
                    e.message
                );
            }
            Retriever::Bm25
        }
    }
}

/// The retriever a persisted index was built with, from its manifest's
/// `retriever` / `sparseModelId`. Errors when a Shimmer index's model can't be
/// loaded: its postings can't be scored, and serving it as BM25 would be wrong.
pub fn retriever_for_manifest(kind: &str, model_id: Option<&str>) -> Result<Retriever, String> {
    match (kind, model_id) {
        (BM25, _) => Ok(Retriever::Bm25),
        (SHIMMER, Some(model_id)) => load_sparse_model(model_id)
            .map(|model| Retriever::Shimmer {
                model,
                model_id: model_id.to_string(),
            })
            .map_err(|e| format!("Index was built with sparse model '{model_id}', which could not be loaded: {e}")),
        _ => Err(format!("Unsupported sparse retriever {kind:?}")),
    }
}

fn mixed_retrievers() -> String {
    "Indexes to merge must use the same sparse retriever".into()
}

/// One document prepared by [`Retriever::encode_document`].
#[derive(Debug, Clone)]
pub enum LexicalDoc {
    /// Shimmer document weights.
    Weights(SparseVector),
    /// BM25 tokens.
    Tokens(Vec<String>),
}

/// A lexical index: Shimmer's [`SparseIndex`] or the BM25 fallback.
#[derive(Debug, Clone)]
pub enum LexicalIndex {
    Shimmer(SparseIndex),
    Bm25(Bm25Index),
}

impl LexicalIndex {
    /// `"shimmer"` or `"bm25"`.
    pub fn kind(&self) -> &'static str {
        match self {
            LexicalIndex::Shimmer(_) => SHIMMER,
            LexicalIndex::Bm25(_) => BM25,
        }
    }

    /// Index one prepared document, rejecting a duplicate chunk id or a
    /// document prepared for the other retriever.
    pub fn add_document(&mut self, chunk_id: &str, doc: LexicalDoc) -> Result<(), String> {
        match (self, doc) {
            (LexicalIndex::Shimmer(index), LexicalDoc::Weights(weights)) => {
                index.add_encoded(chunk_id, weights)
            }
            (LexicalIndex::Bm25(index), LexicalDoc::Tokens(tokens)) => {
                index.add_document(chunk_id, &tokens)
            }
            _ => Err(format!(
                "document {chunk_id} was prepared for another retriever"
            )),
        }
    }

    /// Remove a document; no-op when `chunk_id` is not indexed.
    pub fn remove_document(&mut self, chunk_id: &str) {
        match self {
            LexicalIndex::Shimmer(index) => index.remove_document(chunk_id),
            LexicalIndex::Bm25(index) => index.remove_document(chunk_id),
        }
    }

    /// Set the order `get_scores` output is aligned to. Shimmer refuses an
    /// order that does not list every indexed document exactly once.
    pub fn set_doc_order(&mut self, chunk_ids: Vec<String>) -> Result<(), String> {
        match self {
            LexicalIndex::Shimmer(index) => index.set_doc_order(chunk_ids),
            LexicalIndex::Bm25(index) => {
                index.set_doc_order(chunk_ids);
                Ok(())
            }
        }
    }

    /// Combine indexes of one retriever into a single corpus, prefixing every
    /// chunk id with its part's label (see [`SparseIndex::merge`] and
    /// [`Bm25Index::merge`]). Errors on no parts or a mix of retrievers: Shimmer
    /// weights and BM25 term counts can't be scored together.
    pub fn merge(parts: &[(&str, &LexicalIndex)]) -> Result<Self, String> {
        let Some((_, first)) = parts.first() else {
            return Err("No sparse indexes to merge".into());
        };
        match first {
            LexicalIndex::Shimmer(_) => {
                let shimmer = parts
                    .iter()
                    .map(|&(label, part)| match part {
                        LexicalIndex::Shimmer(index) => Some((label, index)),
                        LexicalIndex::Bm25(_) => None,
                    })
                    .collect::<Option<Vec<_>>>()
                    .ok_or_else(mixed_retrievers)?;
                SparseIndex::merge(&shimmer).map(LexicalIndex::Shimmer)
            }
            LexicalIndex::Bm25(_) => {
                let bm25 = parts
                    .iter()
                    .map(|&(label, part)| match part {
                        LexicalIndex::Bm25(index) => Some((label, index)),
                        LexicalIndex::Shimmer(_) => None,
                    })
                    .collect::<Option<Vec<_>>>()
                    .ok_or_else(mixed_retrievers)?;
                Bm25Index::merge(&bm25).map(LexicalIndex::Bm25)
            }
        }
    }

    /// The current document order (aligned with `get_scores` output).
    pub fn doc_order(&self) -> &[String] {
        match self {
            LexicalIndex::Shimmer(index) => index.doc_order(),
            LexicalIndex::Bm25(index) => index.doc_order(),
        }
    }

    /// Number of entries in the document order — the length of `get_scores`.
    pub fn num_docs(&self) -> usize {
        self.doc_order().len()
    }

    /// Score every document against `query`, aligned with the document order.
    pub fn get_scores(&self, query: &str, weight_mask: Option<&[u8]>) -> Vec<f32> {
        match self {
            LexicalIndex::Shimmer(index) => index.get_scores(query, weight_mask),
            LexicalIndex::Bm25(index) => index.get_scores(&tokenize(query), weight_mask),
        }
    }

    /// The file this index persists to inside an index directory.
    pub fn file_name(kind: &str) -> &'static str {
        if kind == SHIMMER {
            SPARSE_INDEX_FILE
        } else {
            "bm25.json"
        }
    }

    /// Persist the index into `dir`, removing the other retriever's file left
    /// there by an earlier save (a cache leaf that switched retrievers).
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        let stale = match self {
            LexicalIndex::Shimmer(index) => index.save(dir).map(|()| BM25),
            LexicalIndex::Bm25(index) => index.save(dir).map(|()| SHIMMER),
        }?;
        match std::fs::remove_file(dir.join(Self::file_name(stale))) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// Load the index `retriever` persisted into `dir`.
    pub fn load(dir: &Path, retriever: &Retriever) -> std::io::Result<Self> {
        match retriever {
            Retriever::Shimmer { model, .. } => {
                SparseIndex::load(dir, model.clone()).map(LexicalIndex::Shimmer)
            }
            Retriever::Bm25 => Bm25Index::load(dir).map(LexicalIndex::Bm25),
        }
    }
}

#[cfg(test)]
mod tests;
