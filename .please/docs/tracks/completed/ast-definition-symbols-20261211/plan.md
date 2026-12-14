# Plan: AST-based definition extraction and symbol-level candidates

> Track: ast-definition-symbols-20261211
> Spec: [spec.md](./spec.md)

## Overview

- **Source**: /please:plan
- **Track**: ast-definition-symbols-20261211
- **Issue**: #131
- **Created**: 2026-12-11
- **Approach**: run each grammar's `tags.scm` definition query on the tree chunking already builds, store definitions per chunk (index schema 6), drive the definition boosts from them with the regex as fallback, gated on NDCG@10
- **Execution**: code
- **Plan Depth**: standard
- **Planned At**: 83fc91c

## Context

### Problem

The parse tree exists only inside `try_chunk` (`crates/csp/src/chunking/core.rs`), so extracting anywhere else costs a second parse; the boosts in `ranking/boosting.rs` see only `&[Chunk]`.

### Non-Goals

Considered and not built:
- Language-pack `process()`: re-parses every file and gives no name for `const f = async () => …` (fails AC-002). Revisit if T001 finds tags queries unusable.
- A hand-written per-language node-kind table: duplicates `tags.scm` and needs upkeep per language. Revisit if tags coverage is poor for heavily weighted benchmark languages.

## Architecture Decision

**Extraction.** Compile each language's tags query (`tree_sitter_language_pack::get_tags_query`) once and cache it with the grammar. Run it on the existing tree next to `merge_node`, attributing each `@definition.*` capture to the chunk containing its `@name`. Definitions are three-state per chunk: *not extracted* (no usable query, or line fallback), *none*, or *some*; only *not extracted* falls back to the regex (FR-4). `chunk()`/`try_chunk` keep their signatures (tests and `benchmarks/src/strict.rs` use them).

**Storage.** An optional definitions field on `Chunk`, persisted as an extra key in `PersistedChunk` (`chunks.json`), not in `ChunkDict`, so wire and SDK output do not change. `INDEX_SCHEMA_VERSION` 5→6 gives the cache rebuild (AC-006) and keeps the explicit `--index` error. Incremental reuse carries the field because `take_previous_rows` moves whole chunks.

**Benchmark.** Index time and size go to stderr, never into the results JSON. Adopting symbol-level candidates bumps `CHUNKER_VERSION`.

## Tasks

- [x] T001 [SPIKE] Measure tags-query coverage and the TypeScript arrow-function case (file: crates/csp/src/chunking/grammars.rs)
  Validation: the Decision Log tabulates, for the 19 benchmark languages (plus a count over all compiled-in ones), whether a tags query exists, compiles and yields definitions, and whether `const fetchUser = async () => {…}` yields `fetchUser`.
  Method: throwaway test printing the table, not committed.
  STOP: fewer than 14 of the 19 benchmark languages yield definitions, or the arrow function cannot be captured even with the JavaScript query.
- [x] T002 Extract each chunk's definitions during chunking (file: crates/csp/src/chunking/core.rs) (depends on T001)
  Validation: a `"class Foo"` string or comment yields no definition, the arrow function yields `fetchUser`, and a class spanning several chunks is attributed only to the chunk holding its name; line-fallback chunks and languages without a usable query report *not extracted*, distinct from empty; a query that fails to compile disables extraction for that language and indexing still succeeds.
  Method: `cargo test -p code-search-please chunking`
- [x] T003 Persist definitions in index schema 6 (file: crates/csp/src/indexing/index.rs) (depends on T002)
  Validation: save→load and incremental reuse return the same symbol-query results as a fresh build (AC-005); a schema-5 cache rebuilds on first use (AC-006) while an explicit schema-5 `--index` keeps today's error; CLI, MCP and SDK output bytes are unchanged.
  Method: `cargo test --workspace`
- [x] T004 Drive the definition boosts from extracted definitions with regex fallback (file: crates/csp/src/ranking/boosting.rs) (depends on T002)
  Validation: AC-001 to AC-004 each hold as a ranking test, a parsed chunk with no definitions gets no definition boost, and the multipliers are unchanged.
  Method: `cargo test -p code-search-please ranking`
