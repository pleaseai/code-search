# Plan: Search output shaping

> Track: search-output-shaping-20261215
> Spec: [spec.md](./spec.md)

## Overview

- **Source**: /please:plan
- **Track**: search-output-shaping-20261215
- **Issue**: #133
- **Created**: 2026-12-15
- **Approach**: Record ranking adjustments in an opt-in side channel, apply span merge and the byte budget as a library post-step after `search`/`find_related`, route the CLI and MCP through one shared output function, then measure every option in a separate csp-bench report and expose only the options that pass the gate.
- **Plan Depth**: standard
- **Planned At**: ce6aeee

## Context

### Problem

No ranking stage in `search()` records what fired. The CLI (`bin/csp/search.rs`) and MCP (`mcp/tools.rs`) search bodies are untested parallel copies. The index stores no original file text (git checkouts are dropped, merged indexes have no root), and AST chunks leave blank lines between them, drop first-line indentation and can share a boundary line. csp-bench counts tokens as chars/4.

### STOP Conditions

- Any byte of `benchmarks/results/csp-default.json`, or of default `search`/`find_related` output on any surface, changes.
- Span content cannot be rebuilt from index chunks alone.

### Non-Goals

Considered and not built:
- Reading files from disk for merged spans: fails for git and merged indexes. Revisit if missing first-line indentation hurts users.
- A real tokenizer: chars/4 matches existing reports and is used for every row.

## Architecture Decision

**Signals.** Each ranking stage gets a traced variant taking an optional per-chunk signal log; the existing public functions wrap it with none, so there is one code path and recording only reads computed values. `file_path_penalty` becomes the product of named components in the same order, so the float result is unchanged. A signal counts only when it changed the score: a non-zero boost (definition tier 0 does not count), a penalty factor other than 1.0 while penalties are active, or decay on a returned result. `file_coherence` fires for most results; the docs say so. Wire: `"signals": [...]` in pipeline order, present (possibly empty) only when requested, with the names `file_coherence`, `definition`, `stem_match`, `embedded_symbol`, `test_file_penalty`, `reexport_penalty`, `declaration_file_penalty`, `compat_example_penalty` and `file_saturation_decay`.

**Shaping.** `SearchResult` gains one defaulted field (signals, merged ranges, location-only flag) behind a constructor. New `CspIndex` entry points take the shape and the line cap and run merge, then budget; `search`, `find_related`, `QueryOptions` and the Node SDK stay unchanged. A merged result carries `"merged_from": [{"start_line", "end_line"}, ...]`. A location-only result omits `content` exactly as `max_snippet_lines=0` does. Budget cost is the UTF-8 byte length of the content the wire carries after the line cap, from one capping helper shared with the formatter.

**Span merge.** Per file, sort hits by line and sweep with a running end line (gap at most 40, span at most 80). The merged result takes its best member's rank, score, signals and covering test. Content is rebuilt from the file's index chunks: lines placed at `start_line`, first writer wins on a shared line, identical-range (minified) chunks appended, gaps empty.

**Surfaces and stats.** One shared library function per tool runs search, shaping, stats and `format_results`, as #134's `graph_tools` does; CLI and MCP handlers keep only their seed resolution and error text. Options: `--signals`, `--merge-spans`, `--snippet-budget <BYTES>` / `signals`, `merge_spans`, `snippet_budget`; a budget below 1 is an error. Savings stats count shaped results (location-only as 0).

**Measurement and gate.** `csp-bench shape` writes `results/shaping.json` and a table and never touches `csp-default.json`. Tokens are chars/4 of the rendered compact JSON. Contained means the first relevant result's returned code covers every annotated line (any code for a whole-file target); no relevant hit counts as not contained. Rows: baseline, each option, all three; at full code and the 10-line cap. Budget values derived from the baseline size are committed in ADR-0012 before measuring; the budget passes if one recorded value passes at both settings, and every value is reported. Only passing options get surfaces, so nothing is shipped and retracted. ADR-0010 and ADR-0011 are unaffected.

