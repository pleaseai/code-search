//! AST-based chunker with a line-based fallback. Port of semble
//! `chunking/core.py`.
//!
//! The merge algorithm is generic over [`AstNode`] so it can be unit-tested with
//! mock nodes; in production it is driven by [`tree_sitter::Node`] via [`TsNode`].
//! Grammars come from [`tree_sitter_language_pack`] (306 languages, full upstream
//! parity — semble uses the Python `tree_sitter_language_pack`; see ADR-0004).
//! Parsers are fetched from GitHub releases on first use and cached on disk; a
//! language with no available grammar — or an offline fetch failure — makes
//! [`language_for`] return `None`, so [`chunk`] returns `None` and callers fall
//! back to [`chunk_lines`], exactly the upstream behavior when the language pack
//! has no parser for the language.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

use tree_sitter::{
    CaptureQuantifier, Language, Parser, Query, QueryCursor, StreamingIterator, Tree,
};

use super::graph::{
    compile_graph_source, extract_graph, graph_query_source, GraphQuery, SymbolSpan,
};
use crate::graph::FileGraph;
use crate::types::Definition;

pub const RECURSION_DEPTH: usize = 500;
pub const MIN_CHUNK_SIZE: usize = 50;

/// Languages we've already warned about failing to resolve, so a polyglot
/// offline index degrades quietly after the first notice per language.
static WARNED_LANGUAGES: LazyLock<Mutex<HashSet<String>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

/// A resolved grammar plus the lock that serializes parsing with it.
#[derive(Clone)]
struct Grammar {
    language: Language,
    /// Some grammars' external scanners keep process-global mutable state (the
    /// language pack serializes all parsing for that reason; upstream sidesteps
    /// it with worker processes). One lock per grammar keeps a scanner from
    /// ever running concurrently with itself while different languages still
    /// parse in parallel. Shared by every alias that resolves to the grammar.
    parse_lock: Arc<Mutex<()>>,
    /// The grammar's compiled tags query, or `None` when it has none, it does
    /// not compile, or it marks no definition kind csp uses: then chunks of
    /// this language carry no extracted definitions (keyword-pattern fallback).
    tags: Option<Arc<TagsQuery>>,
    /// The grammar's call-graph query (#132), or `None` when it has no call
    /// or import captures: then its files record symbols but no calls.
    graph: Option<Arc<GraphQuery>>,
}

/// The `@definition.<kind>` kinds that count as definitions (#131): types,
/// callables and namespaces. Constants, variables, fields, properties and
/// parameters are left out; a variable that binds a function (JavaScript's
/// `const f = () => {}`) is captured as `definition.function` by the query.
const DEFINITION_KINDS: [&str; 16] = [
    "class",
    "constructor",
    "enum",
    "extension",
    "function",
    "interface",
    "macro",
    "method",
    "mixin",
    "module",
    "namespace",
    "object",
    "struct",
    "trait",
    "type",
    "union",
];

/// tree-sitter-typescript's own `tags.scm`, which upstream runs on top of the
/// JavaScript one; the language pack bundles neither for TypeScript.
const TYPESCRIPT_TAGS: &str = include_str!("queries/typescript-tags.scm");

/// csp's supplements (#131): definition forms the keyword pattern recognises
/// (`type`, `enum`, `record`, `namespace`, an abstract `def`, ...) that the
/// grammar's bundled tags query misses, so extraction never knows less than
/// the fallback it replaces. Keyed by grammar name; appended to its query.
const SUPPLEMENTS: [(&str, &str); 6] = [
    ("typescript", include_str!("queries/csp-typescript.scm")),
    ("tsx", include_str!("queries/csp-typescript.scm")),
    ("java", include_str!("queries/csp-java.scm")),
    ("scala", include_str!("queries/csp-scala.scm")),
    ("csharp", include_str!("queries/csp-csharp.scm")),
    ("cpp", include_str!("queries/csp-cpp.scm")),
];

/// A compiled tags query reduced to what definition extraction reads.
pub(super) struct TagsQuery {
    pub(super) query: Query,
    /// Capture index of `@name`.
    name: u32,
    /// Per capture index, the definition kind when it is a
    /// `@definition.<kind>` capture for one of [`DEFINITION_KINDS`].
    pub(super) kinds: Vec<Option<&'static str>>,
}

/// Grammars resolved so far, keyed by the requested language name.
/// [`tree_sitter_language_pack::get_language`] takes a global lock on every
/// call, so caching keeps parallel indexing from contending on it per file.
/// Failures are not cached, so a transient download error is retried on the
/// next call, as before.
static GRAMMARS: LazyLock<Mutex<HashMap<String, Grammar>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Parse locks keyed by the grammar's own name, so aliases of one grammar
/// (e.g. `shell` and `bash`) share a lock.
static PARSE_LOCKS: LazyLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Lock `mutex`, recovering the data from a poisoned lock: every value guarded
/// here stays consistent even if a holder panicked.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The cached [`Grammar`] for `language`, resolving it on first use. The cache
/// lock is not held across the resolve (which may download a parser), so a slow
/// fetch for one language does not stall the others; two threads racing on the
/// same language both resolve it and the first insert wins.
fn grammar_for(language: &str) -> Option<Grammar> {
    if let Some(cached) = lock(&GRAMMARS).get(language) {
        return Some(cached.clone());
    }
    let resolved = resolve_language(language)?;
    let lock_key = resolved.name().unwrap_or(language).to_string();
    let parse_lock = lock(&PARSE_LOCKS)
        .entry(lock_key.clone())
        .or_default()
        .clone();
    let tags = compile_tags(language, &lock_key, &resolved).map(Arc::new);
    let graph = compile_graph(language, &lock_key, &resolved).map(Arc::new);
    let grammar = Grammar {
        language: resolved,
        parse_lock,
        tags,
        graph,
    };
    Some(
        lock(&GRAMMARS)
            .entry(language.to_string())
            .or_insert(grammar)
            .clone(),
    )
}

/// Resolve a semble language name (the values in
/// [`crate::indexing::files`]'s `EXTENSION_TO_LANGUAGE`) to a tree-sitter grammar
/// from the language pack, or `None` when the pack has no grammar for it.
///
/// This calls [`tree_sitter_language_pack::get_language`], which downloads the
/// parser from GitHub releases on first use and caches it on disk; later calls
/// hit the in-process registry. A network failure (offline) or an unknown
/// language degrades to `None` → line chunking, with a one-time stderr warning
/// per language so the cause is visible without spamming a polyglot index. Use
/// [`is_supported_language`] (a metadata-only check) when you only need to know
/// whether a grammar *exists* without triggering a download. A resolved
/// grammar is cached per language for the rest of the process.
pub fn language_for(language: &str) -> Option<Language> {
    grammar_for(language).map(|grammar| grammar.language)
}

