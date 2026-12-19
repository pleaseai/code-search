//! Qualifier narrowing (ADR 0013): a call's qualifier picks among the
//! same-named candidates before [`super::pick`] scores them.
//!
//! The qualifier's last segment Q (split on `.` and `::`) narrows by:
//! 1. owner: keep the candidates owned by a type, namespace or module named Q;
//! 2. alias: keep the candidates in the files Q's import alias resolves to;
//! 3. import: when Q is no alias, keep the candidates in an imported file
//!    with stem Q.
//!
//! When neither rule keeps a candidate the caller falls back to the bare-name
//! list, except for a call form first captured with a qualifier
//! (`CallSite::qualified_only`), which then gets no edge.
//!
//! Before those rules, a receiver with a type known in the caller's file
//! (#275 step 3) supplies Q for rule 1 alone: `self`, `this`, `Self` and `cls`
//! name the caller's owner, `self.x` / `this.x` a field binding of it, and a
//! bare `x` the nearest binding in the caller's scope chain, then the owner's
//! fields, then the file. Only a language with an implicit `this` (Java, C#,
//! C, C++, Kotlin) reads a class scope or the owner's fields through a bare
//! name; elsewhere the walk visits the caller and its enclosing functions
//! only. A function in a named Kotlin companion object reads the companion's
//! own fields for `this.x` / a bare `x` (`receiver_scope`), while `this` alone
//! still names the outer class's owner (`receiver_owner`). A name declared
//! without a known type (an untyped parameter) stops the walk and narrows
//! nothing. When that type owns no candidate the rules above run on the
//! qualifier as written.
//!
//! Last, [`prefer_definitions`] drops a C++ declaration whose definition, with
//! the same owner, is also a candidate (#297).

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use super::{FileGraph, SymbolId};
use crate::graph::imports::{module_key, resolve_imports, ModuleIndex};
use crate::graph::{CallSite, GraphSymbol};
use crate::indexing::files::detect_language;

/// Qualifiers that name the receiver, not a type; the receiver rule resolves
/// all but `super`.
const SELF_LIKE: [&str; 5] = ["self", "this", "Self", "cls", "super"];

/// Languages where a bare name can read a field of the enclosing class
/// (an implicit `this`).
const IMPLICIT_THIS: [&str; 5] = ["java", "csharp", "c", "cpp", "kotlin"];

/// The last segment of a qualifier path.
fn last_segment(qualifier: &str) -> &str {
    qualifier
        .rsplit("::")
        .next()
        .and_then(|s| s.rsplit('.').next())
        .unwrap_or(qualifier)
}

/// What narrowing reads about the caller's file.
pub(super) struct FileScope<'a> {
    /// The caller's file.
    pub(super) graph: &'a FileGraph,
    pub(super) imported: &'a HashSet<u32>,
    /// Alias name → the files its specifier resolves to.
    pub(super) aliased: HashMap<&'a str, HashSet<u32>>,
    /// Whether a bare name can read a field of the caller's class.
    pub(super) implicit_this: bool,
}

impl<'a> FileScope<'a> {
    pub(super) fn new(
        graph: &'a FileGraph,
        imported: &'a HashSet<u32>,
        modules: &ModuleIndex,
        file: (u32, &str),
    ) -> Self {
        let aliased = graph
            .aliases
            .iter()
            .map(|(alias, spec)| {
                let resolve = |spec: &str| resolve_imports(modules, file, &[spec.to_string()]).0;
                let mut files = resolve(spec);
                // An alias may name an item inside a module (`from .m import
                // Foo as F` is `.m.Foo`); a relative path has no suffix
                // fallback in the resolver, so retry with the module.
                if files.is_empty() {
                    if let Some(module) = item_module(spec) {
                        files = resolve(module);
                    }
                }
                (alias.as_str(), files)
            })
            .collect();
        Self {
            graph,
            imported,
            aliased,
            implicit_this: detect_language(file.1).is_some_and(|l| IMPLICIT_THIS.contains(&l)),
        }
    }
}