Rejected: inferring signals by diffing scores (ties and inserted non-candidates); a separate shaped-result struct (duplicates formatter and stats); refilling after a merge (the spec says no refill).

## Tasks

- [x] T001 Record ranking signals without changing ranking (file: crates/csp/src/ranking/signals.rs) [FR-1, NFR-1, NFR-4, AC-001, AC-002, AC-003]
  Validation: with signals requested, a symbol-defining chunk lists `definition`, a test-file hit lists `test_file_penalty`, and a result no stage touched lists `[]` (AC-001..003); traced and untraced runs return identical result order and scores, including rerank off. Golden tests pin today's default CLI and MCP output for `search` and `find_related`.
  Method: `cargo test -p code-search-please ranking::` and `cargo test -p code-search-please search::` (two invocations; Cargo takes one test filter each), plus the new golden tests
  STOP: any traced run differs from the untraced run in order or score.
- [x] T002 Merge same-file spans (file: crates/csp/src/shape/merge.rs) (depends on T001) [FR-2, AC-004, AC-005, AC-006]
  Validation: hits 30 lines apart within 80 lines merge into one span covering both (AC-004); spans over 80 lines or gaps over 40 stay separate (AC-005, AC-006); merged content holds every member's lines, with a shared boundary line once, minified identical-range chunks kept, and blank gap lines; merged results sit at their best member's rank; merging works on a merged (`label/path`) index and keeps CRLF and bare-`\r` lines intact.
  Method: `cargo test -p code-search-please shape::merge`
- [x] T003 Apply the snippet budget and the shaped entry points (file: crates/csp/src/shape/budget.rs) (depends on T001) [FR-3, FR-4, FR-5, NFR-3, AC-007, AC-008, AC-009, AC-010, AC-015, AC-016]
  Validation: AC-007, AC-008, AC-015 and AC-016 hold. With merge and budget both on, the budget is spent on merged spans (AC-009). `find_related` with signals returns `[]` per result (AC-010). An all-off shape returns results equal to `search`. Savings stats count location-only results as 0.
  Method: `cargo test -p code-search-please shape:: stats::`
- [x] T004 Route CLI and MCP through one shared output function (file: crates/csp/src/mcp/shaped_output.rs) (depends on T002, T003) [FR-6, NFR-2, AC-011, AC-012]
  Validation: the T001 goldens still pass byte for byte (AC-012), and the CLI and MCP give identical text for the same index and options (AC-011), with the existing error messages unchanged.
  Method: `cargo test --workspace`
- [x] T005 Add the `csp-bench shape` report and pre-register the budget values (file: benchmarks/src/shaping.rs) (depends on T004) [FR-7]
  Validation: `csp-bench shape` writes `results/shaping.json` and a table with tokens per query and the containment share for every row. ADR-0012 (Proposed), which records the budget values and the definitions, is committed before the first measured run. `csp-default.json` stays byte-identical after a full default run.
  Method: `cargo run -p csp-bench -- shape` and a default run compared with `cmp`
- [x] T006 Measure, gate, and remove failing options (file: .please/docs/decisions/0012-search-output-shaping.md) (depends on T005) [FR-8, AC-013, AC-014]
  Validation: ADR-0012 holds every measured row and a pass/fail verdict for span merge and the budget under the FR-8 rule, plus the tokens that signals add per query (AC-014). Code for any failed option is gone, including its field, module and tests (AC-013), and the ADR is Accepted.
  Method: `cargo run -p csp-bench -- shape --gate`, then `cargo test --workspace`
  STOP: both span merge and the budget fail. Report the numbers before removing them.
- [x] T007 Expose the surviving options on CLI and MCP (file: crates/csp/src/bin/csp/main.rs) (depends on T006) [FR-6, AC-011]
  Validation: the CLI flags and MCP params turn on each surviving option, and the CLI and MCP agree with every option on (AC-011). A `snippet_budget` of 0 or below is rejected with a message naming the range. With no option set, the output still matches the goldens.
  Method: `cargo test --workspace`, then `/verify` on a scratch index
