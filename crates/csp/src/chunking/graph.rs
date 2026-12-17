//! Graph-fact extraction (#132): call sites and imports read from the tree the
//! chunker already parsed, with one more query per language.
//!
//! The graph query is the grammar's bundled tags query with only its
//! `@reference.call` patterns kept, plus a csp supplement
//! (`queries/csp-graph-<grammar>.scm`) that adds the call captures the bundled
//! query lacks (C, C++, C#, Swift) and `@import` captures. A call is a match
//! with a `@reference.call` capture and a `@name`; an import is an `@import`
//! capture's text.

use std::collections::HashSet;

use tree_sitter::{CaptureQuantifier, Language, Query, QueryCursor, StreamingIterator, Tree};

use super::core::warn_once;
use crate::graph::{CallSite, GraphSymbol};

/// csp's graph supplements, keyed by grammar name.
const GRAPH_SUPPLEMENTS: [(&str, &str); 16] = [
    ("c", include_str!("queries/csp-graph-c.scm")),
    ("cpp", include_str!("queries/csp-graph-cpp.scm")),
    ("csharp", include_str!("queries/csp-graph-csharp.scm")),
    ("elixir", include_str!("queries/csp-graph-elixir.scm")),
    ("go", include_str!("queries/csp-graph-go.scm")),
    ("java", include_str!("queries/csp-graph-java.scm")),
    (
        "javascript",
        include_str!("queries/csp-graph-javascript.scm"),
    ),
    ("kotlin", include_str!("queries/csp-graph-kotlin.scm")),
    ("lua", include_str!("queries/csp-graph-lua.scm")),
    ("python", include_str!("queries/csp-graph-python.scm")),
    ("ruby", include_str!("queries/csp-graph-ruby.scm")),
    ("rust", include_str!("queries/csp-graph-rust.scm")),
    ("scala", include_str!("queries/csp-graph-scala.scm")),
    ("swift", include_str!("queries/csp-graph-swift.scm")),
    (
        "typescript",
        include_str!("queries/csp-graph-typescript.scm"),
    ),
    ("tsx", include_str!("queries/csp-graph-typescript.scm")),
];

/// A compiled graph query reduced to what extraction reads.
pub(super) struct GraphQuery {
    query: Query,
    name: Option<u32>,
    call: Option<u32>,
    import: Option<u32>,
}

/// A symbol with the byte range of its whole definition, as definition
/// extraction found it; [`extract_graph`] turns these into [`GraphSymbol`]s.
#[derive(Debug, Clone)]
pub(super) struct SymbolSpan {
    pub(super) name: String,
    pub(super) kind: &'static str,
    pub(super) line: u32,
    pub(super) start_byte: usize,
    pub(super) end_byte: usize,
    pub(super) start_line: u32,
    pub(super) end_line: u32,
}

/// The graph query source: `bundled` (the grammar's tags query, when it has
/// one) followed by the csp supplement for `language` or its grammar name.
/// `None` when neither exists.
pub(super) fn graph_query_source(
    language: &str,
    grammar_name: &str,
    bundled: Option<&str>,
) -> Option<String> {
    let supplement = GRAPH_SUPPLEMENTS
        .iter()
        .find(|(name, _)| *name == language || *name == grammar_name)
        .map(|(_, source)| *source);
    match (bundled, supplement) {
        (None, None) => None,
        (Some(base), None) => Some(base.to_string()),
        (None, Some(extra)) => Some(extra.to_string()),
        (Some(base), Some(extra)) => Some(format!("{base}\n{extra}")),
    }
}

