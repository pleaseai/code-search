# Plan: Call-graph edges with caller boost, seed expansion and covering tests

> Track: call-graph-signals-20261215
> Spec: [spec.md](./spec.md)

## Overview

- **Source**: /please:plan
- **Track**: call-graph-signals-20261215
- **Issue**: #132
- **Created**: 2026-12-15
- **Approach**: Extract per-file graph facts from the tree the chunker already parses, persist them per file, resolve the call graph index-wide after every build or load, then gate each ranking signal separately on NDCG@10 and recall@10.
- **Plan Depth**: standard
- **Planned At**: 6bd7f2f

## Context

### Problem

Issue #131 left per-chunk definitions but no relations. `compile_tags_source` (`chunking/core.rs`) disables every `@reference.*` pattern. Bundled `@reference.call` captures cover python, rust, go, javascript (so typescript/tsx), java and ruby; C, C++ and C# have none, and no tags query captures imports.

### STOP Conditions

- Fewer than 14 of the 19 benchmark languages yield call sites after T001's supplements: report the per-language table and wait.
- Index time on the benchmark corpus exceeds 2× the baseline at any gate: report and wait. Do not trade extraction coverage for time without a decision.
- Re-recording the baseline with recall@10 changes any NDCG@10 value: report and wait (AC-011).

### Non-Goals

Considered and not built:
- Persisting resolved edges: they depend on other files' definitions and would go stale on incremental builds. Revisit if resolution costs more than ~10% of load time.
- Import resolution beyond path-suffix matching: unresolved imports are dropped and counted.
- A held-out benchmark split or minimum-gain threshold (spec FR-9).

## Architecture Decision

**Extraction.** One extra query per language runs on the tree `chunk_tree` already builds: the bundled tags query recompiled with only its `@reference.call` patterns, plus csp supplements in `chunking/queries/` for missing call captures and for imports. Per-file facts: symbols with full line ranges (from the `@definition` node), call sites with their innermost enclosing symbol, import specifiers, and a test flag from the existing `TEST_FILE_RE`/`TEST_DIR_RE` rules exposed as one public helper. Containment comes from nested symbol ranges. A call from a test file is a `TESTS` edge.

**Resolution.** A call's name is matched against the symbols of its index partition (the whole index, or one repo of a merged index), and the target is chosen before a self-edge is dropped. One match other than the caller scores 1.0. Among several, a unique candidate in the caller's file scores 0.8; when that file has none, a unique candidate in an imported file scores 0.8; otherwise each of the k candidates scores 1/k. When the caller is itself a candidate, only another candidate in its file (0.8, or 1/k among several) or a unique imported one (0.8) gets the edge; otherwise the call is recursion and yields no edge. No match, no edge. The constants live in one place and are reported, not gated.

**Storage.** A new `graph.json` holds the per-file facts, keyed like the `files` manifest and carried over for unchanged files through `PreviousIndex`. Resolution runs index-wide after the file loop in `create_index_with_grammars` and after `load_from_disk`, so deletes and renames refresh edges from unchanged files for free (AC-006). `INDEX_SCHEMA_VERSION` goes 6→7, `CHUNKER_VERSION` is bumped, and `CspIndex::merge` re-keys `graph.json` like the manifest.

**Search.** The resolved graph reaches `search()` as an optional `Arc` in `SearchOptions`; without one, ranking is identical to today. The caller boost runs after `apply_query_boost` in `max_score` units. Seed expansion follows, before `rerank_top_k`, so penalties and saturation still apply, and each neighbour is capped strictly below its seed (AC-004). The covering test is computed in `CspIndex::search` for the final top-k only, as an optional `SearchResult` field that `result_to_dict` writes as `covering_test` and omits when absent.

**Benchmark.** recall@10 is added with `#[serde(default)]`, so old results files still parse. `compare` gains a recall check and a symbol floor from exact per-repo values. `run --per-query <path>` writes a side file for FR-9's moved-query counts, keeping the results JSON reproducible. Variants `no-caller-boost`, `no-expansion` and `no-graph` isolate each signal.

_No ADR in force is contradicted: ADR-0009 keeps the #131 definition boosts unchanged, and ADR-0003 parity holds wherever no graph is passed._

## Tasks

- [x] T001 [SPIKE] Measure call-site and import extraction coverage on the 19 benchmark languages, and add csp supplement queries for the gaps (file: crates/csp/src/chunking/queries/)
  Validation: a per-language table (bundled call captures, supplement call captures, import captures, sample counts from one benchmark repo per language) recorded in the Decision Log; every supplement compiles.
  Method: the `#[ignore]` network tests for supplement compilation, plus a scratch count over `mise run bench:quality`'s synced repos.
  STOP: fewer than 14 of 19 languages yield call sites.
- [x] T002 Add gold-file recall@10, a per-query side file and recall plus symbol-floor checks to csp-bench, then re-record the baseline (file: benchmarks/src/run.rs)
  Validation: the re-recorded `csp-default.json`, `csp-regex-defs.json` and `csp-bm25.json` differ from the committed files only by the added recall fields (AC-011). `compare --fail-on-regression` fails on a candidate that lowers recall@10 or symbol NDCG@10, and older results files still parse.
  Method: `cargo test -p csp-bench`, plus a `git diff` of the re-recorded files filtered to non-recall lines.
