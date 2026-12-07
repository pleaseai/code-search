//! Benchmark dataset: pinned repos, annotated tasks, and target matching.
//!
//! Port of semble `benchmarks/data.py` (MinishLab/semble@22a6c4c). The
//! annotation files and `repos.json` are vendored verbatim from that revision.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::Deserialize;
use serde_json::Value;

/// Directory holding this crate's vendored data (`repos.json`, `annotations/`,
/// `results/`).
pub fn benchmarks_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Root of the gitignored local cache: pinned checkouts under `repos/`, the
/// pinned embedding model under `models/`. `CSP_BENCH_ROOT` overrides the
/// default `~/.csp/bench` (semble uses `~/.cache/semble-bench`).
pub fn bench_root() -> Result<PathBuf> {
    if let Some(root) = std::env::var_os("CSP_BENCH_ROOT") {
        return Ok(PathBuf::from(root));
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .context("cannot locate the home directory; set CSP_BENCH_ROOT")?;
    Ok(PathBuf::from(home).join(".csp").join("bench"))
}

/// An annotated relevant location: a whole file, or a line span within it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub path: String,
    pub start_line: Option<u32>,
    pub end_line: Option<u32>,
}

impl Target {
    /// Upstream `Target.has_span`: both line bounds are set.
    pub fn span(&self) -> Option<(u32, u32)> {
        self.start_line.zip(self.end_line)
    }
}

/// One entry of `repos.json` (upstream `RepoSpec`).
#[derive(Debug, Clone, Deserialize)]
pub struct RepoSpec {
    pub name: String,
    pub language: String,
    pub url: String,
    pub revision: String,
    #[serde(default)]
    pub benchmark_root: Option<String>,
}

impl RepoSpec {
    /// Local checkout directory for this repo.
    pub fn checkout_dir(&self, root: &Path) -> PathBuf {
        root.join("repos").join(&self.name)
    }

    /// Directory that gets indexed (`checkout_dir` or its `benchmark_root`).
    pub fn benchmark_dir(&self, root: &Path) -> PathBuf {
        let checkout = self.checkout_dir(root);
        match &self.benchmark_root {
            Some(sub) => checkout.join(sub),
            None => checkout,
        }
    }
}

/// One annotated query (upstream `Task`).
#[derive(Debug, Clone)]
pub struct Task {
    pub repo: String,
    pub language: String,
    pub query: String,
    pub relevant: Vec<Target>,
    pub secondary: Vec<Target>,
    pub category: String,
}

impl Task {
    /// Primary and secondary targets combined (upstream `Task.all_relevant`).
    /// Both count as relevance 1 — upstream scores them identically.
    pub fn all_relevant(&self) -> impl Iterator<Item = &Target> {
        self.relevant.iter().chain(&self.secondary)
    }

    pub fn n_relevant(&self) -> usize {
        self.relevant.len() + self.secondary.len()
    }
}

/// Upstream `infer_category`: used only when an annotation has no category.
pub fn infer_category(query: &str) -> &'static str {
    if !query.trim().contains(' ') {
        return "symbol";
    }
    let lowered = query.to_lowercase();
    if lowered.starts_with("how ")
        || lowered.starts_with("how does")
        || lowered.starts_with("how are")
    {
        return "architecture";
    }
    "semantic"
}

/// Upstream `_coerce_int`: line bounds may be JSON ints or numeric strings.
fn coerce_line(value: &Value) -> Result<u32> {
    match value {
        Value::Number(n) => n
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .with_context(|| format!("line number out of range: {n}")),
        Value::String(s) => s
            .trim()
            .parse()
            .with_context(|| format!("invalid line number: {s:?}")),
        other => bail!("expected int-compatible value, got {other}"),
    }
}

/// Upstream `_parse_target`: a bare path string, or `{path, start_line?, end_line?}`.
pub fn parse_target(raw: &Value) -> Result<Target> {
    match raw {
        Value::String(path) => Ok(Target {
            path: path.clone(),
            start_line: None,
            end_line: None,
        }),
        Value::Object(map) => {
            let path = match map.get("path") {
                Some(Value::String(p)) => p.clone(),
                Some(other) => other.to_string(),
                None => bail!("target is missing \"path\": {raw}"),
            };
            let line = |key: &str| -> Result<Option<u32>> {
                match map.get(key) {
                    None | Some(Value::Null) => Ok(None),
                    Some(v) => coerce_line(v).map(Some),
                }
            };
            Ok(Target {
                path,
                start_line: line("start_line")?,
                end_line: line("end_line")?,
            })
        }
        other => bail!("expected a path or a mapping, got {other}"),
    }
}

/// Load `repos.json`, keyed (and therefore iterated) by repo name.
pub fn load_repo_specs(dir: &Path) -> Result<BTreeMap<String, RepoSpec>> {
    let path = dir.join("repos.json");
    let raw =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let specs: Vec<RepoSpec> =
        serde_json::from_str(&raw).with_context(|| format!("parsing {}", path.display()))?;
    Ok(specs.into_iter().map(|s| (s.name.clone(), s)).collect())
}

