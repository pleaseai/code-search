//! Graph-fact extraction (#132): call sites and imports read from the tree the
//! chunker already parsed, with one more query per language.
//!
//! The graph query is the grammar's bundled tags query with only its
//! `@reference.call` patterns kept, plus a csp supplement
//! (`queries/csp-graph-<grammar>.scm`) that adds the call captures the bundled
//! query lacks (C, C++, C#, Swift) and `@import` captures. A call is a match
//! with a `@reference.call` capture and a `@name`; an import is an `@import`
//! capture's text. A receiver binding is a `@binding.name` (a local or
//! parameter) or a `@binding.field`, with its `@binding.type` when declared (a
//! name without one is bound to an unknown type); an optional
//! `@binding.scope` node is where its scope is looked up instead of the name.

use std::collections::{BTreeMap, HashMap, HashSet};

use tree_sitter::{CaptureQuantifier, Language, Query, QueryCursor, StreamingIterator, Tree};

use super::core::warn_once;
use crate::graph::{cap_qualifier, Binding, CallSite, GraphSymbol};

mod bindings;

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
    qualifier: Option<u32>,
    alias: Option<u32>,
    alias_path: Option<u32>,
    binding_name: Option<u32>,
    binding_field: Option<u32>,
    binding_type: Option<u32>,
    binding_scope: Option<u32>,
}

