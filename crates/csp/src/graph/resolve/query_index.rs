//! Lookup tables derived from the resolved graph for the query tools (#134):
//! symbols by name, and the resolved import relation per file. They hold no
//! extra facts: both come from data `resolve` already has, so `graph.json`
//! is unchanged.

use std::collections::HashMap;

use super::{CallGraph, SymbolId};
use crate::graph::GraphSymbol;

#[derive(Debug, Default)]
pub(super) struct QueryIndex {
    /// Every symbol by exact name, across files and repos, ordered by
    /// (file, line, symbol index).
    names: HashMap<String, Vec<SymbolId>>,
    /// Files each file imports, per file id: sorted, deduplicated, no self.
    imports: Vec<Vec<u32>>,
    /// The reverse of `imports`.
    imported_by: Vec<Vec<u32>>,
}

impl QueryIndex {
    /// Build from the per-file symbols and each file's resolved imports.
    pub(super) fn build(symbols: &[&[GraphSymbol]], imported: Vec<Vec<u32>>) -> Self {
        let mut names: HashMap<String, Vec<SymbolId>> = HashMap::new();
        for (file, list) in symbols.iter().enumerate() {
            let mut ordered: Vec<(u32, usize)> =
                list.iter().enumerate().map(|(i, s)| (s.line, i)).collect();
            ordered.sort_unstable();
            for (_, index) in ordered {
                names
                    .entry(list[index].name.clone())
                    .or_default()
                    .push(SymbolId {
                        file: file as u32,
                        symbol: index as u32,
                    });
            }
        }
        let imports: Vec<Vec<u32>> = imported
            .into_iter()
            .enumerate()
            .map(|(file, mut list)| {
                list.retain(|&f| f as usize != file);
                list.sort_unstable();
                list.dedup();
                list
            })
            .collect();
        let mut imported_by = vec![Vec::new(); imports.len()];
        for (file, list) in imports.iter().enumerate() {
            for &target in list {
                imported_by[target as usize].push(file as u32);
            }
        }
        Self {
            names,
            imports,
            imported_by,
        }
    }
}

/// Paths are equal when they differ only in `\` versus `/`, like
/// `utils::resolve_chunk`.
fn same_path(a: &str, b: &str) -> bool {
    let sep = |c: u8| c == b'/' || c == b'\\';
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .all(|(x, y)| x == y || (sep(x) && sep(y)))
}

impl CallGraph {
    /// Symbols named exactly `name` (case-sensitive), across files and repos.
    pub fn definitions(&self, name: &str) -> &[SymbolId] {
        self.query.names.get(name).map_or(&[], Vec::as_slice)
    }

    /// Files `file` imports, sorted by file id.
    pub fn imports(&self, file: u32) -> &[u32] {
        self.query
            .imports
            .get(file as usize)
            .map_or(&[], Vec::as_slice)
    }

    /// Files that import `file`, sorted by file id.
    pub fn imported_by(&self, file: u32) -> &[u32] {
        self.query
            .imported_by
            .get(file as usize)
            .map_or(&[], Vec::as_slice)
    }

    /// The id of an indexed path; `\` and `/` are the same separator.
    pub fn file_id(&self, path: &str) -> Option<u32> {
        let exact = self.files.binary_search_by(|f| f.as_str().cmp(path));
        let found = match exact {
            Ok(i) => Some(i),
            Err(_) => self.files.iter().position(|f| same_path(f, path)),
        };
        found.map(|i| i as u32)
    }

    /// The innermost symbol of `file` whose lines include `line`: the
    /// smallest span, ties going to the later start, then the lower index.
    pub fn symbol_at(&self, file: u32, line: u32) -> Option<SymbolId> {
        let symbols = self.symbols.get(file as usize)?;
        symbols
            .iter()
            .enumerate()
            .filter(|(_, s)| s.start_line <= line && line <= s.end_line)
            .min_by_key(|(i, s)| {
                (
                    s.end_line.saturating_sub(s.start_line),
                    std::cmp::Reverse(s.start_line),
                    *i,
                )
            })
            .map(|(i, _)| SymbolId {
                file,
                symbol: i as u32,
            })
    }
}
