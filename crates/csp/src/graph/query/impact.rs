//! Transitive callers of a symbol: what may break when it changes (#134).

use std::collections::{HashMap, HashSet};

use serde::Serialize;

use super::{
    entry, location, no_symbol_message, not_indexed_message, resolve_target, CallEntry,
    SymbolLocation, SymbolTarget,
};
use crate::graph::{CallGraph, SymbolId};

pub const DEFAULT_IMPACT_DEPTH: i64 = 3;
pub const DEFAULT_IMPACT_MIN_CONFIDENCE: f64 = 0.8;
pub const DEFAULT_IMPACT_LIMIT: usize = 50;
const MAX_DEPTH: i64 = 10;

/// Walk options; `None` takes the default.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ImpactOptions {
    pub depth: Option<i64>,
    pub min_confidence: Option<f64>,
    pub limit: Option<usize>,
}

/// The symbol an impact entry reaches the target through.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Via {
    pub name: String,
    pub file_path: String,
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ImpactEntry {
    #[serde(flatten)]
    pub caller: CallEntry,
    pub distance: u32,
    /// The caller lives in a test file.
    pub test: bool,
    pub via: Via,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ImpactGroup {
    pub definition: SymbolLocation,
    pub callers: Vec<ImpactEntry>,
    #[serde(skip_serializing_if = "is_zero")]
    pub omitted: usize,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ImpactResult {
    pub target: SymbolTarget,
    pub depth: u32,
    pub min_confidence: f64,
    pub limit: usize,
    pub groups: Vec<ImpactGroup>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// A walked caller: a symbol, or the file a file-level call is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Key {
    Symbol(SymbolId),
    File(u32),
}

struct Arrival {
    confidence: f64,
    call_line: u32,
    call_lines: Vec<u32>,
    via: SymbolId,
}

impl ImpactOptions {
    /// The options with defaults filled in, as (depth, min_confidence, limit),
    /// or the error for the first one out of range. Callers run this before
    /// loading an index, so a bad option fails without a build (#274).
    pub fn validate(&self) -> Result<(u32, f64, usize), String> {
        let depth = self.depth.unwrap_or(DEFAULT_IMPACT_DEPTH);
        if !(1..=MAX_DEPTH).contains(&depth) {
            return Err(format!("depth must be between 1 and 10, got {depth}"));
        }
        let min = self.min_confidence.unwrap_or(DEFAULT_IMPACT_MIN_CONFIDENCE);
        if !(0.0..=1.0).contains(&min) {
            return Err(format!("min_confidence must be between 0 and 1, got {min}"));
        }
        let limit = self.limit.unwrap_or(DEFAULT_IMPACT_LIMIT);
        if limit == 0 {
            return Err("limit must be at least 1, got 0".to_string());
        }
        Ok((depth as u32, min, limit))
    }
}

/// The sort key of a `via` candidate: (file path, line, name).
fn via_key(graph: &CallGraph, id: SymbolId) -> (&str, u32, &str) {
    match (graph.files.get(id.file as usize), graph.symbol(id)) {
        (Some(file), Some(symbol)) => (file.as_str(), symbol.line, symbol.name.as_str()),
        _ => ("", 0, ""),
    }
}

fn walk(
    graph: &CallGraph,
    root: SymbolId,
    depth: u32,
    min_confidence: f64,
) -> Vec<(u32, Key, Arrival)> {
    let mut seen: HashSet<Key> = HashSet::from([Key::Symbol(root)]);
    let mut frontier = vec![root];
    let mut found = Vec::new();
    for distance in 1..=depth {
        let mut level: HashMap<Key, Arrival> = HashMap::new();
        for &via in &frontier {
            for edge in graph.callers(via) {
                if edge.confidence < min_confidence {
                    continue;
                }
                let key = match edge.caller_symbol() {
                    Some(id) => Key::Symbol(id),
                    None => Key::File(edge.caller_file),
                };
                if seen.contains(&key) {
                    continue;
                }
                let better = match level.get(&key) {
                    None => true,
                    Some(old) => {
                        edge.confidence > old.confidence
                            || (edge.confidence == old.confidence
                                && via_key(graph, via) < via_key(graph, old.via))
                    }
                };
                if better {
                    level.insert(
                        key,
                        Arrival {
                            confidence: edge.confidence,
                            call_line: edge.line,
                            call_lines: edge.lines.clone(),
                            via,
                        },
                    );
                }
            }
        }
        frontier = Vec::new();
        for (key, arrival) in level {
            seen.insert(key);
            if let Key::Symbol(id) = key {
                frontier.push(id);
            }
            found.push((distance, key, arrival));
        }
        frontier.sort();
        if frontier.is_empty() {
            break;
        }
    }
    found
}

fn group(
    graph: &CallGraph,
    id: SymbolId,
    depth: u32,
    min_confidence: f64,
    limit: usize,
) -> Option<ImpactGroup> {
    let definition = location(graph, id)?;
    let mut callers: Vec<ImpactEntry> = Vec::new();
    for (distance, key, arrival) in walk(graph, id, depth, min_confidence) {
        let (file, symbol) = match key {
            Key::Symbol(s) => (s.file, Some(s)),
            Key::File(f) => (f, None),
        };
        let edge = crate::graph::Edge {
            caller_file: file,
            caller: symbol.map(|s| s.symbol),
            line: arrival.call_line,
            lines: arrival.call_lines,
            callee: arrival.via,
            kind: crate::graph::EdgeKind::Calls,
            confidence: arrival.confidence,
        };
        let Some(caller) = entry(graph, file, symbol, &edge) else {
            continue;
        };
        let via = location(graph, arrival.via)?;
        callers.push(ImpactEntry {
            caller,
            distance,
            test: graph.is_test_file(file),
            via: Via {
                name: via.name,
                file_path: via.file_path,
                line: via.line,
            },
        });
    }
    callers.sort_by(|a, b| {
        (
            a.distance,
            &a.caller.file_path,
            a.caller.line,
            &a.caller.name,
            a.caller.call_line,
        )
            .cmp(&(
                b.distance,
                &b.caller.file_path,
                b.caller.line,
                &b.caller.name,
                b.caller.call_line,
            ))
    });
    let omitted = callers.len().saturating_sub(limit);
    callers.truncate(limit);
    Some(ImpactGroup {
        definition,
        callers,
        omitted,
    })
}

/// Transitive callers of the target, nearest first, down to `depth` hops
/// along edges of at least `min_confidence`.
pub fn impact(
    graph: &CallGraph,
    target: &SymbolTarget,
    options: &ImpactOptions,
) -> Result<ImpactResult, String> {
    let (depth, min_confidence, limit) = options.validate()?;
    let mut result = ImpactResult {
        target: target.clone(),
        depth,
        min_confidence,
        limit,
        groups: Vec::new(),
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
        .filter_map(|&id| group(graph, id, depth, min_confidence, limit))
        .collect();
    if result.groups.is_empty() {
        result.message = Some(match target {
            SymbolTarget::Name(name) => format!("No definition found for `{name}`."),
            SymbolTarget::Location { file_path, line } => no_symbol_message(file_path, *line),
        });
    }
    Ok(result)
}