/// Upstream `load_tasks`: every annotation file whose stem names a known repo,
/// in sorted file order, items in file order.
pub fn load_tasks(dir: &Path, specs: &BTreeMap<String, RepoSpec>) -> Result<Vec<Task>> {
    let annotations = dir.join("annotations");
    let mut files: Vec<PathBuf> = Vec::new();
    for entry in std::fs::read_dir(&annotations)
        .with_context(|| format!("reading {}", annotations.display()))?
    {
        // A failed entry would silently drop a repo's queries from the score.
        let path = entry
            .with_context(|| format!("reading {}", annotations.display()))?
            .path();
        if path.extension().is_some_and(|e| e == "json") {
            files.push(path);
        }
    }
    files.sort();

    let mut tasks = Vec::new();
    for file in files {
        let stem = file
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_string();
        if !specs.contains_key(&stem) {
            continue;
        }
        let raw: Value = serde_json::from_str(
            &std::fs::read_to_string(&file)
                .with_context(|| format!("reading {}", file.display()))?,
        )
        .with_context(|| format!("parsing {}", file.display()))?;
        let Value::Array(items) = raw else {
            bail!("{} is not a JSON array", file.display());
        };
        for item in &items {
            let repo = item
                .get("repo")
                .and_then(Value::as_str)
                .unwrap_or(&stem)
                .to_string();
            let Some(spec) = specs.get(&repo) else {
                continue;
            };
            let query = item
                .get("query")
                .and_then(Value::as_str)
                .with_context(|| format!("{}: item without a query", file.display()))?
                .to_string();
            let targets = |key: &str| -> Result<Vec<Target>> {
                match item.get(key) {
                    Some(Value::Array(list)) => list.iter().map(parse_target).collect(),
                    _ => Ok(Vec::new()),
                }
            };
            let category = match item.get("category") {
                Some(Value::String(c)) => c.clone(),
                _ => infer_category(&query).to_string(),
            };
            tasks.push(Task {
                repo,
                language: spec.language.clone(),
                relevant: targets("relevant")?,
                secondary: targets("secondary")?,
                query,
                category,
            });
        }
    }
    Ok(tasks)
}

/// Upstream `apply_task_filters`: empty filter lists mean "no filter".
pub fn filter_tasks(tasks: Vec<Task>, repos: &[String], languages: &[String]) -> Vec<Task> {
    tasks
        .into_iter()
        .filter(|t| repos.is_empty() || repos.contains(&t.repo))
        .filter(|t| languages.is_empty() || languages.contains(&t.language))
        .collect()
}

/// Upstream `grouped_tasks`, keyed by repo name in sorted order (upstream
/// sorts the groups before evaluating them).
pub fn group_tasks(tasks: Vec<Task>) -> BTreeMap<String, Vec<Task>> {
    let mut groups: BTreeMap<String, Vec<Task>> = BTreeMap::new();
    for task in tasks {
        groups.entry(task.repo.clone()).or_default().push(task);
    }
    groups
}

/// Upstream `path_matches`: equal, or either path is a `/`-suffix of the other
/// (so repo-relative annotations match paths relative to `benchmark_root`).
pub fn path_matches(file_path: &str, target_path: &str) -> bool {
    let file = file_path.replace('\\', "/");
    let target = target_path.replace('\\', "/");
    file == target || file.ends_with(&format!("/{target}")) || target.ends_with(&format!("/{file}"))
}

/// Upstream `target_matches_location`: the chunk's file matches and, when the
/// target has a span, the chunk's line range overlaps it.
pub fn target_matches_location(
    file_path: &str,
    start_line: u32,
    end_line: u32,
    target: &Target,
) -> bool {
    if !path_matches(file_path, &target.path) {
        return false;
    }
    match target.span() {
        None => true,
        Some((t_start, t_end)) => !(end_line < t_start || start_line > t_end),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn infers_categories_like_upstream() {
        assert_eq!(infer_category("HandlerStack"), "symbol");
        assert_eq!(infer_category("  padded  "), "symbol");
        assert_eq!(infer_category("How does routing work"), "architecture");
        assert_eq!(infer_category("session management"), "semantic");
    }

    #[test]
    fn parses_string_and_span_targets() {
        assert_eq!(
            parse_target(&json!("src/a.py")).unwrap(),
            Target {
                path: "src/a.py".into(),
                start_line: None,
                end_line: None
            }
        );
        let t = parse_target(&json!({"path": "a.rs", "start_line": "10", "end_line": 20})).unwrap();
        assert_eq!(t.span(), Some((10, 20)));
        assert!(parse_target(&json!(3)).is_err());
    }

    #[test]
    fn path_matching_is_suffix_based_both_ways() {
        assert!(path_matches("ctx.py", "src/flask/ctx.py"));
        assert!(path_matches("/abs/src/flask/ctx.py", "src/flask/ctx.py"));
        assert!(path_matches("a\\b.py", "a/b.py"));
        assert!(!path_matches("xctx.py", "src/flask/ctx.py"));
    }

    #[test]
    fn span_targets_require_line_overlap() {
        let t = Target {
            path: "a.rs".into(),
            start_line: Some(10),
            end_line: Some(20),
        };
        assert!(target_matches_location("a.rs", 1, 10, &t));
        assert!(target_matches_location("a.rs", 20, 30, &t));
        assert!(!target_matches_location("a.rs", 1, 9, &t));
        assert!(!target_matches_location("a.rs", 21, 30, &t));
    }

    #[test]
    fn vendored_dataset_loads_completely() {
        let dir = benchmarks_dir();
        let specs = load_repo_specs(&dir).unwrap();
        assert_eq!(specs.len(), 63);
        let tasks = load_tasks(&dir, &specs).unwrap();
        assert_eq!(tasks.len(), 1251);
        let languages: std::collections::BTreeSet<_> =
            specs.values().map(|s| &s.language).collect();
        assert_eq!(languages.len(), 19);
    }
}
