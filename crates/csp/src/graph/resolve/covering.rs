//! The covering test of a result chunk (FR-6): the test reachable from the
//! chunk's symbols through at most [`COVERING_MAX_HOPS`] call or test edges of
//! confidence [`COVERING_MIN_CONFIDENCE`] or more.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use super::{CallGraph, EdgeKind, SymbolId};
use crate::types::Chunk;

/// Call hops a test may be from the result's symbol: 1 is a test calling it,
/// 2 is a test calling a non-test caller of it.
pub const COVERING_MAX_HOPS: usize = 2;

/// Lowest edge confidence a covering path may use: unique and local/imported
/// matches qualify, an ambiguous 1/k match does not.
pub const COVERING_MIN_CONFIDENCE: f64 = 0.8;

/// A test that reaches a result: its file and line range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoveringTest {
    pub file_path: String,
    pub start_line: u32,
    pub end_line: u32,
}

struct Candidate {
    hops: usize,
    confidence: f64,
    test: CoveringTest,
}

impl Candidate {
    /// Fewer hops, then higher confidence, then path and lines: a total order,
    /// so the same index always picks the same test (AC-010).
    fn cmp(&self, other: &Self) -> Ordering {
        self.hops
            .cmp(&other.hops)
            .then_with(|| other.confidence.total_cmp(&self.confidence))
            .then_with(|| self.test.file_path.cmp(&other.test.file_path))
            .then_with(|| self.test.start_line.cmp(&other.test.start_line))
            .then_with(|| self.test.end_line.cmp(&other.test.end_line))
    }
}

impl CallGraph {
    /// The covering test of chunk `chunk`, or `None` when no test reaches it
    /// or the chunk itself lies in a test file.
    pub fn covering_test(&self, chunk: usize, chunks: &[Chunk]) -> Option<CoveringTest> {
        let targets = self.chunk_targets(chunk, chunks)?;
        let mut seen: HashSet<SymbolId> = targets.iter().copied().collect();
        let mut frontier: Vec<(SymbolId, f64)> = targets.into_iter().map(|id| (id, 1.0)).collect();
        let mut best: Option<Candidate> = None;
        for hops in 1..=COVERING_MAX_HOPS {
            // Each caller of the next hop keeps its strongest path, so a weaker
            // path found first cannot hide a stronger one.
            let mut next: HashMap<SymbolId, f64> = HashMap::new();
            for &(id, path_confidence) in &frontier {
                for edge in self.callers(id) {
                    if edge.confidence < COVERING_MIN_CONFIDENCE {
                        continue;
                    }
                    let confidence = path_confidence.min(edge.confidence);
                    if edge.kind == EdgeKind::Tests {
                        let Some(test) = self.test_span(edge, chunks) else {
                            continue;
                        };
                        let candidate = Candidate {
                            hops,
                            confidence,
                            test,
                        };
                        if best
                            .as_ref()
                            .is_none_or(|b| candidate.cmp(b) == Ordering::Less)
                        {
                            best = Some(candidate);
                        }
                    } else if let Some(caller) = edge.caller_symbol() {
                        if !seen.contains(&caller) {
                            let slot = next.entry(caller).or_insert(confidence);
                            *slot = slot.max(confidence);
                        }
                    }
                }
            }
            if best.is_some() {
                break;
            }
            seen.extend(next.keys().copied());
            frontier = next.into_iter().collect();
        }
        best.map(|b| b.test)
    }

    /// The symbols a chunk stands for: those whose name it holds, else the
    /// innermost symbol spanning its first line. `None` for test files and
    /// files without graph facts.
    fn chunk_targets(&self, chunk: usize, chunks: &[Chunk]) -> Option<Vec<SymbolId>> {
        let named = self.chunk_symbols(chunk);
        if !named.is_empty() {
            return (!self.is_test_file(named[0].file)).then(|| named.to_vec());
        }
        let c = chunks.get(chunk)?;
        let file = self
            .files
            .binary_search_by(|path| path.as_str().cmp(c.file_path.as_str()))
            .ok()?;
        if self.test[file] {
            return None;
        }
        let innermost = self.symbols[file]
            .iter()
            .enumerate()
            .filter(|(_, s)| s.start_line <= c.start_line && c.start_line <= s.end_line)
            .min_by_key(|(_, s)| s.end_line - s.start_line)?;
        Some(vec![SymbolId {
            file: file as u32,
            symbol: innermost.0 as u32,
        }])
    }

    /// The test's span: its calling symbol's lines, or for a file-level call
    /// the chunk holding the call (a `describe`/`it` block, say).
    fn test_span(&self, edge: &super::Edge, chunks: &[Chunk]) -> Option<CoveringTest> {
        let file_path = self.files.get(edge.caller_file as usize)?.clone();
        let (start_line, end_line) = match edge.caller_symbol() {
            Some(id) => {
                let symbol = self.symbol(id)?;
                (symbol.start_line, symbol.end_line)
            }
            None => match self.caller_chunk(edge, chunks).and_then(|i| chunks.get(i)) {
                Some(chunk) => (chunk.start_line, chunk.end_line),
                None => (edge.line, edge.line),
            },
        };
        Some(CoveringTest {
            file_path,
            start_line,
            end_line,
        })
    }
}