/// `spec` without its last item segment (`.m.Foo` → `.m`, `..Foo` → `..`,
/// `self::a::Item` → `self::a`), or `None` for a file path or a single segment.
fn item_module(spec: &str) -> Option<&str> {
    let (module, item) = match spec.rsplit_once("::") {
        Some(split) => split,
        None if !spec.contains('/') => {
            let dot = spec.rfind('.')?;
            // A Python relative import keeps all its leading dots: `.Foo` is
            // the package `.`, not an empty module.
            let module = &spec[..dot];
            let module = if module.chars().all(|c| c == '.') {
                &spec[..=dot]
            } else {
                module
            };
            (module, &spec[dot + 1..])
        }
        None => return None,
    };
    let is_item = item
        .chars()
        .next()
        .is_some_and(|c| c.is_alphabetic() || c == '_');
    (is_item && !module.is_empty()).then_some(module)
}

/// The name of the type, namespace or module that owns `symbol`: its `owner`,
/// else its nearest parent that is not a function or method.
fn owner_of(symbols: &[GraphSymbol], symbol: u32) -> Option<&str> {
    let s = symbols.get(symbol as usize)?;
    if let Some(owner) = &s.owner {
        return Some(owner);
    }
    let mut parent = s.parent;
    while let Some(p) = parent {
        let up = symbols.get(p as usize)?;
        if !matches!(up.kind.as_str(), "function" | "method") {
            return Some(&up.name);
        }
        parent = up.parent;
    }
    None
}

/// The type a `self`-like receiver names.
#[derive(Clone, Copy)]
enum Owner<'a> {
    /// A type symbol of the caller's file, by index: its fields are exactly
    /// the bindings scoped to it.
    Symbol(u32),
    /// A type known only by name (a Rust `impl` or C++ out-of-line `owner`).
    Named(&'a str),
}

impl<'a> Owner<'a> {
    fn name(self, symbols: &'a [GraphSymbol]) -> Option<&'a str> {
        match self {
            Owner::Symbol(at) => symbols.get(at as usize).map(|s| s.name.as_str()),
            Owner::Named(name) => Some(name),
        }
    }
}

fn is_function(s: &GraphSymbol) -> bool {
    matches!(s.kind.as_str(), "function" | "method")
}

/// The type `symbol` is a member of, for a `self`-like receiver: up its parent
/// chain, the first `owner`, or the first symbol that is not a function or
/// method (so a nested function or closure finds its enclosing class). This is
/// the owner the type's own methods carry, for matching `this.g()` calls.
fn receiver_owner(symbols: &[GraphSymbol], symbol: u32) -> Option<Owner<'_>> {
    let mut at = symbol;
    loop {
        let s = symbols.get(at as usize)?;
        if let Some(owner) = &s.owner {
            return Some(Owner::Named(owner));
        }
        if !is_function(s) {
            return Some(Owner::Symbol(at));
        }
        at = s.parent?;
    }
}

/// The scope whose fields a `self`-like receiver reads. As `receiver_owner`,
/// except that a function in a named Kotlin companion (owner = its class,
/// lexical parent = the companion symbol) reads the companion's own fields.
fn receiver_scope(symbols: &[GraphSymbol], symbol: u32) -> Option<Owner<'_>> {
    let mut at = symbol;
    loop {
        let s = symbols.get(at as usize)?;
        if let Some(owner) = &s.owner {
            let companion = s.parent.filter(|&p| {
                symbols
                    .get(p as usize)
                    .is_some_and(|p| !is_function(p) && !is_lexical_scope(p) && p.name != *owner)
            });
            return Some(match companion {
                Some(p) => Owner::Symbol(p),
                None => Owner::Named(owner),
            });
        }
        if !is_function(s) {
            return Some(Owner::Symbol(at));
        }
        at = s.parent?;
    }
}

