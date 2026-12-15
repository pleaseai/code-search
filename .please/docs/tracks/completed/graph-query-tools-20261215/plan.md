# Plan: Symbol graph query tools: def, neighbors and impact

> Track: graph-query-tools-20261215
> Spec: [spec.md](./spec.md)

## Overview

- **Source**: /please:plan
- **Track**: graph-query-tools-20261215
- **Issue**: #134
- **Created**: 2026-12-15
- **Approach**: Derive a name index and import sets in `CallGraph` at resolve time (no format change); answer with public `CspIndex` methods; render through one JSON function the CLI and MCP share.
- **Plan Depth**: standard
- **Planned At**: 89d76bb

## Context

### Problem

Issue #132 resolves `CallGraph` (`graph/resolve.rs`) on every build, load and merge, with `callers`/`callees`, `symbol`, and `files` (sorted paths, indexed by `SymbolId.file`). Three things the queries need are missing:
- A public name → symbols map. `by_name` in `resolve()` is local and keyed by partition.
- File → file import sets. `resolve_imports` results live only inside the `resolve()` loop.
- An innermost-symbol-at-line helper. One exists privately in `covering.rs::chunk_targets`.

graph.json already stores everything (names, kinds, full ranges, import specifiers), so `INDEX_SCHEMA_VERSION` stays 7 (NFR-2).

CLI (`search.rs`) and MCP (`mcp/tools.rs`) output paths are duplicated, with no parity test. `mcp_server_tests.rs` requires every tool to advertise `repo` and `content`.

### Non-Goals

Spec Out of Scope applies. Considered and not built:
- Persisting the name index or import sets: derived data, cheap to rebuild in `resolve()`. Revisit if resolve time on load grows by more than about 10%.
- Refactoring `covering_test` onto the new caller walk: it would put #132's covering output at risk for no user-visible gain. Revisit if the two walks diverge in a bug.
- Savings telemetry for graph tools: `stats` is search-result-shaped; nobody asked.
- A per-result "may be incomplete" note: the tool descriptions and the skill template carry it once, instead of every response.

### STOP Conditions

- STOP if any task needs a graph.json or index schema change. That breaks NFR-2 and needs a user decision.
- STOP if the benchmark results differ from the committed baseline in any byte. Ranking must not change.

## Architecture Decision

**Graph layer.** `resolve()` additionally fills:
- `names: HashMap<String, Vec<SymbolId>>` across all partitions, sorted by path then line;
- `imports` and `imported_by: Vec<Vec<u32>>` per file id, from the `imported` set it already computes.

Merged indexes keep repo-labelled paths and per-repo edges (AC-010).

**Query layer.** `CspIndex::definitions`, `neighbors` and `impact` take a target, either a name or `file_path` + `line`. They return serde structs: groups of `{definition, …lists, omitted}`, plus a `message` when nothing matched (AC-003, AC-005, AC-015). `impact` is a deterministic breadth-first walk over `callers`:
- It filters on `min_confidence`.
- It visits each symbol once, at its shortest distance (AC-008), and keeps the strongest edge among equal-distance arrivals.
- Each entry carries `distance`, `confidence`, `test` and `via` (the callee it calls). An agent can rebuild paths from `via` without a separate path-confidence product.
- File-level callers (`caller == None`) are reported but not expanded.

Ordering everywhere is distance, then path, line and name (NFR-3). The default `limit` is 50 entries per list. Depth must be 1–10 and min confidence 0–1; anything else is rejected (AC-009).

**Surface.** A single `utils` render function turns each result into pretty JSON. Both the CLI subcommands `csp def|neighbors|impact` (via `search::load_index`, flags as for `find-related` plus `--depth`, `--min-confidence`, `--limit`) and the MCP tools (via `get_repo_index`) call it. The only difference between them is how they obtain the index (FR-8). The MCP tools take `repo` and `content` like the others. The graph covers code only, so docs-only content yields no definitions.

**Rejected.**
- Re-resolving imports per query: O(files) per call.
- Separate CLI and MCP renderers: this is how parity drifts today.

ADR-0010 is not contradicted; ADR-0011 records the public graph-query surface.

## Tasks

