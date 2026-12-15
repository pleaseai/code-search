//! Output-shaping report (#133, FR-7): for the baseline and signals rows and
//! both snippet settings, the mean tokens returned per query and the share of
//! queries whose first relevant hit is fully contained in the returned code.
//! Span merge and the snippet budget were measured with this report, failed the
//! FR-8 gate and were removed (ADR-0012); `results/shaping.json` is that
//! recorded evidence and is never written by default.
//!
//! Tokens are chars/4 of the exact text the CLI and MCP print
//! (`shaped_output::search_output`), the convention `run` already uses. Nothing
//! here writes a results file other than the one `--output` names, and the
//! report carries no timings, so a rerun is byte-identical.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use csp::chunking::core::split_lines_keep_ends;
use csp::indexing::index::{CspIndex, QueryOptions};
use csp::mcp::shaped_output::search_output;
use csp::search::SearchResult;
use csp::shape::ShapeOptions;
use csp::utils::capped_content;
use serde::Serialize;

use crate::data::{self, target_matches_location, Target, Task};
use crate::strict::{ensure_grammars, load_pinned_model, load_pinned_sparse_model};
use crate::sync;

/// Results requested per query, as in `run`.
const TOP_K: usize = 10;

/// The two output settings FR-7 measures: full code (the CLI default) and the
/// 10-line cap (the MCP default).
const SETTINGS: [(&str, Option<usize>); 2] = [("full", None), ("cap10", Some(10))];

/// One row: a name and the shape it runs.
pub struct RowSpec {
    pub name: String,
    pub shape: ShapeOptions,
}

/// The rows to run: the baseline alone, or the baseline and signals.
pub fn row_specs(baseline_only: bool) -> Vec<RowSpec> {
    let row = |name: &str, signals| RowSpec {
        name: name.to_string(),
        shape: ShapeOptions { signals },
    };
    let mut rows = vec![row("baseline", false)];
    if !baseline_only {
        rows.push(row("signals", true));
    }
    rows
}

/// Tokens of rendered text: chars/4, integer division.
pub fn tokens_of(text: &str) -> usize {
    text.chars().count() / 4
}

/// Whether `result` returns code that covers some relevant target it matches.
/// A location-only result, or a cap of 0 lines, returns no code. A whole-file
/// target is covered by any code; a span `(ts, te)` needs
/// `start_line <= ts` and `covered_end >= te`, where `covered_end` is the
/// chunk's end line, or under a cap the last line the cap lets through.
pub fn result_contains(result: &SearchResult, cap: Option<usize>, targets: &[&Target]) -> bool {
    if capped_content(&result.chunk.content, cap).is_none() {
        return false;
    }
    let c = &result.chunk;
    let covered_end = match cap {
        None => c.end_line,
        Some(n) => {
            let lines = split_lines_keep_ends(&c.content).len().min(n) as u32;
            c.end_line.min(c.start_line + lines.saturating_sub(1))
        }
    };
    targets.iter().any(|t| {
        target_matches_location(&c.file_path, c.start_line, c.end_line, t)
            && match t.span() {
                None => true,
                Some((ts, te)) => c.start_line <= ts && covered_end >= te,
            }
    })
}

/// Containment of one query: the first result (rank order) matching any
/// relevant target decides; no such result counts as not contained.
pub fn query_contained(results: &[SearchResult], cap: Option<usize>, targets: &[&Target]) -> bool {
    results
        .iter()
        .find(|r| {
            let c = &r.chunk;
            targets
                .iter()
                .any(|t| target_matches_location(&c.file_path, c.start_line, c.end_line, t))
        })
        .is_some_and(|r| result_contains(r, cap, targets))
}

/// Bytes of code the wire carries across `results` under `cap`.
pub fn content_bytes(results: &[SearchResult], cap: Option<usize>) -> usize {
    results
        .iter()
        .filter_map(|r| capped_content(&r.chunk.content, cap))
        .map(|s| s.len())
        .sum()
}

#[derive(Default, Clone, Copy)]
struct Acc {
    queries: u64,
    tokens: u64,
    contained: u64,
    bytes: u64,
}

/// One measured row.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RowReport {
    pub row: String,
    pub mean_tokens: f64,
    pub contained_share: f64,
    pub mean_content_bytes: f64,
}