- [x] T003 Extract per-file graph facts while chunking, without changing chunks or definitions (file: crates/csp/src/chunking/core.rs) (depends on T001)
  Validation: for an offline Python fixture, facts list each symbol's line range, each call with its enclosing symbol, the imports and the test flag. A file that fails to parse yields no facts, and chunks and definitions are byte-identical to before.
  Method: offline `tree-sitter-python` unit tests in `core.rs` and `cargo test --workspace`.
- [x] T004 Persist graph facts per file and resolve the call graph index-wide on build, incremental rebuild, load and merge (file: crates/csp/src/indexing/create.rs) (depends on T003)
  Validation: incremental rebuilds after an edit, a delete and a rename yield the same resolved edges as a full rebuild, including an unchanged file whose call target was deleted (AC-006); a schema-6 cache rebuilds (AC-007) while an explicit schema-6 `--index` keeps the mismatch error; confidence follows the Architecture Decision rule (AC-001); save/load and merge round-trip the graph.
  Method: new tests beside `incremental_reindex_reuses_updates_and_prunes` and `load_or_build_rebuilds_a_schema_5_cache`, plus `cargo test --workspace`.
- [x] T005 Return each result's covering test in the library result and in CLI and MCP output (file: crates/csp/src/utils.rs) (depends on T004)
  Validation: AC-008, AC-009 and AC-010 hold through `CspIndex::search`, `csp search --json` and the MCP `search` tool. Output for an index with no tests is byte-identical to today's. Ranking order is unchanged by the covering test.
  Method: `utils.rs` wire tests (including the upstream key-order test), MCP tool tests, and `/verify`.
- [x] T006 Add the caller boost, tune it on the benchmark, and keep or remove it under the gate (file: crates/csp/src/ranking/boosting.rs) (depends on T002, T004)
  Validation: AC-002 and AC-003 hold in unit tests. The Decision Log records each tuning run and the default-vs-`no-caller-boost` comparison (NDCG@10, recall@10, symbol floor, moved queries, per-language deltas). If the gate fails, the code is removed and the numbers are kept.
  Method: `cargo test --workspace`, `mise run bench:quality`, `csp-bench compare --fail-on-regression`.
  STOP: the boost passes only through a constant at the edge of its tuned range.
- [x] T007 Add seed expansion, tune it, and keep or remove it under the gate (file: crates/csp/src/search.rs) (depends on T006)
  Validation: AC-004 and AC-005 hold in unit tests. The gate compares against T006's outcome, with the same records as T006 and the same removal rule.
  Method: `cargo test --workspace`, `mise run bench:quality`, `csp-bench compare --fail-on-regression`.
- [x] T008 Gate the final default build against the baseline and report cost (file: benchmarks/results/csp-default.json) (depends on T007)
  Validation: the final default passes `compare --fail-on-regression` against the T002 baseline, two runs are byte-identical (NFR-2), index time is ≤2× (NFR-1), index size, mean tokens, edge counts and the per-language ambiguous-resolution share are in the Decision Log, and the baseline is re-recorded from this build.
  Method: two `mise run bench:quality` runs plus the stderr "Index cost" lines for base and candidate, run back to back.
  STOP: index time exceeds 2×, or the final build regresses either metric.
- [x] T009 Document edges, covering tests, any shipped signal and recall@10 (file: .please/docs/references/semble.md) (depends on T008)
  Validation: semble.md §4.10/§4.12/§5/§6.1 and a new ADR-0010 record the divergence and gate outcomes; README.md and README.ko.md agree on `covering_test`, as do the docs site's cli, mcp-server and how-it-works pages; the benchmark README lists the new variants and recall field; the two skill template copies stay byte-identical.
  Method: `bun run lint`, `mise run docs:build`, and `cmp` of the two skill files.

## Key Files

- `crates/csp/src/chunking/core.rs` (`compile_tags_source`, `chunk_tree`, `extract_definitions`)
- `crates/csp/src/chunking/queries/`: new call and import supplements
- `crates/csp/src/indexing/create.rs`, `indexing/types.rs` (`PreviousIndex`, `CreateIndexResult`)
- `crates/csp/src/indexing/index.rs` with `index/chunks_file.rs`, `index/merge.rs`, `index/manifest.rs`
- `crates/csp/src/indexing/cache_orchestrator.rs`
- `crates/csp/src/search.rs`, `ranking/boosting.rs`, `ranking/penalties.rs`
- `crates/csp/src/utils.rs`, `crates/csp/src/types.rs`
- `crates/csp-node/src/lib.rs` (must compile with the new `SearchResult` field; no SDK output change)
- `benchmarks/src/metrics.rs`, `run.rs`, `variant.rs`, `main.rs`
- `.please/docs/references/semble.md`, `.please/docs/decisions/`, `README.md`, `README.ko.md`, `docs/src/content/docs/`

