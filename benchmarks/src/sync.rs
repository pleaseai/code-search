//! Fetch the pinned corpus, embedding model, and sparse model into the local
//! bench cache.
//!
//! Repo syncing ports semble `benchmarks/sync_repos.py`: each repo is checked
//! out detached at the exact revision in `repos.json`. Unlike upstream this
//! fetches only that commit (`--depth 1`) instead of cloning full history.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use anyhow::{bail, Context, Result};
use csp::indexing::dense::DEFAULT_MODEL_NAME;
use csp::indexing::shimmer::DEFAULT_SPARSE_MODEL_NAME;

use crate::data::RepoSpec;

/// Hugging Face commit of [`DEFAULT_MODEL_NAME`] the benchmark is pinned to.
/// `model2vec-rs` always resolves a hub id at `main`, so the harness downloads
/// this revision itself and loads it from a local directory.
pub const MODEL_REVISION: &str = "fab6ed20c9564d7c2b285cabcb977b21544bcd2c";

/// Hugging Face commit of [`DEFAULT_SPARSE_MODEL_NAME`] (Shimmer) the
/// benchmark is pinned to, loaded from a local directory like the dense model.
pub const SPARSE_MODEL_REVISION: &str = "5340bba846fb05cd1f1b8f027f2659f5fdbf2f06";

/// Files a local model directory needs: `model2vec-rs` for the dense model,
/// csp's Shimmer loader for the sparse one.
const MODEL_FILES: &[&str] = &["config.json", "tokenizer.json", "model.safetensors"];

/// A model pinned to a Hugging Face commit.
#[derive(Debug, Clone, Copy)]
pub struct PinnedModel {
    pub name: &'static str,
    pub revision: &'static str,
}

/// The pinned dense embedding model.
pub const DENSE: PinnedModel = PinnedModel {
    name: DEFAULT_MODEL_NAME,
    revision: MODEL_REVISION,
};

/// The pinned Shimmer sparse model.
pub const SPARSE: PinnedModel = PinnedModel {
    name: DEFAULT_SPARSE_MODEL_NAME,
    revision: SPARSE_MODEL_REVISION,
};

impl PinnedModel {
    /// Local directory of the pinned revision.
    pub fn dir(&self, root: &Path) -> PathBuf {
        root.join("models")
            .join(self.name.replace('/', "--"))
            .join(self.revision)
    }

    /// `name@revision`, as recorded in results files.
    pub fn label(&self) -> String {
        format!("{}@{}", self.name, self.revision)
    }
}

fn run(cmd: &mut Command) -> Result<()> {
    let status = cmd.status().with_context(|| format!("spawning {cmd:?}"))?;
    if !status.success() {
        bail!("{cmd:?} exited with {status}");
    }
    Ok(())
}

fn git(dir: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(dir)
        .args(["-c", "advice.detachedHead=false"]);
    cmd
}

/// Current `HEAD` of a checkout, or `None` when there is no repository.
pub fn head_revision(dir: &Path) -> Option<String> {
    if !dir.join(".git").exists() {
        return None;
    }
    let out = git(dir).args(["rev-parse", "HEAD"]).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Local edits in a checkout: modified tracked files or untracked files that
/// are not ignored (csp would index either). `None` when the tree is clean.
fn local_changes(dir: &Path) -> Option<String> {
    let out = match git(dir).args(["status", "--porcelain"]).output() {
        Ok(out) if out.status.success() => out,
        Ok(_) => return Some("`git status` failed".to_string()),
        Err(e) => return Some(format!("`git status` failed: {e}")),
    };
    let changed: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_string)
        .collect();
    if changed.is_empty() {
        return None;
    }
    let shown = changed
        .iter()
        .take(3)
        .cloned()
        .collect::<Vec<_>>()
        .join("; ");
    Some(format!("{} local change(s): {shown}", changed.len()))
}

