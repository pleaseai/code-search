//! rmcp stdio MCP server. Transport layer for the `csp::mcp` tool core.
//!
//! Exposes the `search` and `find_related` tools and the `def`, `neighbors` and
//! `impact` graph query tools over the Model Context Protocol (stdio transport).
//! The tool bodies delegate to the transport-agnostic, unit-tested handlers in
//! `csp::mcp`; this module only owns the rmcp wiring (parameter schemas, the
//! tool router, the server handler, and the runtime).

use std::sync::Arc;

use anyhow::Result;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, Content, Implementation, ServerCapabilities, ServerInfo};
use rmcp::transport::stdio;
use rmcp::{tool, tool_handler, tool_router, ErrorData as McpError, ServerHandler, ServiceExt};
use tokio::sync::Mutex;

use csp::graph::ImpactOptions;
use csp::mcp::{
    def_tool, find_related_tool, impact_tool, neighbors_tool, resolve_content_selection,
    search_tool, ContentSelection, DiskLoadOrBuild, IndexCache, LoadOrBuild, RepoSelection,
    SERVER_INSTRUCTIONS,
};
use csp::shape::ShapeOptions;
use csp::stats::default_stats_file;
use csp::types::ContentType;
use csp::utils::resolve_snippet_lines;

/// MCP default: signature + first body lines, enough to confirm a location
/// while spending far fewer tokens than the full chunk (semble#198).
fn default_max_snippet_lines() -> Option<i64> {
    Some(10)
}

/// Parameters for the `search` tool (mirrors the upstream `mcp.py` tool args).
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct SearchParams {
    /// Natural-language or code query.
    pub query: String,
    /// A local directory path or https:// or http:// git URL (e.g.
    /// https://github.com/org/repo) to index and search, or a list of them to
    /// search several repos at once. Indexes are cached after the first call,
    /// so repeat queries are fast. Multi-repo results prefix file_path with the
    /// repo name. Omitted or empty, it defaults to the server's pre-configured
    /// source.
    pub repo: Option<RepoSelection>,
    /// Maximum number of results (default 5).
    pub top_k: Option<u32>,
    /// Lines of source per result. Default 10 = signature + first body lines,
    /// enough to confirm the location. 0 = file path and line range only. Pass
    /// `null` for the full chunk when the snippet lacks context.
    #[serde(default = "default_max_snippet_lines")]
    pub max_snippet_lines: Option<i64>,
    /// Content to search: `code`, `docs`, `config`, or `all`. Defaults to the
    /// MCP server's configured content (`--content`).
    pub content: Option<ContentSelection>,
    /// Report the ranking adjustments that moved each result as a `signals`
    /// list of names (default false).
    #[serde(default)]
    pub signals: Option<bool>,
}

/// Parameters for the `find_related` tool.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct FindRelatedParams {
    /// Path to the file as stored in the index (use `file_path` from a search result).
    pub file_path: String,
    /// Line number within that file.
    pub line: i64,
    /// The repo (or list of repos) to search, as passed to `search`. For
    /// several repos, pass `file_path` with its repo-name prefix, as returned.
    pub repo: Option<RepoSelection>,
    /// Maximum number of results (default 5).
    pub top_k: Option<u32>,
    /// Lines of source per result. Default 10 = signature + first body lines.
    /// 0 = location only. Pass `null` for the full chunk.
    #[serde(default = "default_max_snippet_lines")]
    pub max_snippet_lines: Option<i64>,
    /// Content containing the related file: `code`, `docs`, `config`, or
    /// `all`. Defaults to the MCP server's configured content (`--content`).
    pub content: Option<ContentSelection>,
    /// Report the ranking adjustments that moved each result as a `signals`
    /// list of names (default false).
    #[serde(default)]
    pub signals: Option<bool>,
}

