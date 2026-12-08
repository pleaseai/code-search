//! Model revalidation for the MCP session cache (#166).
//!
//! A failed model load falls back (the stub embedder for the dense leg, BM25 for
//! the lexical leg) and is retried later (#159). An index built during the
//! outage keeps its fallback legs, and the source fingerprint can't see that,
//! so a cached entry is also compared against the models a build would use now.

use crate::indexing::dense::{load_model, Model, DEFAULT_MODEL_NAME};
use crate::indexing::index::CspIndex;
use crate::indexing::lexical::{load_retriever, Retriever};

use super::LoadOrBuild;

/// The models behind an index's dense and lexical legs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelSignature {
    /// Dense model kind ([`Model::kind`]: `static`, or `stub` for the fallback).
    pub dense: &'static str,
    /// Lexical retriever kind (`shimmer`, or `bm25` for the fallback).
    pub retriever: &'static str,
    /// The Shimmer model id (`None` for BM25).
    pub sparse_model_id: Option<String>,
}

impl ModelSignature {
    /// The signature of a resolved dense model and sparse retriever.
    pub fn new(model: &Model, retriever: &Retriever) -> Self {
        Self {
            dense: model.kind(),
            retriever: retriever.kind(),
            sparse_model_id: retriever.model_id().map(str::to_string),
        }
    }

    /// The models `index` was built with.
    pub fn of(index: &CspIndex) -> Self {
        Self {
            dense: index.model.kind(),
            retriever: index.sparse_index.kind(),
            sparse_model_id: index.sparse_model_id.clone(),
        }
    }

    /// The models a session build would use now: the same lookups
    /// `load_or_build_index` makes with the default model. Both go through the
    /// model caches, so this costs a load attempt only when a failed load is
    /// due for its retry.
    pub fn live() -> Self {
        let (model, _) = load_model(Some(DEFAULT_MODEL_NAME));
        Self::new(&model, &load_retriever())
    }
}

/// Whether `index` was built with other models than `seam` would use now.
pub(super) fn models_changed<S: LoadOrBuild>(seam: &S, index: &CspIndex) -> bool {
    seam.live_models()
        .is_some_and(|live| live != ModelSignature::of(index))
}

#[cfg(test)]
mod tests;
