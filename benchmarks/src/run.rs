//! Quality run: index every pinned repo, score every annotated query, and
//! aggregate NDCG@10 overall, per language and per query category.
//!
//! Port of semble `benchmarks/run_benchmark.py` (MinishLab/semble@22a6c4c),
//! quality half only: latency is not measured (it would make two runs differ),
//! so a results file is byte-identical across runs of the same build.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Instant;

use anyhow::{bail, Context, Result};
use csp::chunking::core::{is_supported_language, language_for};
use csp::indexing::dense::{load_model, Model, DEFAULT_MODEL_NAME};
use csp::indexing::file_walker::walk_files;
use csp::indexing::files::{detect_language, get_extensions};
use csp::indexing::index::{LoadOptions, DEFAULT_CONTENT};
use csp::indexing::lexical::{load_retriever, BM25};
use csp::indexing::shimmer::SPARSE_MODEL_ENV;
use serde::{Deserialize, Serialize};

use crate::data::{RepoSpec, Task};
use crate::metrics::{ndcg_at_k, target_rank};
use crate::sync::{MODEL_REVISION, SPARSE};
use crate::variant::{Searcher, Variant};

/// Upstream `_DIRECT_TOP_K`: results requested per query.
const TOP_K: usize = 10;

/// Upstream revision the annotations and `repos.json` were vendored from.
pub const ANNOTATIONS_SOURCE: &str = "MinishLab/semble@22a6c4c6ec1a35ada3ac9dac7682df26f302576c";

/// Per-repo result (upstream `RepoResult`, without the latency fields).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RepoResult {
    pub repo: String,
    pub language: String,
    pub chunks: usize,
    pub queries: usize,
    pub tokens: usize,
    pub ndcg5: f64,
    pub ndcg10: f64,
    pub by_category: BTreeMap<String, f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Summary {
    pub ndcg10: f64,
    pub ndcg5: f64,
    pub tokens: f64,
    pub by_category: BTreeMap<String, f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LanguageSummary {
    pub repos: usize,
    pub ndcg10: f64,
    pub ndcg5: f64,
    pub tokens: f64,
}

/// The results file (shape follows upstream `_save_results`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Report {
    pub tool: String,
    pub variant: String,
    pub model: String,
    pub model_revision: String,
    /// Sparse retriever the index scored with: `bm25`, or the pinned Shimmer
    /// model as `name@revision`. Absent in results recorded before #142 (BM25).
    /// Not part of [`check_comparable`]: comparing retrievers is the point.
    #[serde(default)]
    pub retriever: String,
    pub annotations: String,
    pub repo_count: usize,
    pub query_count: usize,
    pub summary: Summary,
    pub by_language: BTreeMap<String, LanguageSummary>,
    pub repos: Vec<RepoResult>,
}

fn mean(values: impl IntoIterator<Item = f64>) -> f64 {
    let (sum, n) = values
        .into_iter()
        .fold((0.0, 0usize), |(s, n), v| (s + v, n + 1));
    if n == 0 {
        0.0
    } else {
        sum / n as f64
    }
}

/// Upstream rounds aggregate scores to 4 decimals.
fn round4(v: f64) -> f64 {
    (v * 10_000.0).round() / 10_000.0
}