- [x] T001 Derive the name index and import sets in the resolved call graph (file: crates/csp/src/graph/resolve.rs) [FR-1, FR-3, NFR-2, AC-010]
  Validation: for a fixture graph, every symbol is found under its name across files and repos, and `imports`/`imported_by` match the resolved file imports both ways. A merged two-repo index never maps a name or import across repos. graph.json bytes are unchanged.
  Method: `cargo test -p code-search-please graph::resolve`
  STOP: the import sets cannot be filled without storing extra facts in graph.json.
- [x] T002 Answer def and neighbors from CspIndex (file: crates/csp/src/indexing/index.rs) (depends on T001) [FR-1, FR-2, FR-3, FR-6, FR-9, AC-001, AC-002, AC-003, AC-004, AC-005, AC-014]
  Validation: AC-001, AC-002, AC-003, AC-004, AC-005 and AC-014 hold on fixture indexes. Call relationships carry location and confidence, and test callers are listed apart from non-test callers. Lists past `limit` report `omitted`. Relative, absolute and repo-labelled paths and out-of-range lines resolve as in `find_related` or give AC-005's message; names match literally.
  Method: `cargo test -p code-search-please graph_query`
- [x] T003 Answer impact from CspIndex (file: crates/csp/src/graph/resolve.rs) (depends on T002) [FR-4, FR-5, FR-6, FR-9, NFR-3, AC-006, AC-007, AC-008, AC-009, AC-012, AC-014, AC-015]
  Validation: AC-006, AC-007, AC-008, AC-009, AC-012, AC-014 (impact side) and AC-015 hold. Default depth 3 and min confidence 0.8 are reported in the output. Two runs give byte-identical JSON. `min_confidence` 0 follows 1/k edges; a file-level caller is listed and not expanded.
  Method: `cargo test -p code-search-please impact`
- [x] T004 Expose def, neighbors and impact as MCP tools (file: crates/csp/src/bin/csp/mcp_server.rs) (depends on T003) [FR-7, AC-010]
  Validation: the three tools are listed with `repo` and `content` schemas. A merged two-repo call returns repo-labelled locations (AC-010). `SERVER_INSTRUCTIONS` and the tool descriptions say when to prefer each tool and that edges are name-resolved.
  Method: `cargo test -p code-search-please mcp_server` plus `mcp::tools`
- [x] T005 Add the csp def, neighbors and impact subcommands (file: crates/csp/src/bin/csp/main.rs) (depends on T004) [FR-7, FR-8, AC-009, AC-011]
  Validation: each subcommand prints exactly the bytes its MCP tool returns for the same index and inputs (AC-011). An out-of-range `--depth` exits non-zero with the allowed range.
  Method: `cargo test -p code-search-please --bin csp` plus a /verify run of all three subcommands on a scratch repo
- [x] T006 Route agents to the graph tools in the csp-search templates (file: crates/csp/src/bin/csp/agents/skill.md) [FR-10, AC-013]
  Validation: the skill and all agent templates and their plugin copies describe when to use def, neighbors and impact. The drift guards in `init.rs` and `init_skill.rs` pass (AC-013).
  Method: `cargo test -p code-search-please --bin csp init`
- [x] T007 Document the graph tools (file: README.md) (depends on T005) [FR-11]
  Validation: README EN/KO, docs-site MCP/CLI/library pages, plugin metadata, semble.md (a new intentional-adaptation item) and ADR-0011 describe the three queries. The two READMEs stay in sync.
  Method: `bun run lint` and `mise run docs:build`
- [x] T008 Final gate (file: benchmarks/results/csp-default.json) (depends on T007) [NFR-1, NFR-3]
  Validation: the workspace gate is green, and `csp-bench compare` against the committed baseline exits 0 with byte-identical results (NFR-1). /verify passes.
  Method: Rust gate, `mise run bench:quality`, then `compare --fail-on-regression`, and /verify

## Key Files

- `crates/csp/src/graph/resolve.rs` — `CallGraph`, `resolve()`, impact walk
- `crates/csp/src/indexing/index.rs` — public query methods
- `crates/csp/src/utils.rs` — shared JSON render
- `crates/csp/src/mcp/tools.rs`, `crates/csp/src/mcp.rs` — MCP tool functions, `SERVER_INSTRUCTIONS`
- `crates/csp/src/bin/csp/mcp_server.rs`, `main.rs`, `search.rs` — tools and subcommands
- `crates/csp/src/bin/csp/agents/`, `plugins/csp/` — templates and drift guards
- `README.md`, `README.ko.md`, `docs/src/content/docs/`, `.please/docs/references/semble.md` — docs

