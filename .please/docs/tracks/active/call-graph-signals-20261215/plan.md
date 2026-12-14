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

#131 left per-chunk definitions but no relations. `compile_tags_source` (`chunking/core.rs`) disables every `@reference.*` pattern. Bundled `@reference.call` captures cover python, rust, go, javascript (so typescript/tsx), java and ruby; C, C++ and C# have none, and no tags query captures imports.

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

**Resolution.** A call's name is matched against all symbols in the index: one match scores 1.0; among several, the one in the caller's file or an imported file scores 0.8; otherwise each of k matches scores 1/k; no match, no edge. The constants live in one place and are reported, not gated.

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
- [ ] T006 Add the caller boost, tune it on the benchmark, and keep or remove it under the gate (file: crates/csp/src/ranking/boosting.rs) (depends on T002, T004)
  Validation: AC-002 and AC-003 hold in unit tests. The Decision Log records each tuning run and the default-vs-`no-caller-boost` comparison (NDCG@10, recall@10, symbol floor, moved queries, per-language deltas). If the gate fails, the code is removed and the numbers are kept.
  Method: `cargo test --workspace`, `mise run bench:quality`, `csp-bench compare --fail-on-regression`.
  STOP: the boost passes only through a constant at the edge of its tuned range.
- [ ] T007 Add seed expansion, tune it, and keep or remove it under the gate (file: crates/csp/src/search.rs) (depends on T006)
  Validation: AC-004 and AC-005 hold in unit tests. The gate compares against T006's outcome, with the same records as T006 and the same removal rule.
  Method: `cargo test --workspace`, `mise run bench:quality`, `csp-bench compare --fail-on-regression`.
- [ ] T008 Gate the final default build against the baseline and report cost (file: benchmarks/results/csp-default.json) (depends on T007)
  Validation: the final default passes `compare --fail-on-regression` against the T002 baseline, two runs are byte-identical (NFR-2), index time is ≤2× (NFR-1), index size, mean tokens, edge counts and the per-language ambiguous-resolution share are in the Decision Log, and the baseline is re-recorded from this build.
  Method: two `mise run bench:quality` runs plus the stderr "Index cost" lines for base and candidate, run back to back.
  STOP: index time exceeds 2×, or the final build regresses either metric.
- [ ] T009 Document edges, covering tests, any shipped signal and recall@10 (file: .please/docs/references/semble.md) (depends on T008)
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

- [ ] `cargo fmt --all && cargo clippy --all-targets --all-features -- -D warnings && cargo test --workspace` with the 1.94.1 toolchain
- [ ] `csp-bench compare benchmarks/results/csp-default.json <final> --fail-on-regression` passes, recall and symbol floor included
- [ ] Two consecutive benchmark runs of the final build are byte-identical
- [ ] Index time ≤2× the baseline, and index size, tokens and edge statistics are recorded
- [ ] `/verify` passes, including a schema-6 cache rebuilt as schema 7
- [ ] `bun run lint` and `mise run docs:build` pass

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

## Surprises & Discoveries