- [x] T005 Add the `regex-defs` baseline variant and index cost reporting (file: benchmarks/src/variant.rs) (depends on T004)
  Validation: `regex-defs` produces a results file byte-identical to `csp-default.json` (or the baseline is re-recorded at 83fc91c with the reason logged); each run reports total index time and index size; two consecutive runs give identical results files (NFR-2).
  Method: `mise run bench:quality -- --variant regex-defs` twice, then `cmp`
- [x] T006 Gate the AST boost against the baseline (file: benchmarks/results/csp-default.json) (depends on T003, T005)
  Validation: `compare --fail-on-regression` passes, overall and symbol NDCG@10 are at least the baseline (SC-1), and the Decision Log holds per-category and per-language deltas plus index time and size ratios with time at most 2× (SC-2, SC-4); the baseline file is re-recorded only after this passes.
  Method: release-build runs, baseline and candidate back to back
  STOP: NDCG@10 stays below baseline after extraction defects are fixed, or index time exceeds 2×; report per-language deltas before retuning any multiplier.
  Outcome: the STOP fired. `--fail-on-regression` failed by 0.000046 overall (0.857166 vs 0.857212); symbol rose to 0.9533. The user accepted the deficit (Decision Log, Option A), and the baseline was re-recorded on that decision, not on a passing gate.
- [x] T007 Add symbol-level candidates as an opt-in chunking mode with a `symbols` variant (file: crates/csp/src/chunking/core.rs) (depends on T002)
  Validation: with the mode on, each definition of at most 80 lines becomes one candidate with its leading doc comment and larger ones chunk as today; with it off, chunk output is byte-identical to the default.
  Method: `cargo test -p code-search-please chunking` plus a one-repo `--variant symbols` smoke run
- [x] T008 Adopt or reject symbol-level candidates on the numbers (file: benchmarks/README.md) (depends on T006, T007)
  Validation: the Decision Log records the `symbols` NDCG@10 (overall and per category) and mean result tokens against T006; it is adopted only when NDCG@10 rises and tokens do not, otherwise removed with the numbers kept (SC-3).
  Method: full `symbols` run, then `compare` against the T006 results
- [x] T009 Record the upstream divergence and the decision (file: .please/docs/references/semble.md) (depends on T008)
  Validation: semble.md §4.3, §4.12 and §6.1 describe AST detection with regex fallback (and candidates if adopted), a new ADR records the decision with gate numbers, docs naming the schema version say 6, and the benchmarks README baseline table matches the committed results file (FR-6, FR-7).
  Method: doc review against the Decision Log, plus `bun run lint`

## Key Files

- `crates/csp/src/chunking/core.rs`, `chunking/source.rs` (`SourceChunks`, `to_chunks`, `CHUNKER_VERSION`), `chunking/grammars.rs`
- `crates/csp/src/types.rs` (`Chunk`), `indexing/index.rs`, `indexing/index/chunks_file.rs`
- `crates/csp/src/ranking/boosting.rs` (`chunk_defines_symbol`, `definition_tier`)
- `benchmarks/src/variant.rs`, `benchmarks/src/run.rs`
- `.please/docs/references/semble.md`, `.please/docs/decisions/`, `benchmarks/README.md`

## Verification

- [ ] Quality gate on every commit: `cargo fmt --all && cargo clippy --all-targets --all-features -- -D warnings && cargo test --workspace` (rustup 1.94.1)
- [ ] Benchmark: T005 reproduces the baseline, T006 passes `--fail-on-regression` within 2× index time
- [ ] Runtime via `/verify`: index `crates/csp/src`, run a symbol query, reuse an auto-cache, and confirm a cache written by 0.1.16 is rebuilt

## Review Focus

- Non-ASCII text or CRLF line endings before a definition: the name is attributed to the chunk whose span contains it (T002).
- A tags query that fails to compile, or a language without one: regex fallback, indexing does not fail (T002).
- One name defined in several chunks or files: every defining chunk is boosted, as with the regex today (T004).

## Progress