/// Score one repo's tasks (upstream `evaluate`, single latency-free pass).
pub fn evaluate(
    searcher: &dyn Searcher,
    tasks: &[Task],
    verbose: bool,
) -> (f64, f64, usize, BTreeMap<String, f64>) {
    let mut ndcg5_sum = 0.0;
    let mut ndcg10_sum = 0.0;
    let mut tokens = 0usize;
    let mut per_category: BTreeMap<String, Vec<f64>> = BTreeMap::new();

    for task in tasks {
        let results = searcher.search(&task.query, TOP_K);
        // Upstream: `len(r.chunk.content) // 4` (Python `len` counts code points).
        tokens += results
            .iter()
            .map(|r| r.chunk.content.chars().count() / 4)
            .sum::<usize>();

        let ranks: Vec<usize> = task
            .all_relevant()
            .filter_map(|t| target_rank(&results, t))
            .collect();
        let n_relevant = task.n_relevant();
        let q5 = ndcg_at_k(&ranks, n_relevant, 5);
        let q10 = ndcg_at_k(&ranks, n_relevant, TOP_K);
        ndcg5_sum += q5;
        ndcg10_sum += q10;
        per_category
            .entry(task.category.clone())
            .or_default()
            .push(q10);

        if verbose {
            let targets: Vec<String> = task
                .all_relevant()
                .map(|t| match t.span() {
                    Some((s, e)) => format!("{}:{s}-{e}", t.path),
                    None => t.path.clone(),
                })
                .collect();
            let top: Vec<&str> = results
                .iter()
                .take(5)
                .map(|r| r.chunk.file_path.as_str())
                .collect();
            eprintln!(
                "  [{:<12}] ndcg@10={q10:.3}  ranks={ranks:?}  n_rel={n_relevant}  q={:?}",
                task.category, task.query
            );
            eprintln!("               targets: {}", targets.join(", "));
            eprintln!("               top-5:   {top:?}");
        }
    }

    let total = tasks.len().max(1) as f64;
    let by_category = per_category
        .into_iter()
        .map(|(cat, vals)| (cat, mean(vals)))
        .collect();
    (
        ndcg5_sum / total,
        ndcg10_sum / total,
        tokens / tasks.len().max(1),
        by_category,
    )
}

/// Load the pinned model and refuse to continue on csp's silent stub fallback,
/// which would produce meaningless (but deterministic-looking) scores.
pub fn load_pinned_model(model_dir: &Path) -> Result<LoadOptions> {
    let path = model_dir.to_string_lossy().into_owned();
    let (model, _) = load_model(Some(&path));
    if !matches!(model, Model::Static { .. }) {
        bail!(
            "could not load the pinned model from {path}; refusing to score with the stub embedder"
        );
    }
    Ok(LoadOptions {
        model_path: Some(path),
        content: None,
    })
}

/// Point csp's sparse retriever at the pinned Shimmer directory and refuse to
/// continue on csp's silent BM25 fallback, which would score a different
/// retriever than the one being measured. Call before any thread starts.
pub fn load_pinned_sparse_model(model_dir: &Path) -> Result<()> {
    std::env::set_var(SPARSE_MODEL_ENV, model_dir);
    if load_retriever().kind() == BM25 {
        bail!(
            "could not load the pinned sparse model from {}; refusing to score with the BM25 fallback",
            model_dir.display()
        );
    }
    Ok(())
}

/// Resolve every tree-sitter grammar the repo needs before indexing. A grammar
/// that fails to download makes csp fall back to line chunking, which would
/// change scores between runs; fail loudly instead.
fn ensure_grammars(dir: &Path) -> Result<()> {
    let extensions = get_extensions(DEFAULT_CONTENT, None);
    let ext_refs: Vec<&str> = extensions.iter().map(String::as_str).collect();
    let languages: BTreeSet<&str> = walk_files(dir, &ext_refs, &[])
        .iter()
        .filter_map(|p| detect_language(&p.to_string_lossy()))
        .filter(|lang| is_supported_language(lang))
        .collect();
    let missing: Vec<&str> = languages
        .into_iter()
        .filter(|lang| language_for(lang).is_none())
        .collect();
    if !missing.is_empty() {
        bail!(
            "tree-sitter grammar(s) unavailable for {}: {}",
            dir.display(),
            missing.join(", ")
        );
    }
    Ok(())
}

