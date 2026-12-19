//! Index-wide call resolution (#132).
//!
//! A call's name is matched against every symbol of the same partition (one
//! repo of a merged index; the whole index otherwise):
//! - a call whose name matches no symbol yields no edge;
//! - a call never resolves to the symbol it is made from (a self-call is not
//!   a caller);
//! - one match scores `1.0`;
//! - among several, the only one in the caller's own file — or failing that,
//!   the only one in a file the caller's file imports — scores
//!   [`AMBIGUOUS_LOCAL_CONFIDENCE`] and the others get no edge;
//! - otherwise each of the `k` matches scores `1/k`.
//!
//! A call with a qualifier is first narrowed by its receiver's type, when the
//! caller's file knows it, then by the qualifier itself ([`narrow`], ADR 0013).
//!
//! Edges are deduplicated per (caller, callee), keeping the highest
//! confidence. A call made from a test file is a [`EdgeKind::Tests`] edge.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;

use super::imports::{resolve_imports, ModuleIndex};
use super::{FileGraph, FileGraphs, GraphSymbol};
use crate::types::Chunk;

mod covering;
mod narrow;
mod query_index;
pub use covering::{CoveringTest, COVERING_MAX_HOPS, COVERING_MIN_CONFIDENCE};

/// Confidence of a call resolved, among several same-named symbols, to the
/// one candidate in the caller's file, or when that file has none, to the one
/// in a file it imports.
pub const AMBIGUOUS_LOCAL_CONFIDENCE: f64 = 0.8;

/// A symbol: its file's position in [`CallGraph::files`] and its index in that
/// file's [`FileGraph::symbols`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SymbolId {
    pub file: u32,
    pub symbol: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EdgeKind {
    /// A call from a non-test file.
    Calls,
    /// A call from a test file.
    Tests,
}

/// An edge's identity: calling file, calling symbol and callee.
type EdgeKey = (u32, Option<u32>, SymbolId);

/// A resolved call edge.
#[derive(Debug, Clone, PartialEq)]
pub struct Edge {
    /// The calling file.
    pub caller_file: u32,
    /// The calling symbol, or `None` for a call at file level.
    pub caller: Option<u32>,
    /// The first line of the deduplicated calls (where a file-level call is).
    pub line: u32,
    /// Every line of every call that produced this edge, ascending and
    /// deduplicated; `lines[0]` equals `line`.
    pub lines: Vec<u32>,
    pub callee: SymbolId,
    pub kind: EdgeKind,
    pub confidence: f64,
}

impl Edge {
    /// The calling symbol, when the call is inside one.
    pub fn caller_symbol(&self) -> Option<SymbolId> {
        self.caller.map(|symbol| SymbolId {
            file: self.caller_file,
            symbol,
        })
    }
}

/// Per-language extraction and resolution counts (FR-9).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LanguageGraphStats {
    pub files: usize,
    pub symbols: usize,
    pub calls: usize,
    /// Calls whose name matched no symbol, or that resolved to their caller.
    pub unresolved_calls: usize,
    /// Edges after deduplication, and how many of them are ambiguous
    /// (confidence below 1).
    pub edges: usize,
    pub ambiguous_edges: usize,
    pub imports: usize,
    pub unresolved_imports: usize,
}

/// The resolved call graph of one index, with its symbols mapped to chunks.
#[derive(Debug, Default)]
pub struct CallGraph {
    /// Indexed paths with graph facts, sorted.
    pub files: Vec<String>,
    test: Vec<bool>,
    symbols: Vec<Vec<GraphSymbol>>,
    edges: Vec<Edge>,
    /// Edge indices by callee.
    incoming: HashMap<SymbolId, Vec<usize>>,
    /// Edge indices by calling symbol.
    outgoing: HashMap<SymbolId, Vec<usize>>,
    /// The chunk holding each symbol's name, per file.
    symbol_chunk: Vec<Vec<Option<usize>>>,
    /// Symbols whose name each chunk holds (empty for most chunks).
    chunk_symbols: HashMap<usize, Vec<SymbolId>>,
    /// Each file's chunk range.
    file_chunks: Vec<Range<usize>>,
    query: query_index::QueryIndex,
    pub stats: BTreeMap<String, LanguageGraphStats>,
}

