//! `def` / `neighbors` / `impact` subcommand bodies. The answer text comes from
//! the same library functions the MCP tools use, so both surfaces print the
//! same bytes; errors go to stderr with exit 1.

use csp::graph::ImpactOptions;
use csp::indexing::index::CspIndex;
use csp::mcp::{def_output, graph_target, impact_output, neighbors_output};
use csp::types::ContentType;

use super::{search, EXIT_FAILURE, EXIT_SUCCESS};

/// Where the index comes from, as for `search`.
pub(crate) struct Source<'a> {
    pub index: Option<&'a str>,
    pub paths: &'a [String],
    pub content: Vec<ContentType>,
    pub git_ref: Option<String>,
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

/// Load the index, answer the query, print it; the process exit code.
pub(crate) fn run(source: Source, query: &Query) -> u8 {
    let result = search::load_index(source.index, source.paths, source.content, source.git_ref)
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

#[cfg(test)]
mod graph_tests;