## Verification

- [x] Rust gate green on toolchain 1.94.1 (fmt, clippy `-D warnings`, `cargo test --workspace`)
- [x] `csp-bench compare` against the committed baseline: exit 0, results byte-identical
- [x] /verify drives `csp def`, `neighbors` and `impact` and the MCP tools on a scratch repo

## Review Focus

- A `file_path` given relative, absolute or repo-labelled, and a line of 0 or past EOF (T002): it resolves the same way `find_related` does, or returns AC-005's message.
- A name with regex or glob characters (T002): it matches literally and exactly.
- `min_confidence` of exactly 0 (T003): it follows 1/k edges without dividing or looping.
- A symbol whose only caller is a file-level call (T003): it is listed at distance 1 and not expanded.

## Progress

- [x] (2026-12-15 KST) T001 Derive the name index and import sets in the resolved call graph
  Evidence: `cargo test -p code-search-please graph::resolve` -> 20 passed (5 new in query_index_tests); full `cargo test --workspace` green (537 lib, 86 cli), clippy -D warnings clean. No serde struct or graph.json change. Files: new resolve/query_index.rs (QueryIndex + accessors, keeps resolve.rs < 500 LOC) and resolve/query_index_tests.rs; tests.rs helpers made pub(super) for reuse.
- [x] (2026-12-15 KST) T006 Route agents to the graph tools in the csp-search templates
  Evidence: `cargo test -p code-search-please --bin csp init` -> 30 passed, 0 failed (drift guards included); `cargo fmt --all --check` ok; `bun run lint` exit 0. Ran in a worktree, cherry-picked onto the track branch.
- [x] (2026-12-15 KST) T002 Answer def and neighbors from CspIndex
  Evidence: `cargo test -p code-search-please graph_query` -> 14 passed (12 new in graph::query::graph_query_tests); full `cargo test --workspace` green (549 lib, 86 cli), clippy -D warnings clean; `csp index crates/csp/src` + `csp search "load_or_build_index cache" --top-k 3` returned 3 results. Files: new graph/query.rs + query/graph_query_tests.rs, graph/mod.rs re-exports, CspIndex::definitions/neighbors in indexing/index.rs.
- [x] (2026-12-15 KST) T003 Answer impact from CspIndex
  Evidence: `cargo test -p code-search-please impact` -> 13 passed (graph::query::impact_tests); full `cargo test --workspace` green (562 lib, 86 cli), clippy -D warnings clean; `csp index crates/csp/src` + `csp search "load_or_build_index cache" --top-k 3` returned results. Files: new graph/query/impact.rs + impact_tests.rs, re-exports in graph/query.rs and graph/mod.rs, CspIndex::impact.
- [x] (2026-12-15 KST) T004 Expose def, neighbors and impact as MCP tools
  Evidence: `cargo test -p code-search-please mcp_server` -> 14 passed (2 new: tool list + descriptions, real-Python merged two-repo calls); `mcp::tools` -> 7 passed; `graph_tools` -> 5 passed (handlers, target validation, merged repo labels); full `cargo test --workspace` green (567 lib, 88 cli), clippy -D warnings clean; csp index + search verify ran. Files: new mcp/graph_tools.rs (+ graph_tools/graph_tools_tests.rs), mcp.rs, utils.rs (render_graph), bin/csp/mcp_server.rs (+ tests).
- [x] (2026-12-15 KST) T005 Add the csp def, neighbors and impact subcommands
  Evidence: `cargo test -p code-search-please --bin csp` -> 93 passed (6 new in graph::graph_tests: clap parse + conflicts/requires, CLI answer == MCP tool text for def/neighbors/impact, depth 0/11/-1 range error, exit codes); full workspace green (567 lib, 93 bin), clippy -D warnings clean. Scratch-repo /verify: `csp def leaf <repo>` -> leaf.py:1 definition; `csp neighbors --name leaf` -> callers put (leaf.py) and mid (mid.py); `--file leaf.py --line 7` -> group put; `--line 4` -> groups [] + file.imported_by [mid.py] + "No symbol covers leaf.py:4."; `csp impact --name leaf` -> put d1, mid d1, test_mid d2 test=true; `--depth 0` -> stderr "depth must be between 1 and 10, got 0", exit 1; `csp neighbors <repo>` -> clap error exit 2; `csp search x --index <missing>` -> "Index not found: ..." exit 1; index crates/csp/src + search returned results.