/// Run the benchmark over `groups` (repo → tasks) with one variant.
pub fn run(
    variant: &dyn Variant,
    groups: &BTreeMap<String, Vec<Task>>,
    specs: &BTreeMap<String, RepoSpec>,
    root: &Path,
    options: &LoadOptions,
    verbose: bool,
) -> Result<Report> {
    eprintln!(
        "{:<14} {:<11} {:>6} {:>7} {:>8} {:>8} {:>8}",
        "Repo", "Language", "Chunks", "Tokens", "index", "NDCG@5", "NDCG@10"
    );
    let mut repos = Vec::new();
    let mut retrievers = BTreeSet::new();
    for (name, tasks) in groups {
        let spec = &specs[name];
        let dir = spec.benchmark_dir(root);
        ensure_grammars(&dir)?;
        let started = Instant::now();
        let searcher = variant
            .build(&dir, options)
            .with_context(|| format!("indexing {name} at {}", dir.display()))?;
        let index_ms = started.elapsed().as_secs_f64() * 1000.0;
        retrievers.insert(searcher.retriever());
        if verbose {
            eprintln!("\n--- {name} ---");
        }
        let (ndcg5, ndcg10, tokens, by_category) = evaluate(searcher.as_ref(), tasks, verbose);
        eprintln!(
            "{name:<14} {:<11} {:>6} {tokens:>7} {index_ms:>6.0}ms {ndcg5:>8.3} {ndcg10:>8.3}",
            spec.language,
            searcher.chunk_count()
        );
        repos.push(RepoResult {
            repo: name.clone(),
            language: spec.language.clone(),
            chunks: searcher.chunk_count(),
            queries: tasks.len(),
            tokens,
            ndcg5,
            ndcg10,
            by_category,
        });
    }
    let mut report = aggregate(variant.name(), repos);
    report.retriever = match retrievers.into_iter().collect::<Vec<_>>().as_slice() {
        [kind] if *kind == BM25 => BM25.to_string(),
        [_] => SPARSE.label(),
        kinds => bail!("repos were indexed with different sparse retrievers: {kinds:?}"),
    };
    Ok(report)
}

/// Upstream `_save_results` aggregation: the overall score and each language's
/// score are means over *repos* (each repo's mean over its queries); a
/// category's score is the mean, over repos that have it, of that repo's
/// per-category mean.
pub fn aggregate(variant: &str, repos: Vec<RepoResult>) -> Report {
    let mut by_language: BTreeMap<String, Vec<&RepoResult>> = BTreeMap::new();
    let mut by_category: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for r in &repos {
        by_language.entry(r.language.clone()).or_default().push(r);
        for (cat, v) in &r.by_category {
            by_category.entry(cat.clone()).or_default().push(*v);
        }
    }
    let by_language = by_language
        .into_iter()
        .map(|(lang, rs)| {
            let summary = LanguageSummary {
                repos: rs.len(),
                ndcg10: round4(mean(rs.iter().map(|r| r.ndcg10))),
                ndcg5: round4(mean(rs.iter().map(|r| r.ndcg5))),
                tokens: mean(rs.iter().map(|r| r.tokens as f64)).round(),
            };
            (lang, summary)
        })
        .collect();
    let summary = Summary {
        ndcg10: round4(mean(repos.iter().map(|r| r.ndcg10))),
        ndcg5: round4(mean(repos.iter().map(|r| r.ndcg5))),
        tokens: mean(repos.iter().map(|r| r.tokens as f64)).round(),
        by_category: by_category
            .into_iter()
            .map(|(cat, vals)| (cat, round4(mean(vals))))
            .collect(),
    };
    Report {
        tool: "csp".to_string(),
        variant: variant.to_string(),
        model: DEFAULT_MODEL_NAME.to_string(),
        model_revision: MODEL_REVISION.to_string(),
        retriever: String::new(),
        annotations: ANNOTATIONS_SOURCE.to_string(),
        repo_count: repos.len(),
        query_count: repos.iter().map(|r| r.queries).sum(),
        summary,
        by_language,
        repos,
    }
}