- [x] (2026-12-11 16:45 KST) T001 tags-query coverage spike (throwaway test, removed)
  Evidence: 14/19 benchmark languages yield definitions from the pack's `tags.scm` (python, javascript, go, java, ruby, rust, csharp, kotlin, scala, swift, cpp, elixir, c, lua); no query for typescript, php, bash, haskell, zig. The pack bundles 49 tags queries in all. The JavaScript query compiles on the `typescript` and `tsx` grammars and yields `fetchUser` for `const fetchUser = async () => {…}` → STOP not triggered (14 ≥ 14, arrow function captured).
- [x] (2026-12-11 17:20 KST) T002 extract each chunk's definitions during chunking
  Evidence: `cargo test -p code-search-please --lib chunking -- --include-ignored` → 41 passed (string/comment `class Foo` yields none; TS/TSX arrow `fetchUser`; a class split over ≥3 chunks is attributed only to chunk 0 and each method to its own chunk; bash reports not extracted vs python `Some([])`; a non-compiling or definition-less query disables extraction; CRLF + multibyte text keeps line and chunk); `cargo test --workspace` → 470 + 86 passed.
- [x] (2026-12-11 17:50 KST) T003 persist definitions in index schema 6
  Evidence: `cargo test --workspace` → 477 lib + 86 CLI passed. New: all three definition states round-trip through save→load and `chunks.json` keeps them outside the `ChunkDict` keys; malformed `definitions` is rejected; incremental rebuild carries an unchanged file's definitions (sentinel) and re-persists them; a schema-5 cache is not reused incrementally and is rebuilt to schema 6 (AC-006); an explicit schema-5 index keeps `Index schema version mismatch: expected 6, got 5`; `format_results`/`chunk_to_dict` output is identical with or without definitions; an SDK seed without definitions still excludes itself in `find_related`. Two existing assertions on the manifest's `schemaVersion` changed 5 → 6 (`save_writes_manifest_fields`, `shimmer_index_round_trips_through_disk`) because the schema bump is the point of this task. The symbol-query half of AC-005 is asserted in T004, where definitions start to affect ranking.
- [x] (2026-12-11 18:15 KST) T004 drive the definition boosts from extracted definitions with regex fallback
  Evidence: `cargo test -p code-search-please --lib ranking` → 48 passed: AC-001 (a parsed chunk with `"class Foo"` only in a string/comment gets no boost, while the keyword pattern alone would boost it), AC-002 (`const fetchUser = async …` with extracted `fetchUser` gets exactly ×3 of max; unextracted gets nothing), AC-003 (NL "where is SessionStore created" gives exactly ×3×0.5 from definitions; a mention-only chunk nothing), AC-004 (unextracted chunks get ×3 / ×4.5 as before, and extracted definitions yield identical tiers), a parsed chunk with no definitions is neither boosted nor promoted, every chunk defining the name is boosted. Existing multiplier tests unchanged and green. AC-005: `symbol_query_results_survive_save_and_load` (fresh vs reloaded `search("Foo")` identical, defining chunk first). `cargo test --workspace` → 485 + 86 passed.

- [x] (2026-12-11 19:10 KST) T005 `regex-defs` variant and index cost reporting
  Evidence: `csp-bench run --variant regex-defs` twice → byte-identical; equal to the pre-#131 `csp-default.json` except the variant name (the 83fc91c base build also reproduces it exactly). Each run prints total index time and saved index size to stderr.
- [x] (2026-12-11 20:30 KST) T006 gate the AST boost against the baseline
  Evidence: overall 0.857166 vs 0.857212 (−0.000046, `compare --fail-on-regression` exits 1), symbol 0.9533 (+0.0034), architecture 0.8036 (−0.0010), semantic 0.8552 (−0.0003), tokens 1964 vs 1973; index time 24–33 s vs 30.9 s, size 509.6 vs 502.1 MiB. STOP reported to the lead; the user accepted the deficit (Option A). `csp-default.json` re-recorded from the AST run; `csp-regex-defs.json` keeps the old baseline reproducible; `csp-bm25.json` re-recorded (0.8563 → 0.8579).