fn row_report(name: &str, a: Acc) -> RowReport {
    let n = a.queries.max(1) as f64;
    RowReport {
        row: name.to_string(),
        mean_tokens: a.tokens as f64 / n,
        contained_share: a.contained as f64 / n,
        mean_content_bytes: a.bytes as f64 / n,
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SettingReport {
    pub setting: String,
    pub max_snippet_lines: Option<usize>,
    pub rows: Vec<RowReport>,
    /// Mean tokens the signals row adds per query over the baseline.
    pub signals_added_tokens: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ShapingReport {
    pub tool: String,
    pub top_k: usize,
    pub repo_count: usize,
    pub query_count: usize,
    pub settings: Vec<SettingReport>,
}

/// Build the per-setting reports from accumulated counts.
fn settings_reports(rows: &[RowSpec], acc: &BTreeMap<(usize, usize), Acc>) -> Vec<SettingReport> {
    SETTINGS
        .iter()
        .enumerate()
        .map(|(si, (setting, cap))| {
            let rows: Vec<RowReport> = rows
                .iter()
                .enumerate()
                .map(|(ri, spec)| row_report(&spec.name, acc[&(si, ri)]))
                .collect();
            let signals_added_tokens = rows
                .iter()
                .find(|r| r.row == "signals")
                .zip(rows.first())
                .map(|(s, b)| s.mean_tokens - b.mean_tokens);
            SettingReport {
                setting: setting.to_string(),
                max_snippet_lines: *cap,
                rows,
                signals_added_tokens,
            }
        })
        .collect()
}

fn measure_query(index: &CspIndex, task: &Task, spec: &RowSpec, cap: Option<usize>) -> Acc {
    let text = search_output(index, &task.query, TOP_K, &spec.shape, cap, None);
    let results = index.search_shaped(
        &task.query,
        &QueryOptions {
            top_k: Some(TOP_K),
            ..Default::default()
        },
        &spec.shape,
    );
    let targets: Vec<&Target> = task.all_relevant().collect();
    Acc {
        queries: 1,
        tokens: tokens_of(&text) as u64,
        contained: u64::from(query_contained(&results, cap, &targets)),
        bytes: content_bytes(&results, cap) as u64,
    }
}

/// Arguments of `csp-bench shape`.
pub struct ShapeArgs {
    pub repos: Vec<String>,
    pub languages: Vec<String>,
    pub baseline_only: bool,
    pub output: Option<PathBuf>,
}

pub fn command(args: ShapeArgs, dir: &Path) -> Result<()> {
    let root = data::bench_root()?;
    let specs = data::load_repo_specs(dir)?;
    let tasks = data::filter_tasks(data::load_tasks(dir, &specs)?, &args.repos, &args.languages);
    if tasks.is_empty() {
        bail!("no benchmark tasks matched the requested filters");
    }
    let groups = data::group_tasks(tasks);
    let problems: Vec<String> = groups
        .keys()
        .filter_map(|name| sync::check_repo(&specs[name], &root))
        .collect();
    if !problems.is_empty() {
        bail!("{}\nrun `csp-bench sync` first", problems.join("\n"));
    }
    let options = load_pinned_model(&sync::require_model(&root, sync::DENSE)?)?;
    load_pinned_sparse_model(&sync::require_model(&root, sync::SPARSE)?)?;

    let rows = row_specs(args.baseline_only);
    let mut acc: BTreeMap<(usize, usize), Acc> = BTreeMap::new();
    for (si, _) in SETTINGS.iter().enumerate() {
        for ri in 0..rows.len() {
            acc.insert((si, ri), Acc::default());
        }
    }
    for (name, tasks) in &groups {
        let repo_dir = specs[name].benchmark_dir(&root);
        ensure_grammars(&repo_dir)?;
        let index = CspIndex::from_path(&repo_dir, &options)
            .map_err(anyhow::Error::msg)
            .with_context(|| format!("indexing {name} at {}", repo_dir.display()))?;
        for task in tasks {
            for (si, (_, cap)) in SETTINGS.iter().enumerate() {
                for (ri, spec) in rows.iter().enumerate() {
                    let m = measure_query(&index, task, spec, *cap);
                    let a = acc.get_mut(&(si, ri)).expect("row accumulator");
                    a.queries += m.queries;
                    a.tokens += m.tokens;
                    a.contained += m.contained;
                    a.bytes += m.bytes;
                }
            }
        }
        eprintln!("{name:<14} {} queries", tasks.len());
    }

    let settings = settings_reports(&rows, &acc);
    let report = ShapingReport {
        tool: "csp".to_string(),
        top_k: TOP_K,
        repo_count: groups.len(),
        query_count: groups.values().map(Vec::len).sum(),
        settings,
    };
    print_table(&report);
    // Only an explicit --output writes: the committed shaping.json is the
    // ADR-0012 evidence from the full measurement and must not be clobbered.
    let output = args.output;
    if let Some(path) = output {
        let json = serde_json::to_string_pretty(&report)? + "\n";
        std::fs::write(&path, json).with_context(|| format!("writing {}", path.display()))?;
        eprintln!("\nResults saved to {}", path.display());
    }
    Ok(())
}

fn print_table(report: &ShapingReport) {
    println!(
        "\nOutput shaping: {} queries over {} repos, top_k {}",
        report.query_count, report.repo_count, report.top_k
    );
    for s in &report.settings {
        let cap = s
            .max_snippet_lines
            .map_or("full code".to_string(), |n| format!("{n}-line cap"));
        println!("\n[{}] {cap}", s.setting);
        println!(
            "  {:<22} {:>12} {:>11} {:>14}",
            "row", "tokens/query", "contained", "content B/query"
        );
        for r in &s.rows {
            println!(
                "  {:<22} {:>12.2} {:>10.2}% {:>14.1}",
                r.row,
                r.mean_tokens,
                100.0 * r.contained_share,
                r.mean_content_bytes
            );
        }
        if let Some(d) = s.signals_added_tokens {
            println!("  signals add {d:.2} tokens per query");
        }
    }
}

#[cfg(test)]
#[path = "shaping_tests.rs"]
mod tests;