/// The facts [`extract_graph`] reads from one file.
pub(super) struct GraphFacts {
    pub(super) symbols: Vec<GraphSymbol>,
    pub(super) calls: Vec<CallSite>,
    pub(super) imports: Vec<String>,
    pub(super) aliases: BTreeMap<String, String>,
    pub(super) bindings: Vec<Binding>,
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
    /// The owning type of a C++ out-of-line definition (`void A::f() {}`).
    pub(super) owner: Option<String>,
    /// A C++ function or method declared without its body.
    pub(super) declaration: bool,
    /// The normalized parameter signature of a C++ function or method.
    pub(super) signature: Option<String>,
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

/// Compile `source`, keeping only the patterns with a `@reference.call`,
/// `@import`, `@alias`, `@binding.name` or `@binding.field` capture. A source that fails to compile is reported once and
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
    let alias = query.capture_index_for_name("alias");
    let binding_name = query.capture_index_for_name("binding.name");
    let binding_field = query.capture_index_for_name("binding.field");
    let kept = [call, import, alias, binding_name, binding_field];
    let mut any_pattern = false;
    for pattern in 0..query.pattern_count() {
        let keeps = query
            .capture_quantifiers(pattern)
            .iter()
            .enumerate()
            .any(|(index, q)| *q != CaptureQuantifier::Zero && kept.contains(&Some(index as u32)));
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
    let qualifier = query.capture_index_for_name("qualifier");
    let alias_path = query.capture_index_for_name("alias.path");
    let binding_type = query.capture_index_for_name("binding.type");
    let binding_scope = query.capture_index_for_name("binding.scope");
    Some(GraphQuery {
        query,
        name,
        call,
        import,
        qualifier,
        alias,
        alias_path,
        binding_name,
        binding_field,
        binding_type,
        binding_scope,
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
            owner: None,
            declaration: false,
            signature: None,
        }
    }
}

/// Whether `s` is a plain identifier (letters, digits, `_`, `$`; not starting
/// with a digit).
fn is_identifier(s: &str) -> bool {
    let mut chars = s.chars();
    chars
        .next()
        .is_some_and(|c| c.is_alphabetic() || c == '_' || c == '$')
        && chars.all(|c| c.is_alphanumeric() || c == '_' || c == '$')
}

/// The qualifier for a receiver or scope node's text: set only for a plain
/// dotted or `::` path of identifiers, so calls, generics, indexing and
/// literals give `None`. `super` and `base` are not qualifiers; `this` is.
///
/// A leading `this->` (whitespace allowed around the arrow) reads as `this.`,
/// so C++ `this->repo` is the two-segment `this.repo` that the receiver
/// bindings read; any other `->` (`p->x`) stays no qualifier.
fn plain_qualifier(text: &str) -> Option<String> {
    if let Some(rest) = text
        .strip_prefix("this")
        .and_then(|r| r.trim_start().strip_prefix("->"))
    {
        return plain_qualifier(&format!("this.{}", rest.trim_start()));
    }
    let mut segments = text.split("::").flat_map(|part| part.split('.'));
    if !segments.all(|s| is_identifier(s) && !matches!(s, "super" | "base" | "null" | "nullptr")) {
        return None;
    }
    cap_qualifier(text)
}

/// The owner type named by `text`: the last `::` segment of the path once
/// everything inside angle brackets is removed, when that is a plain
/// identifier. So a path in generic arguments (`Foo<crate::Bar>`: `Foo`) never
/// names the owner, and a projection keeps its tail (`<Foo as Tr>::Assoc`:
/// `Assoc`).
fn owner_name(text: &str) -> Option<String> {
    let mut depth = 0usize;
    let path: String = text
        .chars()
        .filter(|&c| {
            match c {
                '<' => depth += 1,
                '>' => depth = depth.saturating_sub(1),
                _ => return depth == 0,
            }
            false
        })
        .collect();
    let last = path.rsplit("::").next()?.trim();
    is_identifier(last).then(|| last.to_string())
}

/// The class holding a named Kotlin `companion object` that defines the
/// function `def`. The companion is a symbol of its own, so `parent` would give
/// the companion, not the class whose members its functions are called on. An
/// unnamed companion has no symbol, so its functions already have the class as
/// parent; a class or object nested in the companion keeps its own identity.
fn companion_owner(def: tree_sitter::Node, text: &str) -> Option<String> {
    if def.kind() != "function_declaration" {
        return None;
    }
    let body = def.parent().filter(|p| p.kind() == "class_body")?;
    let companion = body.parent().filter(|p| p.kind() == "companion_object")?;
    let mut cursor = companion.walk();
    let named = companion
        .children(&mut cursor)
        .any(|c| c.kind() == "type_identifier");
    if !named {
        return None;
    }
    let class = companion
        .parent()
        .filter(|p| p.kind() == "class_body")?
        .parent()?;
    let mut cursor = class.walk();
    let name = class
        .children(&mut cursor)
        .find(|c| c.kind() == "type_identifier")?;
    owner_name(name.utf8_text(text.as_bytes()).ok()?)
}

/// The owner of a definition where `parent` cannot give it: the scope of a C++
/// out-of-line name (`A::f`, `ns::A::f`: `A`), or the type of the Rust `impl`
/// block holding the definition (`impl Foo`, `impl Trait for Foo`: `Foo`), or
/// the class of a function in a named Kotlin companion object.
pub(super) fn scope_owner(
    name_node: tree_sitter::Node,
    def_node: tree_sitter::Node,
    text: &str,
) -> Option<String> {
    if let Some(parent) = name_node.parent() {
        if parent.kind() == "qualified_identifier" {
            let scope = parent.child_by_field_name("scope")?;
            return owner_name(scope.utf8_text(text.as_bytes()).ok()?);
        }
    }
    if let Some(owner) = companion_owner(def_node, text) {
        return Some(owner);
    }
    let list = def_node
        .parent()
        .filter(|p| p.kind() == "declaration_list")?;
    let imp = list.parent().filter(|p| p.kind() == "impl_item")?;
    let ty = imp.child_by_field_name("type")?;
    owner_name(ty.utf8_text(text.as_bytes()).ok()?)
}

/// The innermost of `spans` (sorted by start byte) whose range contains `byte`.
fn innermost(spans: &[SymbolSpan], byte: usize) -> Option<u32> {
    let before = spans.partition_point(|s| s.start_byte <= byte);
    (0..before)
        .rev()
        .find(|&i| spans[i].end_byte > byte)
        .and_then(|i| u32::try_from(i).ok())
}

/// Whether `name` names a Kotlin `vararg` parameter (`vararg xs: T`, an
/// `Array<out T>`): its `parameter` follows a `parameter_modifiers` that holds
/// `vararg`, or, for a constructor property (`vararg val xs: T`), its
/// `class_parameter` has a `modifiers` child that does.
fn is_vararg_parameter(name: tree_sitter::Node, text: &str) -> bool {
    let has_vararg = |m: tree_sitter::Node| {
        m.utf8_text(text.as_bytes())
            .is_ok_and(|m| m.split_whitespace().any(|w| w == "vararg"))
    };
    let Some(parent) = name.parent() else {
        return false;
    };
    match parent.kind() {
        "parameter" => parent
            .prev_named_sibling()
            .filter(|m| m.kind() == "parameter_modifiers")
            .is_some_and(has_vararg),
        "class_parameter" => {
            let mut cursor = parent.walk();
            let found = parent
                .named_children(&mut cursor)
                .filter(|m| m.kind() == "modifiers")
                .any(has_vararg);
            found
        }
        _ => false,
    }
}

/// The full path an aliased `path` node names: the node's text behind the
/// paths of its enclosing Rust `scoped_use_list`s (`use a::{b as c}` gives
/// `a::b`) or the module of its Python `from` import (`from m import a as b`
/// gives `m.a`, `from . import a as b` gives `.a`).
fn alias_target(path: tree_sitter::Node, text: &str) -> Option<String> {
    let src = |node: tree_sitter::Node| node.utf8_text(text.as_bytes()).ok().map(str::trim);
    let mut target = src(path)?.to_string();
    let mut node = path;
    while let Some(parent) = node.parent() {
        match parent.kind() {
            "scoped_use_list" => {
                if let Some(prefix) = parent.child_by_field_name("path").and_then(src) {
                    target = format!("{prefix}::{target}");
                }
            }
            "import_from_statement" => {
                if let Some(module) = parent.child_by_field_name("module_name").and_then(src) {
                    let dot = if module.ends_with('.') { "" } else { "." };
                    target = format!("{module}{dot}{target}");
                }
                break;
            }
            "use_declaration" => break,
            _ => {}
        }
        node = parent;
    }
    (!target.is_empty()).then_some(target)
}

/// The file's symbols (from `spans`, put in source order) and, when the
/// grammar has a graph query, its call sites and imports.
pub(super) fn extract_graph(
    graph: Option<&GraphQuery>,
    tree: &Tree,
    text: &str,
    mut spans: Vec<SymbolSpan>,
) -> GraphFacts {
    spans.sort_by(|a, b| {
        a.start_byte
            .cmp(&b.start_byte)
            .then(b.end_byte.cmp(&a.end_byte))
    });
    let symbols: Vec<GraphSymbol> = spans
        .iter()
        .enumerate()
        .map(|(i, span)| GraphSymbol {
            name: span.name.clone(),
            kind: span.kind.to_string(),
            line: span.line,
            start_line: span.start_line,
            end_line: span.end_line,
            parent: innermost(&spans[..i], span.start_byte),
            owner: span.owner.clone(),
            declaration: span.declaration,
            signature: span.signature.clone(),
        })
        .collect();
    let Some(graph) = graph else {
        return GraphFacts {
            symbols,
            calls: Vec::new(),
            imports: Vec::new(),
            aliases: BTreeMap::new(),
            bindings: Vec::new(),
        };
    };

    let mut calls: Vec<(usize, CallSite)> = Vec::new();
    let mut imports: Vec<String> = Vec::new();
    let mut aliases: BTreeMap<String, String> = BTreeMap::new();
    let mut found_bindings: Vec<Binding> = Vec::new();
    let mut seen_calls: HashMap<usize, usize> = HashMap::new();
    let mut seen_imports: HashSet<String> = HashSet::new();
    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(&graph.query, tree.root_node(), text.as_bytes());
    while let Some(found) = matches.next() {
        let capture =
            |index: Option<u32>| index.and_then(|ix| found.captures.iter().find(|c| c.index == ix));
        let spec = capture(graph.import)
            .and_then(|import| import.node.utf8_text(text.as_bytes()).ok())
            .map(str::trim)
            .filter(|spec| !spec.is_empty());
        if let Some(spec) = spec {
            if seen_imports.insert(spec.to_string()) {
                imports.push(spec.to_string());
            }
        }
        let alias = capture(graph.alias)
            .and_then(|a| a.node.utf8_text(text.as_bytes()).ok())
            .filter(|a| !a.is_empty());
        // An alias names its `@alias.path` (within the enclosing import), or
        // else the module the same match imports.
        let target = match capture(graph.alias_path) {
            Some(path) => alias_target(path.node, text),
            None => spec.map(str::to_string),
        };
        if let (Some(alias), Some(target)) = (alias, target) {
            aliases.entry(alias.to_string()).or_insert(target);
        }
        let local = capture(graph.binding_name).map(|c| (c, false));
        if let Some((bound, field)) = local.or(capture(graph.binding_field).map(|c| (c, true))) {
            // A pattern without `@binding.type` (an untyped parameter), a
            // captured type that is no plain name (`var`, `auto`, `A[]`), or a
            // Kotlin `vararg` parameter (its declared type is the element's)
            // declares the name with no known type: an empty type.
            let ty = match capture(graph.binding_type) {
                Some(_) if is_vararg_parameter(bound.node, text) => Some(String::new()),
                Some(t) => t
                    .node
                    .utf8_text(text.as_bytes())
                    .ok()
                    .map(|t| bindings::binding_type(t).unwrap_or_default()),
                None => Some(String::new()),
            };
            // A name declared through a `function_declarator` is a `T x(args);`
            // object only inside a function body; elsewhere it is a prototype.
            let prototype = bound
                .node
                .parent()
                .is_some_and(|p| p.kind() == "function_declarator")
                && !super::core::has_ancestor(bound.node, "compound_statement");
            let name = bound
                .node
                .utf8_text(text.as_bytes())
                .ok()
                .filter(|_| !prototype);
            if let (Some(ty), Some(name)) = (ty, name.filter(|n| is_identifier(n))) {
                let at = capture(graph.binding_scope).unwrap_or(bound);
                let inner = innermost(&spans, at.node.start_byte());
                let scope = if field {
                    bindings::field_scope(&symbols, inner)
                } else {
                    inner
                };
                // A field outside any type (`self.x` in a free function) has
                // nothing to belong to.
                if !field || scope.is_some() {
                    found_bindings.push(Binding {
                        name: name.to_string(),
                        ty,
                        scope,
                    });
                }
            }
        }
        let (Some(call), Some(name)) = (capture(graph.call), capture(graph.name)) else {
            continue;
        };
        let qualifier_capture = capture(graph.qualifier);
        let qualifier = qualifier_capture
            .and_then(|q| {
                // A qualifier node that ends where the name does is the whole
                // scoped callee (`ns::Foo::bar`); the scope is what precedes
                // the last `::`.
                let end = if q.node.end_byte() == name.node.end_byte() {
                    name.node.start_byte().checked_sub(2)?
                } else {
                    q.node.end_byte()
                };
                text.get(q.node.start_byte()..end)
            })
            .and_then(plain_qualifier);
        // One name node can match several patterns; the first match makes the
        // call. A later match that carries a qualifier sets it on that call.
        if let Some(&at) = seen_calls.get(&name.node.start_byte()) {
            let site: &mut CallSite = &mut calls[at].1;
            if qualifier_capture.is_none() {
                site.qualified_only = false;
            }
            if site.qualifier.is_none() {
                site.qualifier = qualifier;
            }
            continue;
        }
        seen_calls.insert(name.node.start_byte(), calls.len());
        let Ok(called) = name.node.utf8_text(text.as_bytes()) else {
            continue;
        };
        let site = CallSite {
            name: called.to_string(),
            line: line_of(name.node.start_position().row),
            caller: innermost(&spans, call.node.start_byte()),
            qualifier,
            qualified_only: qualifier_capture.is_some(),
        };
        calls.push((name.node.start_byte(), site));
    }
    calls.sort_by_key(|(byte, _)| *byte);
    let calls: Vec<CallSite> = calls.into_iter().map(|(_, site)| site).collect();
    GraphFacts {
        bindings: bindings::keep_receivers(found_bindings, &calls),
        symbols,
        calls,
        imports,
        aliases,
    }
}

#[cfg(test)]
mod tests;
