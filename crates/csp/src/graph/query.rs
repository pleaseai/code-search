//! Graph queries (#134): where a name is defined, and the direct neighbors of
//! a symbol. Answers are plain serializable structs (snake_case JSON) built
//! from the resolved [`CallGraph`]; edges are matched by name, so they can
//! miss or over-match.

use std::collections::BTreeMap;

use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};

use super::{CallGraph, Edge, EdgeKind, SymbolId};

mod impact;
pub use impact::{
    impact, ImpactEntry, ImpactGroup, ImpactOptions, ImpactResult, Via, DEFAULT_IMPACT_DEPTH,
    DEFAULT_IMPACT_LIMIT, DEFAULT_IMPACT_MIN_CONFIDENCE,
};

/// Default length of each list in a [`NeighborsResult`].
pub const DEFAULT_NEIGHBOR_LIMIT: usize = 50;

/// What a query is about: a name, or a position in an indexed file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SymbolTarget {
    Name(String),
    Location { file_path: String, line: i64 },
}

impl Serialize for SymbolTarget {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Name(name) => {
                let mut map = serializer.serialize_map(Some(1))?;
                map.serialize_entry("name", name)?;
                map.end()
            }
            Self::Location { file_path, line } => {
                let mut map = serializer.serialize_map(Some(2))?;
                map.serialize_entry("file_path", file_path)?;
                map.serialize_entry("line", line)?;
                map.end()
            }
        }
    }
}

/// A definition.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SymbolLocation {
    pub name: String,
    pub kind: String,
    pub file_path: String,
    pub line: u32,
    pub start_line: u32,
    pub end_line: u32,
}

