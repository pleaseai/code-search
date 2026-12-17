//! Receiver bindings (#275 step 3): names bound to a type in the file, read by
//! receiver narrowing (`graph::resolve::narrow`).

use std::collections::HashSet;

use super::is_identifier;
use crate::graph::{Binding, CallSite, GraphSymbol};

/// Type names that declare no type: inferred (`var`, `auto`) or `Self`, which
/// names no symbol.
const NOT_A_TYPE: [&str; 5] = ["var", "auto", "dynamic", "let", "Self"];

/// The receivers that read a type: `self`, `this` and `cls` before a field.
const SELF_RECEIVERS: [&str; 3] = ["self", "this", "cls"];

/// The plain type name of a declared type or constructor callee: the outermost
/// type's last path segment, with generic arguments (`<..>`, Python `[..]`),
/// references, pointers, `const`, `mut`, lifetimes and a nullable `?`
/// stripped. Arrays (`A[]`, `A[,]`) and anything else that is not a plain
/// identifier give `None`.
pub(super) fn binding_type(text: &str) -> Option<String> {
    let mut t = text.trim();
    loop {
        let before = t;
        for prefix in ["&", "*", "mut ", "const "] {
            t = t.strip_prefix(prefix).unwrap_or(t).trim_start();
        }
        if let Some(rest) = t.strip_prefix('\'') {
            // A lifetime: `&'a A`.
            t = rest
                .trim_start_matches(|c: char| c.is_alphanumeric() || c == '_')
                .trim_start();
        }
        for suffix in ["*", "&", "?"] {
            t = t.strip_suffix(suffix).unwrap_or(t).trim_end();
        }
        // A trailing `const` only as its own word (`Foo* const`, not
        // `Reconst`).
        if let Some(rest) = t.strip_suffix("const") {
            if rest.ends_with(|c: char| c.is_whitespace() || c == '*' || c == '&') {
                t = rest.trim_end();
            }
        }
        if t == before {
            break;
        }
    }
    let mut path = String::with_capacity(t.len());
    let mut depth = 0usize;
    let mut inside = String::new();
    for c in t.chars() {
        match c {
            '<' | '[' => {
                depth += 1;
                inside.clear();
            }
            '>' | ']' => {
                if c == ']' && depth == 1 && inside.trim_matches([',', ' ']).is_empty() {
                    return None;
                }
                depth = depth.checked_sub(1)?;
            }
            _ if depth == 0 => path.push(c),
            _ => inside.push(c),
        }
    }
    let path = path.trim().trim_end_matches("::").trim_end_matches('.');
    let last = path.rsplit("::").next()?.rsplit('.').next()?.trim();
    (is_identifier(last) && !NOT_A_TYPE.contains(&last)).then(|| last.to_string())
}

/// The scope of a field binding found inside symbol `inner`: the nearest
/// enclosing symbol that is not a function or method (the class of a method
/// that assigns `self.x`), or `None` when there is none.
pub(super) fn field_scope(symbols: &[GraphSymbol], inner: Option<u32>) -> Option<u32> {
    let mut at = inner?;
    loop {
        // `inner` and the parents come from `symbols` itself.
        let s = &symbols[at as usize];
        if !matches!(s.kind.as_str(), "function" | "method") {
            return Some(at);
        }
        at = s.parent?;
    }
}

/// The names `calls` use as a receiver: a single-segment qualifier (`x` in
/// `x.f()`) or the field after `self`, `this` or `cls` (`x` in `this.x.f()`).
fn receiver_names(calls: &[CallSite]) -> HashSet<&str> {
    calls
        .iter()
        .filter_map(|c| {
            let q = c.qualifier.as_deref()?;
            let mut segments = q.split("::").flat_map(|part| part.split('.'));
            match (segments.next(), segments.next(), segments.next()) {
                (Some(one), None, _) => Some(one),
                (Some(first), Some(field), None) if SELF_RECEIVERS.contains(&first) => Some(field),
                _ => None,
            }
        })
        .collect()
}

/// `bindings` without duplicates, keeping only the names some call uses as a
/// receiver: lookups stay in the file, so no other binding is ever read.
pub(super) fn keep_receivers(bindings: Vec<Binding>, calls: &[CallSite]) -> Vec<Binding> {
    let receivers = receiver_names(calls);
    let mut seen = HashSet::new();
    bindings
        .into_iter()
        .filter(|b| receivers.contains(b.name.as_str()) && seen.insert(b.clone()))
        .collect()
}

#[cfg(test)]
#[test]
fn binding_types_keep_the_outer_plain_name() {
    for (text, want) in [
        ("A", Some("A")),
        ("&mut a::Foo<T>", Some("Foo")),
        ("&'a Foo", Some("Foo")),
        ("&Foo", Some("Foo")),
        ("Foo*", Some("Foo")),
        ("const Foo&", Some("Foo")),
        ("Foo?", Some("Foo")),
        ("Reconst", Some("Reconst")),
        ("Foo* const", Some("Foo")),
        ("const Foo* const", Some("Foo")),
        ("std::vector<A>", Some("vector")),
        ("Optional[Foo]", Some("Optional")),
        ("Option<Foo>", Some("Option")),
        ("a.b.Repo", Some("Repo")),
        ("Vec::<T>", Some("Vec")),
        ("Map<String, List<A>>", Some("Map")),
        ("A[]", None),
        ("A[,]", None),
        ("var", None),
        ("auto", None),
        ("Self", None),
        ("dyn Tr", None),
        ("A | null", None),
        ("(A, B)", None),
        ("", None),
    ] {
        assert_eq!(binding_type(text).as_deref(), want, "{text}");
    }
}