- [x] T008 Document the options (file: README.md) (depends on T007) [FR-9]
  Validation: both READMEs, the docs site CLI and MCP pages, the tool descriptions, SERVER_INSTRUCTIONS, the agent and skill templates with their plugin copies, and semble.md §6.1 item 16 describe the surviving options and the `file_coherence` caveat; the template drift guards pass; the README EN/KO structure matches.
  Method: `cargo test -p code-search-please init` plus `bun run lint` and `mise run docs:build`
- [x] T009 Run the final gate (file: benchmarks/results/csp-default.json) (depends on T008) [NFR-1]
  Validation: fmt, clippy `-D warnings` and the workspace tests pass on toolchain 1.94.1; the default benchmark reproduces NDCG@10 0.857166 and recall@10 0.965691 with a byte-identical results file.
  Method: Rust gate, then `csp-bench run` and `compare`

## Key Files

- `crates/csp/src/search.rs`: pipeline, `SearchResult`, `SearchOptions` (Modify)
- `crates/csp/src/ranking/boosting.rs`, `ranking/penalties.rs`: traced stage variants and penalty components (Modify)
- `crates/csp/src/indexing/index.rs`: shaped entry points and file chunk slices (Modify)
- `crates/csp/src/utils.rs`: `result_to_dict` wire keys and the capped-content helper (Modify)
- `crates/csp/src/stats.rs`: savings under shaping (Modify)
- `crates/csp/src/mcp/tools.rs`, `bin/csp/search.rs`, `bin/csp/mcp_server.rs`, `mcp.rs`: handlers, params, instructions (Modify)
- `crates/csp/src/mcp/graph_tools.rs`, `bin/csp/graph/graph_tests.rs`: shared-output and parity patterns (Reuse)
- `benchmarks/src/{main,run,data,metrics,variant}.rs`: bench entry and relevance (Modify/Reuse)

## Verification

- [x] Every AC-001..016 has a test or an ADR row that shows it.
- [x] Default output goldens and `csp-default.json` are byte-identical at the end.
- [x] ADR-0012 holds the pre-registered values, every measured row, and the verdicts.
- [x] Only options that passed the gate are reachable from the CLI and MCP.

## Review Focus

- A `snippet_budget` of 0 or a negative value (T007).
- Merged-index paths (`label/path`) during span rebuild (T002).
- CRLF and bare-`\r` content in rebuilt spans (T002).

## Progress

- [x] (2026-12-15 KST) T001 Record ranking signals without changing ranking
  Evidence: `cargo test -p code-search-please --lib ranking:: ` -> 51 passed, `--lib search::` -> 24 passed (incl. 7 signal tests), `golden` -> 5 lib (MCP) + 5 bin (CLI) passed, `cargo test --workspace` green (582 lib, 98 bin); verify: built csp, index + search --index + auto-cache twice (HOME isolated) + missing-index (`Index not found`, exit 1) all as expected
- [x] (2026-12-15 KST) T002 Merge same-file spans
  Evidence: `cargo test -p code-search-please --lib shape::merge` -> 14 passed; `cargo test --workspace` -> 596 lib, 98 bin, 28 bench, 3 node passed; clippy -D warnings clean; verify (index, search --index, auto-cache x2, missing index exit 1) as expected
- [x] (2026-12-15 KST) T003 Apply the snippet budget and the shaped entry points
  Evidence: `cargo test -p code-search-please --lib -- shape:: stats::` -> 47 passed; `cargo test --workspace` -> 613 lib, 98 bin, 28 bench, 3 node passed (T001 goldens unchanged); clippy -D warnings clean; verify (index, search --index, auto-cache x2, missing index exit 1) as expected
- [x] (2026-12-15 KST) T004 Route CLI and MCP through one shared output function
  Evidence: `cargo test --workspace` -> 613 lib, 100 bin, 28 bench, 3 node passed (10 T001 goldens untouched and green; new AC-011 parity test over default and all-on shapes, capped and uncapped); clippy -D warnings clean; verify (index, search --index, auto-cache x2, missing index exit 1) as expected
