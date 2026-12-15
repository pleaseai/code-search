//! Hybrid search pipeline. Port of semble `search.py`.
//!
//! semantic + sparse (Shimmer, or the BM25 fallback) → per-list RRF (`k=60`) → alpha-weighted combine → optional
//! rerank. The rerank stage mirrors the upstream `search.search` order:
//! multi-chunk file boost (`boost_multi_chunk_files`), then query-type boost
//! (`apply_query_boost`), then top-k with path penalties + file saturation
//! (`rerank_top_k`, with `penalise_paths = alpha_weight < 1.0`).

use std::collections::HashSet;
use std::sync::Arc;

use crate::graph::{CallGraph, CoveringTest};
use crate::indexing::sparse::selector_to_mask;
use crate::ranking::boosting::{apply_query_boost_traced, boost_multi_chunk_files_traced};
use crate::ranking::penalties::rerank_top_k_traced;
use crate::ranking::signals::{Signal, SignalLog};
use crate::ranking::weighting::resolve_alpha;
use crate::ranking::Scores;
use crate::types::Chunk;

/// Reciprocal Rank Fusion constant.
pub const RRF_K: usize = 60;

/// A 1-indexed inclusive line range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineRange {
    pub start_line: u32,
    pub end_line: u32,
}

/// Output-shaping state of a result (csp addition, #133). The default means
/// "not shaped": what `search` and `find_related` return.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ResultShape {
    /// Ranking signals that changed the score. `None` = not requested;
    /// `Some(vec![])` = requested and no stage fired.
    pub signals: Option<Vec<Signal>>,
    /// The ranges of the hits merged into this result, in line order; empty
    /// when the result is a single unmerged hit.
    pub merged_from: Vec<LineRange>,
    /// The wire output omits `content` (a location-only result).
    pub location_only: bool,
}

/// A scored search hit.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchResult {
    pub chunk: Chunk,
    pub score: f64,
    /// The test reaching this result through the call graph, when one does
    /// (csp addition, #132). Never affects ranking.
    pub covering_test: Option<CoveringTest>,
    /// Output-shaping state (csp addition, #133); default on a fresh result.
    pub shape: ResultShape,
}

impl SearchResult {
    /// An unshaped result.
    pub fn new(chunk: Chunk, score: f64, covering_test: Option<CoveringTest>) -> Self {
        Self {
            chunk,
            score,
            covering_test,
            shape: ResultShape::default(),
        }
    }
}

/// Embedding model (parallels `model2vec.StaticModel`).
pub trait EmbeddingModel {
    fn encode(&self, texts: &[String]) -> Vec<Vec<f32>>;
}

/// Vector backend (parallels `vicinity` cosine backend). `query` returns one
/// result list per query vector — `[(chunk_index, cosine_distance)]` ascending.
pub trait VectorBackend {
    fn query(
        &self,
        vectors: &[Vec<f32>],
        k: usize,
        selector: Option<&[u32]>,
    ) -> Vec<Vec<(usize, f64)>>;
}

/// Sparse backend (parallels upstream `SparseIndex.get_scores`): one score per
/// document for a raw query, which the backend encodes or tokenizes itself.
pub trait SparseBackend {
    fn get_scores(&self, query: &str, weight_mask: Option<&[u8]>) -> Vec<f32>;
}

impl EmbeddingModel for crate::indexing::dense::Model {
    fn encode(&self, texts: &[String]) -> Vec<Vec<f32>> {
        crate::indexing::dense::Model::encode(self, texts)
    }
}

impl VectorBackend for crate::indexing::dense::SelectableBasicBackend {
    fn query(
        &self,
        vectors: &[Vec<f32>],
        k: usize,
        selector: Option<&[u32]>,
    ) -> Vec<Vec<(usize, f64)>> {
        // A backend query error (dimension mismatch, bad selector) is an internal
        // invariant break, but in the hot search path / long-running MCP server we
        // degrade to no semantic hits rather than panicking the whole process.
        match crate::indexing::dense::SelectableBasicBackend::query(self, vectors, k, selector) {
            Ok(results) => results,
            Err(e) => {
                eprintln!("csp: vector backend query failed: {e}");
                Vec::new()
            }
        }
    }
}

