//! Call graph (#132): per-file facts extracted while chunking, and the
//! index-wide graph resolved from them.
//!
//! Deliberate divergence from upstream semble, which ranks every chunk on its
//! own. Each file records its symbols (with full line ranges and the symbol
//! that contains them), its call sites (with the innermost symbol enclosing
//! each), its import specifiers and whether it is a test file. The facts are
//! persisted per file (`graph.json`) and carried over for unchanged files on
//! an incremental rebuild. Calls are resolved to definitions by name across
//! the whole index ([`resolve`]) after every build, load and merge, so an
//! edit, delete or rename refreshes edges from unchanged files too.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

mod imports;
pub(crate) mod query;
mod resolve;

pub use query::{
    neighbor_limit, CallEntry, DefResult, FileNeighbors, ImpactEntry, ImpactGroup, ImpactOptions,
    ImpactResult, NeighborsGroup, NeighborsResult, SymbolLocation, SymbolTarget, Via,
    DEFAULT_IMPACT_DEPTH, DEFAULT_IMPACT_LIMIT, DEFAULT_IMPACT_MIN_CONFIDENCE,
    DEFAULT_NEIGHBOR_LIMIT,
};
pub use resolve::{
    resolve, CallGraph, CoveringTest, Edge, EdgeKind, LanguageGraphStats, SymbolId,
    AMBIGUOUS_LOCAL_CONFIDENCE, COVERING_MAX_HOPS, COVERING_MIN_CONFIDENCE,
};

/// One file's graph facts. Empty lists are omitted when serialized.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileGraph {
    /// The file is a test file under the test-path rules the ranking
    /// penalties use ([`crate::ranking::penalties::is_test_path`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub test: bool,
    /// The facts come from a C++ parse of a file detected as C (a `.h`
    /// header holding C++, #297), so a function with a body is a definition.
    /// Stored only when set.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cpp: bool,
    /// Symbols the file defines, in source order (the definitions #131
    /// extracts, with their full ranges).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub symbols: Vec<GraphSymbol>,
    /// Call sites, in source order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub calls: Vec<CallSite>,
    /// Import specifiers as written (module paths, include paths, ...), in
    /// source order without duplicates.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub imports: Vec<String>,
    /// Import alias name → the import specifier it stands for, in a
    /// deterministic order.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub aliases: BTreeMap<String, String>,
    /// Receivers with a type known in the file (declared locals, parameters
    /// and fields, constructor assignments), kept only for names some call in
    /// the file uses as its receiver. Stored as `b` to keep `graph.json` small.
    #[serde(rename = "b", default, skip_serializing_if = "Vec::is_empty")]
    pub bindings: Vec<Binding>,
}

/// A name bound to a type in one scope: `A x`, `x: A`, `x = new A()`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Binding {
    #[serde(rename = "n")]
    pub name: String,
    /// The type's plain name: the outermost type's last path segment, without
    /// generic arguments, references, pointers or a nullable `?`. Empty for a
    /// name declared without a type (an untyped parameter), which shadows
    /// outer bindings but narrows nothing.
    #[serde(rename = "t")]
    pub ty: String,
    /// Index in [`FileGraph::symbols`] of the symbol the binding belongs to:
    /// the enclosing function or method for a local or parameter, the
    /// enclosing type for a field; `None` at file level.
    #[serde(rename = "s", default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<u32>,
}

/// A symbol a file defines. Lines are 1-indexed and count `\n` only, like
/// chunk lines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphSymbol {
    pub name: String,
    /// The `<kind>` in `@definition.<kind>`.
    pub kind: String,
    /// Line of the name (equal to the matching [`crate::types::Definition`]'s).
    pub line: u32,
    /// First and last line of the whole definition.
    pub start_line: u32,
    pub end_line: u32,
    /// Index in [`FileGraph::symbols`] of the innermost symbol containing this
    /// one; `None` when the file itself contains it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<u32>,
    /// The owning type where `parent` cannot give it: a Rust `impl` target or
    /// a C++ out-of-line definition's scope.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    /// A C++ function or method declared without its body: a prototype or a
    /// member declaration in a class body. A call links to a same-named
    /// definition with the same owner and an equal `signature` over it (#297,
    /// #301), or with the same owner when either signature is unknown. A class
    /// member declared once also links to its class's only out-of-line
    /// definition whatever the spelling (see `prefer_definitions`). Stored
    /// as `decl`, only when set, so a graph without declarations keeps its
    /// bytes.
    #[serde(rename = "decl", default, skip_serializing_if = "std::ops::Not::not")]
    pub declaration: bool,
    /// The normalized parameter types and trailing qualifiers of a C++
    /// function or method, so a declaration pairs with the definition of its
    /// own overload (#301). Stored as `sig`, only when set. `None` for any
    /// other language, and for a C++ parameter list the grammar could not read.
    #[serde(rename = "sig", default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>,
}

