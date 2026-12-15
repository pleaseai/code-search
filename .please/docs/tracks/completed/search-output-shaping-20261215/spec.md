# Search output shaping: signals, span merge and snippet budget

> Track: search-output-shaping-20261215

## Overview

> **Outcome (2026-12-15):** only signals shipped. Span merge and the snippet budget were built, measured under FR-8 and failed the gate, so both were removed; their numbers are in [ADR-0012](../../../decisions/0012-search-output-shaping.md). The requirements below are kept as written when the track was planned.

Agents that call `search` often read a result, then open the file again to see the code around it, or spend tokens on low-ranked snippets they never use. This track adds three opt-in ways to shape the result list so an agent needs fewer follow-up reads and fewer tokens:

- **Signals.** Each result says which ranking adjustments moved it (for example "definition" or "test-file penalty"), so an agent can judge a hit without opening it.
- **Span merge.** Hits that sit close together in one file come back as one contiguous span instead of several fragments.
- **Snippet budget.** A caller sets a size budget; top-ranked results keep their code, and lower-ranked results that no longer fit come back as a location only.

All three are off by default. With none of them requested, the output is byte-identical to today's, and the ranking never changes. Each option is measured on the retrieval-quality benchmark (#130), and span merge and the snippet budget ship only if the numbers show they save tokens without losing the first relevant hit more often. This is a csp-only extension: upstream semble has no output shaping, so it is recorded as a divergence.

Part of epic #129. It builds on the result shape that #132 extended with `covering_test` and on the shared output path that #134 introduced.

## Requirements

### Functional Requirements

- [ ] FR-1: report, when signals are requested, a list of named ranking adjustments on each result: every boost or penalty that changed that result's score during ranking. Names are stable and documented, one per adjustment kind: file coherence boost, definition boost, stem-match boost, embedded-symbol boost, test-file penalty, re-export/barrel penalty, declaration-file penalty, compat/example-directory penalty and file-saturation decay.
- [ ] FR-2: merge, when span merge is requested, results in the same file whose line ranges are at most 40 lines apart (counted from one hit's last line to the next hit's first line) into one result covering the contiguous span from the first line to the last, as long as the merged span is at most 80 lines. Hits merge in line order: a hit joins the span before it when both limits hold, and otherwise starts a new span. The merged result takes the rank, score, signals and covering test of its best-ranked member, shows the file's lines for the whole span (including lines between the original hits), and records the line ranges of the hits it merged.
- [ ] FR-3: apply, when a snippet budget is requested, a size budget to the returned code in rank order. A result whose code fits in the budget that remains keeps its code; from the first result that does not fit, that result and every lower-ranked one return location only: path and line range without code, keeping every other field the result reports. The top-ranked result always keeps its code.
- [ ] FR-4: offer the three options independently, all off by default, and let them combine. When several are on, span merge runs before the snippet budget, so the budget is spent on merged spans.
- [ ] FR-5: apply the options to both `search` and `find_related`. For `find_related`, which runs no ranking adjustments, signals come back as an empty list.
- [ ] FR-6: expose the options through the library, the CLI and the MCP server, with identical results across the three for the same index, query and options.
- [ ] FR-7: measure on the benchmark query set, for each option alone and for all three together, (a) mean tokens returned per query and (b) the share of queries whose first relevant hit is fully contained in the returned code. Report both against today's output at the same result count, for full code (the CLI default) and for the 10-line cap (the MCP default). The snippet budget is measured at one or more budget values, each recorded in the decision record before the measurement runs.
- [ ] FR-8: keep span merge and the snippet budget only if each lowers mean tokens per query against today's output at each setting FR-7 measures (full code and the 10-line cap) without lowering the share of queries whose first relevant hit is fully contained. An option that does not is removed, and its numbers are recorded in the decision record. Signals are exempt from this gate; the report states how many tokens they add per query.
- [ ] FR-9: document the options in both READMEs, the docs site, the MCP tool descriptions, the agent and skill templates, and the semble divergence notes.