- [x] (2026-12-11 19:00 KST) T007 symbol-level candidates as an opt-in mode with a `symbols` variant
  Evidence: `cargo test -p code-search-please --lib chunking -- --include-ignored` (mode on: each short definition one candidate with its leading comment, `Big` > 80 lines chunked as today; mode off byte-identical to the default) plus a full-corpus `--variant symbols` run.
- [x] (2026-12-11 21:00 KST) T008 adopt or reject symbol-level candidates
  Evidence: `symbols` overall 0.8549 (−0.0023), symbol 0.9670, architecture 0.7971, semantic 0.8515, mean tokens 2176 (+11%), index 619 MiB (+22%) → rejected and removed. After removal `--variant default` and `--variant regex-defs` reproduce the committed results byte for byte.
- [x] (2026-12-11 21:20 KST) T009 record the divergence and the decision
  Evidence: ADR-0009 (+ index row); semble.md §4.3, §4.9 (schema 6), §4.12, §6.1 item 13; `benchmarks/README.md` variant list (`regex-defs`), baseline table, semble comparison recomputed against `semble-hybrid-570abf22479d.json` (43/63 repos identical, was 47), BM25 row.

## Decision Log

- 2026-12-11: extraction uses `tags.scm` queries on the existing parse; `process()` and a node-kind table rejected (see Non-Goals).
- 2026-12-11: definitions persist outside `ChunkDict` with schema 6, so wire and SDK output do not change.