/// Uncached [`language_for`]: one language-pack lookup, warning once per
/// language on failure.
fn resolve_language(language: &str) -> Option<Language> {
    match tree_sitter_language_pack::get_language(language) {
        Ok(lang) => Some(lang),
        Err(err) => {
            // Don't swallow the error silently: warn once per language, then
            // fall back to line chunking (the caller treats `None` that way).
            if let Ok(mut warned) = WARNED_LANGUAGES.lock() {
                if warned.insert(language.to_string()) {
                    eprintln!(
                        "csp: could not load tree-sitter grammar for '{language}': {err}. \
                         Falling back to line-based chunking for this language."
                    );
                }
            }
            None
        }
    }
}

/// The tags query source for `language` (falling back to the grammar's own
/// name, `grammar_name`, for an alias): the pack's bundled `tags.scm`, or for
/// TypeScript and TSX the JavaScript query plus [`TYPESCRIPT_TAGS`], as
/// tree-sitter-typescript composes them.
pub(super) fn tags_query_source(language: &str, grammar_name: &str) -> Option<Cow<'static, str>> {
    let names = [language, grammar_name];
    let base: Cow<'static, str> = if names.iter().any(|n| matches!(*n, "typescript" | "tsx")) {
        let javascript = tree_sitter_language_pack::get_tags_query("javascript")?;
        Cow::Owned(format!("{javascript}\n{TYPESCRIPT_TAGS}"))
    } else {
        Cow::Borrowed(
            tree_sitter_language_pack::get_tags_query(language)
                .or_else(|| tree_sitter_language_pack::get_tags_query(grammar_name))?,
        )
    };
    match SUPPLEMENTS.iter().find(|(name, _)| names.contains(name)) {
        Some((_, extra)) => Some(Cow::Owned(format!("{base}\n{extra}"))),
        None => Some(base),
    }
}

/// Compile the tags query for `language`, keeping only the patterns that
/// capture a definition csp uses. A query that fails to compile is reported
/// once and disables extraction for the language; indexing carries on with
/// the keyword-pattern fallback.
fn compile_tags(language: &str, grammar_name: &str, grammar: &Language) -> Option<TagsQuery> {
    let source = tags_query_source(language, grammar_name)?;
    compile_tags_source(language, &source, grammar)
}

/// Print `message` to stderr the first time `key` is seen in this process.
pub(super) fn warn_once(key: &str, message: &str) {
    if lock(&WARNED_LANGUAGES).insert(key.to_string()) {
        eprintln!("{message}");
    }
}

/// Compile the call-graph query for `language` (#132): the bundled tags query
/// (before csp's definition supplements) plus csp's graph supplement.
fn compile_graph(language: &str, grammar_name: &str, grammar: &Language) -> Option<GraphQuery> {
    let bundled = if [language, grammar_name]
        .iter()
        .any(|n| matches!(*n, "typescript" | "tsx"))
    {
        tree_sitter_language_pack::get_tags_query("javascript")
    } else {
        tree_sitter_language_pack::get_tags_query(language)
            .or_else(|| tree_sitter_language_pack::get_tags_query(grammar_name))
    };
    let source = graph_query_source(language, grammar_name, bundled)?;
    compile_graph_source(language, &source, grammar)
}

/// [`compile_tags`] for an explicit query `source`.
pub(super) fn compile_tags_source(
    language: &str,
    source: &str,
    grammar: &Language,
) -> Option<TagsQuery> {
    let mut query = match Query::new(grammar, source) {
        Ok(query) => query,
        Err(err) => {
            warn_once(
                &format!("tags:{language}"),
                &format!(
                    "csp: could not compile the tags query for '{language}': {err}. \
                     Definition boosts fall back to keyword matching for this language."
                ),
            );
            return None;
        }
    };
    let name = query.capture_index_for_name("name")?;
    let kinds: Vec<Option<&'static str>> = query
        .capture_names()
        .iter()
        .map(|capture| {
            let kind = capture.strip_prefix("definition.")?;
            DEFINITION_KINDS.iter().copied().find(|k| *k == kind)
        })
        .collect();
    let mut any_pattern = false;
    for pattern in 0..query.pattern_count() {
        let quantifiers = query.capture_quantifiers(pattern);
        let defines = kinds
            .iter()
            .zip(quantifiers)
            .any(|(kind, q)| kind.is_some() && *q != CaptureQuantifier::Zero);
        if defines {
            any_pattern = true;
        } else {
            // References and excluded kinds: skip them while matching.
            query.disable_pattern(pattern);
        }
    }
    if !any_pattern {
        return None;
    }
    // Leading doc comments are captured as `@doc`; extraction never reads them.
    query.disable_capture("doc");
    Some(TagsQuery { query, name, kinds })
}

/// Each byte-offset boundary's definitions: every match of `tags` whose
/// `@name` starts inside the boundary, once per name node, ordered by line
/// then name.
#[cfg(test)]
fn extract_definitions(
    tags: &TagsQuery,
    tree: &Tree,
    text: &str,
    byte_boundaries: &[ChunkBoundary],
) -> Vec<Vec<Definition>> {
    extract_symbols(tags, tree, text, byte_boundaries).0
}

