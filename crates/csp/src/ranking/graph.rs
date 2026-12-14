//! Call-graph ranking signals (csp addition, #132; not in upstream semble).
//!
//! Seed expansion reads the index's resolved [`CallGraph`] and runs inside the
//! rerank pipeline after the query-type boosts: the top results pull in the
//! chunks they call or are called by, each strictly below the seed that
//! reached it. Without a graph, or with expansion turned off in
//! [`GraphRanking`], the ranking is exactly the upstream one.
//!
//! A caller boost (FR-4) was built, tuned and removed by decision after its
//! gain peaked at the edge of the tuned range; its numbers are in ADR-0010.

use std::collections::HashSet;

use indexmap::IndexMap;

use super::boosting::{count_keyword_matches, query_keywords};
use super::Scores;
use crate::graph::{CallGraph, EdgeKind, SymbolId};
use crate::tokens::split_identifier;
use crate::types::Chunk;

/// Which graph signals run, and their constants. `Default` is what
/// `CspIndex::search` ships.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphRanking {
    pub expansion: Option<SeedExpansion>,
}

impl Default for GraphRanking {
    fn default() -> Self {
        Self {
            expansion: Some(SeedExpansion::default()),
        }
    }
}

/// Which edges seed expansion follows from a seed's symbols.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Follow {
    /// The symbols a seed calls.
    Callees,
    /// The non-test symbols calling a seed.
    Callers,
    Both,
}

/// Expand the top fused results along call edges (FR-5). A neighbour
/// inherits `share` of its seed's score when it matches a query keyword, and
/// `share * miss_factor` when it does not; `share < 1` keeps it below the seed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeedExpansion {
    /// How many top results act as seeds.
    pub seeds: usize,
    /// Fraction of the seed's score a matching neighbour inherits, in `(0, 1)`.
    pub share: f64,
    /// Multiplier on `share` for a neighbour matching no query keyword, in `[0, 1]`.
    pub miss_factor: f64,
    pub follow: Follow,
    /// Edges below this confidence are not followed.
    pub min_confidence: f64,
}

impl Default for SeedExpansion {
    fn default() -> Self {
        // Tuned on the benchmark (#132, ADR-0010): following callers passes
        // the gate for shares 0.45–0.58; seeds and miss factor did not move
        // the score within the tuned ranges.
        Self {
            seeds: 5,
            share: 0.52,
            miss_factor: 0.5,
            follow: Follow::Callers,
            min_confidence: 0.8,
        }
    }
}

/// The chunks one edge hop from `seed`, with the symbol reached in each, in
/// symbol then edge order.
fn neighbours(
    graph: &CallGraph,
    seed: usize,
    params: &SeedExpansion,
    chunks: &[Chunk],
) -> Vec<(usize, Option<SymbolId>)> {
    let mut out = Vec::new();
    for &symbol in graph.chunk_symbols(seed) {
        if matches!(params.follow, Follow::Callees | Follow::Both) {
            for edge in graph.callees(symbol) {
                if edge.confidence >= params.min_confidence {
                    if let Some(chunk) = graph.symbol_chunk(edge.callee) {
                        out.push((chunk, Some(edge.callee)));
                    }
                }
            }
        }
        if matches!(params.follow, Follow::Callers | Follow::Both) {
            for edge in graph.callers(symbol) {
                if edge.kind == EdgeKind::Calls && edge.confidence >= params.min_confidence {
                    if let Some(chunk) = graph.caller_chunk(edge, chunks) {
                        out.push((chunk, edge.caller_symbol()));
                    }
                }
            }
        }
    }
    out.retain(|&(chunk, _)| chunk != seed);
    out
}

/// Whether a neighbour's names (the symbol reached and those its chunk
/// holds) share a keyword with the query.
fn matches_query(
    graph: &CallGraph,
    chunk: usize,
    reached: Option<SymbolId>,
    keywords: &HashSet<String>,
) -> bool {
    if keywords.is_empty() {
        return false;
    }
    let mut parts: HashSet<String> = HashSet::new();
    for id in reached
        .into_iter()
        .chain(graph.chunk_symbols(chunk).iter().copied())
    {
        if let Some(symbol) = graph.symbol(id) {
            parts.extend(split_identifier(&symbol.name));
        }
    }
    count_keyword_matches(keywords, &parts) > 0
}

/// Raise the neighbours of the top `params.seeds` candidates to their
/// inherited score (in place). A neighbour keeps its own score when that is
/// higher, and new neighbours join the pool after the existing candidates.
/// Inherited scores come from the seeds' scores before any expansion, so
/// expansion never chains.
pub fn expand_seeds(
    scores: &mut Scores,
    graph: &CallGraph,
    query: &str,
    chunks: &[Chunk],
    params: &SeedExpansion,
) {
    if graph.is_empty() || params.seeds == 0 || params.share <= 0.0 {
        return;
    }
    let share = params.share.min(1.0 - f64::EPSILON);
    let mut ranked: Vec<(usize, f64)> = scores.iter().map(|(&i, &s)| (i, s)).collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    ranked.truncate(params.seeds);

    let keywords = query_keywords(query);
    let mut inherited: IndexMap<usize, f64> = IndexMap::new();
    for (seed, seed_score) in ranked {
        if seed_score <= 0.0 {
            continue;
        }
        for (chunk, reached) in neighbours(graph, seed, params, chunks) {
            let factor = if matches_query(graph, chunk, reached, &keywords) {
                1.0
            } else {
                params.miss_factor.clamp(0.0, 1.0)
            };
            let score = seed_score * share * factor;
            let entry = inherited.entry(chunk).or_insert(0.0);
            *entry = entry.max(score);
        }
    }
    for (chunk, score) in inherited {
        if score <= 0.0 {
            continue;
        }
        let current = scores.get(&chunk).copied();
        if current.is_none_or(|c| c < score) {
            scores.insert(chunk, score);
        }
    }
}

#[cfg(test)]
mod tests;