- [x] (2026-12-15 KST) T005 Add the `csp-bench shape` report and pre-register the budget values
  Evidence: `cargo test --workspace` green (39 bench tests incl. 11 shaping); `csp-bench shape --rows baseline` -> C 3584.1, F 7865.0 B/query; ADR-0012 (Proposed) committed cc5674e before `csp-bench shape --budgets 1800,2000,3600,3900 --gate` wrote shaping.json (cd342ee); full `csp-bench run` -> `git diff --exit-code csp-default.json` clean, shasum c47d46fa8e85ce5b27c13cda9dd4b20f4a08df93
- [x] (2026-12-15 KST) T006 Measure, gate, and remove failing options
  Evidence: `csp-bench shape --gate` (T005 run, shaping.json cd342ee): merge FAIL (full +21.8 tokens/query; cap -34.6), budget FAIL at 1800/2000/3600/3900; after removal `cargo test --workspace` -> 587 lib, 100 bin, 28 bench, 3 node passed, clippy -D warnings clean; `/tmp/csp133-baseline/compare.sh` -> ALL 22 BYTE-IDENTICAL; csp-default.json sha c47d46fa...; verify (index, search --index, auto-cache x2, missing index exit 1) as expected
- [x] (2026-12-15 KST) T007 Expose the surviving options on CLI and MCP
  Evidence: `cargo test --workspace` -> 587 lib, 104 bin, 28 bench, 3 node passed (T001 goldens untouched and green; new tests: CLI `--signals` parses on search and find-related, MCP `signals` param absent -> off, schema lists optional `signals`, handler output carries `signals` only when on, find_related gives `[]` per result, AC-011 parity test already covers default + signals-on); clippy -D warnings clean; `compare.sh` -> ALL 22 BYTE-IDENTICAL; verify on a scratch index: index, search --index, auto-cache x2 (isolated HOME), missing index -> `Index not found` exit 1; `csp search "rerank_top_k" --index <scratch> --signals --top-k 3` -> `signals` ['file_coherence','definition'], ['file_coherence'], ['file_coherence']; no flag -> 0 `"signals"` keys; `find-related search.rs 317 --signals` -> `[]` per result. The `snippet_budget` validation clause is N/A per ADR-0012 (option removed after the FR-8 gate).
- [x] (2026-12-15 KST) T008 Document the options
  Evidence: `cargo test -p code-search-please init` -> 22 passed (+30 bin) incl. template drift guards; `cmp agents/skill.md plugins/csp/skills/csp-search/SKILL.md` identical; `bun run lint` clean; `mise run docs:build` -> 13 pages built, `nimbus-docs check` ok; `cargo test --workspace` green (587 lib, 104 bin, 28 bench, 3 node), clippy -D warnings clean; `compare.sh` -> ALL 22 BYTE-IDENTICAL; README EN/KO both 39 headings
- [x] (2026-12-15 KST) T009 Run the final gate
  Evidence: toolchain 1.94.1 — `cargo fmt --all --check` ok, `cargo clippy --all-targets --all-features -- -D warnings` clean, `cargo test --workspace` 587 lib / 104 bin / 28 bench / 3 node passed; `cargo run --release -p csp-bench -- run` → NDCG@10 0.8572, recall@10 0.9657, `benchmarks/results/csp-default.json` byte-identical (sha c47d46fa…, `git diff --exit-code` clean); default CLI search/find-related output byte-identical on 22 baseline queries (`/tmp/csp133-baseline/compare.sh`)

## Decision Log

- Decision: golden fixture is a hand-built chunk list (stub 16-dim embedder, BM25), not a file walk
  Rationale: a walk loads tree-sitter grammars and the real model when cached, so output would differ per machine; hand-built chunks with explicit definitions are deterministic offline. CLI goldens exercise `search_output`/`find_related_output`, MCP goldens `search_tool`/`find_related_tool`.
  Date/Author: 2026-12-15 / luna-implementer