/// A call site: the called name as written, and where it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallSite {
    pub name: String,
    pub line: u32,
    /// Index in [`FileGraph::symbols`] of the innermost symbol enclosing the
    /// call; `None` for a call at file level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caller: Option<u32>,
    /// The raw receiver or scope text, set only for a plain dotted or `::`
    /// path. Capped by [`cap_qualifier`]. Stored as `q`, like `qo` below, to
    /// keep `graph.json` small, since the key repeats on every qualified call.
    #[serde(rename = "q", default, skip_serializing_if = "Option::is_none")]
    pub qualifier: Option<String>,
    /// The call form was first captured by a qualifier pattern: no pattern
    /// without `@qualifier` (bundled tags or an earlier csp supplement) matched
    /// its name node. Qualifier narrowing leaves such a call with no edge when
    /// no rule narrows it.
    #[serde(rename = "qo", default, skip_serializing_if = "std::ops::Not::not")]
    pub qualified_only: bool,
}

/// Longest qualifier kept, in chars.
pub const MAX_QUALIFIER_CHARS: usize = 128;

/// Cap a qualifier path at [`MAX_QUALIFIER_CHARS`] by dropping whole leading
/// segments, so the last segment is never cut. Segments are split on `.` and
/// `::`. A last segment longer than the cap gives `None`.
pub fn cap_qualifier(path: &str) -> Option<String> {
    let mut left = path.chars().count();
    let mut rest = (left <= MAX_QUALIFIER_CHARS).then_some(path);
    // One pass: the first segment boundary that leaves at most the cap.
    let mut chars = path.char_indices().peekable();
    while rest.is_none() {
        let (i, c) = chars.next()?;
        left -= 1;
        let len = match c {
            '.' => 1,
            ':' if chars.peek().is_some_and(|&(_, n)| n == ':') => {
                chars.next();
                left -= 1;
                2
            }
            _ => continue,
        };
        if left <= MAX_QUALIFIER_CHARS {
            rest = Some(&path[i + len..]);
        }
    }
    rest.filter(|r| !r.is_empty()).map(str::to_string)
}

/// Graph facts keyed by indexed path, like the `files` manifest. A file with
/// no entry had no graph extracted (line-chunked, or its language has no
/// tags query).
pub type FileGraphs = BTreeMap<String, FileGraph>;

#[cfg(test)]
mod qualifier_tests {
    use super::*;

    #[test]
    fn short_qualifier_is_kept_whole() {
        assert_eq!(cap_qualifier("a.b::c").as_deref(), Some("a.b::c"));
    }

    #[test]
    fn long_qualifier_drops_leading_segments_and_keeps_the_last() {
        let seg = "s".repeat(40);
        let path = format!("{seg}.{seg}::{seg}.{seg}.last");
        let capped = cap_qualifier(&path).unwrap();
        assert!(capped.chars().count() <= MAX_QUALIFIER_CHARS);
        assert!(capped.ends_with(".last"));
        assert!(path.ends_with(&capped));
        // Whole segments only: the result starts at a segment boundary.
        assert!(capped.starts_with(&seg));
    }

    #[test]
    fn oversized_single_segment_gives_none() {
        assert_eq!(cap_qualifier(&"x".repeat(MAX_QUALIFIER_CHARS + 1)), None);
        let path = format!("a.{}", "x".repeat(MAX_QUALIFIER_CHARS + 1));
        assert_eq!(cap_qualifier(&path), None);
    }

    #[test]
    fn empty_fields_are_not_serialized() {
        let graph = FileGraph::default();
        assert_eq!(serde_json::to_string(&graph).unwrap(), "{}");
        let site = CallSite {
            name: "f".into(),
            line: 1,
            caller: None,
            qualifier: None,
            qualified_only: false,
        };
        assert_eq!(
            serde_json::to_string(&site).unwrap(),
            r#"{"name":"f","line":1}"#
        );
    }

    #[test]
    fn qualifier_fields_use_short_keys_and_round_trip() {
        let site = CallSite {
            name: "f".into(),
            line: 1,
            caller: None,
            qualifier: Some("Foo".into()),
            qualified_only: true,
        };
        let json = serde_json::to_string(&site).unwrap();
        assert_eq!(json, r#"{"name":"f","line":1,"q":"Foo","qo":true}"#);
        assert_eq!(serde_json::from_str::<CallSite>(&json).unwrap(), site);
    }

    #[test]
    fn bindings_use_short_keys_and_round_trip() {
        let graph = FileGraph {
            bindings: vec![
                Binding {
                    name: "repo".into(),
                    ty: "A".into(),
                    scope: Some(2),
                },
                Binding {
                    name: "x".into(),
                    ty: "B".into(),
                    scope: None,
                },
                Binding {
                    name: "y".into(),
                    ty: String::new(),
                    scope: Some(1),
                },
            ],
            ..FileGraph::default()
        };
        let json = serde_json::to_string(&graph).unwrap();
        assert_eq!(
            json,
            r#"{"b":[{"n":"repo","t":"A","s":2},{"n":"x","t":"B"},{"n":"y","t":"","s":1}]}"#
        );
        assert_eq!(serde_json::from_str::<FileGraph>(&json).unwrap(), graph);
    }
}