/// Parameters for the `def` tool.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct DefParams {
    /// The exact, case-sensitive symbol name to look up (not a pattern).
    pub name: String,
    /// The repo (or list of repos) to search, as passed to `search`. For
    /// several repos, locations carry the repo-name prefix on `file_path`.
    pub repo: Option<RepoSelection>,
    /// Content to search: `code`, `docs`, `config`, or `all`. Defaults to the
    /// MCP server's configured content (`--content`).
    pub content: Option<ContentSelection>,
}

/// Parameters for the `neighbors` tool.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct NeighborsParams {
    /// Exact symbol name. Pass this, or `file_path` with `line`, not both.
    pub name: Option<String>,
    /// Path of the file as stored in the index (use `file_path` from a search
    /// result). Pass with `line` instead of `name`.
    pub file_path: Option<String>,
    /// Line inside the symbol; the innermost symbol covering it is used.
    pub line: Option<i64>,
    /// Maximum entries per list (default 50); longer lists report `omitted`.
    pub limit: Option<u32>,
    /// The repo (or list of repos) to search, as passed to `search`. For
    /// several repos, pass `file_path` with its repo-name prefix, as returned.
    pub repo: Option<RepoSelection>,
    /// Content to search: `code`, `docs`, `config`, or `all`. Defaults to the
    /// MCP server's configured content (`--content`).
    pub content: Option<ContentSelection>,
}

/// Parameters for the `impact` tool.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct ImpactParams {
    /// Exact symbol name. Pass this, or `file_path` with `line`, not both.
    pub name: Option<String>,
    /// Path of the file as stored in the index (use `file_path` from a search
    /// result). Pass with `line` instead of `name`.
    pub file_path: Option<String>,
    /// Line inside the symbol; the innermost symbol covering it is used.
    pub line: Option<i64>,
    /// How many call hops to follow, 1 to 10 (default 3).
    pub depth: Option<i64>,
    /// Follow only edges at least this confident, 0 to 1 (default 0.8). An
    /// ambiguous name match scores 1/k; pass a lower value to include them.
    pub min_confidence: Option<f64>,
    /// Maximum callers listed per definition, nearest first (default 50).
    pub limit: Option<u32>,
    /// The repo (or list of repos) to search, as passed to `search`. For
    /// several repos, pass `file_path` with its repo-name prefix, as returned.
    pub repo: Option<RepoSelection>,
    /// Content to search: `code`, `docs`, `config`, or `all`. Defaults to the
    /// MCP server's configured content (`--content`).
    pub content: Option<ContentSelection>,
}

/// Index cache shared by every clone of [`CspMcpServer`]. The seam is boxed so
/// tests can count builds; production always uses [`DiskLoadOrBuild`].
type SharedCache = Arc<Mutex<IndexCache<Box<dyn LoadOrBuild + Send>>>>;

/// MCP server holding the session index cache, the default source, and the
/// default content selection. Clones share one cache, so every HTTP session
/// served from one process hits the same warm indexes.
#[derive(Clone)]
pub struct CspMcpServer {
    cache: SharedCache,
    default_source: Option<String>,
    default_ref: Option<String>,
    /// Content types indexed when a tool call omits `content` (the `--content`
    /// flag; code-only by default).
    default_content: Vec<ContentType>,
    /// Where token-savings telemetry is appended; `None` disables recording
    /// (used by tests so they don't touch the real `~/.csp/savings.jsonl`).
    stats_file: Option<std::path::PathBuf>,
    tool_router: ToolRouter<CspMcpServer>,
}

#[tool_router]
impl CspMcpServer {
    pub(crate) fn new(
        default_source: Option<String>,
        default_ref: Option<String>,
        content: Vec<ContentType>,
    ) -> Self {
        Self::with_seam(
            default_source,
            default_ref,
            content,
            Box::new(DiskLoadOrBuild::default()),
        )
    }