impl SparseBackend for crate::indexing::lexical::LexicalIndex {
    fn get_scores(&self, query: &str, weight_mask: Option<&[u8]>) -> Vec<f32> {
        crate::indexing::lexical::LexicalIndex::get_scores(self, query, weight_mask)
    }
}

impl SparseBackend for crate::indexing::sparse_index::SparseIndex {
    fn get_scores(&self, query: &str, weight_mask: Option<&[u8]>) -> Vec<f32> {
        crate::indexing::sparse_index::SparseIndex::get_scores(self, query, weight_mask)
    }
}

impl SparseBackend for crate::indexing::sparse::Bm25Index {
    fn get_scores(&self, query: &str, weight_mask: Option<&[u8]>) -> Vec<f32> {
        let tokens = crate::tokens::tokenize(query);
        crate::indexing::sparse::Bm25Index::get_scores(self, &tokens, weight_mask)
    }
}

/// Convert raw scores to RRF scores `1 / (RRF_K + rank)`; highest raw score →
/// rank 1. Ties break by insertion order (stable sort).
pub fn rrf_scores(scores: &Scores) -> Scores {
    if scores.is_empty() {
        return scores.clone();
    }
    let mut ranked: Vec<(usize, f64)> = scores.iter().map(|(&i, &s)| (i, s)).collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut out = Scores::new();
    for (rank0, (idx, _)) in ranked.into_iter().enumerate() {
        out.insert(idx, 1.0 / (RRF_K as f64 + (rank0 + 1) as f64));
    }
    out
}

/// Indices of the top-k largest entries of `arr`, descending; ties by index.
pub fn sort_top_k(arr: &[f32], top_k: usize) -> Vec<usize> {
    let mut indices: Vec<usize> = (0..arr.len()).collect();
    indices.sort_by(|&a, &b| arr[b].total_cmp(&arr[a]));
    indices.truncate(top_k.min(arr.len()));
    indices
}

/// Semantic search: cosine distance → similarity (`1 - distance`).
pub fn search_semantic(
    query: &str,
    model: &impl EmbeddingModel,
    semantic_index: &impl VectorBackend,
    chunks: &[Chunk],
    top_k: usize,
    selector: Option<&[u32]>,
) -> Vec<(usize, f64)> {
    let query_embedding = model.encode(&[query.to_string()]);
    let batch = semantic_index.query(&query_embedding, top_k, selector);
    let Some(first) = batch.into_iter().next() else {
        return Vec::new();
    };
    first
        .into_iter()
        .filter(|&(index, _)| index < chunks.len())
        .map(|(index, distance)| (index, 1.0 - distance))
        .collect()
}

/// Sparse search: chunks ranked by sparse score, excluding zero/negative scores.
pub fn search_sparse(
    query: &str,
    sparse_index: &impl SparseBackend,
    chunks: &[Chunk],
    top_k: usize,
    selector: Option<&[u32]>,
) -> Vec<(usize, f64)> {
    if query.trim().is_empty() {
        return Vec::new();
    }
    let mask = selector_to_mask(selector, chunks.len());
    let scores = sparse_index.get_scores(query, mask.as_deref());
    let mut results = Vec::new();
    for i in sort_top_k(&scores, top_k) {
        let score = scores[i];
        if score <= 0.0 || i >= chunks.len() {
            continue;
        }
        results.push((i, score as f64));
    }
    results
}

/// Search options.
#[derive(Debug, Clone, Default)]
pub struct SearchOptions {
    /// Semantic weight (`1 - alpha` for the sparse leg); `None` auto-detects by query type.
    pub alpha: Option<f64>,
    /// Chunk-index selector to filter candidates.
    pub selector: Option<Vec<u32>>,
    /// Apply code-tuned reranking. `None` defaults to `true`.
    pub rerank: Option<bool>,
    /// The index's resolved call graph; `None` leaves results without
    /// covering tests (csp addition, #132).
    pub graph: Option<Arc<CallGraph>>,
}

/// Hybrid search: alpha-weighted combination of RRF-normalised semantic and
/// sparse scores, with optional code-tuned reranking.
pub fn search(
    query: &str,
    model: &impl EmbeddingModel,
    semantic_index: &impl VectorBackend,
    sparse_index: &impl SparseBackend,
    chunks: &[Chunk],
    top_k: usize,
    options: &SearchOptions,
) -> Vec<SearchResult> {
    search_impl(
        query,
        model,
        semantic_index,
        sparse_index,
        chunks,
        top_k,
        options,
        false,
    )
    .into_iter()
    .map(|(result, _)| result)
    .collect()
}

