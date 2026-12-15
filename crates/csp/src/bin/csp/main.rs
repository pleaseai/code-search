//! `csp` CLI entrypoint. Port of semble `cli.py`.
//!
//! Wires the clap subcommands to the `csp` core: search / find-related route
//! through the on-disk auto-cache (or an explicit `--index`), index builds and
//! persists, savings/clear drive telemetry, and init writes an agent file.

mod clear;
mod file_types;
mod graph;
mod init;
mod init_pointer;
mod init_skill;
mod mcp_http;
mod mcp_server;
mod search;

use std::path::Path;
use std::process::ExitCode;

use clap::{Parser, Subcommand, ValueEnum};
use csp::indexing::index::{CspIndex, LoadOptions};
use csp::stats::{default_stats_file, format_savings_report, now_secs};
use csp::types::ContentType;
use csp::utils::{is_git_url, resolve_snippet_lines};

#[derive(Parser)]
#[command(name = "csp", version, about = "Instant local code search for agents")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum ContentFilter {
    Code,
    Docs,
    Config,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Agent {
    Antigravity,
    Claude,
    Commandcode,
    Copilot,
    Cursor,
    Gemini,
    Grok,
    Kilo,
    Kiro,
    Opencode,
    Pi,
    Qwen,
    Reasonix,
}

#[derive(Subcommand)]
enum Command {
    /// Search for code matching a query.
    Search {
        query: String,
        /// Local paths or git URLs to search together (default: current
        /// directory). Several are merged into one ranked list, with each
        /// `file_path` prefixed by its repo's label.
        paths: Vec<String>,
        #[arg(long = "top-k", short = 'k')]
        top_k: Option<usize>,
        /// Lines of source per result (default: full chunk). 10 = signature +
        /// body, 0 = no code.
        #[arg(long = "max-snippet-lines", value_name = "N")]
        max_snippet_lines: Option<i64>,
        #[arg(long, value_enum, num_args = 1..)]
        content: Vec<ContentFilter>,
        /// Path to a pre-built index (bypasses the auto-cache). Single path
        /// only.
        #[arg(long)]
        index: Option<String>,
        /// Branch or tag for a git URL. Single path only.
        #[arg(long = "ref")]
        git_ref: Option<String>,
    },
    /// Find code similar to a specific location.
    #[command(name = "find-related")]
    FindRelated {
        /// File path as shown in search results (`<label>/path` when several
        /// paths are searched together).
        file: String,
        line: String,
        /// Local paths or git URLs to search together (default: current
        /// directory).
        paths: Vec<String>,
        #[arg(long = "top-k", short = 'k')]
        top_k: Option<usize>,
        /// Lines of source per result (default: full chunk). 10 = signature +
        /// body, 0 = no code.
        #[arg(long = "max-snippet-lines", value_name = "N")]
        max_snippet_lines: Option<i64>,
        #[arg(long, value_enum, num_args = 1..)]
        content: Vec<ContentFilter>,
        #[arg(long)]
        index: Option<String>,
        #[arg(long = "ref")]
        git_ref: Option<String>,
    },
    /// Show where a symbol name is defined.
    Def {
        /// Exact, case-sensitive symbol name.
        name: String,
        /// Local paths or git URLs to search together (default: current
        /// directory).
        paths: Vec<String>,
        #[arg(long, value_enum, num_args = 1..)]
        content: Vec<ContentFilter>,
        #[arg(long)]
        index: Option<String>,
        #[arg(long = "ref")]
        git_ref: Option<String>,
    },
    /// Show the direct callers, callees, tests and imports of a symbol.
    Neighbors {
        /// Exact symbol name (or use --file with --line).
        #[arg(long, conflicts_with_all = ["file", "line"], required_unless_present = "file")]
        name: Option<String>,
        /// File path as shown in search results; needs --line.
        #[arg(long, requires = "line")]
        file: Option<String>,
        /// Line inside the symbol; needs --file.
        #[arg(long, requires = "file", allow_hyphen_values = true)]
        line: Option<i64>,
        /// Local paths or git URLs to search together (default: current
        /// directory).
        paths: Vec<String>,
        /// Maximum entries per list (default 50).
        #[arg(long)]
        limit: Option<usize>,
        #[arg(long, value_enum, num_args = 1..)]
        content: Vec<ContentFilter>,
        #[arg(long)]
        index: Option<String>,
        #[arg(long = "ref")]
        git_ref: Option<String>,
    },
    /// Show what may break when a symbol changes: its transitive callers.
    Impact {
        /// Exact symbol name (or use --file with --line).
        #[arg(long, conflicts_with_all = ["file", "line"], required_unless_present = "file")]
        name: Option<String>,
        /// File path as shown in search results; needs --line.
        #[arg(long, requires = "line")]
        file: Option<String>,
        /// Line inside the symbol; needs --file.
        #[arg(long, requires = "file", allow_hyphen_values = true)]
        line: Option<i64>,
        /// Local paths or git URLs to search together (default: current
        /// directory).
        paths: Vec<String>,
        /// Call hops to follow, 1 to 10 (default 3).
        #[arg(long, allow_hyphen_values = true)]
        depth: Option<i64>,
        /// Follow only edges at least this confident, 0 to 1 (default 0.8).
        #[arg(long = "min-confidence", allow_hyphen_values = true)]
        min_confidence: Option<f64>,
        /// Maximum callers listed per definition (default 50).
        #[arg(long)]
        limit: Option<usize>,
        #[arg(long, value_enum, num_args = 1..)]
        content: Vec<ContentFilter>,
        #[arg(long)]
        index: Option<String>,
        #[arg(long = "ref")]
        git_ref: Option<String>,
    },
    /// Build a pre-built index and write it to a directory.
    Index {
        path: Option<String>,
        #[arg(long, short = 'o')]
        out: Option<String>,
        #[arg(long, value_enum, num_args = 1..)]
        content: Vec<ContentFilter>,
    },
    /// Run the MCP server (stdio transport; `--http` for streamable HTTP).
    Mcp {
        path: Option<String>,
        #[arg(long = "ref")]
        git_ref: Option<String>,
        #[arg(long, value_enum, num_args = 1..)]
        content: Vec<ContentFilter>,
        /// Serve MCP over streamable HTTP on 127.0.0.1 instead of stdio, so
        /// several agents can share one server.
        #[arg(long)]
        http: bool,
        /// Port for `--http` [default: 8000].
        #[arg(long, requires = "http", value_name = "PORT")]
        port: Option<u16>,
    },
    /// Write a csp sub-agent file (or, with --skill, the csp-search skill)
    /// for your coding agent.
    Init {
        #[arg(long, short = 'a', value_enum)]
        agent: Option<Agent>,
        #[arg(long)]
        force: bool,
        /// Install the csp-search skill instead of the sub-agent: writes
        /// .agents/skills/csp-search/SKILL.md, plus
        /// .claude/skills/csp-search/SKILL.md with --agent claude (other
        /// agents add nothing beyond .agents/skills/).
        #[arg(long)]
        skill: bool,
        /// With --skill: install under the home directory instead of the
        /// project (~/.agents/skills/, plus ~/.claude/skills/ with --agent
        /// claude). ~/.agents/skills/ is shared by every agent that reads it.
        #[arg(long, requires = "skill")]
        global: bool,
        /// With --skill: add a marked one-line pointer to the skill in the
        /// agent's instructions file (AGENTS.md, plus CLAUDE.md with --agent
        /// claude; with --global, the agent's user-level file).
        #[arg(long, requires = "skill")]
        pointer: bool,
    },
    /// List the file extensions indexed per content type.
    #[command(name = "file-types")]
    FileTypes {
        #[arg(long, value_enum, num_args = 1.., default_value = "all")]
        content: Vec<ContentFilter>,
    },
    /// Show token savings and usage stats.
    Savings {
        #[arg(long)]
        verbose: bool,
    },
    /// Clear cached data.
    Clear {
        /// One of: all, index, savings, orphans. `orphans` removes cached
        /// indexes whose source path no longer exists (not part of `all`).
        what: String,
    },
}