- Decision: the merge rebuild splits chunk content on `\n` only (`split_inclusive('\n')`), not with `split_lines_keep_ends`
  Rationale: chunk start_line/end_line count `\n` only (a bare-`\r` file reports line 1 for every chunk), so splitting on bare `\r` would misplace lines; `\r\n` and bare `\r` stay inside their line verbatim.
  Date/Author: 2026-12-15 / luna-implementer
- Decision: rules for a line already filled by another chunk: contained text is skipped, a more complete copy replaces, a partial line (no `\n`) is appended to, otherwise first writer wins; gap lines are `\n` (or `\r\n` after a `\r\n` line)
  Rationale: covers shared boundary lines, AST chunks that lose first-line indentation, and several chunks on one minified line, without reading disk.
  Date/Author: 2026-12-15 / luna-implementer
- Decision: savings stats needed no new signature; `save_search_stats` counts a `shape.location_only` result as 0 snippet chars
  Rationale: default results have `location_only = false`, so default callers record the same numbers; a merged result's content is already the merged chunk content.
  Date/Author: 2026-12-15 / luna-implementer

- Decision: `csp-bench shape` writes the default results file only for unfiltered runs that include every row; `--rows baseline` and filtered runs only print unless `--output` is given
  Rationale: a baseline-only run must not overwrite the full shaping.json.
  Date/Author: 2026-12-15 / implement-executor
- Decision: ship signals only; span merge and the snippet budget removed after both failed FR-8 (user decision, ADR-0012 Accepted)
  Rationale: merge fails at full code (+21.8 tokens/query), every budget value lowers containment at both settings.
  Date/Author: 2026-12-15 / implement-executor
- Decision: `csp-bench shape` writes a file only with `--output`; `--budgets`, `--gate` and the merge/budget rows and gate logic were dropped
  Rationale: those rows cannot run without the removed library code, and shaping.json (cd342ee) is the ADR evidence and must not be clobbered.
  Date/Author: 2026-12-15 / implement-executor
- Decision: removed tests (for the PR body) -- all cover deleted code
  Rationale: `shape/merge_tests.rs` (whole file, 14 tests: hits_thirty_lines_apart_merge_into_one_span, a_span_over_eighty_lines_stays_separate, a_gap_over_forty_lines_stays_separate, overlapping_hits_merge, a_shared_boundary_line_appears_once, a_boundary_line_seen_without_indentation_appears_once, minified_chunks_sharing_one_line_are_all_kept, lines_no_chunk_covers_are_blank, the_merged_result_sits_at_its_best_members_rank_and_takes_its_data, merged_index_paths_merge_per_repo, crlf_and_bare_cr_survive, a_chunk_ending_without_a_newline_does_not_run_into_the_next_line, merging_is_deterministic_and_leaves_unmergeable_lists_equal, rebuilds_a_real_chunked_file_verbatim) and `shape/budget_tests.rs` (whole file, 8 tests: the_top_result_keeps_its_code_and_cuts_everything_below_ac007_ac016, a_zero_budget_still_keeps_the_top_result, no_backfill_after_a_result_that_does_not_fit_ac015, a_budget_larger_than_everything_changes_nothing_ac008, the_cost_is_utf8_bytes_after_the_line_cap, a_zero_line_cap_costs_nothing, the_budget_is_charged_for_merged_spans_not_their_members_ac009, all_off_shape_leaves_results_untouched; the all-off equality stays covered by shaped_tests::all_off_equals_search_and_find_related); in `shape/shaped_tests.rs`: a_budget_cuts_later_results_through_the_entry_point, merging_through_the_entry_point_combines_same_file_hits; in `stats.rs`: save_counts_location_only_results_as_zero_and_merged_content_in_full; in `utils.rs`: a_location_only_result_omits_content_like_a_zero_cap; in bench `shaping_tests.rs`: gate_needs_fewer_tokens_and_no_lost_containment_at_both_settings, gate_is_absent_without_the_rows, budget_fails_when_no_value_passes (gate logic removed), rows_cover_baseline_options_and_every_budget (replaced by rows_are_the_baseline_and_signals). Edited, not removed: utils::shaping_keys_appear_only_when_set_and_in_order (merged_from assertions dropped, signals/covering_test order kept), search_golden_tests AC-011 parity (default + signals-on kept, caps kept; `every_option_on` renamed `signals_on` and its test `signals_change_the_text_but_the_default_does_not`), bench containment tests (location-only assertions dropped), content_bytes test (renamed, expectations updated for the added row).
  Date/Author: 2026-12-15 / implement-executor