impl CallGraph {
    pub fn is_empty(&self) -> bool {
        self.edges.is_empty()
    }

    pub fn edges(&self) -> &[Edge] {
        &self.edges
    }

    pub fn is_test_file(&self, file: u32) -> bool {
        self.test.get(file as usize).copied().unwrap_or(false)
    }

    pub fn symbol(&self, id: SymbolId) -> Option<&GraphSymbol> {
        self.symbols.get(id.file as usize)?.get(id.symbol as usize)
    }

    /// Edges into `id`.
    pub fn callers(&self, id: SymbolId) -> impl Iterator<Item = &Edge> {
        self.incoming
            .get(&id)
            .into_iter()
            .flatten()
            .map(|&e| &self.edges[e])
    }

    /// Edges out of `id`.
    pub fn callees(&self, id: SymbolId) -> impl Iterator<Item = &Edge> {
        self.outgoing
            .get(&id)
            .into_iter()
            .flatten()
            .map(|&e| &self.edges[e])
    }

    /// Symbols whose name lies in chunk `chunk`.
    pub fn chunk_symbols(&self, chunk: usize) -> &[SymbolId] {
        self.chunk_symbols.get(&chunk).map_or(&[], Vec::as_slice)
    }

    /// The chunk holding `id`'s name.
    pub fn symbol_chunk(&self, id: SymbolId) -> Option<usize> {
        *self
            .symbol_chunk
            .get(id.file as usize)?
            .get(id.symbol as usize)?
    }

    /// The chunk an edge's call comes from: its calling symbol's chunk, or
    /// for a file-level call the chunk holding the call's line.
    pub fn caller_chunk(&self, edge: &Edge, chunks: &[Chunk]) -> Option<usize> {
        if let Some(id) = edge.caller_symbol() {
            return self.symbol_chunk(id);
        }
        let range = self.file_chunks.get(edge.caller_file as usize)?.clone();
        range.into_iter().find(|&i| {
            chunks
                .get(i)
                .is_some_and(|c| c.start_line <= edge.line && edge.line <= c.end_line)
        })
    }
}

/// Each indexed file's chunk range, from the contiguous runs in `chunks`.
fn chunk_ranges(chunks: &[Chunk]) -> HashMap<&str, Range<usize>> {
    let mut ranges: HashMap<&str, Range<usize>> = HashMap::new();
    for (i, chunk) in chunks.iter().enumerate() {
        ranges
            .entry(chunk.file_path.as_str())
            .and_modify(|r| r.end = i + 1)
            .or_insert(i..i + 1);
    }
    ranges
}

/// The chunk of `range` holding `symbol`'s name: the one listing it among
/// its extracted definitions, else the first whose lines include its line.
fn locate(symbol: &GraphSymbol, range: &Range<usize>, chunks: &[Chunk]) -> Option<usize> {
    let defines = |c: &Chunk| {
        c.definitions.as_ref().is_some_and(|defs| {
            defs.iter()
                .any(|d| d.name == symbol.name && d.line == symbol.line)
        })
    };
    let covers = |c: &Chunk| c.start_line <= symbol.line && symbol.line <= c.end_line;
    range
        .clone()
        .find(|&i| defines(&chunks[i]))
        .or_else(|| range.clone().find(|&i| covers(&chunks[i])))
}

/// The partition a path belongs to: its first segment in a merged index
/// (`"{label}/{path}"`), the whole index otherwise.
fn partition(path: &str, merged: bool) -> &str {
    if merged {
        path.split('/').next().unwrap_or("")
    } else {
        ""
    }
}