/// Process exit codes returned by `dispatch` / `run_clear` (mapped to
/// `ExitCode` in `run`). Plain `u8` so tests can assert on them directly.
const EXIT_SUCCESS: u8 = 0;
const EXIT_FAILURE: u8 = 1;

/// Resolve `--content` flags to content types (empty → code-only; `all` → all),
/// in [`ContentType::normalize`]'s canonical form.
fn resolve_content(filters: &[ContentFilter]) -> Vec<ContentType> {
    if filters.is_empty() {
        return vec![ContentType::Code];
    }
    if filters.contains(&ContentFilter::All) {
        return vec![ContentType::Code, ContentType::Docs, ContentType::Config];
    }
    let types: Vec<ContentType> = filters
        .iter()
        .map(|f| match f {
            ContentFilter::Code => ContentType::Code,
            ContentFilter::Docs => ContentType::Docs,
            ContentFilter::Config => ContentType::Config,
            ContentFilter::All => unreachable!(),
        })
        .collect();
    ContentType::normalize(&types)
}

fn run() -> ExitCode {
    ExitCode::from(dispatch(Cli::parse().command))
}

/// Execute a parsed subcommand, returning a process exit code (`0` success,
/// `1` failure). Split from `run` — and returning a plain `u8` rather than
/// `ExitCode` — so the dispatch logic is unit-testable without going through
/// `Cli::parse` (which reads argv) or an opaque, non-comparable `ExitCode`.
fn dispatch(command: Command) -> u8 {
    dispatch_with_stats(command, &default_stats_file())
}

