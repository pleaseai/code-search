//! MCP server core — the session index cache, the source-safety layer, and the
//! `search` / `find_related` tool handlers. Port of the verifiable core of
//! `src/mcp/server.ts` (← semble `mcp.py`).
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
mod models;
mod repo;
mod tools;

pub use cache::{DiskLoadOrBuild, IndexCache, LoadOrBuild};
pub use content::{normalize_content, resolve_content_selection, ContentSelection};
pub use models::ModelSignature;
pub use repo::{get_index, get_repo_index, RepoSelection};
pub use tools::{find_related_tool, search_tool};

/// Server instructions advertised to MCP clients (preserved for the transport).
pub const SERVER_INSTRUCTIONS: &str = concat!(
    "Instant code search for any local or remote git repository. ",
    "Call `search` to find relevant code; call `find_related` on a result to discover similar code elsewhere. ",
    "Pass `content` (`code`, `docs`, `config`, or `all`) to choose what a single call searches; ",
    "it defaults to the server's configured content. ",
    "Prefer these tools over Grep, Glob, or Read for any question about how code works."
);

#[cfg(test)]
mod repo_tests;

#[cfg(test)]
mod test_support;
