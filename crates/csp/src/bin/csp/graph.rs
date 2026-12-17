//! `def` / `neighbors` / `impact` subcommand bodies. The answer text comes from
//! the same library functions the MCP tools use, so both surfaces print the
//! same bytes; errors go to stderr with exit 1.

use clap::Args;
use csp::graph::{neighbor_limit, ImpactOptions};
use csp::indexing::index::CspIndex;
use csp::mcp::{def_output, graph_target, impact_output, neighbors_output};

use super::{resolve_content, search, ContentFilter, EXIT_FAILURE, EXIT_SUCCESS};

/// Where the index comes from, as for `search`.
#[derive(Debug, Args)]
pub(crate) struct GraphSource {
    /// Local paths or git URLs to search together (default: current
    /// directory).
    paths: Vec<String>,
    #[arg(long, value_enum, num_args = 1..)]
    content: Vec<ContentFilter>,
    #[arg(long)]
    index: Option<String>,
    #[arg(long = "ref")]
    git_ref: Option<String>,
}

/// The symbol a query is about: a name, or a file and line.
#[derive(Debug, Args)]
pub(crate) struct SymbolArgs {
    /// Exact symbol name (or use --file with --line).
    #[arg(long, conflicts_with_all = ["file", "line"], required_unless_present = "file")]
    name: Option<String>,
    /// File path as shown in search results; needs --line.
    #[arg(long, requires = "line")]
    file: Option<String>,
    /// Line inside the symbol; needs --file.
    #[arg(long, requires = "file", allow_hyphen_values = true)]
    line: Option<i64>,
}

#[derive(Debug, Args)]
pub(crate) struct DefArgs {
    /// Exact, case-sensitive symbol name.
    name: String,
    #[command(flatten)]
    source: GraphSource,
}

#[derive(Debug, Args)]
pub(crate) struct NeighborsArgs {
    #[command(flatten)]
    symbol: SymbolArgs,
    #[command(flatten)]
    source: GraphSource,
    /// Maximum entries per list (default 50).
    #[arg(long)]
    limit: Option<usize>,
}

#[derive(Debug, Args)]
pub(crate) struct ImpactArgs {
    #[command(flatten)]
    symbol: SymbolArgs,
    #[command(flatten)]
    source: GraphSource,
    /// Call hops to follow, 1 to 10 (default 3).
    #[arg(long, allow_hyphen_values = true)]
    depth: Option<i64>,
    /// Follow only edges at least this confident, 0 to 1 (default 0.8).
    #[arg(long = "min-confidence", allow_hyphen_values = true)]
    min_confidence: Option<f64>,
    /// Maximum callers listed per definition (default 50).
    #[arg(long)]
    limit: Option<usize>,
}

pub(crate) enum Query {
    Def {
        name: String,
    },
    Neighbors {
        name: Option<String>,
        file: Option<String>,
        line: Option<i64>,
        limit: Option<usize>,
    },
    Impact {
        name: Option<String>,
        file: Option<String>,
        line: Option<i64>,
        options: ImpactOptions,
    },
}

/// The text a query prints, or the error message.
pub(crate) fn answer(index: &CspIndex, query: &Query) -> Result<String, String> {
    match query {
        Query::Def { name } => Ok(def_output(index, name)),
        Query::Neighbors {
            name,
            file,
            line,
            limit,
        } => {
            let target = graph_target(name.as_deref(), file.as_deref(), *line)?;
            neighbors_output(index, &target, *limit)
        }
        Query::Impact {
            name,
            file,
            line,
            options,
        } => {
            let target = graph_target(name.as_deref(), file.as_deref(), *line)?;
            impact_output(index, &target, options)
        }
    }
}

/// Reject out-of-range options before any index is loaded or built (#274).
fn check(query: &Query) -> Result<(), String> {
    match query {
        Query::Impact { options, .. } => options.validate().map(|_| ()),
        Query::Neighbors { limit, .. } => neighbor_limit(*limit).map(|_| ()),
        Query::Def { .. } => Ok(()),
    }
}

/// Check the options, load the index, answer the query, print it; the process
/// exit code.
fn run(source: GraphSource, query: &Query) -> u8 {
    let content = resolve_content(&source.content);
    let result = check(query)
        .and_then(|()| {
            search::load_index(
                source.index.as_deref(),
                &source.paths,
                content,
                source.git_ref,
            )
        })
        .and_then(|index| answer(&index, query));
    match result {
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

pub(crate) fn run_def(args: DefArgs) -> u8 {
    run(args.source, &Query::Def { name: args.name })
}

pub(crate) fn run_neighbors(args: NeighborsArgs) -> u8 {
    let SymbolArgs { name, file, line } = args.symbol;
    run(
        args.source,
        &Query::Neighbors {
            name,
            file,
            line,
            limit: args.limit,
        },
    )
}

pub(crate) fn run_impact(args: ImpactArgs) -> u8 {
    let SymbolArgs { name, file, line } = args.symbol;
    run(
        args.source,
        &Query::Impact {
            name,
            file,
            line,
            options: ImpactOptions {
                depth: args.depth,
                min_confidence: args.min_confidence,
                limit: args.limit,
            },
        },
    )
}

#[cfg(test)]
mod graph_tests;