/// One caller, callee or test relationship.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CallEntry {
    /// `None` for a call at file level.
    pub name: Option<String>,
    pub kind: Option<String>,
    pub file_path: String,
    /// The symbol's name line; the call line for a file-level call.
    pub line: u32,
    pub start_line: u32,
    pub end_line: u32,
    /// The first call line.
    pub call_line: u32,
    /// Every call line, ascending; the first equals `call_line`.
    pub call_lines: Vec<u32>,
    pub confidence: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DefResult {
    pub name: String,
    pub definitions: Vec<SymbolLocation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NeighborsGroup {
    pub definition: SymbolLocation,
    pub callers: Vec<CallEntry>,
    pub callees: Vec<CallEntry>,
    pub tests: Vec<CallEntry>,
    pub imports: Vec<String>,
    pub imported_by: Vec<String>,
    /// How many entries each truncated list lost.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub omitted: BTreeMap<String, usize>,
}

/// A file's import relations, for a position outside every symbol.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FileNeighbors {
    pub file_path: String,
    pub imports: Vec<String>,
    pub imported_by: Vec<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub omitted: BTreeMap<String, usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NeighborsResult {
    pub target: SymbolTarget,
    pub groups: Vec<NeighborsGroup>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<FileNeighbors>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

pub(crate) fn no_symbol_message(file_path: &str, line: i64) -> String {
    format!("No symbol covers {file_path}:{line}.")
}

pub(crate) fn not_indexed_message(file_path: &str) -> String {
    format!("No graph facts for {file_path}: it is not indexed, or its language has no tags query.")
}

/// The definition of `id` as a location.
pub(crate) fn location(graph: &CallGraph, id: SymbolId) -> Option<SymbolLocation> {
    let symbol = graph.symbol(id)?;
    Some(SymbolLocation {
        name: symbol.name.clone(),
        kind: symbol.kind.clone(),
        file_path: graph.files.get(id.file as usize)?.clone(),
        line: symbol.line,
        start_line: symbol.start_line,
        end_line: symbol.end_line,
    })
}

/// The symbols a target names; `Ok(None)` when its file has no graph facts
/// and `Ok(Some(vec![]))` when nothing is there.
pub(crate) fn resolve_target(graph: &CallGraph, target: &SymbolTarget) -> Option<Vec<SymbolId>> {
    match target {
        SymbolTarget::Name(name) => Some(graph.definitions(name).to_vec()),
        SymbolTarget::Location { file_path, line } => {
            let file = graph.file_id(file_path)?;
            let at = u32::try_from(*line)
                .ok()
                .and_then(|line| graph.symbol_at(file, line));
            Some(at.into_iter().collect())
        }
    }
}

pub fn definitions(graph: &CallGraph, name: &str) -> DefResult {
    let definitions: Vec<SymbolLocation> = graph
        .definitions(name)
        .iter()
        .filter_map(|&id| location(graph, id))
        .collect();
    let message = definitions
        .is_empty()
        .then(|| format!("No definition found for `{name}`."));
    DefResult {
        name: name.to_string(),
        definitions,
        message,
    }
}

/// A call entry: `id` is the symbol shown (caller or callee), `edge` the call.
/// A file-level caller has no symbol and shows the call line.
fn entry(graph: &CallGraph, file: u32, id: Option<SymbolId>, edge: &Edge) -> Option<CallEntry> {
    let file_path = graph.files.get(file as usize)?.clone();
    Some(match id.and_then(|id| graph.symbol(id)) {
        Some(symbol) => CallEntry {
            name: Some(symbol.name.clone()),
            kind: Some(symbol.kind.clone()),
            file_path,
            line: symbol.line,
            start_line: symbol.start_line,
            end_line: symbol.end_line,
            call_line: edge.line,
            call_lines: edge.lines.clone(),
            confidence: edge.confidence,
        },
        None => CallEntry {
            name: None,
            kind: None,
            file_path,
            line: edge.line,
            start_line: edge.line,
            end_line: edge.line,
            call_line: edge.line,
            call_lines: edge.lines.clone(),
            confidence: edge.confidence,
        },
    })
}

/// Sort by (file, line, name, call line), then keep the first `limit`,
/// returning how many were dropped.
fn finish(mut list: Vec<CallEntry>, limit: usize) -> (Vec<CallEntry>, usize) {
    list.sort_by(|a, b| {
        (&a.file_path, a.line, &a.name, a.call_line).cmp(&(
            &b.file_path,
            b.line,
            &b.name,
            b.call_line,
        ))
    });
    let omitted = list.len().saturating_sub(limit);
    list.truncate(limit);
    (list, omitted)
}

fn paths(graph: &CallGraph, files: &[u32], limit: usize) -> (Vec<String>, usize) {
    let mut list: Vec<String> = files
        .iter()
        .filter_map(|&f| graph.files.get(f as usize).cloned())
        .collect();
    list.sort();
    let omitted = list.len().saturating_sub(limit);
    list.truncate(limit);
    (list, omitted)
}

fn note(omitted: &mut BTreeMap<String, usize>, key: &str, count: usize) {
    if count > 0 {
        omitted.insert(key.to_string(), count);
    }
}

fn group(graph: &CallGraph, id: SymbolId, limit: usize) -> Option<NeighborsGroup> {
    let definition = location(graph, id)?;
    let mut callers = Vec::new();
    let mut tests = Vec::new();
    for edge in graph.callers(id) {
        let Some(shown) = entry(graph, edge.caller_file, edge.caller_symbol(), edge) else {
            continue;
        };
        match edge.kind {
            EdgeKind::Calls => callers.push(shown),
            EdgeKind::Tests => tests.push(shown),
        }
    }
    let callees: Vec<CallEntry> = graph
        .callees(id)
        .filter_map(|edge| entry(graph, edge.callee.file, Some(edge.callee), edge))
        .collect();
    let (callers, omitted_callers) = finish(callers, limit);
    let (callees, omitted_callees) = finish(callees, limit);
    let (tests, omitted_tests) = finish(tests, limit);
    let (imports, omitted_imports) = paths(graph, graph.imports(id.file), limit);
    let (imported_by, omitted_importers) = paths(graph, graph.imported_by(id.file), limit);
    let mut omitted = BTreeMap::new();
    note(&mut omitted, "callers", omitted_callers);
    note(&mut omitted, "callees", omitted_callees);
    note(&mut omitted, "tests", omitted_tests);
    note(&mut omitted, "imports", omitted_imports);
    note(&mut omitted, "imported_by", omitted_importers);
    Some(NeighborsGroup {
        definition,
        callers,
        callees,
        tests,
        imports,
        imported_by,
        omitted,
    })
}

/// The `neighbors` list size with the default filled in, or the error for 0.
/// Callers run this before loading an index, so a bad limit fails without a
/// build (#274).
pub fn neighbor_limit(limit: Option<usize>) -> Result<usize, String> {
    let limit = limit.unwrap_or(DEFAULT_NEIGHBOR_LIMIT);
    if limit == 0 {
        return Err("limit must be at least 1, got 0".to_string());
    }
    Ok(limit)
}

/// Direct callers, callees, tests and imports of the target. Each list holds
/// at most `limit` entries (default [`DEFAULT_NEIGHBOR_LIMIT`]); a `limit` of
/// 0 is an error.
pub fn neighbors(
    graph: &CallGraph,
    target: &SymbolTarget,
    limit: Option<usize>,
) -> Result<NeighborsResult, String> {
    let limit = neighbor_limit(limit)?;
    let mut result = NeighborsResult {
        target: target.clone(),
        groups: Vec::new(),
        file: None,
        message: None,
    };
    let Some(ids) = resolve_target(graph, target) else {
        if let SymbolTarget::Location { file_path, .. } = target {
            result.message = Some(not_indexed_message(file_path));
        }
        return Ok(result);
    };
    result.groups = ids
        .iter()
        .filter_map(|&id| group(graph, id, limit))
        .collect();
    if !result.groups.is_empty() {
        return Ok(result);
    }
    match target {
        SymbolTarget::Name(name) => {
            result.message = Some(format!("No definition found for `{name}`."));
        }
        SymbolTarget::Location { file_path, line } => {
            if let Some(file) = graph.file_id(file_path) {
                let (imports, omitted_imports) = paths(graph, graph.imports(file), limit);
                let (imported_by, omitted_importers) = paths(graph, graph.imported_by(file), limit);
                let mut omitted = BTreeMap::new();
                note(&mut omitted, "imports", omitted_imports);
                note(&mut omitted, "imported_by", omitted_importers);
                result.file = Some(FileNeighbors {
                    file_path: graph.files[file as usize].clone(),
                    imports,
                    imported_by,
                    omitted,
                });
            }
            result.message = Some(no_symbol_message(file_path, *line));
        }
    }
    Ok(result)
}

#[cfg(test)]
mod graph_query_tests;
#[cfg(test)]
mod impact_tests;