/// [`extract_definitions`], also returning each extracted definition with the
/// range of its whole definition node, for the call graph (#132).
pub(super) fn extract_symbols(
    tags: &TagsQuery,
    tree: &Tree,
    text: &str,
    byte_boundaries: &[ChunkBoundary],
) -> (Vec<Vec<Definition>>, Vec<SymbolSpan>) {
    let mut per_chunk: Vec<Vec<Definition>> = vec![Vec::new(); byte_boundaries.len()];
    let mut spans: Vec<SymbolSpan> = Vec::new();
    let mut seen: HashSet<usize> = HashSet::new();
    let is_cpp = tree.language().name() == Some("cpp");
    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(&tags.query, tree.root_node(), text.as_bytes());
    while let Some(found) = matches.next() {
        let mut kind = None;
        let mut name = None;
        for capture in found.captures {
            if capture.index == tags.name {
                name = Some(capture.node);
            } else if let Some(Some(k)) = tags.kinds.get(capture.index as usize) {
                kind = Some((*k, capture.node));
            }
        }
        let (Some((kind, def_node)), Some(node)) = (kind, name) else {
            continue;
        };
        let start = node.start_byte();
        // One name node can match several patterns (Rust captures a method
        // both as `method` and `function`); the first match wins.
        if !seen.insert(start) {
            continue;
        }
        let slot = byte_boundaries.partition_point(|b| b.end <= start);
        if byte_boundaries.get(slot).is_none_or(|b| b.start > start) {
            continue;
        }
        let Ok(name) = node.utf8_text(text.as_bytes()) else {
            continue;
        };
        let definition = matches!(kind, "function" | "method")
            .then(|| c_function_definition(def_node))
            .flatten();
        let span_node = definition
            .or_else(|| {
                (kind == "method")
                    .then(|| swift_member(node, def_node))
                    .flatten()
            })
            .unwrap_or(def_node);
        // A C++ `T x(args);` in a function body parses as a prototype, so it
        // keeps its chunk `Definition` but is no graph symbol.
        if !(is_cpp && is_local_object_declaration(def_node)) {
            let mut span = SymbolSpan::new(name.to_string(), kind, node, span_node);
            span.owner = super::graph::scope_owner(node, def_node, text);
            // A C++ declarator with no function body around it is a
            // prototype or a member declaration.
            span.declaration = is_cpp
                && matches!(kind, "function" | "method")
                && def_node.kind() == "function_declarator"
                && definition.is_none();
            if is_cpp && matches!(kind, "function" | "method") {
                span.signature = super::cpp_signature::cpp_signature(def_node, text.as_bytes());
            }
            spans.push(span);
        }
        per_chunk[slot].push(Definition {
            name: name.to_string(),
            kind: kind.to_string(),
            line: u32::try_from(node.start_position().row + 1).unwrap_or(u32::MAX),
        });
    }
    for definitions in &mut per_chunk {
        definitions.sort_by(|a, b| a.line.cmp(&b.line).then_with(|| a.name.cmp(&b.name)));
    }
    (per_chunk, spans)
}

/// Whether the C++ `function_declarator` `def` is a `T x(args);` object
/// declaration inside a function body, which the grammar reads as a prototype:
/// its `declaration` sits under a `compound_statement` at any depth.
pub(super) fn is_local_object_declaration(def: tree_sitter::Node) -> bool {
    def.kind() == "function_declarator"
        && def.parent().is_some_and(|p| p.kind() == "declaration")
        && has_ancestor(def, "compound_statement")
}

/// Whether some ancestor of `node` has the given kind.
pub(super) fn has_ancestor(node: tree_sitter::Node, kind: &str) -> bool {
    let mut cur = node.parent();
    while let Some(n) = cur {
        if n.kind() == kind {
            return true;
        }
        cur = n.parent();
    }
    false
}

/// The Swift member declaration that holds the method name `name`, when the
/// tags query captured the whole type `def` as the method's definition (its
/// `class_declaration` and `protocol_declaration` method patterns do), so the
/// method spans its own declaration and not its type's (#293). The Swift
/// grammar carries no language name, so the node kinds identify it.
fn swift_member<'t>(
    name: tree_sitter::Node<'t>,
    def: tree_sitter::Node<'t>,
) -> Option<tree_sitter::Node<'t>> {
    if !matches!(def.kind(), "class_declaration" | "protocol_declaration") {
        return None;
    }
    let mut member = name;
    while let Some(parent) = member.parent() {
        if parent.id() == def.id() {
            return None;
        }
        if matches!(parent.kind(), "class_body" | "protocol_body") {
            return parent
                .parent()
                .is_some_and(|owner| owner.id() == def.id())
                .then_some(member);
        }
        member = parent;
    }
    None
}

/// The `function_definition` whose declarator is the C/C++ `function_declarator`
/// `def`, so a function's span covers its body. A prototype and a declarator
/// inside a parameter list have no such definition and give `None`. The walk
/// also steps through a parent `function_declarator` when the node is its
/// `declarator` (a function returning a function pointer), never its `parameters`.
fn c_function_definition(def: tree_sitter::Node) -> Option<tree_sitter::Node> {
    if def.kind() != "function_declarator" {
        return None;
    }
    let mut top = def;
    while let Some(parent) = top.parent() {
        let wrapper = matches!(
            parent.kind(),
            "pointer_declarator"
                | "reference_declarator"
                | "parenthesized_declarator"
                | "attributed_declarator"
        );
        let returns_fn_ptr = parent.kind() == "function_declarator"
            && parent
                .child_by_field_name("declarator")
                .is_some_and(|d| d.id() == top.id());
        if !wrapper && !returns_fn_ptr {
            break;
        }
        top = parent;
    }
    let parent = top.parent().filter(|p| p.kind() == "function_definition")?;
    (parent.child_by_field_name("declarator")?.id() == top.id()).then_some(parent)
}

/// A half-open `[start, end)` boundary in character offsets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChunkBoundary {
    pub start: usize,
    pub end: usize,
}

/// The minimal structural shape of a tree-sitter node the chunker depends on.
pub trait AstNode: Sized {
    fn start_byte(&self) -> usize;
    fn end_byte(&self) -> usize;
    fn children(&self) -> Vec<Self>;
}

/// Check whether the language pack knows a grammar for `language`.
///
/// This is a metadata-only lookup ([`tree_sitter_language_pack::has_language`],
/// resolving aliases) — unlike [`language_for`] it does **not** download the
/// parser, so [`crate::chunking::source::chunk_source`] can gate AST chunking
/// cheaply before paying for a fetch. A recognized language can still fall back
/// to line chunking later if the actual download fails (e.g. offline).
pub fn is_supported_language(language: &str) -> bool {
    tree_sitter_language_pack::has_language(language)
}

/// [`AstNode`] adapter over a real [`tree_sitter::Node`]. `Node` is `Copy` and
/// carries the tree's lifetime, so children are collected via a transient cursor.
struct TsNode<'tree>(tree_sitter::Node<'tree>);

impl<'tree> AstNode for TsNode<'tree> {
    fn start_byte(&self) -> usize {
        self.0.start_byte()
    }
    fn end_byte(&self) -> usize {
        self.0.end_byte()
    }
    fn children(&self) -> Vec<Self> {
        let mut cursor = self.0.walk();
        self.0.children(&mut cursor).map(TsNode).collect()
    }
}

/// Convert a UTF-8 byte offset into a character offset (Python parity:
/// `len(as_bytes[:offset].decode("utf-8"))`). Floors to the nearest char
/// boundary so a mid-codepoint offset can't panic.
fn byte_to_char(text: &str, byte: usize) -> usize {
    let mut b = byte.min(text.len());
    while b > 0 && !text.is_char_boundary(b) {
        b -= 1;
    }
    text[..b].chars().count()
}

