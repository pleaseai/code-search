//! Ranking variants: the seam for scoring alternative pipelines on the same
//! csp build and the same pinned corpus.
//!
//! A variant owns both halves of retrieval for one repo: it builds whatever
//! index it needs from the checkout ([`Variant::build`]) and answers queries
//! from it ([`Searcher::search`]). The built-ins below differ only in the
//! `SearchOptions` knobs csp already exposes (`alpha`, `rerank`), mirroring
//! semble's `baselines/ablations.py` modes, plus `bm25`, which swaps the
//! Shimmer sparse leg for csp's offline BM25 fallback (#142), and `regex-defs`,
//! which drops the extracted definitions so the definition boosts use the
//! upstream keyword pattern for every chunk (#131). A variant with
//! its own retriever implements [`Variant`] and registers in [`resolve`];
//! nothing else in the harness changes.

use std::path::Path;

use std::collections::BTreeMap;

use anyhow::{bail, Result};
use csp::graph::LanguageGraphStats;
use csp::indexing::index::{CspIndex, LoadOptions, QueryOptions};
use csp::indexing::lexical::Retriever;
use csp::ranking::graph::{Follow, GraphRanking, SeedExpansion};
use csp::search::{search, SearchOptions, SearchResult};

/// A ranking pipeline under evaluation.
pub trait Variant {
    /// Stable name, recorded in the results file.
    fn name(&self) -> &str;
    /// One-line description for `csp-bench variants`.
    fn description(&self) -> String;
    /// Index the checkout at `dir`.
    fn build(&self, dir: &Path, options: &LoadOptions) -> Result<Box<dyn Searcher>>;
    /// Whether indexing loads the Shimmer model (`run` then requires the pinned one).
    fn uses_shimmer(&self) -> bool;
}

/// An index built by a [`Variant`] for one repo.
pub trait Searcher {
    /// Number of indexed chunks (reported per repo).
    fn chunk_count(&self) -> usize;
    /// Sparse retriever kind the index was built with (`shimmer` or `bm25`).
    fn retriever(&self) -> &'static str;
    /// Top-`top_k` results for `query`, best first.
    fn search(&self, query: &str, top_k: usize) -> Vec<SearchResult>;
    /// Bytes the index takes on disk once saved (reported, never recorded in
    /// the results file).
    fn index_bytes(&self) -> Result<u64>;
    /// Call-graph extraction and resolution counts per language (reported,
    /// never recorded in the results file).
    fn graph_stats(&self) -> BTreeMap<String, LanguageGraphStats> {
        BTreeMap::new()
    }
}

/// The shipped csp pipeline with optional overrides of its existing knobs.
/// `alpha = None, rerank = true` is exactly what `CspIndex::search` runs.
pub struct CspVariant {
    name: String,
    alpha: Option<f64>,
    rerank: bool,
    /// Index with the BM25 fallback instead of the Shimmer default.
    bm25: bool,
    /// Drop the extracted definitions after indexing, so every chunk falls
    /// back to the keyword pattern: the ranking before #131.
    regex_defs: bool,
    /// Pass the call graph to search (#132); `false` is the ranking before it.
    graph: bool,
    /// Which graph signals run when `graph` is on.
    graph_ranking: GraphRanking,
}

impl Variant for CspVariant {
    fn name(&self) -> &str {
        &self.name
    }

    fn uses_shimmer(&self) -> bool {
        !self.bm25
    }

    fn description(&self) -> String {
        let alpha = match self.alpha {
            None => "auto (0.3 symbol / 0.5 NL)".to_string(),
            Some(a) => format!("{a} (fixed)"),
        };
        let graph = if !self.graph {
            "off".to_string()
        } else {
            match &self.graph_ranking.expansion {
                None => "covering tests only".to_string(),
                Some(e) => format!(
                    "expansion seeds {} share {} miss {} follow {:?} min confidence {}",
                    e.seeds, e.share, e.miss_factor, e.follow, e.min_confidence
                ),
            }
        };
        format!(
            "csp hybrid search, sparse = {}, alpha = {alpha}, rerank = {}, definitions = {}, graph = {graph}",
            if self.bm25 {
                "BM25 fallback"
            } else {
                "Shimmer"
            },
            if self.rerank { "on" } else { "off" },
            if self.regex_defs {
                "keyword pattern"
            } else {
                "extracted"
            }
        )
    }

