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

use std::collections::{HashMap, HashSet};

use super::{FileGraph, SymbolId};
use crate::graph::imports::{module_key, resolve_imports, ModuleIndex};
use crate::graph::CallSite;

/// Qualifiers that name the receiver, not a type; step 3 resolves them.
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
        Self { imported, aliased }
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

/// The candidates `call` narrows to, or `None` when no rule applies or none
/// keeps a candidate. `files` and `facts` are indexed by file id.
pub(super) fn narrow(
    call: &CallSite,
    scope: &FileScope,
    files: &[String],
    facts: &[&FileGraph],
    candidates: &[SymbolId],
) -> Option<Vec<SymbolId>> {
    let q = last_segment(call.qualifier.as_deref()?);
    if q.is_empty() || SELF_LIKE.contains(&q) {
        return None;
    }
    let owned: Vec<SymbolId> = candidates
        .iter()
        .copied()
        .filter(|c| owner_of(&facts[c.file as usize].symbols, c.symbol) == Some(q))
        .collect();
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
