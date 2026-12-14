//! Per-query records: the `run --per-query` side file and the query-level
//! movement counts of `compare --base-queries --candidate-queries`.
//!
//! The results file stays an aggregate (and byte-reproducible); everything
//! that names a single query lives here.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

/// One scored query.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueryRecord {
    pub repo: String,
    pub language: String,
    pub category: String,
    pub query: String,
    pub ndcg10: f64,
    pub recall10: f64,
    /// 1-based ranks at which the annotated targets were found (annotation
    /// order; targets that were not found are absent).
    pub ranks: Vec<usize>,
}

/// The side file: records ordered by repo name, then annotation order.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PerQueryFile {
    pub variant: String,
    pub queries: Vec<QueryRecord>,
}

pub fn read(path: &Path) -> Result<PerQueryFile> {
    let raw =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    serde_json::from_str(&raw).with_context(|| format!("parsing {}", path.display()))
}

pub fn write(path: &Path, file: &PerQueryFile) -> Result<()> {
    let json = serde_json::to_string_pretty(file)? + "\n";
    std::fs::write(path, json).with_context(|| format!("writing {}", path.display()))
}

/// How many queries rose, fell or stayed equal (exact comparison).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Moves {
    pub up: usize,
    pub down: usize,
    pub same: usize,
}

impl Moves {
    fn add(&mut self, base: f64, cand: f64) {
        if cand > base {
            self.up += 1;
        } else if cand < base {
            self.down += 1;
        } else {
            self.same += 1;
        }
    }
}

/// NDCG@10 and recall@10 movements of one group of queries.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct MovePair {
    pub ndcg10: Moves,
    pub recall10: Moves,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct MoveReport {
    pub overall: MovePair,
    pub by_category: BTreeMap<String, MovePair>,
    pub by_language: BTreeMap<String, MovePair>,
}

/// Records keyed by (repo, query, occurrence): a query text repeated within a
/// repo is matched in annotation order.
fn keyed(records: &[QueryRecord]) -> BTreeMap<(&str, &str, usize), &QueryRecord> {
    let mut seen: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    let mut out = BTreeMap::new();
    for r in records {
        let n = seen.entry((&r.repo, &r.query)).or_default();
        out.insert((r.repo.as_str(), r.query.as_str(), *n), r);
        *n += 1;
    }
    out
}

/// Match the two record sets by (repo, query) and count the queries that moved.
/// Errors when they do not cover the same queries.
pub fn count_moves(base: &[QueryRecord], candidate: &[QueryRecord]) -> Result<MoveReport> {
    let (a, b) = (keyed(base), keyed(candidate));
    if a.keys().ne(b.keys()) {
        let describe = |x: &BTreeMap<_, &QueryRecord>, y: &BTreeMap<_, &QueryRecord>| {
            let only: Vec<String> = x
                .keys()
                .filter(|k| !y.contains_key(*k))
                .take(3)
                .map(|(repo, q, _)| format!("{repo}: {q:?}"))
                .collect();
            let n = x.keys().filter(|k| !y.contains_key(*k)).count();
            format!("{n} (e.g. {})", only.join("; "))
        };
        bail!(
            "per-query files do not cover the same queries — only in base: {}; only in candidate: {}",
            describe(&a, &b),
            describe(&b, &a)
        );
    }
    let mut report = MoveReport::default();
    for (key, base_rec) in &a {
        let cand_rec = b[key];
        let apply = |pair: &mut MovePair| {
            pair.ndcg10.add(base_rec.ndcg10, cand_rec.ndcg10);
            pair.recall10.add(base_rec.recall10, cand_rec.recall10);
        };
        apply(&mut report.overall);
        apply(
            report
                .by_category
                .entry(base_rec.category.clone())
                .or_default(),
        );
        apply(
            report
                .by_language
                .entry(base_rec.language.clone())
                .or_default(),
        );
    }
    Ok(report)
}

/// Print the movement counts.
pub fn print_moves(report: &MoveReport) {
    let line = |label: &str, p: &MovePair| {
        println!(
            "  {label:<13} ndcg@10 up {:>4} down {:>4} same {:>4}   recall@10 up {:>4} down {:>4} same {:>4}",
            p.ndcg10.up, p.ndcg10.down, p.ndcg10.same, p.recall10.up, p.recall10.down, p.recall10.same
        );
    };
    println!("Queries moved (candidate vs base)");
    line("overall", &report.overall);
    println!("By category");
    for (cat, p) in &report.by_category {
        line(cat, p);
    }
    println!("By language");
    for (lang, p) in &report.by_language {
        line(lang, p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(repo: &str, lang: &str, cat: &str, q: &str, ndcg: f64, recall: f64) -> QueryRecord {
        QueryRecord {
            repo: repo.into(),
            language: lang.into(),
            category: cat.into(),
            query: q.into(),
            ndcg10: ndcg,
            recall10: recall,
            ranks: vec![],
        }
    }

    #[test]
    fn counts_moved_queries_overall_and_by_group() {
        let base = vec![
            rec("a", "go", "symbol", "q1", 0.5, 1.0),
            rec("a", "go", "semantic", "q2", 0.5, 0.5),
            rec("b", "rust", "symbol", "q1", 1.0, 1.0),
        ];
        let cand = vec![
            rec("b", "rust", "symbol", "q1", 1.0, 0.5), // order differs
            rec("a", "go", "symbol", "q1", 0.7, 1.0),   // ndcg up
            rec("a", "go", "semantic", "q2", 0.4, 1.0), // ndcg down, recall up
        ];
        let m = count_moves(&base, &cand).unwrap();
        assert_eq!(
            m.overall.ndcg10,
            Moves {
                up: 1,
                down: 1,
                same: 1
            }
        );
        assert_eq!(
            m.overall.recall10,
            Moves {
                up: 1,
                down: 1,
                same: 1
            }
        );
        assert_eq!(
            m.by_category["symbol"].ndcg10,
            Moves {
                up: 1,
                down: 0,
                same: 1
            }
        );
        assert_eq!(
            m.by_category["semantic"].recall10,
            Moves {
                up: 1,
                down: 0,
                same: 0
            }
        );
        assert_eq!(
            m.by_language["rust"].recall10,
            Moves {
                up: 0,
                down: 1,
                same: 0
            }
        );
    }

    #[test]
    fn rejects_files_over_different_queries() {
        let base = vec![rec("a", "go", "symbol", "q1", 0.5, 1.0)];
        let other = vec![rec("a", "go", "symbol", "q2", 0.5, 1.0)];
        assert!(count_moves(&base, &other).is_err());
        assert!(count_moves(&base, &[]).is_err());
        let doubled = vec![base[0].clone(), base[0].clone()];
        assert!(count_moves(&base, &doubled).is_err());
        assert!(count_moves(&doubled, &doubled).is_ok());
    }
}