    /// Like [`CspMcpServer::new`], with an explicit build seam.
    fn with_seam(
        default_source: Option<String>,
        default_ref: Option<String>,
        content: Vec<ContentType>,
        seam: Box<dyn LoadOrBuild + Send>,
    ) -> Self {
        Self {
            cache: Arc::new(Mutex::new(IndexCache::with_seam(seam))),
            default_source,
            default_ref,
            default_content: content,
            stats_file: Some(default_stats_file()),
            tool_router: Self::tool_router(),
        }
    }

    #[tool(
        description = "Search a codebase with a natural-language or code query. Pass a git URL or local path as `repo` to index it on demand; indexes are cached for the session. Use this to find where something is implemented, understand a library, or locate related code. Pass `signals: true` to list the ranking adjustments that moved each result."
    )]
    async fn search(
        &self,
        Parameters(p): Parameters<SearchParams>,
    ) -> Result<CallToolResult, McpError> {
        let content = resolve_content_selection(p.content, &self.default_content);
        let mut cache = self.cache.lock().await;
        let out = search_tool(
            &mut cache,
            self.default_source.as_deref(),
            self.default_ref.as_deref(),
            &p.query,
            p.repo.as_ref(),
            &content,
            p.top_k.unwrap_or(5) as usize,
            &ShapeOptions {
                signals: p.signals.unwrap_or(false),
            },
            resolve_snippet_lines(p.max_snippet_lines),
            self.stats_file.as_deref(),
        );
        Ok(CallToolResult::success(vec![Content::text(out)]))
    }

    #[tool(
        description = "Find code chunks semantically similar to a specific location in a file. Use after `search` to explore related implementations or callers. Pass file_path and line from a prior search result. With `signals: true` each result carries an empty `signals` list, since no ranking adjustments run."
    )]
    async fn find_related(
        &self,
        Parameters(p): Parameters<FindRelatedParams>,
    ) -> Result<CallToolResult, McpError> {
        let content = resolve_content_selection(p.content, &self.default_content);
        let mut cache = self.cache.lock().await;
        let out = find_related_tool(
            &mut cache,
            self.default_source.as_deref(),
            self.default_ref.as_deref(),
            &p.file_path,
            p.line,
            p.repo.as_ref(),
            &content,
            p.top_k.unwrap_or(5) as usize,
            &ShapeOptions {
                signals: p.signals.unwrap_or(false),
            },
            resolve_snippet_lines(p.max_snippet_lines),
            self.stats_file.as_deref(),
        );
        Ok(CallToolResult::success(vec![Content::text(out)]))
    }

    #[tool(
        description = "Find where a symbol name is defined (exact, case-sensitive name; every definition across the index). Use instead of `search` when you already know the name. Names are resolved by name with no types, so it can miss or over-match; code only."
    )]
    async fn def(&self, Parameters(p): Parameters<DefParams>) -> Result<CallToolResult, McpError> {
        let content = resolve_content_selection(p.content, &self.default_content);
        let mut cache = self.cache.lock().await;
        let out = def_tool(
            &mut cache,
            self.default_source.as_deref(),
            self.default_ref.as_deref(),
            &p.name,
            p.repo.as_ref(),
            &content,
        );
        Ok(CallToolResult::success(vec![Content::text(out)]))
    }

    #[tool(
        description = "Show the direct callers, callees, tests and imports of one symbol, given its name or a file_path and line. Use after `search` or `def` to see how a symbol is used; prefer `impact` for what a change may break. Call edges are resolved by name with no types, so they can miss or over-match; code only."
    )]
    async fn neighbors(
        &self,
        Parameters(p): Parameters<NeighborsParams>,
    ) -> Result<CallToolResult, McpError> {
        let content = resolve_content_selection(p.content, &self.default_content);
        let mut cache = self.cache.lock().await;
        let out = neighbors_tool(
            &mut cache,
            self.default_source.as_deref(),
            self.default_ref.as_deref(),
            p.name.as_deref(),
            p.file_path.as_deref(),
            p.line,
            p.limit.map(|l| l as usize),
            p.repo.as_ref(),
            &content,
        );
        Ok(CallToolResult::success(vec![Content::text(out)]))
    }

    #[tool(
        description = "List what may break when a symbol changes: its transitive callers, nearest first, with distance, confidence and whether the caller is a test. Pass a name or a file_path and line. Use before editing a function. Edges are resolved by name with no types, so they can miss or over-match; code only."
    )]
    async fn impact(
        &self,
        Parameters(p): Parameters<ImpactParams>,
    ) -> Result<CallToolResult, McpError> {
        let content = resolve_content_selection(p.content, &self.default_content);
        let mut cache = self.cache.lock().await;
        let out = impact_tool(
            &mut cache,
            self.default_source.as_deref(),
            self.default_ref.as_deref(),
            p.name.as_deref(),
            p.file_path.as_deref(),
            p.line,
            &ImpactOptions {
                depth: p.depth,
                min_confidence: p.min_confidence,
                limit: p.limit.map(|l| l as usize),
            },
            p.repo.as_ref(),
            &content,
        );
        Ok(CallToolResult::success(vec![Content::text(out)]))
    }
}

