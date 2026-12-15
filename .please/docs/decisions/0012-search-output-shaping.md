# ADR 0012 — Search output shaping: signals, span merge and snippet budget

- **Status**: Proposed
- **Date**: 2026-12-15
- **Deciders**: csp maintainers
- **Context**: [Issue #133](https://github.com/pleaseai/code-search/issues/133) (Epic [#129](https://github.com/pleaseai/code-search/issues/129)); track `search-output-shaping-20261215`
- **Builds on**: [ADR 0010](0010-call-graph-edges-and-signals.md) (covering tests on results), [ADR 0011](0011-graph-query-tools.md) (the shared output path)

## Context

Agents that call `search` often read a result, then open the file again to see the code around it,
or spend tokens on low-ranked snippets they never use. #133 adds three opt-in ways to shape the
result list: signals (which ranking adjustments moved a result), span merge (close hits in one file
come back as one span) and a snippet budget (lower-ranked results that no longer fit come back as a
location only). All three are off by default; the ranking never changes. Upstream semble has no
output shaping, so this is a csp-only extension.

Signals only add information. Span merge and the budget exist to save tokens, so they ship only if
the benchmark shows that they do without losing the first relevant hit more often (FR-8). This
record fixes the measurement and the budget values before the first shaped row runs, so the values
cannot be tuned to the result.

## Options

1. **Signals**: a `signals` list per result naming each boost, penalty or decay that changed its
   score. Exempt from the gate; the report states the tokens it adds per query.
2. **Span merge**: same-file hits at most 40 lines apart, in a span of at most 80 lines, become one
   result at the best member's rank.
3. **Snippet budget**: a byte budget over returned code in rank order; from the first result that
   does not fit, that result and every lower-ranked one return a location only.

## Definitions

- **Corpus**: the pinned csp-bench corpus, 1,251 queries over 63 repos. Each repo is indexed once,
  exactly as the `default` variant does, and every row runs on that index.
- **Result count**: `top_k = 10`, as in `csp-bench run`.
- **Tokens per query**: chars/4 (integer division on the character count) of the exact text
  `csp::mcp::shaped_output::search_output` renders, which is the compact JSON the CLI and MCP print.
  The mean is over all queries.
- **Settings**: full code (`max_snippet_lines` unset, the CLI default) and the 10-line cap
  (`max_snippet_lines = 10`, the MCP default).
- **Rows**, per setting: `baseline` (no option), `signals`, `merge`, `budget=<B>` for each budget
  value, and `all(budget=<B>)` (signals, merge and budget) for each budget value.
- **First relevant hit**: the first result, in rank order, whose file and line range match any
  relevant target of the query (primary or secondary), by the benchmark's own location match.
- **Contained**: the first relevant hit returns code (it is not location-only and the cap does not
  omit its content) and, for at least one relevant target it matches, the returned lines cover the
  target. A whole-file target is covered by any returned code. A span target `(ts, te)` is covered
  when `start_line <= ts` and `covered_end >= te`, where `covered_end` is the result's `end_line`
  with no cap, and otherwise the smaller of `end_line` and `start_line + returned_lines - 1`. A
  query with no relevant hit is not contained. The **contained share** is the share of queries that
  are contained.
- **Content bytes per query** (reported for every row): the UTF-8 bytes of the code the wire
  carries across the 10 results, after the line cap, with location-only results counting 0.

## Gate (FR-8)

An option passes at a setting when its mean tokens per query are lower than the baseline's and its
contained share is no lower than the baseline's. Span merge passes when it passes at both settings.
The budget passes when at least one budget value passes at both settings with its `budget=<B>` row;
the verdict of every value is reported. Signals are exempt. An option that fails is removed, and its
numbers stay in this record.

## Pre-registered budget values

Measured before any shaped row ran, with `csp-bench shape --rows baseline` in release, on the full
corpus (the baseline row is the unshaped output):

| Setting | Mean content bytes per query |
|---------|------------------------------|
| 10-line cap (`C`) | 3584.1 |
| Full code (`F`) | 7865.0 |

Rule, fixed in advance: the budget values are `C/2`, `C`, `F/4` and `F/2`, each rounded to the
nearest 100 bytes, deduplicated and ascending.

| Rule term | Exact | Rounded |
|-----------|-------|---------|
| `C/2` | 1792.0 | 1800 |
| `F/4` | 1966.3 | 2000 |
| `C` | 3584.1 | 3600 |
| `F/2` | 3932.5 | 3900 |

Budget values: **1800, 2000, 3600, 3900** bytes.

## Decision

Proposed: measure all rows with these values, then keep only the options that pass the gate. The
decision, the verdicts and the final Accepted status are recorded under Results by T006.

## Results

To be filled in after the measured run.