    fn build(&self, dir: &Path, options: &LoadOptions) -> Result<Box<dyn Searcher>> {
        let built = if self.bm25 {
            CspIndex::from_path_with_retriever(dir, options, None, Retriever::Bm25)
        } else {
            CspIndex::from_path(dir, options)
        };
        let mut index = built.map_err(anyhow::Error::msg)?;
        if self.regex_defs {
            for chunk in &mut index.chunks {
                chunk.definitions = None;
            }
        }
        Ok(Box::new(CspSearcher {
            index,
            alpha: self.alpha,
            rerank: self.rerank,
            graph: self.graph,
            graph_ranking: self.graph_ranking.clone(),
        }))
    }
}

struct CspSearcher {
    index: CspIndex,
    alpha: Option<f64>,
    rerank: bool,
    graph: bool,
    graph_ranking: GraphRanking,
}

impl Searcher for CspSearcher {
    fn chunk_count(&self) -> usize {
        self.index.chunks.len()
    }

    fn retriever(&self) -> &'static str {
        self.index.sparse_index.kind()
    }

    fn graph_stats(&self) -> BTreeMap<String, LanguageGraphStats> {
        self.index.call_graph.stats.clone()
    }

    fn index_bytes(&self) -> Result<u64> {
        let dir = tempfile::tempdir()?;
        self.index
            .save(dir.path(), None)
            .map_err(anyhow::Error::msg)?;
        let mut total = 0;
        for entry in std::fs::read_dir(dir.path())? {
            total += entry?.metadata()?.len();
        }
        Ok(total)
    }

    fn search(&self, query: &str, top_k: usize) -> Vec<SearchResult> {
        if self.alpha.is_none()
            && self.rerank
            && self.graph
            && self.graph_ranking == GraphRanking::default()
        {
            // The default goes through the public entry point, so the baseline
            // measures exactly what users get.
            return self.index.search(
                query,
                &QueryOptions {
                    top_k: Some(top_k),
                    ..Default::default()
                },
            );
        }
        if query.trim().is_empty() || self.index.chunks.is_empty() {
            return Vec::new();
        }
        let idx = &self.index;
        search(
            query,
            &idx.model,
            &idx.semantic_index,
            &idx.sparse_index,
            &idx.chunks,
            top_k,
            &SearchOptions {
                alpha: self.alpha,
                selector: None,
                rerank: Some(self.rerank),
                graph: self.graph.then(|| std::sync::Arc::clone(&idx.call_graph)),
                graph_ranking: self.graph_ranking.clone(),
            },
        )
    }
}

fn csp_variant(name: &str, alpha: Option<f64>, rerank: bool) -> Box<dyn Variant> {
    Box::new(CspVariant {
        name: name.to_string(),
        alpha,
        rerank,
        bm25: false,
        regex_defs: false,
        graph: true,
        graph_ranking: GraphRanking::default(),
    })
}

/// The default pipeline with the given graph signals.
fn graph_variant(name: &str, graph: bool, graph_ranking: GraphRanking) -> Box<dyn Variant> {
    Box::new(CspVariant {
        name: name.to_string(),
        alpha: None,
        rerank: true,
        bm25: false,
        regex_defs: false,
        graph,
        graph_ranking,
    })
}

/// Named built-in variants, in `csp-bench variants` order. Names follow
/// semble's ablation modes (`semble-auto`, `semble-sparse`, ...).
pub fn builtin() -> Vec<Box<dyn Variant>> {
    vec![
        csp_variant("default", None, true),
        csp_variant("sparse", Some(0.0), true),
        csp_variant("semantic", Some(1.0), true),
        csp_variant("balanced", Some(0.5), true),
        csp_variant("unranked", None, false),
        Box::new(CspVariant {
            name: "bm25".to_string(),
            alpha: None,
            rerank: true,
            bm25: true,
            regex_defs: false,
            graph: true,
            graph_ranking: GraphRanking::default(),
        }),
        Box::new(CspVariant {
            name: "regex-defs".to_string(),
            alpha: None,
            rerank: true,
            bm25: false,
            regex_defs: true,
            graph: true,
            graph_ranking: GraphRanking::default(),
        }),
        graph_variant("no-expansion", true, GraphRanking { expansion: None }),
        graph_variant("no-graph", false, GraphRanking::default()),
    ]
}

