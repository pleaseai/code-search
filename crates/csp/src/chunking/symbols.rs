//! Experimental symbol-level candidates (#131, FR-5): index each definition of
//! at most [`MAX_SYMBOL_LINES`] lines, with its leading comments, as one chunk,
//! the unit entire-graph indexes. Off by default; the `symbols` benchmark
//! variant turns it on to measure it against the default chunking.
//!
//! The rest of the file keeps the default AST boundaries minus the candidate
//! spans, so a definition longer than the limit chunks as today while the
//! definitions inside it can still become candidates.

use std::sync::atomic::{AtomicBool, Ordering};

use tree_sitter::{Node, QueryCursor, StreamingIterator, Tree};

use super::core::{ChunkBoundary, TagsQuery};

/// Longest definition, in lines (its leading comments included), that becomes
/// one candidate.
pub const MAX_SYMBOL_LINES: usize = 80;

static SYMBOL_CANDIDATES: AtomicBool = AtomicBool::new(false);

/// Turn symbol-level candidates on or off for every later chunking call in
/// this process. Experimental: only the benchmark harness sets it.
pub fn set_symbol_candidates(enabled: bool) {
    SYMBOL_CANDIDATES.store(enabled, Ordering::SeqCst);
}

/// Whether [`set_symbol_candidates`] turned the mode on.
pub fn symbol_candidates_enabled() -> bool {
    SYMBOL_CANDIDATES.load(Ordering::SeqCst)
}

/// Byte boundaries with every qualifying definition as its own candidate and
/// the remaining text cut from `base`. Pieces of `base` left holding only
/// whitespace are dropped.
pub(super) fn symbol_boundaries(
    tags: &TagsQuery,
    tree: &Tree,
    text: &str,
    base: &[ChunkBoundary],
) -> Vec<ChunkBoundary> {
    let spans = candidate_spans(tags, tree, text);
    if spans.is_empty() {
        return base.to_vec();
    }
    let mut out = spans.clone();
    for boundary in base {
        let mut cursor = boundary.start;
        for span in spans
            .iter()
            .filter(|s| s.end > boundary.start && s.start < boundary.end)
        {
            if span.start > cursor {
                push_piece(&mut out, text, cursor, span.start);
            }
            cursor = cursor.max(span.end);
        }
        if cursor < boundary.end {
            push_piece(&mut out, text, cursor, boundary.end);
        }
    }
    out.sort_by_key(|b| (b.start, b.end));
    out
}

fn push_piece(out: &mut Vec<ChunkBoundary>, text: &str, start: usize, end: usize) {
    if text.get(start..end).is_some_and(|s| !s.trim().is_empty()) {
        out.push(ChunkBoundary { start, end });
    }
}

/// The outermost non-overlapping definition spans of at most
/// [`MAX_SYMBOL_LINES`] lines, sorted by start.
fn candidate_spans(tags: &TagsQuery, tree: &Tree, text: &str) -> Vec<ChunkBoundary> {
    let mut spans = Vec::new();
    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(&tags.query, tree.root_node(), text.as_bytes());
    while let Some(found) = matches.next() {
        let Some(node) = found
            .captures
            .iter()
            .find(|c| matches!(tags.kinds.get(c.index as usize), Some(Some(_))))
            .map(|c| c.node)
        else {
            continue;
        };
        let anchor = statement_anchor(node);
        let first = leading_comments(anchor);
        let lines = anchor.end_position().row - first.start_position().row + 1;
        if lines <= MAX_SYMBOL_LINES {
            spans.push(ChunkBoundary {
                start: first.start_byte(),
                end: anchor.end_byte(),
            });
        }
    }
    // Longest first at each start, so a container is kept over what it holds.
    spans.sort_by(|a, b| a.start.cmp(&b.start).then(b.end.cmp(&a.end)));
    let mut selected: Vec<ChunkBoundary> = Vec::new();
    for span in spans {
        if selected.last().is_none_or(|last| span.start >= last.end) {
            selected.push(span);
        }
    }
    selected
}

/// The statement a definition node stands for: climb through wrappers whose
/// only other named children are decorators or annotations (`export`,
/// `const f = …`, `@decorator`), stopping below the root.
fn statement_anchor(node: Node<'_>) -> Node<'_> {
    let mut anchor = node;
    while let Some(parent) = anchor.parent() {
        if parent.parent().is_none() {
            break;
        }
        let mut walker = parent.walk();
        let only_decorations = parent
            .named_children(&mut walker)
            .filter(|c| c.id() != anchor.id())
            .all(|c| is_decoration(c.kind()));
        if !only_decorations {
            break;
        }
        anchor = parent;
    }
    anchor
}

fn is_decoration(kind: &str) -> bool {
    kind.contains("decorator") || kind.contains("annotation") || kind.contains("attribute")
}

/// The first of the comments directly above `anchor` (no blank line between),
/// or `anchor` itself.
fn leading_comments(anchor: Node<'_>) -> Node<'_> {
    let mut first = anchor;
    while let Some(prev) = first.prev_sibling() {
        let adjacent = first.start_position().row <= prev.end_position().row + 1;
        if prev.kind().contains("comment") && adjacent {
            first = prev;
        } else {
            break;
        }
    }
    first
}