/// The types bound to `name` in scope `at`, or `None` when it binds none. A
/// name declared there only without a known type (an empty `ty`) gives an
/// empty list: it shadows any outer binding, but narrows nothing. Lambdas and
/// closures own no scope, so their untyped parameters share the enclosing one;
/// a typed binding there wins over them.
fn bound_in<'a>(graph: &'a FileGraph, name: &str, at: Option<u32>) -> Option<Vec<&'a str>> {
    let mut types: Vec<&str> = Vec::new();
    let mut found = false;
    for b in graph
        .bindings
        .iter()
        .filter(|b| b.name == name && b.scope == at)
    {
        found = true;
        if !b.ty.is_empty() && !types.contains(&b.ty.as_str()) {
            types.push(&b.ty);
        }
    }
    found.then_some(types)
}

/// A scope a bare name can read without an implicit `this`: a function,
/// method, namespace or module, not a class-like type.
fn is_lexical_scope(s: &GraphSymbol) -> bool {
    is_function(s) || matches!(s.kind.as_str(), "namespace" | "module")
}

/// The types of the field `name` of `owner` in `graph`. A type known only by
/// name reads the first type symbol so named.
fn field_types<'a>(graph: &'a FileGraph, owner: Owner<'_>, name: &str) -> Option<Vec<&'a str>> {
    match owner {
        Owner::Symbol(at) => bound_in(graph, name, Some(at)),
        Owner::Named(owner) => graph.symbols.iter().enumerate().find_map(|(i, s)| {
            (s.name == owner && !is_function(s))
                .then(|| bound_in(graph, name, u32::try_from(i).ok()))
                .flatten()
        }),
    }
}

/// The receiver types of `call` known in its file, or `None`. An empty list
/// is a receiver declared without a known type.
fn receiver_types<'a>(call: &CallSite, scope: &FileScope<'a>) -> Option<Vec<&'a str>> {
    let graph = scope.graph;
    let mut segments = call
        .qualifier
        .as_deref()?
        .split("::")
        .flat_map(|part| part.split('.'));
    let owner = || receiver_owner(&graph.symbols, call.caller?);
    let scope_of = || receiver_scope(&graph.symbols, call.caller?);
    match (segments.next()?, segments.next(), segments.next()) {
        (s, None, _) if s != "super" && SELF_LIKE.contains(&s) => {
            Some(vec![owner()?.name(&graph.symbols)?])
        }
        (x, None, _) => {
            // Without an implicit `this`, a bare name never reads a class
            // scope: past the caller itself, only enclosing functions,
            // namespaces and modules count.
            let mut at = call.caller;
            let mut first = true;
            while let Some(symbol) = at {
                let s = graph.symbols.get(symbol as usize)?;
                if first || scope.implicit_this || is_lexical_scope(s) {
                    if let Some(types) = bound_in(graph, x, Some(symbol)) {
                        return Some(types);
                    }
                }
                first = false;
                at = s.parent;
            }
            scope
                .implicit_this
                .then(scope_of)
                .flatten()
                .and_then(|o| field_types(graph, o, x))
                .or_else(|| bound_in(graph, x, None))
        }
        (s, Some(x), None) if s != "super" && s != "Self" && SELF_LIKE.contains(&s) => {
            field_types(graph, scope_of()?, x)
        }
        _ => None,
    }
}

/// The candidates owned by a type, namespace or module named in `owners`.
fn owned_by(candidates: &[SymbolId], facts: &[&FileGraph], owners: &[&str]) -> Vec<SymbolId> {
    candidates
        .iter()
        .copied()
        .filter(|c| {
            owner_of(&facts[c.file as usize].symbols, c.symbol).is_some_and(|o| owners.contains(&o))
        })
        .collect()
}

