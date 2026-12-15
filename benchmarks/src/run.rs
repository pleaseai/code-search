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
use csp::graph::LanguageGraphStats;
use csp::indexing::dense::DEFAULT_MODEL_NAME;
use csp::indexing::index::LoadOptions;
use csp::indexing::lexical::BM25;
use serde::{Deserialize, Serialize};

use crate::data::{RepoSpec, Task};
use crate::metrics::{ndcg_at_k, recall_at_k, target_rank};
use crate::perquery::QueryRecord;
use crate::strict::ensure_grammars;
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
    /// Gold-file recall@10 (see [`recall_at_k`]). Absent in results recorded
    /// before it existed; the fields below follow the same rule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recall10: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by_category_recall: Option<BTreeMap<String, f64>>,
    pub by_category: BTreeMap<String, f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Summary {
    pub ndcg10: f64,
    pub ndcg5: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recall10: Option<f64>,
    pub tokens: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by_category_recall: Option<BTreeMap<String, f64>>,
    pub by_category: BTreeMap<String, f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LanguageSummary {
    pub repos: usize,
    pub ndcg10: f64,
    pub ndcg5: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recall10: Option<f64>,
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

/// One repo's scores plus the per-query records behind them.
pub struct RepoEval {
    pub ndcg5: f64,
    pub ndcg10: f64,
    pub recall10: f64,
    pub tokens: usize,
    pub by_category: BTreeMap<String, f64>,
    pub by_category_recall: BTreeMap<String, f64>,
    pub queries: Vec<QueryRecord>,
}

/// Score one repo's tasks (upstream `evaluate`, single latency-free pass).
pub fn evaluate(searcher: &dyn Searcher, tasks: &[Task], verbose: bool) -> RepoEval {
    let mut ndcg5_sum = 0.0;
    let mut ndcg10_sum = 0.0;
    let mut recall10_sum = 0.0;
    let mut tokens = 0usize;
    let mut per_category: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut per_category_recall: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut queries = Vec::with_capacity(tasks.len());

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
        let r10 = recall_at_k(&results, task.all_relevant(), TOP_K);
        ndcg5_sum += q5;
        ndcg10_sum += q10;
        recall10_sum += r10;
        per_category
            .entry(task.category.clone())
            .or_default()
            .push(q10);
        per_category_recall
            .entry(task.category.clone())
            .or_default()
            .push(r10);
        queries.push(QueryRecord {
            repo: task.repo.clone(),
            language: task.language.clone(),
            category: task.category.clone(),
            query: task.query.clone(),
            ndcg10: q10,
            recall10: r10,
            ranks: ranks.clone(),
        });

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
                "  [{:<12}] ndcg@10={q10:.3}  recall@10={r10:.3}  ranks={ranks:?}  n_rel={n_relevant}  q={:?}",
                task.category, task.query
            );
            eprintln!("               targets: {}", targets.join(", "));
            eprintln!("               top-5:   {top:?}");
        }
    }

    let total = tasks.len().max(1) as f64;
    let means = |m: BTreeMap<String, Vec<f64>>| -> BTreeMap<String, f64> {
        m.into_iter().map(|(cat, vals)| (cat, mean(vals))).collect()
    };
    RepoEval {
        ndcg5: ndcg5_sum / total,
        ndcg10: ndcg10_sum / total,
        recall10: recall10_sum / total,
        tokens: tokens / tasks.len().max(1),
        by_category: means(per_category),
        by_category_recall: means(per_category_recall),
        queries,
    }
}