/// Merge adjacent chunks up to the desired length.
pub fn merge_adjacent_chunks(
    chunks: &[ChunkBoundary],
    desired_length: usize,
) -> Vec<ChunkBoundary> {
    if chunks.is_empty() {
        return Vec::new();
    }

    let mut merged = Vec::new();
    let first = chunks[0];
    let mut current_start = first.start;
    let mut current_end = first.end;
    let mut current_length = current_end.saturating_sub(current_start);

    for group in &chunks[1..] {
        let length = group.end.saturating_sub(group.start);
        if current_length + length > desired_length {
            merged.push(ChunkBoundary {
                start: current_start,
                end: current_end,
            });
            current_start = group.start;
            current_end = group.end;
            current_length = length;
            continue;
        }
        current_end = group.end;
        current_length += length;
    }

    merged.push(ChunkBoundary {
        start: current_start,
        end: current_end,
    });
    merged
}

/// Recursively merge and split nodes.
pub fn merge_node_inner<N: AstNode>(
    node: &N,
    desired_length: usize,
    depth: usize,
) -> Vec<ChunkBoundary> {
    let children = node.children();

    let whole = ChunkBoundary {
        start: node.start_byte(),
        end: node.end_byte(),
    };

    // No children → only option is the node itself.
    if children.is_empty() {
        return vec![whole];
    }
    let length = node.end_byte().saturating_sub(node.start_byte());
    // Guard pathological recursion, and don't recurse into short nodes.
    if depth > RECURSION_DEPTH || length < MIN_CHUNK_SIZE {
        return vec![whole];
    }

    let mut groups = Vec::new();
    let mut index = 0;
    while index < children.len() {
        let child = &children[index];
        let start = child.start_byte();
        let mut end = child.end_byte();
        let mut run_length = end.saturating_sub(start);
        index += 1;

        // A single oversized child is split further.
        if run_length > desired_length {
            groups.extend(merge_node_inner(child, desired_length, depth + 1));
            continue;
        }

        // Extend the group with following children while they fit.
        while index < children.len() {
            let next = &children[index];
            let child_length = next.end_byte().saturating_sub(next.start_byte());
            if run_length + child_length > desired_length {
                break;
            }
            end = next.end_byte();
            run_length += child_length;
            index += 1;
        }

        groups.push(ChunkBoundary { start, end });
    }

    groups
}

/// Recursively turn nodes into chunks, then merge adjacent chunks.
pub fn merge_node<N: AstNode>(node: &N, desired_length: usize) -> Vec<ChunkBoundary> {
    let raw = merge_node_inner(node, desired_length, 0);
    merge_adjacent_chunks(&raw, desired_length)
}

/// Split `text` into lines, keeping each line's terminator. Lines break only
/// on `\n`, `\r\n` and bare `\r`.
///
/// This differs on purpose from upstream's Python `str.splitlines(keepends=True)`,
/// which also breaks on `\v`, `\f`, `\x1c`-`\x1e`, `\x85`, `\u2028` and
/// `\u2029`. csp keeps those characters inside the line, so for them a line
/// is what editors, `grep -n` and git count: line-fallback chunks start and
/// end on those lines, and a snippet cap counts them (this function is shared
/// with `utils::result_to_dict`). A bare `\r` is the exception: it splits
/// here, as it does upstream, although `grep -n` and git don't count it as a
/// line break. Chunk `start_line`/`end_line` count `\n` only, both here and
/// upstream.
pub fn split_lines_keep_ends(text: &str) -> Vec<&str> {
    if text.is_empty() {
        return Vec::new();
    }
    let bytes = text.as_bytes();
    let n = bytes.len();
    let mut lines = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < n {
        match bytes[i] {
            b'\n' => {
                lines.push(&text[start..i + 1]);
                i += 1;
                start = i;
            }
            b'\r' => {
                if i + 1 < n && bytes[i + 1] == b'\n' {
                    lines.push(&text[start..i + 2]);
                    i += 2;
                } else {
                    lines.push(&text[start..i + 1]);
                    i += 1;
                }
                start = i;
            }
            _ => i += 1,
        }
    }
    if start < n {
        lines.push(&text[start..]);
    }
    lines
}

/// Chunk source code by line (character offsets).
pub fn chunk_lines(text: &str, desired_length: usize) -> Vec<ChunkBoundary> {
    if text.trim().is_empty() {
        return Vec::new();
    }
    let mut lines_as_groups = Vec::new();
    let mut index = 0;
    for line in split_lines_keep_ends(text) {
        let len = line.chars().count();
        lines_as_groups.push(ChunkBoundary {
            start: index,
            end: index + len,
        });
        index += len;
    }
    merge_adjacent_chunks(&lines_as_groups, desired_length)
}

/// Chunk source via tree-sitter. Returns `Some(vec![])` for whitespace-only
/// input, and `None` when no grammar is bundled for `language` or parsing fails
/// (callers fall back to [`chunk_lines`]).
///
/// The merge runs on tree-sitter **byte** offsets (as upstream does), then each
/// boundary is converted to a **character** offset for the caller — matching
/// semble's `len(as_bytes[:n].decode("utf-8"))`.
pub fn chunk(text: &str, language: &str, desired_length: usize) -> Option<Vec<ChunkBoundary>> {
    try_chunk(text, language, desired_length).ok()
}

/// Why [`try_chunk`] produced no boundaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AstFailure {
    /// The grammar could not be loaded: unknown to the pack, not compiled into
    /// this build, or its download failed (e.g. offline).
    NoGrammar,
    /// The grammar loaded but the parser rejected it or returned no tree.
    Parse,
}

/// [`chunk`], reporting why AST chunking failed so callers can tell a missing
/// grammar (which may load later) from a parse failure.
pub fn try_chunk(
    text: &str,
    language: &str,
    desired_length: usize,
) -> Result<Vec<ChunkBoundary>, AstFailure> {
    chunk_tree(text, language, desired_length, false).map(|ast| ast.boundaries)
}

/// AST chunk boundaries plus the definitions each one holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AstChunks {
    /// Character-offset boundaries, as [`try_chunk`] returns them.
    pub boundaries: Vec<ChunkBoundary>,
    /// One list per boundary, or `None` when the language has no usable tags
    /// query (the definitions were not extracted).
    pub definitions: Option<Vec<Vec<Definition>>>,
    /// The file's call-graph facts (#132), extracted with the definitions;
    /// `None` exactly when `definitions` is. [`FileGraph::test`] is left
    /// `false`: only the caller knows the file's path.
    pub graph: Option<FileGraph>,
    /// The parse tree holds `ERROR` or `MISSING` nodes: the grammar did not
    /// read the whole text cleanly.
    pub has_error: bool,
}

/// [`try_chunk`], also extracting each chunk's definitions from the same parse
/// with the grammar's tags query (#131). A definition belongs to the chunk
/// that contains its name.
pub fn try_chunk_with_definitions(
    text: &str,
    language: &str,
    desired_length: usize,
) -> Result<AstChunks, AstFailure> {
    chunk_tree(text, language, desired_length, true)
}