/// Problem with a local checkout (missing, at the wrong revision, or edited),
/// if any. Edited checkouts are reported, never cleaned up: they may hold
/// someone's work.
pub fn check_repo(spec: &RepoSpec, root: &Path) -> Option<String> {
    let dir = spec.checkout_dir(root);
    let head = head_revision(&dir);
    if let Some(changes) = head.as_ref().and_then(|_| local_changes(&dir)) {
        return Some(format!(
            "{}: {changes} in {}; restore or remove the checkout",
            spec.name,
            dir.display()
        ));
    }
    match head {
        None => Some(format!(
            "{}: missing checkout at {}",
            spec.name,
            dir.display()
        )),
        Some(head) if head != spec.revision => Some(format!(
            "{}: expected {}, found {head}",
            spec.name, spec.revision
        )),
        Some(_) => None,
    }
}

fn sync_repo(spec: &RepoSpec, root: &Path) -> Result<()> {
    let dir = spec.checkout_dir(root);
    let head = head_revision(&dir);
    if let Some(changes) = head.as_ref().and_then(|_| local_changes(&dir)) {
        bail!(
            "{changes} in {}; restore or remove the checkout",
            dir.display()
        );
    }
    if head.as_deref() == Some(spec.revision.as_str()) {
        eprintln!("{}: up to date @ {}", spec.name, &spec.revision[..12]);
        return Ok(());
    }
    if !dir.join(".git").exists() {
        std::fs::create_dir_all(&dir)?;
        run(Command::new("git").args(["init", "-q"]).arg(&dir))?;
        run(git(&dir).args(["remote", "add", "origin", &spec.url]))?;
    }
    eprintln!("{}: fetching {}", spec.name, &spec.revision[..12]);
    run(git(&dir).args(["fetch", "-q", "--depth", "1", "origin", &spec.revision]))?;
    run(git(&dir).args(["checkout", "-q", "--detach", &spec.revision]))?;
    Ok(())
}

/// Sync every spec, `jobs` repos at a time. Reports all failures at the end.
pub fn sync_repos(specs: &[&RepoSpec], root: &Path, jobs: usize) -> Result<()> {
    let next = AtomicUsize::new(0);
    let failures = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..jobs.max(1).min(specs.len().max(1)) {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(spec) = specs.get(i) else { break };
                if let Err(e) = sync_repo(spec, root) {
                    failures
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .push(format!("{}: {e:#}", spec.name));
                }
            });
        }
    });
    let mut failures = failures
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if !failures.is_empty() {
        failures.sort();
        bail!(
            "failed to sync {} repo(s):\n  {}",
            failures.len(),
            failures.join("\n  ")
        );
    }
    eprintln!("Synced {} pinned repo(s).", specs.len());
    Ok(())
}

/// Download the pinned model revision unless it is already present.
pub fn sync_model(root: &Path, model: PinnedModel) -> Result<PathBuf> {
    let dir = model.dir(root);
    std::fs::create_dir_all(&dir)?;
    for file in MODEL_FILES {
        let dest = dir.join(file);
        if dest.exists() {
            continue;
        }
        let url = format!(
            "https://huggingface.co/{}/resolve/{}/{file}",
            model.name, model.revision
        );
        eprintln!(
            "{}: downloading {file} @ {}",
            model.name,
            &model.revision[..12]
        );
        let partial = dir.join(format!("{file}.partial"));
        run(Command::new("curl")
            .args(["-fsSL", "--retry", "3", "-o"])
            .arg(&partial)
            .arg(&url))?;
        std::fs::rename(&partial, &dest)?;
    }
    Ok(dir)
}

/// The pinned model directory, failing when `sync` has not fetched it yet.
pub fn require_model(root: &Path, model: PinnedModel) -> Result<PathBuf> {
    let dir = model.dir(root);
    let missing: Vec<&str> = MODEL_FILES
        .iter()
        .copied()
        .filter(|f| !dir.join(f).exists())
        .collect();
    if !missing.is_empty() {
        bail!(
            "pinned model {}@{} is missing {} in {}; run `csp-bench sync` first",
            model.name,
            &model.revision[..12],
            missing.join(", "),
            dir.display()
        );
    }
    Ok(dir)
}