/// Print the per-language and per-category summary (upstream `_print_summary`).
pub fn print_summary(report: &Report) {
    eprintln!();
    eprintln!(
        "csp-bench: variant={}  repos={}  queries={}",
        report.variant, report.repo_count, report.query_count
    );
    eprintln!("NDCG@10 (mean over repos): {:.4}", report.summary.ndcg10);
    eprintln!("NDCG@5  (mean over repos): {:.4}", report.summary.ndcg5);
    eprintln!();
    eprintln!("By language");
    for (lang, s) in &report.by_language {
        eprintln!(
            "  {lang:<11} repos={}  ndcg@10={:.4}  ndcg@5={:.4}  tokens={:.0}",
            s.repos, s.ndcg10, s.ndcg5, s.tokens
        );
    }
    eprintln!();
    eprintln!("By category (NDCG@10, mean over repos)");
    for (cat, v) in &report.summary.by_category {
        eprintln!("  {cat:<13} {v:.4}");
    }
}

/// Refuse to compare reports that did not score the same thing: the same
/// repos with the same number of queries each, the same annotations, and the
/// same model. A filtered run would otherwise pass a full-corpus gate.
pub fn check_comparable(base: &Report, candidate: &Report) -> Result<()> {
    let coverage = |r: &Report| -> Vec<(String, usize)> {
        let mut repos: Vec<(String, usize)> = r
            .repos
            .iter()
            .map(|x| (x.repo.clone(), x.queries))
            .collect();
        repos.sort();
        repos
    };
    let mut problems = Vec::new();
    let (a, b) = (coverage(base), coverage(candidate));
    if a != b {
        let only = |x: &[(String, usize)], y: &[(String, usize)]| -> Vec<String> {
            x.iter()
                .filter(|e| !y.contains(e))
                .map(|(r, q)| format!("{r} ({q} queries)"))
                .collect()
        };
        problems.push(format!(
            "repos differ — only in base: [{}]; only in candidate: [{}]",
            only(&a, &b).join(", "),
            only(&b, &a).join(", ")
        ));
    }
    if base.annotations != candidate.annotations {
        problems.push(format!(
            "annotations differ: {} vs {}",
            base.annotations, candidate.annotations
        ));
    }
    if (&base.model, &base.model_revision) != (&candidate.model, &candidate.model_revision) {
        problems.push(format!(
            "models differ: {}@{} vs {}@{}",
            base.model, base.model_revision, candidate.model, candidate.model_revision
        ));
    }
    if !problems.is_empty() {
        bail!("reports are not comparable:\n  {}", problems.join("\n  "));
    }
    Ok(())
}

/// Overall NDCG@10 at full precision (the summary field is rounded for
/// display, which could hide a small loss). Summed in repo-name order so the
/// result does not depend on how the report lists its repos.
fn exact_ndcg10(report: &Report) -> f64 {
    let mut repos: Vec<&RepoResult> = report.repos.iter().collect();
    repos.sort_by(|a, b| a.repo.cmp(&b.repo));
    mean(repos.iter().map(|r| r.ndcg10))
}