/// Run the benchmark over `groups` (repo → tasks) with one variant.
pub fn run(
    variant: &dyn Variant,
    groups: &BTreeMap<String, Vec<Task>>,
    specs: &BTreeMap<String, RepoSpec>,
    root: &Path,
    options: &LoadOptions,
    verbose: bool,
) -> Result<(Report, Vec<QueryRecord>)> {
    eprintln!(
        "{:<14} {:<11} {:>6} {:>7} {:>8} {:>8} {:>8} {:>9}",
        "Repo", "Language", "Chunks", "Tokens", "index", "NDCG@5", "NDCG@10", "Recall@10"
    );
    let mut repos = Vec::new();
    let mut queries = Vec::new();
    let mut retrievers = BTreeSet::new();
    let mut total_index_ms = 0.0;
    let mut total_index_bytes = 0u64;
    let mut graph_stats: BTreeMap<String, LanguageGraphStats> = BTreeMap::new();
    for (name, tasks) in groups {
        let spec = &specs[name];
        let dir = spec.benchmark_dir(root);
        ensure_grammars(&dir)?;
        let started = Instant::now();
        let searcher = variant
            .build(&dir, options)
            .with_context(|| format!("indexing {name} at {}", dir.display()))?;
        let index_ms = started.elapsed().as_secs_f64() * 1000.0;
        total_index_ms += index_ms;
        total_index_bytes += searcher
            .index_bytes()
            .with_context(|| format!("measuring the saved index of {name}"))?;
        retrievers.insert(searcher.retriever());
        for (language, stats) in searcher.graph_stats() {
            add_graph_stats(graph_stats.entry(language).or_default(), &stats);
        }
        if verbose {
            eprintln!("\n--- {name} ---");
        }
        let eval = evaluate(searcher.as_ref(), tasks, verbose);
        eprintln!(
            "{name:<14} {:<11} {:>6} {:>7} {index_ms:>6.0}ms {:>8.3} {:>8.3} {:>9.3}",
            spec.language,
            searcher.chunk_count(),
            eval.tokens,
            eval.ndcg5,
            eval.ndcg10,
            eval.recall10
        );
        repos.push(RepoResult {
            repo: name.clone(),
            language: spec.language.clone(),
            chunks: searcher.chunk_count(),
            queries: tasks.len(),
            tokens: eval.tokens,
            ndcg5: eval.ndcg5,
            ndcg10: eval.ndcg10,
            recall10: Some(eval.recall10),
            by_category_recall: Some(eval.by_category_recall),
            by_category: eval.by_category,
        });
        queries.extend(eval.queries);
    }
    // Index cost (#131): wall-clock and on-disk size vary between machines and
    // runs, so they go to stderr only and never into the results file.
    eprintln!(
        "\nIndex cost: total index time {:.1} s, total saved index size {:.1} MiB",
        total_index_ms / 1000.0,
        total_index_bytes as f64 / (1024.0 * 1024.0)
    );
    print_graph_stats(&graph_stats);
    let mut report = aggregate(variant.name(), repos);
    report.retriever = match retrievers.into_iter().collect::<Vec<_>>().as_slice() {
        [kind] if *kind == BM25 => BM25.to_string(),
        [_] => SPARSE.label(),
        kinds => bail!("repos were indexed with different sparse retrievers: {kinds:?}"),
    };
    Ok((report, queries))
}

fn add_graph_stats(total: &mut LanguageGraphStats, stats: &LanguageGraphStats) {
    total.files += stats.files;
    total.symbols += stats.symbols;
    total.calls += stats.calls;
    total.unresolved_calls += stats.unresolved_calls;
    total.edges += stats.edges;
    total.ambiguous_edges += stats.ambiguous_edges;
    total.imports += stats.imports;
    total.unresolved_imports += stats.unresolved_imports;
}