/// Pick the edges one call resolves to, as (callee, confidence) pairs.
fn pick(
    candidates: &[SymbolId],
    caller: Option<SymbolId>,
    caller_file: u32,
    imported: &HashSet<u32>,
) -> Vec<(SymbolId, f64)> {
    let others: Vec<SymbolId> = candidates
        .iter()
        .copied()
        .filter(|&c| Some(c) != caller)
        .collect();
    let only = |keep: &dyn Fn(&SymbolId) -> bool| {
        let mut kept = others.iter().copied().filter(|c| keep(c));
        match (kept.next(), kept.next()) {
            (Some(one), None) => Some(one),
            _ => None,
        }
    };
    let local = |c: &SymbolId| c.file == caller_file;
    let from_import = |c: &SymbolId| imported.contains(&c.file);
    let shares = |among: Vec<SymbolId>| {
        let share = 1.0 / among.len() as f64;
        among.into_iter().map(|c| (c, share)).collect::<Vec<_>>()
    };
    if others.is_empty() {
        return Vec::new();
    }
    // A call whose name is also its caller's may be recursion. It reaches
    // another symbol only through evidence: a same-file overload, or a single
    // definition in an imported file (`def load(p): return helpers.load(p)`).
    // Otherwise it stays home and yields no edge, rather than pointing at a
    // same-named symbol in an unrelated file.
    if caller.is_some_and(|c| candidates.contains(&c)) {
        let locals: Vec<SymbolId> = others.iter().copied().filter(local).collect();
        return match locals.len() {
            0 => only(&from_import)
                .map(|one| vec![(one, AMBIGUOUS_LOCAL_CONFIDENCE)])
                .unwrap_or_default(),
            1 => vec![(locals[0], AMBIGUOUS_LOCAL_CONFIDENCE)],
            _ => shares(locals),
        };
    }
    if others.len() == 1 {
        return vec![(others[0], 1.0)];
    }
    // A definition in the caller's own file outranks an imported one, so
    // several local candidates stay ambiguous.
    let preferred = if others.iter().any(local) {
        only(&local)
    } else {
        only(&from_import)
    };
    match preferred {
        Some(one) => vec![(one, AMBIGUOUS_LOCAL_CONFIDENCE)],
        None => shares(others),
    }
}

