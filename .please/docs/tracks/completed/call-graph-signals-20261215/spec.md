# Call-graph edges with caller boost, seed expansion and covering tests

> Track: call-graph-signals-20261215

## Overview

> **Outcome (2026-12-15):** the caller boost and seed expansion described below were built, measured and removed by decision (plan.md Decision Log); neither ships. The shipped system records the edges and reports covering tests only, and ranking is unchanged.

Agents search with csp to find the code that answers a question, then often need the code around it: who calls a function, what it imports, and which test covers it. csp ranks each chunk on its own today. It knows which symbols a chunk defines (since #131), but not how chunks relate, so a heavily used function ranks like an unused one, and a chunk that only connects to a strong hit is never pulled in.

This track is Phase 2 of Epic #129 (issue #132). It records call, import, containment and test relations between files and symbols while indexing, and uses them in three ways:
- a boost for symbols with many callers;
- seed expansion, which lets strong results pull in their close neighbours, each ranked below the seed that pulled it in;
- a covering test attached to each result, separate from the ranking.

The graph is an expansion channel from the fused results, not a separate retriever. Each ranking signal ships only if it passes the retrieval benchmark (#130) and the index-time budget. Adding graph signals is a deliberate divergence from upstream semble, and it is recorded as one.

## Requirements

### Functional Requirements

- [ ] FR-1: extract, while indexing, four kinds of relations for every language csp parses whose grammar exposes them:
  - calls from one symbol to another;
  - imports from a file to a module or symbol;
  - containment of a symbol inside a file or another symbol;
  - test-to-target relations.
- [ ] FR-2: resolve each call's target by name against the definitions #131 extracts, and give the resulting edge a confidence: high when the name matches exactly one definition, lower when it matches several. A call whose name matches no definition yields no edge.
- [ ] FR-3: store the relations per file with the index, so that:
  - a saved, reloaded or cache-reused index carries the same edges as a fresh build;
  - an incremental rebuild re-extracts only the changed files' relations and then refreshes name resolution across the index;
  - a cached index written without edges is rebuilt (an explicitly saved index in the older format keeps today's schema-mismatch error on load).
- [ ] FR-4: boost a result by the number of distinct non-test callers of the symbols it defines, counting only edges at or above a confidence threshold, with a capped, diminishing (logarithmic) shape. The constants are tuned on the benchmark, not copied from entire-graph.
- [ ] FR-5: expand the top fused results along high-confidence edges:
  - a neighbour inherits a share of its seed's score, larger when the neighbour itself matches query terms;
  - each neighbour stays below the seed it was reached from;
  - the share, the number of seeds and the edge kinds followed are tuned on the benchmark.
- [ ] FR-6: attach to each returned result the test reachable from its symbols through call or test relations, as its covering test. The covering test does not change the ranking. It is exposed in the library result and in the CLI and MCP output, and documented in both READMEs and the docs site.
- [ ] FR-7: add gold-file recall@10 to the benchmark harness alongside NDCG@10, reported overall, per category and per language, without changing any NDCG@10 value.
- [ ] FR-8: gate the caller boost and seed expansion separately. A signal ships only if, against the baseline:
  - it improves NDCG@10 or recall@10 without regressing the other;
  - overall and symbol-category NDCG@10 stay at or above the baseline.
  A signal that fails after tuning is removed, and its measured numbers are recorded. The edges and covering tests stay either way.
- [ ] FR-9: report the change in index time, index size and mean result tokens on the benchmark corpus against the baseline, and report edge counts and the share of ambiguous call resolutions per language. For each ranking signal, report its per-category and per-language deltas and how many queries it moves up or down, so the size of a gain can be judged; the same benchmark tunes and gates the signals, and no held-out split or minimum gain is required (user decision).
- [ ] FR-10: record the divergence from upstream semble (graph edges, any shipped graph signal, covering tests and the recall metric) in the upstream reference analysis.

### Non-functional Requirements

- [ ] NFR-1: keep total index time on the benchmark corpus within 2× the baseline.
- [ ] NFR-2: keep benchmark runs reproducible: two consecutive runs of the same build produce identical results files.

## Acceptance Criteria

- [ ] AC-001 (FR-2): When a call's name matches two or more definitions, the system shall give that edge a lower confidence than a call whose name matches exactly one definition.
- [ ] AC-002 (FR-4): If every caller of a symbol is in a test file, then the system shall not apply a caller boost to the result that defines it.
- [ ] AC-003 (FR-4): If a symbol's only callers reach it through edges below the confidence threshold, then the system shall not apply a caller boost to it.
- [ ] AC-004 (FR-5): The system shall not rank a neighbour reached through seed expansion above the seed it was reached from.
- [ ] AC-005 (FR-5): When two neighbours of the same seed differ only in whether they match a query term, the system shall give the matching neighbour the larger inherited score.
- [ ] AC-006 (FR-3): When a file is edited, deleted or renamed and the index is rebuilt incrementally, the system shall hold the same edges as a full rebuild of the same files. This includes edges from unchanged files whose call target moved, appeared or disappeared.
- [ ] AC-007 (FR-3): If a cached index was written by a csp version that records no edges, then the system shall rebuild it instead of searching it with edges missing.
- [ ] AC-008 (FR-6): When a result's function is called by a test function, the system shall return that test's file and line range as the result's covering test, in the library result and in the CLI and MCP output.
- [ ] AC-009 (FR-6): If no test reaches a result, then the system shall omit the covering test from that result instead of returning an empty or placeholder value.
- [ ] AC-010 (FR-6): When several tests reach the same result, the system shall return the same covering test on every run of the same index.
- [ ] AC-011 (FR-7): When the harness scores an existing results run, the system shall report the same NDCG@10 values as before recall@10 was added.

## Success Criteria

- [ ] SC-1: the caller boost and seed expansion each improve NDCG@10 or gold-file recall@10 on the benchmark without regressing the other metric, with overall and symbol NDCG@10 at or above the baseline (overall 0.857166, symbol 0.9533). A signal that misses this is removed, and its numbers are recorded (issue #132, user decision).
- [ ] SC-2: total index time on the benchmark corpus is at most 2× the baseline (Epic #129, issue #132).
- [ ] SC-3: tests show that after file edits, deletes and renames, an incremental rebuild gives the same edges as a full rebuild (issue #132).

## Out of Scope

- New MCP tools such as `def`, `neighbors` and `impact`, and graph queries exposed to users (#134, Phase 4).
- Per-result signals, span merge and snippet budgets (#133, Phase 3).
- The covering test in the Node SDK (`@pleaseai/csp-sdk`) types: a follow-up, once the library and wire shape settle.
- Type-aware or cross-language call resolution. Resolution is by name only.
- Using the graph as an independent retriever that returns hits no fused result led to.
- Changing chunk boundaries or the #131 definition boosts.

## Assumptions

- The baseline is `benchmarks/results/csp-default.json` as re-recorded by #131 (overall 0.857166, architecture 0.8036, semantic 0.8552, symbol 0.9533, mean result tokens 1964). It is re-recorded with recall@10 at this track's base commit before any comparison, and the re-record changes no NDCG@10 value.
- "Gold-file recall@10" is the share of a query's target files that appear among its top 10 results, averaged over queries; the plan fixes the exact definition. Upstream semble reports only NDCG@10, so recall@10 is a csp addition.
- "Without regressing the other metric" compares overall values, and every comparison is deterministic: no noise tolerance is assumed. Per-category and per-language deltas are reported, not gated, apart from the symbol-category floor. Comparisons use the unrounded values the harness computes, not the four-decimal summary in the results file.
- Index time is compared as the harness's total per-repo index time over the full corpus: release build, same machine, baseline and candidate run back to back.
- Persisting edges needs a new index format version after #131's version 6. Existing caches rebuild once on first use (AC-007).
- Incremental rebuilds apply to local sources. Git sources rebuild in full today and keep doing so.
- A test is a symbol in a file the existing test-path rules classify as a test. The covering test is reported per result, not per symbol, and the plan fixes both how many call hops count as "reachable" in FR-6 and the tie-break that makes AC-010 deterministic.
- The covering-test output field is additive. Existing CLI and MCP fields keep their names and meaning.
- Everything this track does not deliberately change stays at upstream parity.