## Verification

- [x] `cargo fmt --all && cargo clippy --all-targets --all-features -- -D warnings && cargo test --workspace` with the 1.94.1 toolchain
- [x] `csp-bench compare benchmarks/results/csp-default.json <final> --fail-on-regression` passes, recall and symbol floor included
- [x] Two consecutive benchmark runs of the final build are byte-identical
- [x] Index time ≤2× the baseline, and index size, tokens and edge statistics are recorded
- [x] `/verify` passes, including a schema-6 cache rebuilt as schema 7
- [x] `bun run lint` and `mise run docs:build` pass

## Review Focus

- A call inside a string, comment or macro body must not become an edge (T003).
- Non-ASCII and CRLF files: line ranges of symbols and call sites must agree with chunk line numbers (T003).
- Recursive and mutually recursive calls: a self-call is not a caller, and expansion must not loop (T004, T007).
- A test file that is also a seed result gets no covering test of its own (T005).
- `merge` of two indexes with the same symbol names: resolution must not cross repo labels (T004).

## Progress

- [x] (2026-12-15) T001 spike: 15/19 languages yield call sites (threshold 14), no STOP. Supplements `csp-graph-{lang}.scm` add calls for c/cpp/csharp/swift and imports for all 15.
  Evidence: ignored test `graph_supplements_compile_and_capture_calls_and_imports` passes for 16 grammars (tsx included); per-language counts in the Decision Log.
- [x] (2026-12-15) T002 csp-bench gains gold-file recall@10 (overall, per category, per language), `run --per-query`, `compare --base-queries/--candidate-queries` moved-query counts, and `--fail-on-regression` over unrounded overall NDCG@10, recall@10 and symbol NDCG@10. Baselines re-recorded.
  Evidence: bench 28 tests passed, clippy clean; re-recorded csp-default/regex-defs/bm25 differ from main only by added recall keys (JSON with recall stripped equals the committed JSON, so no NDCG@10 moved: AC-011, no STOP); default recall@10 0.965691 (architecture 0.9426, semantic 0.9698, symbol 0.9933), NDCG@10 0.857166, symbol 0.953265; bm25 recall@10 0.9655.
- [x] (2026-12-15) T003 graph facts extracted during chunking (`chunking/graph.rs`, `FileGraph` in `graph/mod.rs`), `CHUNKER_VERSION` 1→2, test flag from `ranking::penalties::is_test_path`.
  Evidence: `cargo test -p code-search-please --lib graph::` 19 passed; chunking `--ignored` 13 passed; existing chunk/definition tests unchanged and green; line-fallback files carry no graph.
- [x] (2026-12-15) T004 `graph.json` persisted per file, `INDEX_SCHEMA_VERSION` 6→7, `CallGraph` resolved on build/load/merge (merge re-keys by repo label), incremental reuse carries facts only for unchanged files.
  Evidence: `cargo test --workspace` 519 lib passed; ignored `incremental_graph_matches_a_full_rebuild` (AC-006) passes; `load_or_build_rebuilds_a_schema_6_cache` (AC-007) and `load_rejects_a_schema_6_index` pass; `/verify`: fresh index writes schema 7 + graph.json (94 files, 10,728 calls on crates/csp/src), a downgraded schema-6 cache rebuilds to 7, explicit schema-6 `--index` exits 1 with `Index schema version mismatch: expected 7, got 6`.
  Test changes: three schema assertions moved 6→7 (`save_writes_manifest_fields`, `load_rejects_a_schema_5_index` message, `shimmer_index_round_trips_through_disk`) — the version bump itself, not a weakening.
- [x] (2026-12-15) T005 `CallGraph::covering_test` (≤2 hops, every edge ≥0.8, nearest then path confidence, path and lines tie-break), `SearchResult.covering_test`, additive `covering_test` after `content` in CLI/MCP output, omitted when absent; ranking untouched.
  Evidence: `cargo test --workspace` 526 lib passed (AC-008/009/010 in `graph::resolve::tests`, ranking-unchanged in `search_attaches_covering_tests_without_changing_the_ranking`, MCP in `search_tool_reports_the_covering_test_only_where_one_reaches`); `/verify`: `csp search` and MCP `search` on a scratch Python repo report `covering_test {tests/test_billing.py, 4, 8}` on `billing.py`, none on `shipping.py` or on the test file.
- [x] (2026-12-15) T006 caller boost built, tuned (36 configs) and removed by user decision after the edge-constant STOP; numbers in the Decision Log.
  Evidence: AC-002/AC-003 unit tests passed before removal; sweep table in the Decision Log; removal leaves `cargo test --workspace` green.
  Test changes: five caller-boost unit tests were removed with the feature before any commit (`many_non_test_callers_lift_the_definition_on_a_capped_log_curve`, `callers_only_from_tests_give_no_boost`, `callers_through_low_confidence_edges_give_no_boost`, `calls_between_a_chunks_own_symbols_do_not_count`, `an_empty_graph_or_zero_scale_changes_nothing`).