/// Only the call-graph facts of `text` read with `language`'s grammar, from
/// the same chunk boundaries [`try_chunk_with_definitions`] would use; its
/// chunks and definitions are discarded. `Ok(None)` when the grammar has no
/// usable tags query or the text is blank.
pub fn try_graph(
    text: &str,
    language: &str,
    desired_length: usize,
) -> Result<Option<FileGraph>, AstFailure> {
    chunk_tree(text, language, desired_length, true).map(|ast| ast.graph)
}

fn chunk_tree(
    text: &str,
    language: &str,
    desired_length: usize,
    extract: bool,
) -> Result<AstChunks, AstFailure> {
    if text.trim().is_empty() {
        return Ok(AstChunks {
            boundaries: Vec::new(),
            definitions: None,
            graph: None,
            has_error: false,
        });
    }
    let grammar = grammar_for(language).ok_or(AstFailure::NoGrammar)?;
    let tree = parse(&grammar, text)?;
    let byte_boundaries = merge_node(&TsNode(tree.root_node()), desired_length);
    let (definitions, graph) = match (&grammar.tags, extract) {
        (Some(tags), true) => {
            let (definitions, graph) = file_graph(
                tags,
                grammar.graph.as_deref(),
                &tree,
                text,
                &byte_boundaries,
            );
            (Some(definitions), Some(graph))
        }
        _ => (None, None),
    };
    let boundaries = byte_boundaries
        .iter()
        .map(|b| ChunkBoundary {
            start: byte_to_char(text, b.start),
            end: byte_to_char(text, b.end),
        })
        .collect();
    Ok(AstChunks {
        boundaries,
        definitions,
        graph,
        has_error: tree.root_node().has_error(),
    })
}

/// Parse `text` with `grammar`, holding its parse lock.
fn parse(grammar: &Grammar, text: &str) -> Result<Tree, AstFailure> {
    // The scanner is created in `set_language`, used by `parse`, and
    // destroyed when the parser drops, so all three stay under the lock.
    let _guard = lock(&grammar.parse_lock);
    let mut parser = Parser::new();
    if parser.set_language(&grammar.language).is_err() {
        return Err(AstFailure::Parse);
    }
    parser.parse(text.as_bytes(), None).ok_or(AstFailure::Parse)
}