/// [`search`] that also reports, per result, the ranking signals that changed
/// its score (pipeline order; empty when no stage touched it). Same code path
/// as `search`, so order and scores are identical.
pub fn search_traced(
    query: &str,
    model: &impl EmbeddingModel,
    semantic_index: &impl VectorBackend,
    sparse_index: &impl SparseBackend,
    chunks: &[Chunk],
    top_k: usize,
    options: &SearchOptions,
) -> Vec<(SearchResult, Vec<Signal>)> {
    search_impl(
        query,
        model,
        semantic_index,
        sparse_index,
        chunks,
        top_k,
        options,
        true,
    )
}

#[allow(clippy::too_many_arguments)]
fn search_impl(
    query: &str,
    model: &impl EmbeddingModel,
    semantic_index: &impl VectorBackend,
    sparse_index: &impl SparseBackend,
    chunks: &[Chunk],
    top_k: usize,
    options: &SearchOptions,
    record_signals: bool,
) -> Vec<(SearchResult, Vec<Signal>)> {
    let mut signal_log = record_signals.then(SignalLog::new);
    let alpha_weight = resolve_alpha(query, options.alpha);
    let rerank = options.rerank.unwrap_or(true);
    let selector = options.selector.as_deref();

    // Over-fetch so the merged pool is large enough after union & re-ranking.
    let candidate_count = top_k * 5;

    let mut semantic_scores = Scores::new();
    for (idx, score) in search_semantic(
        query,
        model,
        semantic_index,
        chunks,
        candidate_count,
        selector,
    ) {
        semantic_scores.insert(idx, score);
    }

    let mut sparse_scores = Scores::new();
    for (idx, score) in search_sparse(query, sparse_index, chunks, candidate_count, selector) {
        if score != 0.0 {
            sparse_scores.insert(idx, score);
        }
    }

    let normalized_semantic = rrf_scores(&semantic_scores);
    let normalized_sparse = rrf_scores(&sparse_scores);

    // Union, then sort by start_line to counteract hash-iteration nondeterminism.
    let mut seen: HashSet<usize> = HashSet::new();
    let mut union: Vec<usize> = Vec::new();
    for &idx in normalized_semantic.keys().chain(normalized_sparse.keys()) {
        if seen.insert(idx) {
            union.push(idx);
        }
    }
    union.sort_by(|&a, &b| chunks[a].start_line.cmp(&chunks[b].start_line));

    let mut combined = Scores::new();
    for &idx in &union {
        let s = normalized_semantic.get(&idx).copied().unwrap_or(0.0);
        let b = normalized_sparse.get(&idx).copied().unwrap_or(0.0);
        combined.insert(idx, alpha_weight * s + (1.0 - alpha_weight) * b);
    }
    // Drop chunks whose fused score is exactly 0.0 before ranking (parity with
    // semble#219's `combined_scores = {... if score}`).
    combined.retain(|_, &mut score| score != 0.0);

    let ranked: Vec<(usize, f64)> = if rerank {
        boost_multi_chunk_files_traced(&mut combined, chunks, signal_log.as_mut());
        let boosted = apply_query_boost_traced(&combined, query, chunks, signal_log.as_mut());
        // Path penalties apply only when the sparse leg contributes (alpha_weight < 1.0).
        rerank_top_k_traced(
            &boosted,
            chunks,
            top_k,
            alpha_weight < 1.0,
            signal_log.as_mut(),
        )
    } else {
        let mut entries: Vec<(usize, f64)> = combined.iter().map(|(&i, &s)| (i, s)).collect();
        entries.sort_by(|a, b| b.1.total_cmp(&a.1));
        entries.truncate(top_k);
        entries
    };

    ranked
        .into_iter()
        .map(|(idx, score)| {
            let result = SearchResult::new(
                chunks[idx].clone(),
                score,
                options
                    .graph
                    .as_ref()
                    .and_then(|graph| graph.covering_test(idx, chunks)),
            );
            let signals = signal_log
                .as_ref()
                .map(|log| log.signals_for(idx))
                .unwrap_or_default();
            (result, signals)
        })
        .collect()
}

#[cfg(test)]
mod signals_tests;
#[cfg(test)]
mod tests;