- Decision: CLI `--signals` is a plain bool flag and MCP `signals` is `Option<bool>` with serde default (absent = off); both build `ShapeOptions { signals }` in the handler
  Rationale: matches the default-off contract so absent flag/param keeps the T001 goldens byte-identical; the shared `shaped_output` renderers keep CLI and MCP text identical (AC-011).
  Date/Author: 2026-12-15 / implement-executor

## Surprises & Discoveries

- Observation: with reranking on, a returned result with an empty signal list is practically unreachable; only rerank off (or a stage-level call) yields `[]`
  Evidence: a non-best chunk of a file always gets `file_saturation_decay`, the best chunk gets `file_coherence`; tests assert `[]` for rerank off and for a stage-level run on an untouched chunk
- Observation: the line chunker does not split an over-long line (a 3200-char single line stayed one chunk), so same-range minified chunks only arise from AST chunks; the append rule is tested with synthetic chunks
  Evidence: `chunk_source` on `// head`, a 3200-char line and `// tail` returned three chunks, one per line
- Observation: both options fail the FR-8 gate: span merge raises full-code tokens (2355.94 vs 2334.09) and every budget value loses containment at both settings (best: budget=3900 cap10 95.92% vs 96.08%)
  Evidence: benchmarks/results/shaping.json gate block; T006 STOP applies (report before removing)
- Observation: ADR-0012 pre-registration table prints C/2 as 1792.0 (exact 1792.05); the rounded value 1800 is unaffected
  Evidence: .please/docs/decisions/0012-search-output-shaping.md

## Outcomes & Retrospective

### What Was Shipped

- Opt-in ranking signals on `search` and `find_related` across the library (`CspIndex::search_shaped` / `find_related_shaped`), the CLI (`--signals`) and MCP (`signals: true`). Signals are recorded through traced variants of each ranking stage, with ranking bit-identical.
- One shared output function for the CLI and MCP (`mcp::shaped_output`), pinned by golden tests.
- `csp-bench shape`, a token and first-hit containment report. ADR-0012 (Accepted) holds the pre-registered budget values, every measured row and the verdicts.
- Span merge and the snippet budget were built, measured and removed after both failed the FR-8 gate (user decision).

### What Went Well

- Pre-registering the budget values and the gate in ADR-0012 before measuring made the remove/keep call mechanical, and the STOP rule surfaced it to the user before any code was deleted.
- Golden tests generated from the unmodified code, plus a 22-query byte-compare against a saved baseline binary, caught nothing because nothing broke. They made "default output unchanged" a checked fact after every task.
- Reusing one executor across T001–T004 kept its knowledge of the code and made each later brief short.

### What Could Improve

- The plan's task lines had no requirement tags, so the coverage preflight failed on format alone. `/please:plan` should emit the `[FR-…, AC-…]` tag block.
- The plan's `## Verification` section has no `### Automated Tests` subsection.
- About two thirds of this track's code (span merge, budget) was written and then removed. For options gated on a measurement, a cheaper prototype measured in the bench before the production implementation would have saved that work.
- The `file_coherence` description first said the boost needs several matching chunks. It actually applies to the best chunk of every candidate file, and that was caught only in review of the docs.

### Tech Debt Created

- None in code. `csp-bench shape` can no longer regenerate `benchmarks/results/shaping.json`, because the merge and budget rows were removed. The file is kept as ADR-0012 evidence, and the bench README says so.
