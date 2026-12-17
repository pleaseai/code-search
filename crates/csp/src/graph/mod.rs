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
}

/// Graph facts keyed by indexed path, like the `files` manifest. A file with
/// no entry had no graph extracted (line-chunked, or its language has no
/// tags query).
pub type FileGraphs = BTreeMap<String, FileGraph>;