- [x] (2026-12-15) T007 seed expansion built (`ranking/graph.rs`, called from `search()` between `apply_query_boost` and `rerank_top_k`), tuned on 57 configs, passed the gate with an interior constant (callers, share 0.52), then removed by user decision; numbers in the Decision Log.
  Evidence: AC-004 `a_neighbour_never_outranks_the_seed_that_reached_it` and AC-005 `a_neighbour_matching_the_query_inherits_more` passed (530 lib) before removal; removal commit leaves `cargo test --workspace` green (526 lib, 86, 28, 3).
  Test changes: four expansion unit tests were removed with the feature (`a_neighbour_never_outranks_the_seed_that_reached_it`, `a_neighbour_matching_the_query_inherits_more`, `expansion_keeps_higher_scores_and_follows_only_the_top_seeds`, `test_callers_are_never_pulled_in`), plus the bench `resolve` assertions for the removed `no-graph`, `no-expansion` and `expand=` variants.
- [x] (2026-12-15) T008 re-run on the final build (no ranking change): identical to the baseline, two byte-identical runs, cost and edge statistics recorded; the committed baselines already equal this build.
  Evidence: `compare --fail-on-regression` exit 0, 0 queries moved; `cmp` of both runs, the base and the committed results files identical; index time ≤1.06×; numbers in the Decision Log (T008, final).
- [x] (2026-12-15) T009 ADR-0010 (edges and covering tests; caller boost and seed expansion measured and not shipped, with all sweeps and gate numbers); semble.md §4.10/§4.12/§5/§6.1 item 14; README.md and README.ko.md document `covering_test` (MCP tools, CLI); docs site cli/mcp-server/how-it-works pages (new "Call graph" section); benchmark README notes the call-graph statistics and that the baseline is unchanged by #132.
  Evidence: `bun run lint` clean; `mise run docs:build` passes; `cmp` of the two skill files identical (unchanged).

## Decision Log

- 2026-12-15: Resolve edges at build and load, not persisted, so AC-006 holds by construction.
- 2026-12-15: Per-query benchmark data goes to a side file, keeping results JSON reproducible.
- 2026-12-15: T001 coverage (one benchmark repo per language; calls / imports with supplements). Bundled `@reference.call` exists for 11/19 (elixir, go, java, javascript, kotlin, lua, python, ruby, rust, scala, typescript); csharp bundled tags only have `@reference.send/class/interface`; c, cpp, swift have tags but no references; bash, haskell, php, zig have no tags query (no definitions, so no edges).

  | Language | Repo (files) | Calls | Imports |
  |---|---|---|---|
  | c | redis (750) | 80591 | 1787 |
  | cpp | fmtlib (46) | 11235 | 131 |
  | csharp | newtonsoft-json (945) | 45264 | 4985 |
  | elixir | plug (78) | 11662 | 171 |
  | go | gin (99) | 9016 | 516 |
  | java | gson (259) | 18308 | 2554 |
  | javascript | express (141) | 11002 | 399 |
  | kotlin | ktor (2353) | 85174 | 12754 |
  | lua | telescope.nvim (75) | 5798 | 278 |
  | python | flask (83) | 3912 | 649 |
  | ruby | sinatra (147) | 41008 | 219 |
  | rust | axum (291) | 9260 | 1596 |
  | scala | circe (230) | 4487 | 1108 |
  | swift | alamofire (97) | 11020 | 181 |
  | typescript | zod (364) | 31593 | 986 |
  | bash / haskell / php / zig | — | 0 | 0 |

  15/19 ≥ 14: no STOP.
- 2026-12-15: `graph.json` stores per-file facts keyed by indexed path; the test flag is fixed at extraction from the original indexed path, so merged indexes (re-keyed `{label}/{path}`) keep it. A merged index resolves per repo (first path segment), never across repos.

- **2026-12-15 (T002)**: New report fields sit before the existing `tokens`/`by_category` keys so the re-record is insertion-only. Rationale: AC-011 is checked as a byte-level diff of the results files.

- **2026-12-15 (T006, tuning)**: Caller boost `scale * max_score * ln(1+min(n,cap))/ln(1+cap)`, n = distinct non-test callers over edges ≥ `min_confidence`, excluding the chunk's own symbols, added after `apply_query_boost`. The reference `no-caller-boost` (graph on, no signal) reproduces the baseline exactly (0.857166 / 0.965691 / 0.953265). Sweep against the baseline, unrounded:

| Variant | NDCG@10 | recall@10 | symbol NDCG@10 | Gate |
|---|---:|---:|---:|---|
| `caller=0.01,3,0.8` | 0.858076 | 0.965691 | 0.953265 | PASS |
| `caller=0.01,3,1.0` | 0.857582 | 0.965691 | 0.953265 | PASS |
| `caller=0.01,10,0.8` | 0.857748 | 0.965691 | 0.953265 | PASS |
| `caller=0.01,10,1.0` | 0.857255 | 0.965691 | 0.953265 | PASS |
| `caller=0.01,30,0.8` | 0.857741 | 0.965691 | 0.953265 | PASS |
| `caller=0.01,30,1.0` | 0.857255 | 0.965691 | 0.953265 | PASS |
| `caller=0.02,3,0.8` | 0.857311 | 0.965691 | 0.953265 | PASS |
| `caller=0.02,3,1.0` | 0.856781 | 0.965691 | 0.953265 | FAIL |
| `caller=0.02,10,0.8` | 0.857841 | 0.965691 | 0.953265 | PASS |
| `caller=0.02,10,1.0` | 0.857637 | 0.965691 | 0.953265 | PASS |
| `caller=0.02,30,0.8` | 0.857773 | 0.965691 | 0.953265 | PASS |
| `caller=0.02,30,1.0` | 0.857280 | 0.965691 | 0.953265 | PASS |
| `caller=0.05,3,0.8` | 0.857348 | 0.964898 | 0.954138 | FAIL |
| `caller=0.05,3,1.0` | 0.856389 | 0.964898 | 0.953265 | FAIL |
| `caller=0.05,10,0.8` | 0.857675 | 0.965691 | 0.953265 | PASS |
| `caller=0.05,10,1.0` | 0.856827 | 0.965691 | 0.953265 | FAIL |
| `caller=0.05,30,0.8` | 0.857517 | 0.965691 | 0.953265 | PASS |
| `caller=0.05,30,1.0` | 0.856779 | 0.965691 | 0.953265 | FAIL |
| `caller=0.1,3,0.8` | 0.856761 | 0.963707 | 0.954138 | FAIL |
| `caller=0.1,3,1.0` | 0.856676 | 0.963707 | 0.953265 | FAIL |
| `caller=0.1,10,0.8` | 0.857766 | 0.964898 | 0.954138 | FAIL |
| `caller=0.1,10,1.0` | 0.856839 | 0.964898 | 0.953265 | FAIL |
| `caller=0.1,30,0.8` | 0.858033 | 0.965691 | 0.954138 | PASS |
| `caller=0.1,30,1.0` | 0.857158 | 0.965691 | 0.953265 | FAIL |
| `caller=0.2,3,0.8` | 0.853368 | 0.966069 | 0.957758 | FAIL |
| `caller=0.2,3,1.0` | 0.853675 | 0.965672 | 0.956484 | FAIL |
| `caller=0.2,10,0.8` | 0.857841 | 0.965276 | 0.957934 | FAIL |
| `caller=0.2,10,1.0` | 0.857033 | 0.964879 | 0.956659 | FAIL |
| `caller=0.2,30,0.8` | 0.857604 | 0.965294 | 0.954138 | FAIL |
| `caller=0.2,30,1.0` | 0.856668 | 0.965294 | 0.953265 | FAIL |
| `caller=0.4,3,0.8` | 0.843657 | 0.964085 | 0.954204 | FAIL |
| `caller=0.4,3,1.0` | 0.845720 | 0.964879 | 0.952930 | FAIL |
| `caller=0.4,10,0.8` | 0.847828 | 0.965672 | 0.957758 | FAIL |
| `caller=0.4,10,1.0` | 0.847643 | 0.964879 | 0.956484 | FAIL |
| `caller=0.4,30,0.8` | 0.854635 | 0.964482 | 0.957934 | FAIL |
| `caller=0.4,30,1.0` | 0.854064 | 0.964085 | 0.956659 | FAIL |

  Best passing: `caller=0.01,3,0.8` (+0.000909 NDCG, 8 up / 1 down, recall and symbol unchanged): scale and cap both at the lower edge. Best interior: `caller=0.02,10,0.8` (+0.000675, 10 up / 4 down). Every scale ≥ 0.2 fails. Reported to the lead as the T006 STOP (edge constant); decision below.

- **2026-12-15 (T006, decision)**: Caller boost removed by user decision (option (c) of the STOP report): the gain was +0.000675 to +0.000909 NDCG@10 over 9–14 moved queries, recall@10 never improved in any of the 36 configs, and the best constant sat at the lower edge of both scale and cap. Code, bench knobs and its five unit tests (never committed) are removed; edges, `graph.json` and covering tests stay.

- **2026-12-15 (T007, tuning)**: Seed expansion, gated with no caller boost (`compare` against the baseline; "PASS" below means no regression, and the signal gate also needs an improvement). Unrounded:

| Variant (`expand=seeds,share,miss,follow,min_conf`) | NDCG@10 | recall@10 | symbol NDCG@10 | Gate |
|---|---:|---:|---:|---|
| `expand=3,0.3,0.5,callees,0.8` | 0.857166 | 0.965691 | 0.953265 | PASS |
| `expand=3,0.3,0.5,callers,0.8` | 0.857166 | 0.965691 | 0.953265 | PASS |
| `expand=3,0.3,0.5,both,0.8` | 0.857166 | 0.965691 | 0.953265 | PASS |
| `expand=3,0.6,0.5,callees,0.8` | 0.856682 | 0.964501 | 0.953265 | FAIL |
| `expand=3,0.6,0.5,callers,0.8` | 0.856976 | 0.964898 | 0.953265 | FAIL |
| `expand=3,0.6,0.5,both,0.8` | 0.856939 | 0.965294 | 0.953265 | FAIL |
| `expand=3,0.9,0.5,callees,0.8` | 0.856490 | 0.964898 | 0.952651 | FAIL |
| `expand=3,0.9,0.5,callers,0.8` | 0.856952 | 0.965294 | 0.953265 | FAIL |
| `expand=3,0.9,0.5,both,0.8` | 0.856469 | 0.965294 | 0.952651 | FAIL |
| `expand=5,0.3,0.5,callees,0.8` | 0.857166 | 0.965691 | 0.953265 | PASS |
| `expand=5,0.3,0.5,callers,0.8` | 0.857166 | 0.965691 | 0.953265 | PASS |
| `expand=5,0.3,0.5,both,0.8` | 0.857166 | 0.965691 | 0.953265 | PASS |
| `expand=5,0.6,0.5,callees,0.8` | 0.856493 | 0.964104 | 0.953265 | FAIL |
| `expand=5,0.6,0.5,callers,0.8` | 0.856965 | 0.964898 | 0.953265 | FAIL |
| `expand=5,0.6,0.5,both,0.8` | 0.856741 | 0.964898 | 0.953265 | FAIL |
| `expand=5,0.9,0.5,callees,0.8` | 0.856109 | 0.964104 | 0.952651 | FAIL |
| `expand=5,0.9,0.5,callers,0.8` | 0.857033 | 0.965294 | 0.953265 | FAIL |
| `expand=5,0.9,0.5,both,0.8` | 0.856172 | 0.964501 | 0.952651 | FAIL |
| `expand=10,0.3,0.5,callees,0.8` | 0.857166 | 0.965691 | 0.953265 | PASS |
| `expand=10,0.3,0.5,callers,0.8` | 0.857166 | 0.965691 | 0.953265 | PASS |
| `expand=10,0.3,0.5,both,0.8` | 0.857166 | 0.965691 | 0.953265 | PASS |
| `expand=10,0.6,0.5,callees,0.8` | 0.856618 | 0.964482 | 0.953265 | FAIL |
| `expand=10,0.6,0.5,callers,0.8` | 0.856965 | 0.964898 | 0.953265 | FAIL |
| `expand=10,0.6,0.5,both,0.8` | 0.856868 | 0.965276 | 0.953265 | FAIL |
| `expand=10,0.9,0.5,callees,0.8` | 0.856322 | 0.964482 | 0.953306 | FAIL |
| `expand=10,0.9,0.5,callers,0.8` | 0.857026 | 0.965294 | 0.953265 | FAIL |
| `expand=10,0.9,0.5,both,0.8` | 0.856396 | 0.964879 | 0.953306 | FAIL |
| `expand=5,0.4,0,callees,0.8` | 0.856909 | 0.965294 | 0.953265 | FAIL |
| `expand=5,0.4,0,callers,0.8` | 0.857121 | 0.965691 | 0.953265 | FAIL |
| `expand=5,0.4,0,both,0.8` | 0.856863 | 0.965294 | 0.953265 | FAIL |
| `expand=5,0.4,0.5,callees,0.8` | 0.856875 | 0.965294 | 0.953265 | FAIL |
| `expand=5,0.4,0.5,callers,0.8` | 0.857121 | 0.965691 | 0.953265 | FAIL |
| `expand=5,0.4,0.5,both,0.8` | 0.856829 | 0.965294 | 0.953265 | FAIL |
| `expand=5,0.4,1.0,callees,0.8` | 0.856681 | 0.965294 | 0.953265 | FAIL |
| `expand=5,0.4,1.0,callers,0.8` | 0.857109 | 0.965691 | 0.953265 | FAIL |
| `expand=5,0.4,1.0,both,0.8` | 0.856624 | 0.965294 | 0.953265 | FAIL |
| `expand=5,0.5,0,callees,0.8` | 0.856732 | 0.964501 | 0.953265 | FAIL |
| `expand=5,0.5,0,callers,0.8` | 0.857194 | 0.965691 | 0.953265 | PASS |
| `expand=5,0.5,0,both,0.8` | 0.856979 | 0.965294 | 0.953265 | FAIL |
| `expand=5,0.5,0.5,callees,0.8` | 0.856698 | 0.964501 | 0.953265 | FAIL |
| `expand=5,0.5,0.5,callers,0.8` | 0.857194 | 0.965691 | 0.953265 | PASS |
| `expand=5,0.5,0.5,both,0.8` | 0.856945 | 0.965294 | 0.953265 | FAIL |
| `expand=5,0.5,1.0,callees,0.8` | 0.856435 | 0.964898 | 0.953265 | FAIL |
| `expand=5,0.5,1.0,callers,0.8` | 0.857183 | 0.965691 | 0.953265 | PASS |
| `expand=5,0.5,1.0,both,0.8` | 0.856442 | 0.964898 | 0.953265 | FAIL |
| `expand=5,0.6,0,callees,0.8` | 0.856530 | 0.964104 | 0.953265 | FAIL |
| `expand=5,0.5,0,callees,1.0` | 0.856732 | 0.964501 | 0.953265 | FAIL |
| `expand=5,0.6,0,callers,0.8` | 0.856965 | 0.964898 | 0.953265 | FAIL |
| `expand=5,0.5,0,callers,1.0` | 0.857184 | 0.965691 | 0.953265 | PASS |
| `expand=5,0.6,0,both,0.8` | 0.856778 | 0.964898 | 0.953265 | FAIL |
| `expand=5,0.5,0,both,1.0` | 0.856750 | 0.964501 | 0.953265 | FAIL |
| `expand=3,0.5,0,callers,0.8` | 0.857194 | 0.965691 | 0.953265 | PASS |
| `expand=10,0.5,0,callers,0.8` | 0.857194 | 0.965691 | 0.953265 | PASS |
| `expand=20,0.5,0,callers,0.8` | 0.857194 | 0.965691 | 0.953265 | PASS |
| `expand=5,0.45,0,callers,0.8` | 0.857184 | 0.965691 | 0.953265 | PASS |
| `expand=5,0.55,0,callers,0.8` | 0.857205 | 0.965691 | 0.953265 | PASS |
| `expand=5,0.5,0.25,callers,0.8` | 0.857194 | 0.965691 | 0.953265 | PASS |
| `expand=5,0.52,0,callers,0.8` | 0.857205 | 0.965691 | 0.953265 | PASS |
| `expand=5,0.58,0,callers,0.8` | 0.857194 | 0.965691 | 0.953265 | PASS |
| `expand=5,0.55,0,callers,1.0` | 0.857184 | 0.965691 | 0.953265 | PASS |

  Share 0.3 moves nothing; share ≥ 0.6 fails for every follow mode; `callees` and `both` fail at every share from 0.4. `callers` passes for share 0.45–0.58 at seeds 3–20, and seeds and miss factor 0–0.5 leave the score unchanged. Chosen constant (decision below): seeds 5, share 0.52 (middle of the passing band, tied best with 0.55 at 0.857205, +0.000039), miss 0.5, callers, min confidence 0.8. Interior constant, so no STOP. Per category: architecture +0.0002, semantic −0.0001, symbol 0; per language: python +0.0004, typescript +0.0004, c −0.0002, cpp −0.0008; 2 queries up, 2 down, recall unchanged everywhere.