/// Print the per-language and per-category deltas between two reports.
/// Returns `true` when the candidate's unrounded overall NDCG@10 is lower.
pub fn print_comparison(base: &Report, candidate: &Report) -> bool {
    let row = |label: &str, a: Option<f64>, b: Option<f64>| {
        let fmt = |v: Option<f64>| v.map_or_else(|| "     -".to_string(), |v| format!("{v:.4}"));
        let delta = match (a, b) {
            (Some(a), Some(b)) => format!("{:+.4}", b - a),
            _ => "-".to_string(),
        };
        println!("  {label:<13} {:>8} {:>8} {delta:>8}", fmt(a), fmt(b));
    };
    println!("NDCG@10: {} -> {}", base.variant, candidate.variant);
    println!("  {:<13} {:>8} {:>8} {:>8}", "", "base", "cand", "delta");
    row(
        "overall",
        Some(base.summary.ndcg10),
        Some(candidate.summary.ndcg10),
    );
    let (exact_base, exact_cand) = (exact_ndcg10(base), exact_ndcg10(candidate));
    println!(
        "  {:<13} {exact_base:>8.6} {exact_cand:>8.6} {:>+8.6}",
        "unrounded",
        exact_cand - exact_base
    );
    println!("By category");
    let cats: BTreeSet<&String> = base
        .summary
        .by_category
        .keys()
        .chain(candidate.summary.by_category.keys())
        .collect();
    for cat in cats {
        row(
            cat,
            base.summary.by_category.get(cat).copied(),
            candidate.summary.by_category.get(cat).copied(),
        );
    }
    println!("By language");
    let langs: BTreeSet<&String> = base
        .by_language
        .keys()
        .chain(candidate.by_language.keys())
        .collect();
    for lang in langs {
        row(
            lang,
            base.by_language.get(lang).map(|s| s.ndcg10),
            candidate.by_language.get(lang).map(|s| s.ndcg10),
        );
    }
    exact_cand < exact_base
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(name: &str, lang: &str, ndcg10: f64, cats: &[(&str, f64)]) -> RepoResult {
        RepoResult {
            repo: name.into(),
            language: lang.into(),
            chunks: 1,
            queries: 2,
            tokens: 10,
            ndcg5: ndcg10,
            ndcg10,
            by_category: cats.iter().map(|(c, v)| (c.to_string(), *v)).collect(),
        }
    }

    #[test]
    fn aggregates_as_means_over_repos() {
        let report = aggregate(
            "default",
            vec![
                repo("a", "go", 1.0, &[("symbol", 1.0)]),
                repo("b", "go", 0.5, &[("symbol", 0.5), ("semantic", 0.5)]),
                repo("c", "rust", 0.0, &[("semantic", 0.0)]),
            ],
        );
        assert_eq!(report.summary.ndcg10, 0.5);
        assert_eq!(report.by_language["go"].ndcg10, 0.75);
        assert_eq!(report.by_language["go"].repos, 2);
        assert_eq!(report.summary.by_category["symbol"], 0.75);
        assert_eq!(report.summary.by_category["semantic"], 0.25);
        assert_eq!(report.query_count, 6);
    }

    #[test]
    fn comparison_flags_overall_regressions() {
        let base = aggregate("base", vec![repo("a", "go", 0.8, &[])]);
        let worse = aggregate("cand", vec![repo("a", "go", 0.7, &[])]);
        assert!(print_comparison(&base, &worse));
        assert!(!print_comparison(&worse, &base));
        assert!(!print_comparison(&base, &base));
    }

    #[test]
    fn comparison_uses_unrounded_scores() {
        let base = aggregate("base", vec![repo("a", "go", 0.800_04, &[])]);
        let worse = aggregate("cand", vec![repo("a", "go", 0.800_01, &[])]);
        assert_eq!(base.summary.ndcg10, worse.summary.ndcg10);
        assert!(print_comparison(&base, &worse));
    }

    #[test]
    fn rejects_reports_over_different_corpora() {
        let full = aggregate(
            "base",
            vec![repo("a", "go", 0.5, &[]), repo("b", "go", 0.5, &[])],
        );
        let partial = aggregate("cand", vec![repo("a", "go", 1.0, &[])]);
        assert!(check_comparable(&full, &full).is_ok());
        assert!(check_comparable(&full, &partial).is_err());
        let mut other_model = full.clone();
        other_model.model_revision = "other".into();
        assert!(check_comparable(&full, &other_model).is_err());
        let mut other_annotations = full.clone();
        other_annotations.annotations = "other".into();
        assert!(check_comparable(&full, &other_annotations).is_err());
    }
}
