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
//! fields, then the file. When that type owns no candidate the rules above
//! run on the qualifier as written.

use std::collections::{HashMap, HashSet};

use super::{FileGraph, SymbolId};
use crate::graph::imports::{module_key, resolve_imports, ModuleIndex};
use crate::graph::CallSite;

/// Qualifiers that name the receiver, not a type; the receiver rule resolves
/// all but `super`.
const SELF_LIKE: [&str; 5] = ["self", "this", "Self", "cls", "super"];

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
fn owner_of(symbols: &[crate::graph::GraphSymbol], symbol: u32) -> Option<&str> {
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

/// The type `symbol` is a member of, for a `self`-like receiver: up its parent
/// chain, the first `owner`, or the first symbol that is not a function or
/// method (so a nested function or closure finds its enclosing class).
fn receiver_owner(symbols: &[crate::graph::GraphSymbol], symbol: u32) -> Option<&str> {
    let mut at = symbol;
    loop {
        let s = symbols.get(at as usize)?;
        if let Some(owner) = &s.owner {
            return Some(owner);
        }
        if !matches!(s.kind.as_str(), "function" | "method") {
            return Some(&s.name);
        }
        at = s.parent?;
    }
}

/// The types bound to `name` in scope `at`, or `None` when it binds none.
fn bound_in<'a>(graph: &'a FileGraph, name: &str, at: Option<u32>) -> Option<Vec<&'a str>> {
    let mut types: Vec<&str> = Vec::new();
    for b in graph
        .bindings
        .iter()
        .filter(|b| b.name == name && b.scope == at)
    {
        if !types.contains(&b.ty.as_str()) {
            types.push(&b.ty);
        }
    }
    (!types.is_empty()).then_some(types)
}

/// The types of the field `name` of the type named `owner` in `graph`.
fn field_types<'a>(graph: &'a FileGraph, owner: &str, name: &str) -> Option<Vec<&'a str>> {
    graph.symbols.iter().enumerate().find_map(|(i, s)| {
        let is_type = s.name == owner && !matches!(s.kind.as_str(), "function" | "method");
        is_type
            .then(|| bound_in(graph, name, u32::try_from(i).ok()))
            .flatten()
    })
}

/// The receiver types of `call` known in its file (`graph`), or `None`.
fn receiver_types<'a>(call: &CallSite, graph: &'a FileGraph) -> Option<Vec<&'a str>> {
    let mut segments = call
        .qualifier
        .as_deref()?
        .split("::")
        .flat_map(|part| part.split('.'));
    let owner = || receiver_owner(&graph.symbols, call.caller?);
    match (segments.next()?, segments.next(), segments.next()) {
        (s, None, _) if s != "super" && SELF_LIKE.contains(&s) => Some(vec![owner()?]),
        (x, None, _) => {
            let mut at = call.caller;
            while let Some(symbol) = at {
                if let Some(types) = bound_in(graph, x, Some(symbol)) {
                    return Some(types);
                }
                at = graph.symbols.get(symbol as usize)?.parent;
            }
            owner()
                .and_then(|o| field_types(graph, o, x))
                .or_else(|| bound_in(graph, x, None))
        }
        (s, Some(x), None) if s != "super" && s != "Self" && SELF_LIKE.contains(&s) => {
            field_types(graph, owner()?, x)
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
    if let Some(types) = receiver_types(call, scope.graph) {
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