/// Each byte boundary's definitions and the file's call-graph facts, read from
/// `tree` with the grammar's tags and graph queries.
fn file_graph(
    tags: &TagsQuery,
    graph: Option<&GraphQuery>,
    tree: &Tree,
    text: &str,
    byte_boundaries: &[ChunkBoundary],
) -> (Vec<Vec<Definition>>, FileGraph) {
    let (definitions, spans) = extract_symbols(tags, tree, text, byte_boundaries);
    let facts = extract_graph(graph, tree, text, spans);
    let graph = FileGraph {
        cpp: false,
        test: false,
        symbols: facts.symbols,
        calls: facts.calls,
        imports: facts.imports,
        aliases: facts.aliases,
        bindings: facts.bindings,
    };
    (definitions, graph)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone)]
    struct FakeNode {
        start: usize,
        end: usize,
        children: Vec<FakeNode>,
    }

    impl AstNode for FakeNode {
        fn start_byte(&self) -> usize {
            self.start
        }
        fn end_byte(&self) -> usize {
            self.end
        }
        fn children(&self) -> Vec<Self> {
            self.children.clone()
        }
    }

    fn leaf(start: usize, end: usize) -> FakeNode {
        FakeNode {
            start,
            end,
            children: vec![],
        }
    }
    fn branch(start: usize, end: usize, children: Vec<FakeNode>) -> FakeNode {
        FakeNode {
            start,
            end,
            children,
        }
    }
    fn b(start: usize, end: usize) -> ChunkBoundary {
        ChunkBoundary { start, end }
    }

    #[test]
    fn constants_match_semble_defaults() {
        assert_eq!(RECURSION_DEPTH, 500);
        assert_eq!(MIN_CHUNK_SIZE, 50);
    }

    #[test]
    fn recognizes_expanded_language_set() {
        // The original curated set stays supported...
        for lang in [
            "rust",
            "python",
            "javascript",
            "typescript",
            "tsx",
            "go",
            "java",
            "c",
            "cpp",
            "ruby",
            "json",
            "bash",
            "html",
            "css",
        ] {
            assert!(is_supported_language(lang), "{lang} should be supported");
        }
        // ...plus the languages that used to fall through to line chunking and
        // now resolve to a language-pack grammar (full upstream parity). This is
        // a metadata-only check (`has_language`) — it does not download parsers.
        for lang in [
            "kotlin", "swift", "php", "scala", "lua", "csharp", "dart", "elixir", "haskell",
            "ocaml", "zig", "nix", "perl", "r", "julia", "clojure",
        ] {
            assert!(
                is_supported_language(lang),
                "{lang} should be supported by the language pack"
            );
        }
        assert!(!is_supported_language("not-a-real-language"));
    }

    // --- merge_adjacent_chunks ---

    #[test]
    fn merge_empty() {
        assert_eq!(merge_adjacent_chunks(&[], 100), vec![]);
    }

    #[test]
    fn merge_single_passthrough() {
        assert_eq!(merge_adjacent_chunks(&[b(0, 50)], 100), vec![b(0, 50)]);
    }

    #[test]
    fn merge_under_desired() {
        let input = [b(0, 30), b(30, 60), b(60, 80)];
        assert_eq!(merge_adjacent_chunks(&input, 100), vec![b(0, 80)]);
    }

    #[test]
    fn merge_keeps_separate_when_exceeds() {
        let input = [b(0, 60), b(60, 130)];
        assert_eq!(
            merge_adjacent_chunks(&input, 100),
            vec![b(0, 60), b(60, 130)]
        );
    }

    #[test]
    fn merge_greedily_packs() {
        let input = [b(0, 40), b(40, 80), b(80, 130), b(130, 160)];
        assert_eq!(
            merge_adjacent_chunks(&input, 100),
            vec![b(0, 80), b(80, 160)]
        );
    }

    // --- chunk_lines ---

    #[test]
    fn chunk_lines_empty() {
        assert_eq!(chunk_lines("", 100), vec![]);
    }

    #[test]
    fn chunk_lines_whitespace_only() {
        assert_eq!(chunk_lines("   \n\n\t  \n", 100), vec![]);
    }

    #[test]
    fn chunk_lines_short_single_chunk() {
        let src = "hello\nworld\n";
        let chunks = chunk_lines(src, 1500);
        assert_eq!(chunks, vec![b(0, src.chars().count())]);
    }

    #[test]
    fn chunk_lines_contiguous_cover() {
        let src: String = (0..200).map(|i| format!("line {i}\n")).collect();
        let chunks = chunk_lines(&src, 500);
        assert_eq!(chunks[0].start, 0);
        assert_eq!(chunks.last().unwrap().end, src.chars().count());
        for w in chunks.windows(2) {
            assert_eq!(w[1].start, w[0].end);
        }
    }

    #[test]
    fn chunk_lines_preserves_crlf() {
        let src = "a\r\nb\r\nc\r\n";
        assert_eq!(chunk_lines(src, 1500), vec![b(0, src.chars().count())]);
    }

    #[test]
    fn lines_break_only_on_newline_and_carriage_return() {
        // Intentional divergence from Python `str.splitlines` (#259): `\f`,
        // `\v`, `\x1c`, `\x85` and `\u2028` stay inside the line.
        let src = "a\x0cb\nc\x0bd\u{2028}e\r\nf\u{85}g\x1ch\ri";
        assert_eq!(
            split_lines_keep_ends(src),
            vec!["a\x0cb\n", "c\x0bd\u{2028}e\r\n", "f\u{85}g\x1ch\r", "i"]
        );
        assert_eq!(
            chunk_lines(src, 1),
            vec![b(0, 4), b(4, 11), b(11, 17), b(17, 18)]
        );
        // Chunk line numbers count `\n` only, so none of those characters
        // shift `end_line`.
        let chunks = crate::chunking::source::chunk_source(src, "foo.txt", None);
        assert_eq!((chunks[0].start_line, chunks[0].end_line), (1, 3));
    }

    // --- merge_node / merge_node_inner ---

    #[test]
    fn inner_single_boundary_for_leaf() {
        assert_eq!(merge_node_inner(&leaf(10, 60), 100, 0), vec![b(10, 60)]);
    }

    #[test]
    fn inner_no_recurse_below_min_chunk_size() {
        let root = branch(0, 40, vec![leaf(0, 20), leaf(20, 40)]);
        assert_eq!(merge_node_inner(&root, 100, 0), vec![b(0, 40)]);
    }

    #[test]
    fn inner_caps_recursion_depth() {
        let root = branch(0, 200, vec![leaf(0, 100), leaf(100, 200)]);
        assert_eq!(
            merge_node_inner(&root, 50, RECURSION_DEPTH + 1),
            vec![b(0, 200)]
        );
    }

    #[test]
    fn inner_groups_children_up_to_desired() {
        let root = branch(
            0,
            300,
            vec![leaf(0, 40), leaf(40, 80), leaf(80, 200), leaf(200, 300)],
        );
        assert_eq!(
            merge_node_inner(&root, 100, 0),
            vec![b(0, 80), b(80, 200), b(200, 300)]
        );
    }

    #[test]
    fn merge_node_merges_adjacent_inner_groups() {
        let root = branch(0, 150, vec![leaf(0, 30), leaf(30, 60), leaf(60, 150)]);
        assert_eq!(merge_node(&root, 100), vec![b(0, 60), b(60, 150)]);
    }

    // --- chunk (tree-sitter) ---

    #[test]
    fn chunk_whitespace_returns_empty() {
        assert_eq!(chunk("   \n\t\n", "typescript", 1500), Some(vec![]));
        assert_eq!(chunk("", "python", 1500), Some(vec![]));
    }

    #[test]
    fn chunk_returns_none_without_parser() {
        // An unknown language is rejected by the language pack's bundled manifest
        // without any network access, so `chunk` returns `None` → line fallback.
        assert_eq!(
            chunk("let x = 1\n", "__definitely_not_a_real_language__", 1500),
            None
        );
    }

    // The remaining `chunk(...)` tests parse real source, which makes the language
    // pack download the grammar from GitHub releases on first use (then cache it).
    // They are `#[ignore]`d so the default `cargo test` stays offline; run them
    // with `cargo test -- --ignored` where network is available.

    #[test]
    #[ignore = "downloads a tree-sitter grammar from GitHub releases"]
    fn chunk_parses_real_rust_into_covering_boundaries() {
        let src = "fn a() {\n    let x = 1;\n}\n\nfn b() {\n    let y = 2;\n}\n";
        let boundaries = chunk(src, "rust", 1500).expect("rust is supported → Some");
        assert!(!boundaries.is_empty());
        // Boundaries are character offsets within the source.
        let n = src.chars().count();
        for b in &boundaries {
            assert!(
                b.start <= b.end && b.end <= n,
                "boundary {b:?} out of range"
            );
        }
        // A small desired length splits the two functions into separate chunks.
        let split = chunk(src, "rust", 20).expect("Some");
        assert!(
            split.len() >= 2,
            "small desired_length should split: {split:?}"
        );
    }

    #[test]
    #[ignore = "downloads a tree-sitter grammar from GitHub releases"]
    fn concurrent_first_use_parses_with_the_grammar() {
        // Many threads hit an uncached grammar at the same moment. Go is resolved
        // by no other test here, so the process-wide cache starts cold for it.
        // Every thread must get the same AST split, which line chunking would
        // not produce for this source.
        let src = "func alpha() {\n\tx := 1\n\tprintln(x)\n}\n\nfunc beta() {\n\ty := 2\n\tprintln(y)\n}\n";
        let start = std::sync::Barrier::new(8);
        let results: Vec<_> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        start.wait();
                        chunk(src, "go", 40)
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let first = results[0].clone().expect("go is supported → Some");
        assert!(first.len() >= 2, "expected an AST split: {first:?}");
        assert_ne!(first, chunk_lines(src, 40), "fell back to line chunking");
        for r in &results {
            assert_eq!(r.as_ref(), Some(&first));
        }
    }

    #[test]
    #[ignore = "downloads a tree-sitter grammar from GitHub releases"]
    fn chunk_byte_to_char_handles_multibyte() {
        // A multibyte comment ensures byte→char conversion doesn't over-count.
        let src = "// café ☕ a comment\nfn z() {}\n";
        let boundaries = chunk(src, "rust", 1500).expect("Some");
        let n = src.chars().count();
        for b in &boundaries {
            assert!(b.end <= n, "char boundary {b:?} exceeds char count {n}");
        }
    }

    #[test]
    #[ignore = "downloads tree-sitter grammars from GitHub releases"]
    fn newly_supported_languages_are_ast_chunked() {
        // Languages outside the old curated set now AST-chunk instead of falling
        // back to line chunking. A small `desired_length` forces a split that the
        // AST honors at declaration boundaries.
        let cases = [
            (
                "kotlin",
                "fun a() {\n    val x = 1\n}\n\nfun b() {\n    val y = 2\n}\n",
            ),
            (
                "swift",
                "func a() {\n    let x = 1\n}\n\nfunc b() {\n    let y = 2\n}\n",
            ),
            (
                "php",
                "<?php\nfunction a() {\n    $x = 1;\n}\nfunction b() {\n    $y = 2;\n}\n",
            ),
        ];
        for (lang, src) in cases {
            let boundaries = chunk(src, lang, 1500)
                .unwrap_or_else(|| panic!("{lang} should AST-chunk → Some, not line fallback"));
            assert!(!boundaries.is_empty(), "{lang}: expected boundaries");
            let n = src.chars().count();
            for b in &boundaries {
                assert!(
                    b.start <= b.end && b.end <= n,
                    "{lang}: boundary {b:?} out of range (n={n})"
                );
            }
            let split = chunk(src, lang, 20).expect("Some");
            assert!(
                split.len() >= 2,
                "{lang}: small desired_length should split: {split:?}"
            );
        }
    }

    // --- definition extraction (#131); real grammars, so network-gated ---

    fn defs_of(src: &str, language: &str, desired: usize) -> Vec<Option<Vec<(String, String)>>> {
        let ast = try_chunk_with_definitions(src, language, desired).expect("AST chunked");
        match ast.definitions {
            None => vec![None; ast.boundaries.len()],
            Some(per_chunk) => per_chunk
                .into_iter()
                .map(|d| Some(d.into_iter().map(|d| (d.kind, d.name)).collect()))
                .collect(),
        }
    }

    // --- offline extraction tests (#131): a grammar linked into the test
    // binary drives the tags-query code without a download. The bundled tags
    // queries are compiled into the pack crate, so reading them is offline too.

    fn offline_python() -> Language {
        tree_sitter_python::LANGUAGE.into()
    }

    fn offline_python_tags() -> TagsQuery {
        let source = tags_query_source("python", "python").expect("bundled python tags query");
        compile_tags_source("python", &source, &offline_python()).expect("compiles")
    }

    fn offline_parse(src: &str) -> Tree {
        let mut parser = Parser::new();
        parser.set_language(&offline_python()).unwrap();
        parser.parse(src, None).unwrap()
    }

    fn offline_extract(src: &str, cuts: &[usize]) -> Vec<Vec<(String, String, u32)>> {
        let tree = offline_parse(src);
        let mut starts = vec![0];
        starts.extend_from_slice(cuts);
        let mut ends = cuts.to_vec();
        ends.push(src.len());
        let boundaries: Vec<ChunkBoundary> = starts
            .into_iter()
            .zip(ends)
            .map(|(start, end)| ChunkBoundary { start, end })
            .collect();
        extract_definitions(&offline_python_tags(), &tree, src, &boundaries)
            .into_iter()
            .map(|defs| defs.into_iter().map(|d| (d.kind, d.name, d.line)).collect())
            .collect()
    }

    fn triple(kind: &str, name: &str, line: u32) -> (String, String, u32) {
        (kind.to_string(), name.to_string(), line)
    }

    #[test]
    fn offline_extraction_attributes_definitions_to_the_chunk_holding_the_name() {
        let src =
            "class Foo:\n    def bar(self):\n        return 'class Nope'\n\ndef baz():\n    pass\n";
        let cut = src.find("def baz").unwrap();
        assert_eq!(
            offline_extract(src, &[cut]),
            vec![
                vec![triple("class", "Foo", 1), triple("function", "bar", 2)],
                vec![triple("function", "baz", 5)],
            ]
        );
    }

    #[test]
    fn offline_extraction_reports_parsed_chunks_without_definitions() {
        let src = "# def nope(): pass\nVALUE = \"class Nope\"\n";
        assert_eq!(offline_extract(src, &[]), vec![vec![]]);
    }

    #[test]
    fn offline_extraction_sorts_by_line_and_skips_names_outside_every_chunk() {
        // The only boundary ends before `late`, so that name falls outside
        // every boundary and is dropped rather than attributed to a neighbour.
        let src = "def b():\n    pass\ndef a():\n    pass\ndef late():\n    pass\n";
        let end = src.find("def late").unwrap();
        let tree = offline_parse(src);
        let boundaries = [ChunkBoundary { start: 0, end }];
        let per_chunk = extract_definitions(&offline_python_tags(), &tree, src, &boundaries);
        let names: Vec<_> = per_chunk[0].iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["b", "a"]);
    }

    #[test]
    fn offline_tags_query_keeps_only_definition_patterns() {
        let tags = offline_python_tags();
        let kinds: Vec<_> = tags.kinds.iter().flatten().copied().collect();
        assert!(
            kinds.contains(&"class") && kinds.contains(&"function"),
            "{kinds:?}"
        );
        // The `@reference.call` pattern is disabled, so calls yield nothing.
        assert_eq!(offline_extract("print(len(x))\n", &[]), vec![vec![]]);
    }

    #[test]
    fn offline_tags_query_rejects_unusable_sources() {
        let python = offline_python();
        // Does not compile.
        assert!(compile_tags_source("python", "(not_a_node) @name", &python).is_none());
        // Compiles but has no `@name` capture.
        let no_name = "(function_definition) @definition.function";
        assert!(compile_tags_source("python", no_name, &python).is_none());
        // Has `@name` but only kinds csp does not keep.
        let only_refs = "(call function: (identifier) @name) @reference.call";
        assert!(compile_tags_source("python", only_refs, &python).is_none());
    }

    #[test]
    fn offline_tags_query_sources_compose_supplements() {
        let ts = tags_query_source("typescript", "typescript").expect("typescript");
        assert!(ts.contains(TYPESCRIPT_TAGS), "vendored TypeScript tags");
        assert!(ts.contains("type_alias_declaration"), "csp supplement");
        assert_eq!(ts, tags_query_source("tsx", "tsx").expect("tsx"));
        let java = tags_query_source("java", "java").expect("java");
        assert!(java.contains("record_declaration"), "csp supplement");
        let python = tags_query_source("python", "python").expect("python");
        assert_eq!(
            python.as_ref(),
            tree_sitter_language_pack::get_tags_query("python").unwrap()
        );
        assert!(tags_query_source("bash", "bash").is_none());
    }

    fn pair(kind: &str, name: &str) -> (String, String) {
        (kind.to_string(), name.to_string())
    }

    #[test]
    #[ignore = "downloads tree-sitter grammars from GitHub releases"]
    fn keyword_in_string_or_comment_is_not_a_definition() {
        let src = "# class Foo\nFIXTURE = \"class Foo\"\n\ndef bar():\n    return \"def Foo\"\n";
        let defs = defs_of(src, "python", 1500);
        assert_eq!(defs, vec![Some(vec![pair("function", "bar")])]);
    }

    #[test]
    #[ignore = "downloads tree-sitter grammars from GitHub releases"]
    fn typescript_arrow_function_and_interface_are_definitions() {
        let src = "export const fetchUser = async (id: string) => {\n  return id\n}\n\ninterface SessionStore {\n  get(key: string): string\n}\n";
        for language in ["typescript", "tsx"] {
            let defs = defs_of(src, language, 1500);
            assert_eq!(
                defs,
                vec![Some(vec![
                    pair("function", "fetchUser"),
                    pair("interface", "SessionStore"),
                    pair("method", "get"),
                ])],
                "{language}"
            );
        }
    }

    #[test]
    #[ignore = "downloads tree-sitter grammars from GitHub releases"]
    fn supplements_compile_and_capture_keyword_forms() {
        // A supplement that failed to compile would silently disable the whole
        // language's extraction, so each one is checked against real code.
        type Case<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)]);
        let cases: [Case; 7] = [
            (
                "typescript",
                "export type Input<T> = T[]\nenum Color { Red }\nnamespace Api.V1 { }\n",
                &[
                    ("type", "Input"),
                    ("enum", "Color"),
                    ("namespace", "Api.V1"),
                ],
            ),
            ("tsx", "type Props = { a: number }\n", &[("type", "Props")]),
            (
                "java",
                "enum Mode { A }\nrecord Point(int x) {}\n@interface Marker {}\n",
                &[
                    ("enum", "Mode"),
                    ("class", "Point"),
                    ("interface", "Marker"),
                ],
            ),
            (
                "scala",
                "trait FlatMap[F[_]] {\n  def flatMap[A, B](fa: F[A]): F[B]\n}\n",
                &[("interface", "FlatMap"), ("function", "flatMap")],
            ),
            (
                "csharp",
                "namespace Acme.Core;\nstruct P { }\nenum E { A }\nrecord R(int X);\n",
                &[
                    ("namespace", "Acme.Core"),
                    ("struct", "P"),
                    ("enum", "E"),
                    ("class", "R"),
                ],
            ),
            (
                "cpp",
                "namespace detail { int x; }\n",
                &[("namespace", "detail")],
            ),
            (
                // A simple block namespace comes from the bundled query
                // (`definition.module`); the supplement adds the qualified form.
                "csharp",
                "namespace Plain { }\nnamespace Acme.Core { }\n",
                &[("module", "Plain"), ("namespace", "Acme.Core")],
            ),
        ];
        for (language, src, expected) in cases {
            let defs: Vec<(String, String)> = defs_of(src, language, 4000)
                .into_iter()
                .flat_map(|d| d.expect("extracted"))
                .collect();
            for (kind, name) in expected {
                assert!(
                    defs.contains(&pair(kind, name)),
                    "{language}: missing {kind} {name} in {defs:?}"
                );
            }
        }
    }

    #[test]
    #[ignore = "downloads tree-sitter grammars from GitHub releases"]
    fn class_spanning_chunks_belongs_to_the_chunk_with_its_name() {
        let methods: String = (0..12)
            .map(|i| format!("    def method_{i}(self):\n        return {i} + {i} + {i}\n\n"))
            .collect();
        let src = format!("class Foo:\n{methods}");
        let ast = try_chunk_with_definitions(&src, "python", 200).expect("AST chunked");
        assert!(
            ast.boundaries.len() >= 3,
            "expected a split: {:?}",
            ast.boundaries
        );
        let per_chunk = ast.definitions.expect("python has a tags query");
        let holding_foo: Vec<usize> = per_chunk
            .iter()
            .enumerate()
            .filter(|(_, d)| d.iter().any(|d| d.name == "Foo"))
            .map(|(i, _)| i)
            .collect();
        assert_eq!(holding_foo, vec![0]);
        // Every method is attributed to exactly one chunk, the one holding it.
        let chars: Vec<char> = src.chars().collect();
        for i in 0..12 {
            let name = format!("method_{i}");
            let holders: Vec<usize> = per_chunk
                .iter()
                .enumerate()
                .filter(|(_, d)| d.iter().any(|d| d.name == name))
                .map(|(i, _)| i)
                .collect();
            assert_eq!(holders.len(), 1, "{name}: {holders:?}");
            let b = ast.boundaries[holders[0]];
            let text: String = chars[b.start..b.end].iter().collect();
            assert!(
                text.contains(&format!("def {name}(")),
                "{name} not in its chunk"
            );
        }
    }

    #[test]
    #[ignore = "downloads tree-sitter grammars from GitHub releases"]
    fn language_without_tags_query_reports_not_extracted() {
        // Bash has a grammar but no tags query: not extracted, which differs
        // from a parsed chunk with no definitions.
        let ast = try_chunk_with_definitions("foo() { echo 1; }\n", "bash", 1500).unwrap();
        assert!(!ast.boundaries.is_empty());
        assert_eq!(ast.definitions, None);
        let ast = try_chunk_with_definitions("x = 1\n", "python", 1500).unwrap();
        assert_eq!(ast.definitions, Some(vec![vec![]]));
        // `try_chunk` itself never runs the query.
        assert_eq!(
            try_chunk("x = 1\n", "python", 1500).unwrap(),
            ast.boundaries
        );
    }

    #[test]
    #[ignore = "downloads tree-sitter grammars from GitHub releases"]
    fn tags_query_that_fails_to_compile_disables_extraction() {
        let python = language_for("python").expect("python grammar");
        assert!(compile_tags_source("python", "(no_such_node) @name", &python).is_none());
        // A query with no definition capture csp uses is not usable either.
        assert!(compile_tags_source(
            "python",
            "(call function: (identifier) @name) @reference.call",
            &python
        )
        .is_none());
        assert!(compile_tags_source(
            "python",
            "(function_definition name: (identifier) @name) @definition.function",
            &python
        )
        .is_some());
    }

    #[test]
    #[ignore = "downloads tree-sitter grammars from GitHub releases"]
    fn definitions_after_multibyte_text_and_crlf_keep_their_chunk_and_line() {
        let filler = "# café ☕ — ünïcode filler line for the chunker\r\n".repeat(8);
        let src = format!(
            "{filler}def first():\r\n    return 1\r\n\r\n{filler}def second():\r\n    return 2\r\n"
        );
        let chunks = crate::chunking::source::chunk_source(&src, "a.py", Some("python"));
        let mut found = Vec::new();
        for chunk in &chunks {
            for d in chunk.definitions.as_ref().expect("extracted") {
                assert!(
                    (chunk.start_line..=chunk.end_line).contains(&d.line),
                    "{d:?} outside {}..={}",
                    chunk.start_line,
                    chunk.end_line
                );
                let line = src.split('\n').nth(d.line as usize - 1).unwrap();
                assert!(
                    line.contains(&format!("def {}(", d.name)),
                    "{d:?} -> {line:?}"
                );
                assert!(chunk.content.contains(&format!("def {}(", d.name)));
                found.push(d.name.clone());
            }
        }
        assert_eq!(found, vec!["first", "second"]);
    }
}
