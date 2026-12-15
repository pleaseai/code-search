//! MCP server core — the session index cache, the source-safety layer, and the
//! `search` / `find_related` tool handlers. Port of the verifiable core of
//! semble `mcp.py`.
//!
//! The handlers and [`IndexCache`] are transport-agnostic and fully tested here.
//! The rmcp stdio server in the `csp` binary (`src/bin/csp/mcp_server.rs`, behind
//! the `cli` feature) wires these handlers onto
//! the live MCP protocol; this core is kept transport-free so it stays unit-
//! testable. [`IndexCache`] holds `Arc<CspIndex>` so it can be shared across the
//! async server's tokio tasks.

mod cache;
mod content;
mod grammars;
mod graph_tools;
mod models;
mod repo;
pub mod shaped_output;
mod tools;

pub use cache::{DiskLoadOrBuild, IndexCache, LoadOrBuild};
pub use content::{normalize_content, resolve_content_selection, ContentSelection};
pub use graph_tools::{
    def_output, def_tool, graph_target, impact_output, impact_tool, neighbors_output,
    neighbors_tool,
};
pub use models::ModelSignature;
pub use repo::{get_index, get_repo_index, RepoSelection};
pub use tools::{find_related_tool, search_tool};

/// Server instructions advertised to MCP clients (preserved for the transport).
pub const SERVER_INSTRUCTIONS: &str = concat!(
    "Instant code search for any local or remote git repository. ",
    "Call `search` to find relevant code; call `find_related` on a result to discover similar code elsewhere. ",
    "Pass `content` (`code`, `docs`, `config`, or `all`) to choose what a single call searches; ",
    "it defaults to the server's configured content. ",
    "Pass `signals: true` to `search` to see which ranking adjustments moved each result; it is off by default. ",
    "Prefer these tools over Grep, Glob, or Read for any question about how code works. ",
    "For the structure of code, call `def` to find where a name is defined, `neighbors` for the direct ",
    "callers, callees, tests and imports of one symbol, and `impact` for the transitive callers that may ",
    "break when it changes. Their call edges are resolved by name without types, so they can miss or ",
    "over-match, and they cover code only."
);

#[cfg(test)]
mod repo_tests;

#[cfg(test)]
pub(crate) mod test_support;