### Non-functional Requirements

- [ ] NFR-1: leave ranking unchanged. The benchmark results stay byte-identical to the current baseline (NDCG@10 0.857166, recall@10 0.965691).
- [ ] NFR-2: keep the default output byte-identical, for every surface, when no option is requested.
- [ ] NFR-3: require no index rebuild and no change to the on-disk index format.
- [ ] NFR-4: produce deterministic output: the same index, query and options always give the same results in the same order.

## Acceptance Criteria

- [ ] AC-001 (FR-1): When signals are requested and a result's chunk defines the queried symbol, that result's signals shall include the definition boost.
- [ ] AC-002 (FR-1): When signals are requested and a result comes from a test file while the sparse leg contributes, that result's signals shall include the test-file penalty.
- [ ] AC-003 (FR-1): When signals are requested and no adjustment changed a result's score, that result shall carry an empty signal list.
- [ ] AC-004 (FR-2): When span merge is requested and two hits in one file are 30 lines apart and the span from the first hit's first line to the second hit's last line is at most 80 lines, the system shall return one result covering that span.
- [ ] AC-005 (FR-2): If merging two same-file hits would produce a span longer than 80 lines, then the system shall return them as separate results.
- [ ] AC-006 (FR-2): When span merge is requested and two hits in one file are more than 40 lines apart, the system shall return them as separate results.
- [ ] AC-007 (FR-3): When a snippet budget smaller than the top result's code is requested, the system shall still return the top result's code.
- [ ] AC-016 (FR-3): When a snippet budget smaller than the top result's code is requested, the system shall return every lower-ranked result as location only.
- [ ] AC-008 (FR-3): When a snippet budget larger than all returned code is requested, the system shall return every result's code unchanged.
- [ ] AC-009 (FR-4): When span merge and a snippet budget are both requested, the system shall spend the budget on the merged spans, not on the hits they replaced.
- [ ] AC-010 (FR-5): When signals are requested from `find_related`, every result shall carry an empty signal list.
- [ ] AC-011 (FR-6): When the same query and options go through the CLI and the MCP server on one index, both shall return the same results.
- [ ] AC-012 (NFR-2): The system shall not change any byte of `search` or `find_related` output, on any surface, when no option is requested.
- [ ] AC-013 (FR-8): If an option fails the FR-8 gate, then the system shall not expose that option.
- [ ] AC-014 (FR-8): If an option fails the FR-8 gate, then the decision record shall hold its measured numbers.
- [ ] AC-015 (FR-3): When a snippet budget is requested and a result's code does not fit in the budget that remains, the system shall return that result and every lower-ranked result as location only, even when a lower-ranked result's code would fit.

## Out of Scope

- Ranking changes of any kind, including new boosts or penalties.
- Turning any option on by default, for the CLI or for MCP clients.
- Node SDK bindings for the new options (a follow-up).
- A caller boost signal: the caller boost was measured and removed in #132.
- Shaping the output of `def`, `neighbors` and `impact`.
- Caller-adjustable merge distance or span cap; the 40- and 80-line values are fixed.
- Choosing an option preset or agent-specific defaults; agents opt in per call.

## Assumptions

- Span merge thresholds use the issue's values as exact numbers: at most 40 lines between hits and at most 80 lines per merged span.
- Span merge can return fewer results than the requested count; it does not fetch more results to refill the list.
- The snippet budget is a byte budget, as the issue says, and is spent on the code after any line cap the caller already set.
- "Fully contained" means the returned code covers every line of the target's annotated span. For a target annotated as a whole file, the first relevant hit counts as contained when it returns code at all.
- Token counts in the report come from one documented counting method used for every row, so the rows compare with each other.
- Surfaces follow #134: library, CLI and MCP; the Node SDK is out of scope.