/// [`dispatch`] with the token-savings file injected so tests can redirect the
/// telemetry that `search` / `find-related` append (keeping the real `~/.csp`
/// untouched).
fn dispatch_with_stats(command: Command, stats_file: &Path) -> u8 {
    match command {
        Command::Init {
            agent,
            force,
            skill,
            global,
            pointer,
        } => init::dispatch_init(init::InitArgs {
            agent,
            force,
            skill,
            global,
            pointer,
        }),
        Command::Savings { verbose } => {
            print!(
                "{}",
                format_savings_report(&default_stats_file(), verbose, now_secs())
            );
            EXIT_SUCCESS
        }
        Command::Clear { what } => clear::run_clear(&what),
        Command::FileTypes { content } => {
            println!(
                "{}",
                file_types::file_types_output(&resolve_content(&content))
            );
            EXIT_SUCCESS
        }
        Command::Index { path, out, content } => {
            let Some(out) = out else {
                eprintln!("--out / -o is required for `index`.");
                return EXIT_FAILURE;
            };
            let path = path.unwrap_or_else(|| ".".to_string());
            let options = LoadOptions {
                content: Some(resolve_content(&content)),
                ..Default::default()
            };
            let built = if is_git_url(&path) {
                CspIndex::from_git(&path, &options, None)
            } else {
                // Seed from the index already in `out`, if compatible, so only
                // changed files are re-chunked and re-embedded.
                CspIndex::from_path_incremental(Path::new(&path), &options, Path::new(&out))
            };
            match built.and_then(|idx| idx.save(Path::new(&out), None)) {
                Ok(()) => EXIT_SUCCESS,
                Err(e) => {
                    eprintln!("{e}");
                    EXIT_FAILURE
                }
            }
        }
        Command::Search {
            query,
            paths,
            top_k,
            max_snippet_lines,
            content,
            index,
            git_ref,
        } => {
            match search::load_index(index.as_deref(), &paths, resolve_content(&content), git_ref) {
                Ok(idx) => {
                    println!(
                        "{}",
                        search::search_output(
                            &idx,
                            &query,
                            top_k.unwrap_or(5),
                            resolve_snippet_lines(max_snippet_lines),
                            Some(stats_file),
                        )
                    );
                    EXIT_SUCCESS
                }
                Err(e) => {
                    eprintln!("{e}");
                    EXIT_FAILURE
                }
            }
        }
        Command::Def {
            name,
            paths,
            content,
            index,
            git_ref,
        } => graph::run(
            graph::Source {
                index: index.as_deref(),
                paths: &paths,
                content: resolve_content(&content),
                git_ref,
            },
            &graph::Query::Def { name },
        ),
        Command::Neighbors {
            name,
            file,
            line,
            paths,
            limit,
            content,
            index,
            git_ref,
        } => graph::run(
            graph::Source {
                index: index.as_deref(),
                paths: &paths,
                content: resolve_content(&content),
                git_ref,
            },
            &graph::Query::Neighbors {
                name,
                file,
                line,
                limit,
            },
        ),
        Command::Impact {
            name,
            file,
            line,
            paths,
            depth,
            min_confidence,
            limit,
            content,
            index,
            git_ref,
        } => graph::run(
            graph::Source {
                index: index.as_deref(),
                paths: &paths,
                content: resolve_content(&content),
                git_ref,
            },
            &graph::Query::Impact {
                name,
                file,
                line,
                options: csp::graph::ImpactOptions {
                    depth,
                    min_confidence,
                    limit,
                },
            },
        ),
        Command::FindRelated {
            file,
            line,
            paths,
            top_k,
            max_snippet_lines,
            content,
            index,
            git_ref,
        } => {
            let idx = match search::load_index(
                index.as_deref(),
                &paths,
                resolve_content(&content),
                git_ref,
            ) {
                Ok(idx) => idx,
                Err(e) => {
                    eprintln!("{e}");
                    return EXIT_FAILURE;
                }
            };
            match search::find_related_output(
                &idx,
                &file,
                &line,
                top_k.unwrap_or(5),
                resolve_snippet_lines(max_snippet_lines),
                Some(stats_file),
            ) {
                Ok(out) => {
                    println!("{out}");
                    EXIT_SUCCESS
                }
                Err(e) => {
                    eprintln!("{e}");
                    EXIT_FAILURE
                }
            }
        }
        Command::Mcp {
            path,
            git_ref,
            content,
            http,
            port,
        } => {
            // `path` is the default source for tool calls that omit `repo`;
            // None when no path was given (the tool then requires an explicit `repo`).
            // `git_ref` (--ref) pins the revision when that default source is a git URL.
            let content = resolve_content(&content);
            let served = if http {
                let port = port.unwrap_or(mcp_http::DEFAULT_PORT);
                mcp_http::run_mcp_http(path, git_ref, content, port)
            } else {
                mcp_server::run_mcp(path, git_ref, content)
            };
            match served {
                Ok(()) => EXIT_SUCCESS,
                Err(e) => {
                    eprintln!("{e}");
                    EXIT_FAILURE
                }
            }
        }
    }
}

fn main() -> ExitCode {
    run()
}

#[cfg(test)]
#[path = "main_tests.rs"]
mod tests;