/// Compile `source`, keeping only the patterns with a `@reference.call` or
/// `@import` capture. A source that fails to compile is reported once and
/// leaves the language without graph facts beyond its symbols.
pub(super) fn compile_graph_source(
    language: &str,
    source: &str,
    grammar: &Language,
) -> Option<GraphQuery> {
    let mut query = match Query::new(grammar, source) {
        Ok(query) => query,
        Err(err) => {
            warn_once(
                &format!("graph:{language}"),
                &format!(
                    "csp: could not compile the call-graph query for '{language}': {err}. \
                     Its files get no call edges."
                ),
            );
            return None;
        }
    };
    let call = query.capture_index_for_name("reference.call");
    let import = query.capture_index_for_name("import");
    let mut any_pattern = false;
    for pattern in 0..query.pattern_count() {
        let keeps = query
            .capture_quantifiers(pattern)
            .iter()
            .enumerate()
            .any(|(index, q)| {
                *q != CaptureQuantifier::Zero && [call, import].contains(&Some(index as u32))
            });
        if keeps {
            any_pattern = true;
        } else {
            query.disable_pattern(pattern);
        }
    }
    if !any_pattern {
        return None;
    }
    let name = query.capture_index_for_name("name");
    Some(GraphQuery {
        query,
        name,
        call,
        import,
    })
}

fn line_of(row: usize) -> u32 {
    u32::try_from(row + 1).unwrap_or(u32::MAX)
}

impl SymbolSpan {
    pub(super) fn new(
        name: String,
        kind: &'static str,
        name_node: tree_sitter::Node,
        def: tree_sitter::Node,
    ) -> Self {
        Self {
            name,
            kind,
            line: line_of(name_node.start_position().row),
            start_byte: def.start_byte(),
            end_byte: def.end_byte(),
            start_line: line_of(def.start_position().row),
            end_line: line_of(def.end_position().row),
        }
    }
}

/// The innermost of `spans` (sorted by start byte) whose range contains `byte`.
fn innermost(spans: &[SymbolSpan], byte: usize) -> Option<u32> {
    let before = spans.partition_point(|s| s.start_byte <= byte);
    (0..before)
        .rev()
        .find(|&i| spans[i].end_byte > byte)
        .and_then(|i| u32::try_from(i).ok())
}

/// The file's symbols (from `spans`, put in source order) and, when the
/// grammar has a graph query, its call sites and imports.
pub(super) fn extract_graph(
    graph: Option<&GraphQuery>,
    tree: &Tree,
    text: &str,
    mut spans: Vec<SymbolSpan>,
) -> (Vec<GraphSymbol>, Vec<CallSite>, Vec<String>) {
    spans.sort_by(|a, b| {
        a.start_byte
            .cmp(&b.start_byte)
            .then(b.end_byte.cmp(&a.end_byte))
    });
    let symbols = spans
        .iter()
        .enumerate()
        .map(|(i, span)| GraphSymbol {
            name: span.name.clone(),
            kind: span.kind.to_string(),
            line: span.line,
            start_line: span.start_line,
            end_line: span.end_line,
            parent: innermost(&spans[..i], span.start_byte),
            owner: None,
        })
        .collect();
    let Some(graph) = graph else {
        return (symbols, Vec::new(), Vec::new());
    };

    let mut calls = Vec::new();
    let mut imports: Vec<String> = Vec::new();
    let mut seen_calls: HashSet<usize> = HashSet::new();
    let mut seen_imports: HashSet<String> = HashSet::new();
    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(&graph.query, tree.root_node(), text.as_bytes());
    while let Some(found) = matches.next() {
        let capture =
            |index: Option<u32>| index.and_then(|ix| found.captures.iter().find(|c| c.index == ix));
        if let Some(import) = capture(graph.import) {
            if let Ok(spec) = import.node.utf8_text(text.as_bytes()) {
                let spec = spec.trim();
                if !spec.is_empty() && seen_imports.insert(spec.to_string()) {
                    imports.push(spec.to_string());
                }
            }
        }
        let (Some(call), Some(name)) = (capture(graph.call), capture(graph.name)) else {
            continue;
        };
        // One name node can match several patterns; the first match wins.
        if !seen_calls.insert(name.node.start_byte()) {
            continue;
        }
        let Ok(called) = name.node.utf8_text(text.as_bytes()) else {
            continue;
        };
        let site = CallSite {
            name: called.to_string(),
            line: line_of(name.node.start_position().row),
            caller: innermost(&spans, call.node.start_byte()),
            qualifier: None,
        };
        calls.push((name.node.start_byte(), site));
    }
    calls.sort_by_key(|(byte, _)| *byte);
    (
        symbols,
        calls.into_iter().map(|(_, site)| site).collect(),
        imports,
    )
}

#[cfg(test)]
mod tests;