/// Resolve a variant by name. Besides the built-ins, `alpha=<x>` fixes the
/// semantic weight to any `x` in `[0, 1]` with reranking on.
pub fn resolve(name: &str) -> Result<Box<dyn Variant>> {
    if let Some(v) = builtin().into_iter().find(|v| v.name() == name) {
        return Ok(v);
    }
    if let Some(raw) = name.strip_prefix("alpha=") {
        let alpha: f64 = raw
            .parse()
            .map_err(|_| anyhow::anyhow!("invalid alpha in variant {name:?}"))?;
        if !(0.0..=1.0).contains(&alpha) {
            bail!("alpha must be within [0, 1], got {alpha}");
        }
        return Ok(csp_variant(name, Some(alpha), true));
    }
    if let Some(raw) = name.strip_prefix("expand=") {
        let expansion = Some(parse_expansion(name, raw)?);
        return Ok(graph_variant(name, true, GraphRanking { expansion }));
    }
    let known: Vec<String> = builtin().iter().map(|v| v.name().to_string()).collect();
    bail!(
        "unknown variant {name:?}; expected one of {}, alpha=<0..1> or expand=<seeds>,<share>,<miss>,<callees|callers|both>,<min confidence>",
        known.join(", ")
    )
}

/// `expand=<seeds>,<share>,<miss>,<callees|callers|both>,<min confidence>`,
/// for tuning seed expansion.
fn parse_expansion(name: &str, raw: &str) -> Result<SeedExpansion> {
    let parts: Vec<&str> = raw.split(',').collect();
    let [seeds, share, miss, follow, min_confidence] = parts.as_slice() else {
        bail!("variant {name:?} needs expand=<seeds>,<share>,<miss>,<follow>,<min confidence>");
    };
    let invalid = || anyhow::anyhow!("invalid seed expansion in variant {name:?}");
    let params = SeedExpansion {
        seeds: seeds.parse().map_err(|_| invalid())?,
        share: share.parse().map_err(|_| invalid())?,
        miss_factor: miss.parse().map_err(|_| invalid())?,
        follow: match *follow {
            "callees" => Follow::Callees,
            "callers" => Follow::Callers,
            "both" => Follow::Both,
            _ => return Err(invalid()),
        },
        min_confidence: min_confidence.parse().map_err(|_| invalid())?,
    };
    let unit = 0.0..=1.0;
    let valid = params.seeds > 0
        && params.share > 0.0
        && params.share < 1.0
        && unit.contains(&params.miss_factor)
        && unit.contains(&params.min_confidence);
    if !valid {
        bail!(
            "variant {name:?} needs seeds >= 1, share in (0, 1), miss and min confidence in [0, 1]"
        );
    }
    Ok(params)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_builtins_and_alpha_overrides() {
        assert_eq!(resolve("default").unwrap().name(), "default");
        assert_eq!(resolve("regex-defs").unwrap().name(), "regex-defs");
        assert_eq!(resolve("alpha=0.7").unwrap().name(), "alpha=0.7");
        assert!(resolve("alpha=1.5").is_err());
        assert!(resolve("alpha=x").is_err());
        assert_eq!(resolve("no-graph").unwrap().name(), "no-graph");
        assert_eq!(resolve("no-expansion").unwrap().name(), "no-expansion");
        assert!(resolve("expand=5,0.5,0.5,both,0.8").is_ok());
        assert!(resolve("expand=5,1.0,0.5,both,0.8").is_err());
        assert!(resolve("expand=5,0.5,0.5,sideways,0.8").is_err());
        assert!(resolve("expand=0,0.5,0.5,callees,0.8").is_err());
        assert!(resolve("nope").is_err());
    }

    #[test]
    fn only_the_bm25_variant_skips_shimmer() {
        assert!(!resolve("bm25").unwrap().uses_shimmer());
        assert!(resolve("default").unwrap().uses_shimmer());
        assert!(resolve("alpha=0.7").unwrap().uses_shimmer());
    }

    #[test]
    fn builtin_names_are_unique() {
        let mut names: Vec<String> = builtin().iter().map(|v| v.name().to_string()).collect();
        let total = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), total);
    }
}
