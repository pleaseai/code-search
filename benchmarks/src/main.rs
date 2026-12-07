//! `csp-bench` — retrieval-quality benchmark (NDCG@10) for csp.
//!
//! Port of semble's `benchmarks/` harness: 63 pinned repos in 19 languages,
//! ~1,250 annotated queries. See `benchmarks/README.md`.
//!
//! ```text
//! csp-bench sync                      # fetch pinned repos + model into ~/.csp/bench
//! csp-bench run                       # score the shipped ranking
//! csp-bench run --variant unranked    # score another variant
//! csp-bench compare BASE.json CAND.json
//! ```

mod data;
mod metrics;
mod run;
mod strict;
mod sync;
mod variant;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};

/// Environment variable selecting the variant when `--variant` is absent.
const VARIANT_ENV: &str = "CSP_BENCH_VARIANT";

#[derive(Parser)]
#[command(
    name = "csp-bench",
    about = "Retrieval-quality (NDCG@10) benchmark for csp"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Fetch the pinned repos and embedding model into the bench cache.
    Sync {
        /// Restrict to one or more repo names.
        #[arg(long = "repo")]
        repos: Vec<String>,
        /// Only verify local checkouts against the pinned revisions.
        #[arg(long)]
        check: bool,
        /// Repos fetched in parallel.
        #[arg(long, default_value_t = 8)]
        jobs: usize,
    },
    /// Score a ranking variant on the pinned corpus.
    Run {
        /// Restrict to one or more repo names.
        #[arg(long = "repo")]
        repos: Vec<String>,
        /// Restrict to one or more languages.
        #[arg(long = "language")]
        languages: Vec<String>,
        /// Ranking variant (see `csp-bench variants`); falls back to
        /// $CSP_BENCH_VARIANT, then `default`.
        #[arg(long)]
        variant: Option<String>,
        /// Results file. Defaults to benchmarks/results/csp-<variant>.json for
        /// a full run; filtered runs only print unless this is given.
        #[arg(long)]
        output: Option<PathBuf>,
        /// Print per-query ranks and top-5 files.
        #[arg(long)]
        verbose: bool,
    },
    /// List the built-in ranking variants.
    Variants,
    /// Compare two results files (overall, per category, per language).
    Compare {
        base: PathBuf,
        candidate: PathBuf,
        /// Exit non-zero when the candidate's overall NDCG@10 is lower.
        #[arg(long)]
        fail_on_regression: bool,
    },
}

fn read_report(path: &Path) -> Result<run::Report> {
    let raw =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    serde_json::from_str(&raw).with_context(|| format!("parsing {}", path.display()))
}

fn main() -> ExitCode {
    match real_main() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("csp-bench: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn real_main() -> Result<ExitCode> {
    let cli = Cli::parse();
    let dir = data::benchmarks_dir();
    match cli.command {
        Command::Sync { repos, check, jobs } => {
            let root = data::bench_root()?;
            let specs = data::load_repo_specs(&dir)?;
            if let Some(unknown) = repos.iter().find(|r| !specs.contains_key(*r)) {
                bail!("unknown repo {unknown:?}");
            }
            let selected: Vec<&data::RepoSpec> = specs
                .values()
                .filter(|s| repos.is_empty() || repos.contains(&s.name))
                .collect();
            if check {
                let problems: Vec<String> = selected
                    .iter()
                    .filter_map(|s| sync::check_repo(s, &root))
                    .collect();
                if !problems.is_empty() {
                    bail!("{}", problems.join("\n"));
                }
                sync::require_model(&root, sync::DENSE)?;
                sync::require_model(&root, sync::SPARSE)?;
                eprintln!(
                    "Verified {} pinned repo(s) and the pinned models.",
                    selected.len()
                );
                return Ok(ExitCode::SUCCESS);
            }
            sync::sync_model(&root, sync::DENSE)?;
            sync::sync_model(&root, sync::SPARSE)?;
            sync::sync_repos(&selected, &root, jobs)?;
        }
        Command::Run {
            repos,
            languages,
            variant,
            output,
            verbose,
        } => {
            let name = variant
                .or_else(|| std::env::var(VARIANT_ENV).ok().filter(|v| !v.is_empty()))
                .unwrap_or_else(|| "default".to_string());
            let variant = variant::resolve(&name)?;
            let root = data::bench_root()?;
            let specs = data::load_repo_specs(&dir)?;
            let tasks = data::filter_tasks(data::load_tasks(&dir, &specs)?, &repos, &languages);
            if tasks.is_empty() {
                bail!("no benchmark tasks matched the requested filters");
            }
            let groups = data::group_tasks(tasks);
            // Unlike upstream (which silently skips repos without a checkout),
            // every selected repo must be present at its pinned revision.
            let problems: Vec<String> = groups
                .keys()
                .filter_map(|name| sync::check_repo(&specs[name], &root))
                .collect();
            if !problems.is_empty() {
                bail!("{}\nrun `csp-bench sync` first", problems.join("\n"));
            }
            let options = strict::load_pinned_model(&sync::require_model(&root, sync::DENSE)?)?;
            if variant.uses_shimmer() {
                strict::load_pinned_sparse_model(&sync::require_model(&root, sync::SPARSE)?)?;
            }
            let report = run::run(variant.as_ref(), &groups, &specs, &root, &options, verbose)?;
            run::print_summary(&report);

            let filtered = !repos.is_empty() || !languages.is_empty();
            let output = output.or_else(|| {
                (!filtered).then(|| {
                    let file = format!("csp-{}.json", name.replace(['=', '/'], "-"));
                    dir.join("results").join(file)
                })
            });
            if let Some(path) = output {
                let json = serde_json::to_string_pretty(&report)? + "\n";
                std::fs::write(&path, json)
                    .with_context(|| format!("writing {}", path.display()))?;
                eprintln!("\nResults saved to {}", path.display());
            }
        }
        Command::Variants => {
            for v in variant::builtin() {
                println!("{:<10} {}", v.name(), v.description());
            }
            println!(
                "{:<10} csp hybrid search, alpha fixed to x in [0, 1], rerank = on",
                "alpha=<x>"
            );
        }
        Command::Compare {
            base,
            candidate,
            fail_on_regression,
        } => {
            let (base, candidate) = (read_report(&base)?, read_report(&candidate)?);
            run::check_comparable(&base, &candidate)?;
            let regressed = run::print_comparison(&base, &candidate);
            if regressed && fail_on_regression {
                eprintln!("csp-bench: candidate NDCG@10 is lower than the base");
                return Ok(ExitCode::FAILURE);
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}
