# Symbol graph query tools: def, neighbors and impact

> Track: graph-query-tools-20261215

## Overview

csp now records, for every indexed code file, the symbols it defines, the calls between them, the
files it imports and which callers are tests (#132). Today that knowledge only feeds one field on
search results, the covering test. Agents that need to answer "where is `X` defined", "what calls
this" or "what might break if I change this" still have to search by text and read files to
reconstruct relationships the index already holds.

This track exposes the symbol graph as three queries, available as MCP tools next to `search` and
`find_related`, as CLI subcommands, and as library methods:

- **def**: every definition of a symbol name, with its file, line and kind.
- **neighbors**: the direct callers, callees, imports and tests of one symbol, each relationship
  with its confidence.
- **impact**: the transitive callers of a symbol up to a depth limit, with test callers flagged.

These queries are a csp-only extension: upstream semble has no graph tools. Search ranking does not
change.

## Requirements

### Functional Requirements

- [ ] FR-1: return, for a symbol name, every definition in the index with its file path, line,
  end line and kind.
- [ ] FR-2: identify the target symbol of `neighbors` and `impact` either by name or by a file path
  and line, where the line selects the innermost symbol whose definition spans it.
- [ ] FR-3: return, for a target symbol, its direct callers in non-test files, its callees, and
  its test callers, each call relationship with its location and confidence, plus the files its
  file imports and the files that import its file, each import relationship as the linked file's
  path.
- [ ] FR-4: return, for a target symbol, its transitive callers up to a depth limit, following only
  relationships at or above a minimum confidence, with each caller's distance from the target and a
  flag marking callers in test files.
- [ ] FR-5: default `impact` to depth 3 and minimum confidence 0.8, accept a caller-supplied depth
  from 1 to 10 and a caller-supplied minimum confidence from 0 to 1, and report the values used.
- [ ] FR-6: when a symbol name matches several definitions in `neighbors` or `impact`, return one
  group per matching definition, each with that definition's location and kind and its own result
  set.
- [ ] FR-7: expose `def`, `neighbors` and `impact` as MCP tools, as CLI subcommands of the same
  names and as library methods, accepting the same repository selection as `search` (local path
  or git URL, optional ref, one or several repositories) and reusing the same index cache.
- [ ] FR-8: produce identical results from the MCP tool, the CLI subcommand and the library method
  for the same index and the same inputs.
- [ ] FR-9: cap the number of entries a `neighbors` or `impact` result returns at a
  caller-adjustable limit, and state in the output when entries were left out.
- [ ] FR-10: update the csp-search agent and skill templates, and their plugin copies, so agents
  are told when to use `def`, `neighbors` and `impact` rather than `search`.
- [ ] FR-11: document the three queries in both READMEs, the docs site's MCP and CLI pages, and the
  semble reference as a deliberate divergence from upstream.

### Non-functional Requirements

- [ ] NFR-1: leave search ranking unchanged: benchmark results stay identical to the current
  baseline (overall NDCG@10 0.857166, recall@10 0.965691).
- [ ] NFR-2: answer from indexes in the current on-disk format (the one that already holds the
  call-graph facts from #132) without changing that format or forcing a rebuild.
- [ ] NFR-3: return results in a stable, documented order, so two calls on the same index give
  byte-identical output.

## Acceptance Criteria

- [ ] AC-001 (FR-1): When a name has two or more definitions, `def` shall return all of them.
- [ ] AC-002 (FR-3): When a symbol has a definition but no callers, callees, imports or tests,
  `neighbors` shall return that definition with every relationship list empty.
- [ ] AC-003 (FR-1): If a name matches no definition, then `def`, `neighbors` and `impact` shall
  return an empty result that says no definition was found, not an error.
- [ ] AC-004 (FR-2): When a file path and line fall inside a method nested in a class,
  `neighbors` shall target the method, not the class.
- [ ] AC-005 (FR-2): If a file path and line fall outside every symbol in that file, then
  `neighbors` shall return the file's imports and importers and say that no symbol covers the
  line.
- [ ] AC-006 (FR-4): When a test calls a function that calls the target, `impact` shall list the
  function at distance 1 and the test at distance 2 with its test flag set.
- [ ] AC-007 (FR-4, FR-5): When the only path to a caller passes through a relationship below the
  minimum confidence, `impact` shall leave that caller out, and shall include it when the caller
  lowers the minimum confidence.
- [ ] AC-008 (FR-4): When callers form a cycle, `impact` shall list each caller once, at its
  shortest distance, and terminate.
- [ ] AC-009 (FR-5): If a caller asks for a depth outside 1 to 10 or a minimum confidence outside 0
  to 1, then the tool shall reject the request with a message naming the allowed range.
- [ ] AC-010 (FR-7): When an index spans several repositories, relationships shall stay within one
  repository, and every location shall carry the path that identifies its repository.
- [ ] AC-011 (FR-8): When the CLI subcommand and the MCP tool run the same query on the same index,
  their outputs shall be identical.
- [ ] AC-012 (FR-9): When `impact` finds more callers than the limit, it shall return the nearest
  callers first, up to the limit, and report how many were left out.
- [ ] AC-013 (FR-10): The csp-search skill template and its plugin copy shall stay byte-identical,
  and the template drift guard (#124) shall pass.
- [ ] AC-014 (FR-6): When a name has two or more definitions, `neighbors` and `impact` shall
  return one group per definition.
- [ ] AC-015 (FR-2): If a file path and line fall outside every symbol in that file, then `impact`
  shall return an empty result that says no symbol covers the line.

## Out of Scope

- Node SDK bindings (`@pleaseai/csp-sdk`) for the three queries. That is a follow-up.
- Any change to search ranking, or graph-based ranking signals (removed in #132, ADR-0010).
- Improving edge resolution: qualified-name matching, type-aware dispatch, and the two deferred
  #132 findings (merged edges keep the first call's line; the 1/k split spans every candidate).
- Symbols in languages without a tags query (bash, haskell, php, zig). They have no definitions,
  so the queries return no definition for them.
- Docs and config content. The graph covers code only.
- Transitive callees ("what does this depend on"). Only callers are transitive.

## Assumptions

- Name matching is exact and case-sensitive against the definition names #131 extracts (`parse`,
  not `Parser.parse`).
- "Imports" are file-to-file relationships, because import resolution in #132 is file-level, so
  `neighbors` reports them for the target symbol's file.
- A test caller is a caller in a file the test-path rules mark as a test, as in #132's `Tests`
  relationships.
- The output is a snake_case JSON document like the existing CLI and MCP search output. The plan
  fixes the exact shape and the default entry limit.
- `impact` reports, for each caller, the confidence of the relationship that reached it; the plan
  decides whether a path confidence is also shown.