- **2026-12-15 (T008, superseded by the run below; it measured the build with seed expansion)**: Final default vs the base build (main plus the recall harness), run back to back: NDCG@10 0.857166 → 0.857205, recall@10 0.965691 → 0.965691, symbol 0.953265 → 0.953265; `compare --fail-on-regression` exit 0. Two runs byte-identical (results and per-query files). Index time 16.9 s → 21.7 s / 20.2 s (≤1.28×), saved size 509.6 → 537.4 MiB (+5.5%), mean tokens 1964 → 1959. `no-expansion` and `no-graph` reproduce the baseline exactly. Re-recorded `csp-default.json` (= the candidate run), `csp-bm25.json` (NDCG 0.857850 → 0.858079, recall 0.965549 → 0.965946) and `csp-regex-defs.json` (0.857212 → 0.857287). Edge counts per language (whole corpus): c 51083 edges (89.3% ambiguous), cpp 69540 (95.3%), csharp 90009 (95.1%), elixir 60946 (94.4%), go 10587 (62.0%), java 299056 (97.2%), javascript 654 (49.8%), kotlin 16998 (80.6%), lua 18545 (76.1%), python 30770 (84.1%), ruby 41252 (91.9%), rust 63811 (94.5%), scala 26255 (96.2%), sourcepawn 9808 (99.6%), swift 23935 (96.4%), typescript 40552 (92.2%). An ambiguous name yields one 1/k edge per candidate, so ambiguous edges dominate the count; only edges ≥ 0.8 feed covering tests and expansion.

- **2026-12-15 (T007, decision)**: User decision: remove seed expansion, a deliberate one-off override of the no-minimum-gain rule. It passed the gate, but +0.000039 NDCG@10 at 2 up / 2 down is about 23× smaller than the caller boost already removed (+0.000909), so shipping it would add an upstream ranking divergence with no measurable effect. The ranking code (`ranking/graph.rs`, the `query_keywords` extraction, `SearchOptions::graph_ranking`) and the bench `no-graph` / `no-expansion` / `expand=` variants are removed; edges, `graph.json`, `covering_test` and the bench call-graph statistics stay. Acceptance items for both ranking signals are unmet by decision.

- **2026-12-15 (T008, final)**: Final build (graph extraction plus `covering_test`, no ranking change) vs the base build (main plus the recall harness), run back to back: NDCG@10 0.857166 → 0.857166, recall@10 0.965691 → 0.965691, symbol 0.953265 → 0.953265; `compare --fail-on-regression` exit 0, 0 queries moved in any language. Both final runs, their per-query files and the base are byte-identical, and equal the committed `csp-default.json`; `csp-bm25.json` and `csp-regex-defs.json` re-run from this build are byte-identical to the committed files too, so no baseline changes. Index time 17.1 s → 18.1 s / 17.9 s (≤1.06×), saved size 509.6 → 537.4 MiB (+5.5%), mean tokens 1964 unchanged. Edge counts per language: see the review-fix entry below.