/// Resolve the call graph of an index from its per-file facts. `merged` marks
/// a merged index, whose repos resolve separately.
pub fn resolve(graphs: &FileGraphs, chunks: &[Chunk], merged: bool) -> CallGraph {
    let files: Vec<String> = graphs.keys().cloned().collect();
    let facts: Vec<&FileGraph> = graphs.values().collect();
    let ranges = chunk_ranges(chunks);
    let file_chunks: Vec<Range<usize>> = files
        .iter()
        .map(|path| ranges.get(path.as_str()).cloned().unwrap_or(0..0))
        .collect();

    // Symbol names, per partition.
    let mut by_name: HashMap<(&str, &str), Vec<SymbolId>> = HashMap::new();
    let mut symbol_chunk: Vec<Vec<Option<usize>>> = Vec::with_capacity(files.len());
    let mut chunk_symbols: HashMap<usize, Vec<SymbolId>> = HashMap::new();
    for (file, (path, graph)) in files.iter().zip(&facts).enumerate() {
        let file = file as u32;
        let mut located = Vec::with_capacity(graph.symbols.len());
        for (index, symbol) in graph.symbols.iter().enumerate() {
            let id = SymbolId {
                file,
                symbol: index as u32,
            };
            by_name
                .entry((partition(path, merged), symbol.name.as_str()))
                .or_default()
                .push(id);
            let chunk = locate(symbol, &file_chunks[file as usize], chunks);
            if let Some(chunk) = chunk {
                chunk_symbols.entry(chunk).or_default().push(id);
            }
            located.push(chunk);
        }
        symbol_chunk.push(located);
    }

    // Imports, per partition.
    let mut modules: HashMap<&str, ModuleIndex> = HashMap::new();
    let mut members: HashMap<&str, Vec<(u32, &str)>> = HashMap::new();
    for (file, path) in files.iter().enumerate() {
        members
            .entry(partition(path, merged))
            .or_default()
            .push((file as u32, path.as_str()));
    }
    for (part, list) in members {
        modules.insert(part, ModuleIndex::new(list.into_iter()));
    }

    let language_of = |path: &str| -> String {
        ranges
            .get(path)
            .and_then(|r| chunks[r.start].language.clone())
            .unwrap_or_default()
    };
    let mut stats: BTreeMap<String, LanguageGraphStats> = BTreeMap::new();
    let mut best: HashMap<EdgeKey, (f64, Vec<u32>)> = HashMap::new();
    let mut order: Vec<EdgeKey> = Vec::new();
    let mut file_imports: Vec<Vec<u32>> = Vec::with_capacity(files.len());
    for (file, (path, graph)) in files.iter().zip(&facts).enumerate() {
        let file = file as u32;
        let part = partition(path, merged);
        let (imported, unresolved_imports) =
            resolve_imports(&modules[part], (file, path), &graph.imports);
        file_imports.push(imported.iter().copied().collect());
        let scope = narrow::FileScope::new(graph, &imported, &modules[part], (file, path));
        let entry = stats.entry(language_of(path)).or_default();
        entry.files += 1;
        entry.symbols += graph.symbols.len();
        entry.calls += graph.calls.len();
        entry.imports += graph.imports.len();
        entry.unresolved_imports += unresolved_imports;
        for call in &graph.calls {
            let caller = call.caller.map(|symbol| SymbolId { file, symbol });
            let candidates = by_name
                .get(&(part, call.name.as_str()))
                .map_or(&[][..], Vec::as_slice);
            let narrowed = narrow::narrow(call, &scope, &files, &facts, candidates);
            // A call form first captured with a qualifier that no rule
            // narrowed gets no edge, as at 0.1.17.
            // A C++ declaration yields to its definition (#297).
            let picked = match narrowed {
                Some(list) => pick(
                    &narrow::prefer_definitions(&list, &files, &facts),
                    caller,
                    file,
                    &imported,
                ),
                None if call.qualified_only => Vec::new(),
                None => pick(
                    &narrow::prefer_definitions(candidates, &files, &facts),
                    caller,
                    file,
                    &imported,
                ),
            };
            if picked.is_empty() {
                entry.unresolved_calls += 1;
            }
            for (callee, confidence) in picked {
                let key = (file, call.caller, callee);
                match best.get_mut(&key) {
                    Some(slot) => {
                        slot.0 = slot.0.max(confidence);
                        slot.1.push(call.line);
                    }
                    None => {
                        best.insert(key, (confidence, vec![call.line]));
                        order.push(key);
                    }
                }
            }
        }
    }

    let mut edges = Vec::with_capacity(order.len());
    let mut incoming: HashMap<SymbolId, Vec<usize>> = HashMap::new();
    let mut outgoing: HashMap<SymbolId, Vec<usize>> = HashMap::new();
    for key in order {
        let (caller_file, caller, callee) = key;
        let (confidence, mut lines) = best.remove(&key).expect("every ordered key has a slot");
        lines.sort_unstable();
        lines.dedup();
        let line = lines[0];
        let test = facts[caller_file as usize].test;
        let entry = stats
            .entry(language_of(&files[caller_file as usize]))
            .or_default();
        entry.edges += 1;
        if confidence < 1.0 {
            entry.ambiguous_edges += 1;
        }
        let index = edges.len();
        edges.push(Edge {
            caller_file,
            caller,
            line,
            lines,
            callee,
            kind: if test {
                EdgeKind::Tests
            } else {
                EdgeKind::Calls
            },
            confidence,
        });
        incoming.entry(callee).or_default().push(index);
        if let Some(symbol) = caller {
            outgoing
                .entry(SymbolId {
                    file: caller_file,
                    symbol,
                })
                .or_default()
                .push(index);
        }
    }

    let symbol_lists: Vec<&[GraphSymbol]> = facts.iter().map(|g| g.symbols.as_slice()).collect();
    let query = query_index::QueryIndex::build(&symbol_lists, file_imports);

    CallGraph {
        test: facts.iter().map(|g| g.test).collect(),
        symbols: facts.iter().map(|g| g.symbols.clone()).collect(),
        files,
        edges,
        incoming,
        outgoing,
        symbol_chunk,
        chunk_symbols,
        file_chunks,
        query,
        stats,
    }
}

#[cfg(test)]
mod declaration_tests;
#[cfg(test)]
mod narrow_tests;
#[cfg(test)]
mod query_index_tests;
#[cfg(test)]
mod receiver_tests;
#[cfg(test)]
mod tests;