- 2026-12-11: TypeScript/TSX use the JavaScript tags query plus tree-sitter-typescript's own `queries/tags.scm`, vendored verbatim (`chunking/queries/typescript-tags.scm`). That is how upstream tree-sitter-typescript composes its tags (`tree-sitter.json`), and the pack bundles neither, so it stays within "each grammar's tags.scm".
- 2026-12-11: definition kinds kept: class, constructor, enum, extension, function, interface, macro, method, mixin, module, namespace, object, struct, trait, type, union. Constants, variables, fields, properties, parameters and labels are dropped; a variable binding a function is already `definition.function` in the JS query. Patterns without a kept kind are disabled before matching, and `@doc` is disabled.
- 2026-12-11: `find_related` excluded its seed with `chunk == seed`; an SDK seed is rebuilt from a `ChunkDict` with no definitions, so the seed check now uses `Chunk::same_source` (identity fields only).
- 2026-12-11: an extracted name matches the queried symbol exactly or as the last segment of a `.`/`::`-qualified name (Elixir `defmodule MyApp.Router`), mirroring the keyword pattern's namespace prefix.
- 2026-12-11: first T006 run (AST default vs baseline): overall 0.857167 vs 0.857212, `compare --fail-on-regression` fails. Per-query diffs against `regex-defs` traced java/typescript/scala losses partly to extraction gaps: bundled tags queries miss forms the keyword pattern recognises (TS `type` aliases, `enum`, `namespace`; Java `enum`, `record`, `@interface`; Scala abstract `def`; C# `struct`, `enum`, `record`, `namespace`; C++ `namespace`). csp appends small supplement queries (`chunking/queries/csp-<lang>.scm`) for exactly those forms, so extraction never knows less than the fallback it replaces; a test compiles each one and checks its captures. Other per-query moves (an embedded `toString` now matching every Java `toString` method, Kotlin `fun <T> withTimeout` now captured) are the intended semantics, not defects.
- 2026-12-11: second T006 run (with supplements): overall 0.857166 vs 0.857212, still failing; scala now even, typescript −0.0045 (was −0.0106). One remaining move was an extraction defect: nlohmann-json `adl_serializer` (rank 1→2) — the macro line `NLOHMANN_JSON_NAMESPACE_BEGIN` makes tree-sitter-cpp wrap `struct adl_serializer` in an `ERROR` node, so the chunk claimed "parsed, no definitions" and lost the keyword boost. A chunk that overlaps an `ERROR`/`MISSING` node is now *not extracted* (`None`, keyword fallback); `AstChunks::definitions` becomes one `Option` per boundary.
- 2026-12-11: third T006 run (parse-error fallback): overall 0.856455 (−0.000757), worse than without it (0.857166, −0.000046). `adl_serializer` recovered, but macro-heavy C++ lost more: abseil `StrCat` 1→3 / `Status` 1→2, fmtlib `basic_format_args` 1→2 (cpp +0.0211 → +0.0061). Whole-chunk regex fallback in ERROR-bearing chunks gives back the false positives AST extraction removed. Reverted; the C++-after-macro miss stays a known limitation. Gate still fails by 0.000046 overall (symbol +0.0034, architecture −0.0010, semantic −0.0003); the remaining per-query losses are intended semantics (embedded `toString` matching every Java `toString`, Kotlin `withTimeout` captured, ecto/zod ordering among two defining files). Per the T006 STOP rule this goes to the lead before any further change. Index time: AST 24.0–33.2 s vs base 30.9 s (≤1.1×, noisy); saved index size 509.6 vs 502.1 MiB (+1.5%). Two runs of each build are byte-identical; `regex-defs` reproduces the committed baseline byte for byte except the variant name.

- 2026-12-11: user decision (via lead, Option A): accept the −0.000046 overall NDCG@10 deficit. Builds are deterministic, so it is a real but negligible deficit (0.857166 vs 0.857212), traded for symbol +0.0034 (architecture −0.0010, semantic −0.0003). Re-record `csp-default.json` from the AST run and keep `regex-defs` as the reproducible old baseline. The reverted ERROR-node fallback stays a known limitation.
- 2026-12-11: T008 — symbol-level candidates rejected (overall 0.8549, symbol 0.9670, architecture 0.7971, semantic 0.8515, mean tokens 2176 (+11%), index 619 MiB (+22%)): NDCG@10 fell and tokens rose. The mode, its `symbols` variant and `chunking/symbols.rs` are removed; `CHUNKER_VERSION` stays 1.

## Surprises & Discoveries

- Plan named `crates/csp/src/chunking/grammars.rs` for T001; grammar resolution lives in `chunking/core.rs` (the fingerprint module is `indexing/grammars.rs`). The spike was throwaway, so nothing depended on the path.

## Outcomes & Retrospective

### What Was Shipped

- Per-chunk definition extraction from each grammar's `tags.scm` on the existing parse (TypeScript/TSX via the JS query plus tree-sitter-typescript's own; csp supplement queries for the keyword-pattern forms bundled queries miss), three-state per chunk.
- Definition boosts driven by extracted definitions with the keyword regex as fallback; multipliers unchanged.
- Definitions persisted outside `ChunkDict` in index schema 6; CLI/MCP/SDK output unchanged.
- `regex-defs` benchmark variant and per-run index time/size reporting; baselines re-recorded.
- ADR-0009 and semble.md divergence notes. Symbol-level candidates measured and rejected; the mode was removed.

### What Went Well

- The `regex-defs` variant reproduced the old baseline byte for byte on the new build, so every NDCG delta could be attributed to extraction alone, and per-query diffs against it found two real extraction gaps (TS type aliases, Scala abstract `def`).
- Deterministic builds made the −0.000046 overall deficit unambiguous, which let the user decide on facts rather than on noise.

### What Could Improve

- Benchmark index-time numbers from the first batch were skewed by running `cargo test` concurrently; benchmark batches need an idle machine, and index time should be measured as a ratio within one batch.
- The parse-error fallback was implemented and benchmarked before checking how often C++ chunks overlap `ERROR` nodes; a quick count of affected chunks per repo would have predicted the regression.
- The acceptance item "≥ regex boost overall" left no room for a negligible deterministic deficit; future gates could state a tolerance or a per-category rule up front.

### Tech Debt Created

- Definitions behind tree-sitter parse errors (C++ after unexpanded macros) are invisible; the chunk counts as "parsed, no definitions" (ADR-0009, known limitation).
- csp-owned supplement queries (`chunking/queries/csp-<lang>.scm`) must be kept compiling against grammar upgrades; the `supplements_compile_and_capture_keyword_forms` test (network-gated) is the guard.
