# ADR 0012 — Search output shaping: signals, span merge and snippet budget

- **Status**: Accepted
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
| `C/2` | 1792.05 | 1800 |
| `F/4` | 1966.3 | 2000 |
| `C` | 3584.1 | 3600 |
| `F/2` | 3932.5 | 3900 |

Budget values: **1800, 2000, 3600, 3900** bytes.

## Decision

Measure all rows with the pre-registered values, then keep only the options that pass the gate.
The outcome is under Results.

## Results

Measured on the full corpus (1,251 queries, 63 repos, `top_k` 10) with `csp-bench shape --budgets 1800,2000,3600,3900 --gate`, at commit `cd342ee`. The numbers below are copied from [`benchmarks/results/shaping.json`](../../../benchmarks/results/shaping.json), which stays in the repository as the evidence. Every shaped row ran, so span merge and the budget were judged on the values recorded above.

### Full code

| Row | Tokens per query | Contained share | Content bytes per query |
|-----|------------------|-----------------|-------------------------|
| `baseline` | 2334.09 | 96.08% | 7865.0 |
| `signals` | 2422.66 | 96.08% | 7865.0 |
| `merge` | 2355.94 | 96.40% | 7958.9 |
| `budget=1800` | 690.89 | 85.45% | 1612.8 |
| `budget=2000` | 736.10 | 86.33% | 1783.7 |
| `budget=3600` | 1134.42 | 92.33% | 3290.2 |
| `budget=3900` | 1210.35 | 92.57% | 3577.7 |
| `all(budget=1800)` | 773.38 | 83.61% | 1612.2 |
| `all(budget=2000)` | 817.32 | 84.73% | 1778.5 |
| `all(budget=3600)` | 1209.68 | 92.25% | 3264.0 |
| `all(budget=3900)` | 1283.47 | 92.65% | 3543.5 |

### 10-line cap

| Row | Tokens per query | Contained share | Content bytes per query |
|-----|------------------|-----------------|-------------------------|
| `baseline` | 1222.78 | 96.08% | 3584.1 |
| `signals` | 1311.34 | 96.08% | 3584.1 |
| `merge` | 1188.18 | 96.08% | 3459.8 |
| `budget=1800` | 693.38 | 92.81% | 1597.5 |
| `budget=2000` | 746.03 | 93.76% | 1794.6 |
| `budget=3600` | 1125.16 | 95.76% | 3214.2 |
| `budget=3900` | 1165.67 | 95.92% | 3367.1 |
| `all(budget=1800)` | 776.57 | 92.81% | 1596.6 |
| `all(budget=2000)` | 829.54 | 93.76% | 1795.1 |
| `all(budget=3600)` | 1191.31 | 95.76% | 3149.6 |
| `all(budget=3900)` | 1226.85 | 95.92% | 3283.9 |

### Signals cost

Signals add **88.57 tokens per query at full code** and **88.56 at the 10-line cap** (the `signals`
row minus the `baseline` row). They change neither the order nor the containment.

### Verdicts

**Span merge: FAIL.** The result is split. At the 10-line cap it passes: 1188.18 against 1222.78
tokens per query (-34.6) with an equal contained share (96.08%). At full code it fails: 2355.94
against 2334.09 tokens per query (+21.8), although the contained share rises from 96.08% to 96.40%.
FR-8 needs a pass at both settings, and the rule was recorded before the measurement, so span merge
is removed.

**Snippet budget: FAIL at every pre-registered value.** Each value saves many tokens and lowers the
contained share at both settings:

| Budget (bytes) | Full code: tokens, contained | 10-line cap: tokens, contained |
|----------------|------------------------------|--------------------------------|
| 1800 | 690.89 (-1643.20), 85.45% (-10.63 pts) | 693.38 (-529.40), 92.81% (-3.27 pts) |
| 2000 | 736.10 (-1597.99), 86.33% (-9.75 pts) | 746.03 (-476.75), 93.76% (-2.32 pts) |
| 3600 | 1134.42 (-1199.67), 92.33% (-3.75 pts) | 1125.16 (-97.62), 95.76% (-0.32 pts) |
| 3900 | 1210.35 (-1123.74), 92.57% (-3.51 pts) | 1165.67 (-57.11), 95.92% (-0.16 pts) |

Baseline: 2334.09 tokens and 96.08% at full code; 1222.78 tokens and 96.08% at the 10-line cap. The
budget fails because the first relevant hit is often not the top result, so cutting later results
to a location removes code the agent needed. The closest value, 3900 at the cap, still loses 0.16
points.

**Signals: exempt**, ships opt-in.

## Decision (final)

Ship **signals only**, opt-in and off by default, on `search` and `find_related`. Remove span merge
and the snippet budget completely: their code, their result fields (`merged_from`, location-only),
their tests and their `csp-bench shape` rows are gone, and they are never exposed on the CLI or in
MCP. Their measured numbers stay in this record and in `benchmarks/results/shaping.json`. The
benchmark crate keeps the `baseline` and `signals` rows and the containment metric, and writes a
file only when `--output` is given, so the evidence file is not overwritten.