// `router = self.tool_router` routes through the stored field (the default
// `Self::tool_router()` would rebuild the router on every call and leave the
// field unread).
#[tool_handler(router = self.tool_router)]
impl ServerHandler for CspMcpServer {
    fn get_info(&self) -> ServerInfo {
        // Without an explicit `Implementation`, rmcp reports its own crate
        // name and version (`rmcp`/`1.7.0`) as the server's identity.
        ServerInfo::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("csp", env!("CARGO_PKG_VERSION")))
            .with_instructions(SERVER_INSTRUCTIONS.to_string())
    }
}

#[cfg(test)]
impl CspMcpServer {
    /// Code-only server over `source` with an injected build seam and no
    /// savings telemetry (keeps tests off the real `~/.csp/savings.jsonl`).
    pub(crate) fn for_test(source: Option<String>, seam: Box<dyn LoadOrBuild + Send>) -> Self {
        let mut server = Self::with_seam(source, None, vec![ContentType::Code], seam);
        server.stats_file = None;
        server
    }
}

/// Start the MCP server on stdio and block until the client disconnects.
///
/// `default_source` is the source indexed when a tool call omits `repo`;
/// `default_ref` pins the git revision for that default source (the `--ref`
/// flag); `content` is the content-type filter applied when a tool call omits
/// its own `content` selection.
pub fn run_mcp(
    default_source: Option<String>,
    default_ref: Option<String>,
    content: Vec<ContentType>,
) -> Result<()> {
    let rt = tokio::runtime::Runtime::new()?;
    block_then_abandon(rt, async move {
        let service = CspMcpServer::new(default_source, default_ref, content)
            .serve(stdio())
            .await?;
        service.waiting().await?;
        Ok::<(), anyhow::Error>(())
    })
}

/// Drive `fut` to completion on `rt`, then abandon the runtime without joining
/// its workers.
///
/// Tool handlers run synchronous index/model work inline on a runtime worker.
/// Dropping the runtime would join that worker, so `csp mcp` would stay alive
/// after stdin EOF until an in-flight index build finished.
/// `shutdown_background` returns immediately, so the process exits without
/// waiting for them. It runs from a drop guard so a panic in `fut` abandons the
/// runtime too, instead of joining it during unwinding.
pub(crate) fn block_then_abandon<F: std::future::Future>(
    rt: tokio::runtime::Runtime,
    fut: F,
) -> F::Output {
    struct Abandon(Option<tokio::runtime::Runtime>);
    impl Drop for Abandon {
        fn drop(&mut self) {
            if let Some(rt) = self.0.take() {
                rt.shutdown_background();
            }
        }
    }
    let guard = Abandon(Some(rt));
    guard.0.as_ref().expect("runtime is set").block_on(fut)
}

#[cfg(test)]
#[path = "mcp_server_tests.rs"]
mod tests;