- **2026-12-15 (PR #267 review fixes)**: Resolver and extraction fixes from bot review (Gemini, Greptile, cubic, plus local gpt and ocr passes). A call now picks its target among all candidates before dropping a self-edge, so recursion no longer points at a same-named symbol in another file, while a same-named delegate in the caller's file or a unique imported file still gets its edge. Several definitions in the caller's own file stay ambiguous instead of falling back to a single imported one. The covering-test walk keeps each caller's strongest path. Import resolution looks up a file's full path before its module key, so `./foo.service.ts`, `./foo.js` and `fmt/core.h` name that file alone; it also folds Rust `main.rs`, resolves Python `from . import`, Java/Kotlin/Scala wildcards (module, else package directory) and Elixir aliases (snake_case paths), keeps trailing underscores, and treats `\\` as a separator only on Windows. The graph queries add C/C++ `#include <...>`, Go raw-string imports, Rust `use a as b` (path only), JS/TS dynamic `import()`, Java wildcard imports, and C# `o?.M()` plus qualified and generic `new`. `csp-bench compare` now rejects per-query files whose variant does not match the compared reports. TypeScript `.js`/`.jsx`/`.mjs`/`.cjs` specifiers fall back to their TypeScript source when no such file exists. Re-run of the default variant on the final code: results identical to the baseline apart from index time (ranking untouched). Index time 20.7 s in a single run, saved size 537.5 MiB. Edge counts per language (whole corpus): c 50439 edges (89.2% ambiguous), cpp 69135 (95.3%), csharp 53359 (92.0%), elixir 44217 (94.3%), go 10449 (61.8%), java 252563 (96.9%), javascript 657 (51.4%), kotlin 15366 (79.0%), lua 16138 (72.7%), python 15493 (69.3%), ruby 15087 (80.0%), rust 55825 (93.9%), scala 22133 (95.9%), sourcepawn 9764 (99.6%), swift 16188 (94.8%), typescript 39554 (92.2%; a second review round let `./x.js` specifiers fall back to their `.ts` source, cutting unresolved TypeScript imports from 1358 to 931). Against the first review-fix run, edges fall most in Python (30767 → 15493), C# (90106 → 53359), Elixir (60533 → 44217) and Java (289270 → 252563). That run predates the delegation, import and query fixes, which all change these counts together, so no single fix is credited.

## Surprises & Discoveries

- Both graph ranking signals were tiny on this benchmark: the caller boost's best gain (+0.000909) appeared only at the smallest scale tried and grew as the boost shrank, and seed expansion's best (+0.000039) moved 2 queries each way. Name-only resolution leaves most edges ambiguous (51.4%–99.6% per language), so few confident edges exist to rank with.
- Summed index time is noisy at corpus scale: the same base build measured 16.9 s and 17.1 s in two sessions, and the graph build 18–22 s.

## Outcomes & Retrospective

### What Was Shipped

- Call-graph facts (symbols, call sites, imports) extracted while chunking for 15 of 19 benchmark languages. They persist per file in `graph.json` (index schema 7, chunker version 2), and name-based call and test edges are resolved index-wide at build, incremental rebuild, load and merge.
- `covering_test` on search results: the nearest test within two hops over edges ≥ 0.8, deterministic. It is an additive key in CLI and MCP output and does not change the ranking.
- csp-bench: gold-file recall@10, `--per-query`, moved-query counts, `--fail-on-regression` over unrounded NDCG@10, recall@10 and symbol NDCG@10, and per-language call-graph statistics.
- Neither ranking signal ships. The caller boost (+0.000909 at best, edge of range) and seed expansion (+0.000039) were both removed by user decision, with their sweeps in ADR-0010.

### What Went Well

- Building the recall harness and the unrounded regression gate first (T002) made each signal decision mechanical and reproducible. The final build reproduces the baseline byte for byte.
- Resolving edges from stored per-file facts, instead of persisting edges, made incremental rebuilds match full rebuilds without extra invalidation logic (AC-006).

### What Could Improve

- Both signals were small enough that a quick prototype sweep before full implementation would have shown it. Measuring the signal on a throwaway branch first would have saved two build-then-remove cycles.
- Index time is noisy at corpus scale: the same build measured 16.9–17.1 s and the graph build 18–22 s across sessions. Reporting a median of several runs would make the 2× budget check sturdier.
- Commit signing hung twice on ssh-agent, which stalled the commit chain until the agent was restarted.

### Tech Debt Created

- Name-only resolution leaves 51.4%–99.6% of edges ambiguous per language, which limits the covering test today and any future graph signal.
- bash, haskell, php and zig produce no graph facts (no tags query).
- The Node SDK does not expose `covering_test`.
