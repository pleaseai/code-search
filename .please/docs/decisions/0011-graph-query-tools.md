# ADR 0011 — Expose the call graph as def, neighbors and impact queries

- **Status**: Accepted
- **Date**: 2026-12-15
- **Deciders**: csp maintainers
- **Context**: [Issue #134](https://github.com/pleaseai/code-search/issues/134) (Epic [#129](https://github.com/pleaseai/code-search/issues/129)); track `graph-query-tools-20261215`
- **Builds on**: [ADR 0010](0010-call-graph-edges-and-signals.md) (call-graph facts and name resolution)

## Context

ADR 0010 gave per-file graph facts and a name-resolved call graph to every indexed code file whose
language has a tags query; line-chunked files and languages without one have none. The graph only
feeds one field on search results: the covering test. To answer "where is `X` defined", "what
calls this" or "what might break if I change this", an agent still searches by text and reads
files to rebuild relationships the index already holds. Upstream semble has no graph, so any
query surface over it is a csp-only extension.

## Decision

1. **Three queries.** `def` takes a name only. `neighbors` and `impact` target a symbol by exact,
   case-sensitive name or by a file path and line. A line selects the innermost symbol whose
   definition spans it.
   - `def` returns every definition of a name.
   - `neighbors` returns direct callers, callees, test callers, and the target file's imports
     and importers. Each call carries its location and confidence.
   - `impact` returns transitive callers, found breadth-first over edges at or above a minimum
     confidence (default 0.8, range 0–1) up to a depth (default 3, range 1–10). Each caller is
     listed once at its shortest distance. It carries the confidence of the edge that reached it,
     the symbol it calls (`via`) and a test flag. File-level callers are listed but not expanded.
2. **One group per definition.** A name with several definitions returns one group per
   definition in `neighbors` and `impact`, rather than merging their results.
3. **No-match results are not errors.**
   - An unknown name, or a line outside every symbol, returns an empty result with a message.
   - For a line outside every symbol, `neighbors` still returns the file's imports and
     importers.
   - Out-of-range options (depth, minimum confidence, limit) are errors that name the allowed
     range.
4. **Derived lookups, no format change.** `resolve()` also builds a name → symbols map and
   per-file import sets from data it already computes. `graph.json` and `INDEX_SCHEMA_VERSION`
   stay as they are, so existing caches answer the queries without a rebuild.
5. **One renderer, three surfaces.**
   - The library methods (`CspIndex::definitions`, `neighbors`, `impact`) return serde
     structs.
   - The CLI subcommands (`csp def|neighbors|impact`) and the MCP tools of the same names
     render them through one function, so both print identical bytes for the same index and
     inputs.
   - Results are ordered by distance, then path, line and name, and every `neighbors` and
     `impact` list is capped by a `limit` (default 50) that reports how many entries it left out.
     `def` returns every definition.
6. **Ranking is untouched.** The queries read the graph and never feed search. The retrieval
   benchmark stays byte-identical.

## Alternatives considered

- **Persisting the name index and import sets**: rejected. They are derived and cheap to rebuild
  in `resolve()`. Revisit if load-time resolution grows by more than about 10%.
- **Re-resolving imports per query**: rejected. It costs O(files) per call.
- **Separate CLI and MCP renderers**: rejected. That is how the existing CLI and MCP paths
  drifted.
- **A path-confidence product per `impact` entry**: rejected. Each entry's edge confidence plus
  `via` lets an agent rebuild a path and judge it.
- **Transitive callees and Node SDK bindings**: deferred. Neither was asked for in #134.

## Consequences

- Agents can answer structural questions in one call instead of search-and-read loops. The
  csp-search skill and agent templates route them to the queries.
- Edges are still resolved by name only, so the results can miss dynamic calls or over-match
  common names. The tool descriptions say so, and the confidence on each edge lets the agent
  weigh it.
- Languages without a tags query (bash, haskell, php, zig) and docs or config content have no
  symbols, so the queries return no definition for them.