/// The candidates `call` narrows to, or `None` when no rule applies or none
/// keeps a candidate. `files` and `facts` are indexed by file id.
pub(super) fn narrow(
    call: &CallSite,
    scope: &FileScope,
    files: &[String],
    facts: &[&FileGraph],
    candidates: &[SymbolId],
) -> Option<Vec<SymbolId>> {
    if let Some(types) = receiver_types(call, scope) {
        let owned = owned_by(candidates, facts, &types);
        if !owned.is_empty() {
            return Some(owned);
        }
    }
    let q = last_segment(call.qualifier.as_deref()?);
    if q.is_empty() || SELF_LIKE.contains(&q) {
        return None;
    }
    let owned = owned_by(candidates, facts, &[q]);
    if !owned.is_empty() {
        return Some(owned);
    }
    // An alias names its module exactly, so it shadows an imported file that
    // only shares its name, even when the aliased files keep no candidate.
    let linked = if let Some(aliased) = scope.aliased.get(q) {
        keep(candidates, |file| aliased.contains(&file))
    } else {
        keep(candidates, |file| {
            scope.imported.contains(&file)
                && files
                    .get(file as usize)
                    .is_some_and(|p| module_key(p).rsplit('/').next() == Some(q))
        })
    };
    (!linked.is_empty()).then_some(linked)
}

/// `candidates` without each C++ declaration that a function or method
/// definition among them shares an owner with (#297): a header's
/// `Name() const;` in `class Flag` yields to `Flag::Name() const { ... }`.
/// The candidates share their name already; an owner-less declaration yields
/// to an owner-less definition. Only a definition in a C or C++ file counts:
/// a same-named function in another language never replaces a declaration, and
/// neither does one in a C `.h` file, where a prototype is not marked.
pub(super) fn prefer_definitions<'c>(
    candidates: &'c [SymbolId],
    files: &[String],
    facts: &[&FileGraph],
) -> Cow<'c, [SymbolId]> {
    let symbol = |c: &SymbolId| facts[c.file as usize].symbols.get(c.symbol as usize);
    let declared = |c: &SymbolId| symbol(c).is_some_and(|s| s.declaration);
    if !candidates.iter().any(declared) {
        return Cow::Borrowed(candidates);
    }
    let owner = |c: &SymbolId| owner_of(&facts[c.file as usize].symbols, c.symbol);
    let defined: Vec<Option<&str>> = candidates
        .iter()
        .filter(|c| {
            symbol(c).is_some_and(|s| !s.declaration && is_function(s))
                && files
                    .get(c.file as usize)
                    .and_then(|p| detect_language(p).map(|l| (p, l)))
                    .is_some_and(|(p, l)| l == "cpp" || (l == "c" && !is_c_header(p)))
        })
        .map(owner)
        .collect();
    Cow::Owned(
        candidates
            .iter()
            .copied()
            .filter(|c| !declared(c) || !defined.contains(&owner(c)))
            .collect(),
    )
}

/// Whether `path` is a `.h` file: C graph facts leave a bodiless prototype
/// unmarked there, so a function in one is not known to have a body.
fn is_c_header(path: &str) -> bool {
    path.len() >= 2 && path.as_bytes()[path.len() - 2..].eq_ignore_ascii_case(b".h")
}

/// The candidates whose file passes `in_file`.
fn keep(candidates: &[SymbolId], in_file: impl Fn(u32) -> bool) -> Vec<SymbolId> {
    candidates
        .iter()
        .copied()
        .filter(|c| in_file(c.file))
        .collect()
}

#[cfg(test)]
#[test]
fn item_module_keeps_the_whole_relative_prefix() {
    for (spec, want) in [
        (".helpers.Foo", Some(".helpers")),
        (".Foo", Some(".")),
        ("..Foo", Some("..")),
        ("..pkg.Foo", Some("..pkg")),
        ("m.a", Some("m")),
        ("self::a::Item", Some("self::a")),
        ("Foo", None),
        ("./util.vue", None),
        (".", None),
    ] {
        assert_eq!(item_module(spec), want, "{spec}");
    }
}