/// Call-graph counts per language (#132, FR-9), to stderr only like the index
/// cost: edges and the share of them resolved ambiguously.
fn print_graph_stats(stats: &BTreeMap<String, LanguageGraphStats>) {
    if stats.is_empty() {
        return;
    }
    eprintln!(
        "\nCall graph\n  {:<12} {:>7} {:>8} {:>8} {:>10} {:>8} {:>9} {:>8} {:>8}",
        "language",
        "files",
        "symbols",
        "calls",
        "unresolved",
        "edges",
        "ambiguous",
        "imports",
        "unres."
    );
    for (language, s) in stats {
        let share = if s.edges == 0 {
            0.0
        } else {
            100.0 * s.ambiguous_edges as f64 / s.edges as f64
        };
        eprintln!(
            "  {language:<12} {:>7} {:>8} {:>8} {:>10} {:>8} {:>8.1}% {:>8} {:>8}",
            s.files,
            s.symbols,
            s.calls,
            s.unresolved_calls,
            s.edges,
            share,
            s.imports,
            s.unresolved_imports
        );
    }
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
    // Recall is reported only when every repo carries it (a mixed set would
    // average over a different corpus than NDCG does).
    let has_recall = repos.iter().all(|r| r.recall10.is_some());
    let mut by_category_recall: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for r in &repos {
        for (cat, v) in r.by_category_recall.iter().flatten() {
            by_category_recall.entry(cat.clone()).or_default().push(*v);
        }
    }
    let by_language = by_language
        .into_iter()
        .map(|(lang, rs)| {
            let summary = LanguageSummary {
                repos: rs.len(),
                ndcg10: round4(mean(rs.iter().map(|r| r.ndcg10))),
                ndcg5: round4(mean(rs.iter().map(|r| r.ndcg5))),
                recall10: has_recall.then(|| round4(mean(rs.iter().filter_map(|r| r.recall10)))),
                tokens: mean(rs.iter().map(|r| r.tokens as f64)).round(),
            };
            (lang, summary)
        })
        .collect();
    let summary = Summary {
        ndcg10: round4(mean(repos.iter().map(|r| r.ndcg10))),
        ndcg5: round4(mean(repos.iter().map(|r| r.ndcg5))),
        recall10: has_recall.then(|| round4(mean(repos.iter().filter_map(|r| r.recall10)))),
        tokens: mean(repos.iter().map(|r| r.tokens as f64)).round(),
        by_category_recall: has_recall.then(|| {
            by_category_recall
                .into_iter()
                .map(|(cat, vals)| (cat, round4(mean(vals))))
                .collect()
        }),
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
    if let Some(r) = report.summary.recall10 {
        eprintln!("Recall@10 (mean over repos): {r:.4}");
    }
    eprintln!();
    eprintln!("By language");
    for (lang, s) in &report.by_language {
        eprintln!(
            "  {lang:<11} repos={}  ndcg@10={:.4}  ndcg@5={:.4}  recall@10={}  tokens={:.0}",
            s.repos,
            s.ndcg10,
            s.ndcg5,
            s.recall10
                .map_or_else(|| "-".to_string(), |r| format!("{r:.4}")),
            s.tokens
        );
    }
    eprintln!();
    eprintln!("By category (NDCG@10, mean over repos)");
    for (cat, v) in &report.summary.by_category {
        let recall = report
            .summary
            .by_category_recall
            .as_ref()
            .and_then(|m| m.get(cat))
            .map_or_else(|| "-".to_string(), |r| format!("{r:.4}"));
        eprintln!("  {cat:<13} {v:.4}   recall@10 {recall}");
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

/// Overall gold-file recall@10 at full precision, summed in repo-name order.
/// `None` when any repo lacks the field (a report recorded before recall).
fn exact_recall10(report: &Report) -> Option<f64> {
    let mut repos: Vec<&RepoResult> = report.repos.iter().collect();
    repos.sort_by(|a, b| a.repo.cmp(&b.repo));
    let values: Option<Vec<f64>> = repos.iter().map(|r| r.recall10).collect();
    values.map(mean)
}

/// Symbol-category NDCG@10 at full precision: the mean, over the repos that
/// have the category, of each repo's per-category mean, in repo-name order.
/// `None` when no repo has symbol queries.
fn exact_symbol_ndcg10(report: &Report) -> Option<f64> {
    let mut repos: Vec<&RepoResult> = report.repos.iter().collect();
    repos.sort_by(|a, b| a.repo.cmp(&b.repo));
    let values: Vec<f64> = repos
        .iter()
        .filter_map(|r| r.by_category.get(SYMBOL_CATEGORY).copied())
        .collect();
    (!values.is_empty()).then(|| mean(values))
}

const SYMBOL_CATEGORY: &str = "symbol";

/// What `compare --fail-on-regression` fails on.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Regressions {
    /// One line per failed check.
    pub failures: Vec<String>,
    /// Checks that were skipped, and why.
    pub notes: Vec<String>,
}

/// The candidate regresses when its unrounded overall NDCG@10, its unrounded
/// overall recall@10 or its unrounded symbol-category NDCG@10 is lower than
/// the base's. The comparison is exact, with no tolerance. The recall check is
/// skipped (with a note) when either report predates recall.
pub fn regressions(base: &Report, candidate: &Report) -> Regressions {
    let mut out = Regressions::default();
    let (b, c) = (exact_ndcg10(base), exact_ndcg10(candidate));
    if c < b {
        out.failures
            .push(format!("overall NDCG@10 fell: {b:.6} -> {c:.6}"));
    }
    match (exact_recall10(base), exact_recall10(candidate)) {
        (Some(b), Some(c)) if c < b => out
            .failures
            .push(format!("overall recall@10 fell: {b:.6} -> {c:.6}")),
        (Some(_), Some(_)) => {}
        _ => out.notes.push(
            "recall@10 check skipped: a report has no recall fields (recorded before recall@10)"
                .to_string(),
        ),
    }
    if let (Some(b), Some(c)) = (exact_symbol_ndcg10(base), exact_symbol_ndcg10(candidate)) {
        if c < b {
            out.failures
                .push(format!("symbol NDCG@10 fell: {b:.6} -> {c:.6}"));
        }
    }
    out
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
    let (sym_base, sym_cand) = (exact_symbol_ndcg10(base), exact_symbol_ndcg10(candidate));
    if let (Some(a), Some(b)) = (sym_base, sym_cand) {
        println!(
            "  {:<13} {a:>8.6} {b:>8.6} {:>+8.6}",
            "symbol (unr.)",
            b - a
        );
    }
    print_recall_comparison(base, candidate, row);
    exact_cand < exact_base
}

/// The recall@10 half of the comparison: overall (rounded and unrounded), per
/// category and per language. Prints a one-line note when a report has none.
fn print_recall_comparison(
    base: &Report,
    candidate: &Report,
    row: impl Fn(&str, Option<f64>, Option<f64>),
) {
    let (Some(exact_base), Some(exact_cand)) = (exact_recall10(base), exact_recall10(candidate))
    else {
        println!("recall@10: not compared (a report has no recall fields)");
        return;
    };
    println!("recall@10: {} -> {}", base.variant, candidate.variant);
    println!("  {:<13} {:>8} {:>8} {:>8}", "", "base", "cand", "delta");
    row("overall", base.summary.recall10, candidate.summary.recall10);
    println!(
        "  {:<13} {exact_base:>8.6} {exact_cand:>8.6} {:>+8.6}",
        "unrounded",
        exact_cand - exact_base
    );
    println!("By category");
    let empty = BTreeMap::new();
    let (bc, cc) = (
        base.summary.by_category_recall.as_ref().unwrap_or(&empty),
        candidate
            .summary
            .by_category_recall
            .as_ref()
            .unwrap_or(&empty),
    );
    for cat in bc.keys().chain(cc.keys()).collect::<BTreeSet<_>>() {
        row(cat, bc.get(cat).copied(), cc.get(cat).copied());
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
            base.by_language.get(lang).and_then(|s| s.recall10),
            candidate.by_language.get(lang).and_then(|s| s.recall10),
        );
    }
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
            recall10: None,
            by_category_recall: None,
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

    fn with_recall(mut r: RepoResult, recall: f64, cats: &[(&str, f64)]) -> RepoResult {
        r.recall10 = Some(recall);
        r.by_category_recall = Some(cats.iter().map(|(c, v)| (c.to_string(), *v)).collect());
        r
    }

    #[test]
    fn aggregates_recall_as_means_over_repos() {
        let report = aggregate(
            "default",
            vec![
                with_recall(repo("a", "go", 1.0, &[]), 1.0, &[("symbol", 1.0)]),
                with_recall(
                    repo("b", "go", 0.5, &[]),
                    0.5,
                    &[("symbol", 0.5), ("semantic", 0.5)],
                ),
                with_recall(repo("c", "rust", 0.0, &[]), 0.0, &[("semantic", 0.0)]),
            ],
        );
        assert_eq!(report.summary.recall10, Some(0.5));
        assert_eq!(report.by_language["go"].recall10, Some(0.75));
        let cats = report.summary.by_category_recall.unwrap();
        assert_eq!(cats["symbol"], 0.75);
        assert_eq!(cats["semantic"], 0.25);
        // Without recall on every repo, none is reported.
        let mixed = aggregate(
            "default",
            vec![
                with_recall(repo("a", "go", 1.0, &[]), 1.0, &[]),
                repo("b", "go", 0.5, &[]),
            ],
        );
        assert_eq!(mixed.summary.recall10, None);
        assert_eq!(mixed.by_language["go"].recall10, None);
    }

    #[test]
    fn old_reports_without_recall_still_parse_and_round_trip() {
        let report = aggregate("default", vec![repo("a", "go", 0.5, &[("symbol", 0.5)])]);
        let json = serde_json::to_string_pretty(&report).unwrap();
        assert!(!json.contains("recall"), "no recall keys for old data");
        let parsed: Report = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.summary.recall10, None);
        assert_eq!(parsed.repos[0].by_category_recall, None);
        assert_eq!(serde_json::to_string_pretty(&parsed).unwrap(), json);
    }

    #[test]
    fn recall_fields_serialize_between_existing_keys() {
        let report = aggregate(
            "default",
            vec![with_recall(
                repo("a", "go", 0.5, &[("symbol", 0.5)]),
                0.9,
                &[("symbol", 0.9)],
            )],
        );
        let json = serde_json::to_string(&report).unwrap();
        let pos = |k: &str| json.find(k).unwrap();
        assert!(pos("\"ndcg5\"") < pos("\"recall10\""));
        assert!(pos("\"recall10\"") < pos("\"tokens\""));
        assert!(pos("\"by_category_recall\"") < pos("\"by_category\""));
    }

    #[test]
    fn gate_flags_a_recall_drop_even_when_ndcg_rises() {
        let base = aggregate(
            "base",
            vec![with_recall(
                repo("a", "go", 0.8, &[("symbol", 0.9)]),
                0.9,
                &[],
            )],
        );
        let cand = aggregate(
            "cand",
            vec![with_recall(
                repo("a", "go", 0.9, &[("symbol", 0.9)]),
                0.8,
                &[],
            )],
        );
        let r = regressions(&base, &cand);
        assert_eq!(r.failures.len(), 1);
        assert!(r.failures[0].contains("recall@10"));
        assert!(regressions(&cand, &base)
            .failures
            .iter()
            .all(|f| !f.contains("recall")));
    }

    #[test]
    fn gate_flags_a_symbol_ndcg_drop_even_when_overall_is_equal() {
        let base = aggregate(
            "base",
            vec![with_recall(
                repo("a", "go", 0.8, &[("symbol", 0.9), ("semantic", 0.7)]),
                0.9,
                &[],
            )],
        );
        let cand = aggregate(
            "cand",
            vec![with_recall(
                repo("a", "go", 0.8, &[("symbol", 0.85), ("semantic", 0.75)]),
                0.9,
                &[],
            )],
        );
        let r = regressions(&base, &cand);
        assert_eq!(r.failures.len(), 1);
        assert!(r.failures[0].contains("symbol NDCG@10"));
        assert!(regressions(&base, &base).failures.is_empty());
    }

    #[test]
    fn gate_skips_recall_for_old_reports_and_keeps_the_ndcg_check() {
        let old = aggregate("base", vec![repo("a", "go", 0.8, &[("symbol", 0.9)])]);
        let new = aggregate(
            "cand",
            vec![with_recall(
                repo("a", "go", 0.8, &[("symbol", 0.9)]),
                0.1,
                &[],
            )],
        );
        let r = regressions(&old, &new);
        assert!(r.failures.is_empty());
        assert_eq!(r.notes.len(), 1);
        let worse = aggregate("cand", vec![repo("a", "go", 0.7, &[("symbol", 0.9)])]);
        assert_eq!(regressions(&old, &worse).failures.len(), 1);
    }
}