- [x] (2026-12-15 KST) T007 Document the graph tools
  Evidence: `bun run lint` -> eslint exit 0, no findings; in docs/ `bun run typecheck && bun run build && bun run check` -> 0 errors, 13 pages built, nimbus-docs check all ok. README.md and README.ko.md both 812 lines with 84 code fences. Ran in a worktree based on main; cherry-picked onto the track branch (e1663ba). Also updated `.claude-plugin/marketplace.json` (names the MCP tools) and the README/agents-md snippets that mirror the csp-search skill.
- [x] (2026-12-15 KST) T008 Final gate
  Evidence: Rust gate on 1.94.1 (fmt --check, clippy -D warnings, `cargo test --workspace`) -> 567 lib + 93 bin + 28 + 3 passed, 0 failed; `bun run lint` and `bun run typecheck` exit 0 (after fixing a pre-existing `#132` line in this plan that eslint read as a heading). `csp-bench run` -> `compare benchmarks/results/csp-default.json <new> --fail-on-regression` exit 0, overall NDCG@10 0.857166 -> 0.857166, and `cmp` reports the results file byte-identical to the committed baseline. /verify: index + search, auto-cache twice, missing `--index` -> `Index not found`, exit 1. Graph: `csp def|neighbors|impact` on csp's own index; `impact --depth 11` -> `depth must be between 1 and 10, got 11`, exit 1; `neighbors --file graph/query.rs --line 1` -> `No symbol covers graph/query.rs:1.`; over `csp mcp` stdio, tools/list has def/find_related/impact/neighbors/search, and the `impact` tool text is byte-identical to `csp impact` on the same repo (test caller at distance 2, `test: true`).

## Decision Log

- 2026-12-15: T003 put the impact walk in graph/query/impact.rs (not resolve.rs, which the task's file: names) so resolve.rs and covering.rs stay untouched and under the size limit. / implement-executor
- 2026-12-15: Phase 3 designed inline from one exploration pass; the seams were unambiguous.
- 2026-12-15: Added trailing traceability tags to the task lines so the implement coverage gate (analyze) maps every FR/NFR/AC; the mapping follows each task's Validation line.

## Surprises & Discoveries

## Outcomes & Retrospective

### What Was Shipped

`def`, `neighbors` and `impact` queries over the #132 call graph, as `CspIndex` methods, `csp` subcommands and MCP tools. One output function per query feeds both surfaces, so their output is byte-identical. The name index and import sets are derived in `resolve()`, so there is no index format change. Agent templates, both READMEs, the docs site, plugin metadata, semble.md and ADR-0011 are updated. Benchmark results are byte-identical to the baseline.

### What Went Well

- A binding design note (API names, JSON shape, walk semantics, messages) written before dispatch let one serial executor carry T001–T005 with no rework. Each task's review was a short read.
- T006 (templates) and T007 (docs) ran in worktrees in parallel with the code chain. That was safe because they touched disjoint files.
- Parity by construction (`*_output` functions shared by the CLI and MCP) made AC-011 a structural property rather than a test-only one.

### What Could Improve

- The plan's task lines had no traceability tags, so the implement coverage gate failed until they were added. `/please:plan` should emit `[FR-…, AC-…]` blocks.
- The T007 worktree was created from `main`, not the track branch, so the agent read the feature code through `git show`. A worktree base on the current branch would avoid this.
- A worktree executor wrote its progress sink in a shape `merge-progress-sink.ts` rejected (no matching `## Progress` entry), so the records were applied by hand.
- `main.rs` crossed 500 LOC after T005 and needed a follow-up refactor. Flattened clap args from the start would have avoided it.

### Tech Debt Created

- `impact` validates options after loading the index, so a bad `--depth` on a cold cache builds the index first.
- The Node SDK does not expose the queries.
