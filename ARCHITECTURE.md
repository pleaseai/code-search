# Architecture

This document is the map of the csp codebase: where things live, where to start reading, and the
rules the code keeps. The public surface (CLI flags, MCP tool parameters, library names) is
specified in `README.md` / `README.ko.md`; the reasons behind the structure are in the ADRs under
`.please/docs/decisions/`.

## Bird's-Eye Overview

csp gives coding agents ranked code snippets for a natural-language or symbol query, on CPU, with
no API keys and no services. It is a Rust port of [MinishLab/semble](https://github.com/MinishLab/semble),
and the Python upstream is the source of truth for its behavior ([ADR-0003](.please/docs/decisions/0003-rewrite-in-rust.md);
the earlier TypeScript implementation was removed under that decision).

An index is built once per source and content selection, cached on disk, and queried many times:

```text
                index build (network allowed)                         query (no network)
 path / git URL ─► walk ─► chunk (tree-sitter, line fallback) ─┬─► dense: Model2Vec vectors     ┐
                                                               ├─► sparse: Shimmer (BM25 fallback)├─► CspIndex ─► search / find_related
                                                               └─► graph facts (calls, imports)  ┘             def / neighbors / impact
                                         persisted to ~/.csp/index/<key>/ or `csp index -o <dir>`
```

Two retrievers score every `search` query: static Model2Vec embeddings
(`minishlab/blink-code-16M-int8`) and the Shimmer learned sparse model (`minishlab/shimmer`, BM25
when it cannot be loaded). Their ranked lists are fused with Reciprocal Rank Fusion, then reranked
with code-aware boosts and path penalties. `find_related` uses only the dense nearest neighbors,
and `def`, `neighbors` and `impact` read the graph without retrieval. csp adds a call graph on
top of the upstream design; it answers graph queries and reports a covering test per result, and
it never changes the ranking.

## Workspace

A Cargo workspace (`Cargo.toml`) with three members, plus two JavaScript packaging directories:

| Path | What it is | Ships as |
| --- | --- | --- |
| `crates/csp` | The library and the `csp` binary (`src/bin/csp/`, behind the default-on `cli` feature, which pulls in clap, tokio and rmcp). | crates.io `code-search-please` (library name `csp`); the release binaries |
| `crates/csp-node` | napi-rs bindings over `crates/csp`, built with `default-features = false` ([ADR-0008](.please/docs/decisions/0008-napi-sdk-separate-package.md)). | npm `@pleaseai/csp-sdk` |
| `benchmarks` | `csp-bench`, the NDCG@10 retrieval-quality harness over the annotated repos in `benchmarks/annotations/`. | not published |
| `npm/` | The launcher for the standalone binary: `npm/csp/install.js` copies the platform binary over `npm/csp/bin/csp.js` at postinstall; `npm/csp/lib/resolve.js` resolves the platform package. It is not a napi addon. | npm `@pleaseai/csp` |
| `plugins/` | The Claude Code / Codex plugins (`plugins/csp`, `plugins/csp-mcp`). | plugin marketplace |

`docs/` is the standalone documentation site (Astro + Nimbus), deployed by `.github/workflows/docs.yml`.

## Entry Points

The public contract is `README.md`. Read it first; everything below exists to fulfil it.

**CLI**: `crates/csp/src/bin/csp/main.rs` holds the clap `Command` enum and `dispatch`. Its
subcommands are `search`, `find-related`, `def`, `neighbors`, `impact`, `index`, `mcp`, `init`,
`file-types`, `savings` and `clear`. The README documents all eleven (`clear` under its "Clear"
section).

**MCP server**: `crates/csp/src/bin/csp/mcp_server.rs` wires the tools onto rmcp over stdio;
`crates/csp/src/bin/csp/mcp_http.rs` serves the same server over loopback streamable HTTP for
`csp mcp --http`. The tools are `search`, `find_related`, `def`, `neighbors` and `impact`. Their
bodies live in the library (`crates/csp/src/mcp.rs` and `crates/csp/src/mcp/`), which has no
transport code.

**Library**: `CspIndex` in `crates/csp/src/indexing/index.rs`. Builders: `from_path`,
`from_path_incremental`, `from_git`, `load_from_disk`, `merge`. Queries: `search`, `find_related`,
`definitions`, `neighbors`, `impact`. Persistence: `save`.

**Node SDK**: `crates/csp-node/src/lib.rs`, typed by the committed `crates/csp-node/index.d.ts`.
`CspIndex.fromPath`, `fromGit` and `loadFromDisk` are async (libuv worker pool); `merge`,
`search`, `findRelated`, `save`, `stats` and the `sources` getter are sync. The graph queries are
not exposed yet.

To follow one query end to end, read `crates/csp/src/bin/csp/search.rs` (index acquisition) →
`crates/csp/src/indexing/cache_orchestrator.rs` (build or reuse) → `crates/csp/src/search.rs`
(fusion and rerank) → `crates/csp/src/mcp/shaped_output.rs` (savings and wire text).

## Module Structure

### `crates/csp/src` (library)

| Module | Responsibility | Upstream counterpart |
| --- | --- | --- |
| `types.rs` | `Chunk`, `ContentType`, `SearchResult` dicts. `ChunkDict` is the camelCase on-disk and SDK shape; `chunk_from_dict` validates untrusted JSON. | `types.py` |
| `tokens.rs` | Identifier-aware tokenization: camel/Pascal/snake splitting plus the lowercased compound. | `tokens.py` |
| `chunking/` | `core.rs`: AST chunker (target 750 chars, `MIN_CHUNK_SIZE` 50, `RECURSION_DEPTH` 500) with line fallback, and definition extraction when the grammar and its tags query are usable; otherwise ranking keeps upstream's keyword regex ([ADR-0009](.please/docs/decisions/0009-ast-definition-detection.md)). `source.rs`: public entry point, `CHUNKER_VERSION`. `graph.rs`: call and import facts from the same parse tree. `queries/`: csp tree-sitter query supplements. | `chunking/` |
| `indexing/` | Everything that builds, persists and reloads an index (see below). | `index/`, `cache.py` |
| `search.rs` | Hybrid retrieval: candidates from both legs, per-list RRF (`RRF_K` 60), alpha blend, then the rerank stages. | `search.py` |
| `ranking/` | `weighting.rs` (adaptive alpha), `boosting.rs` (file coherence, definition, stem and embedded-symbol boosts), `penalties.rs` (path penalties, file-saturation top-k), `signals.rs` (read-only trace of which stage moved a score, csp-only). | `ranking/` |
| `graph/` | csp-only call graph ([ADR-0010](.please/docs/decisions/0010-call-graph-edges-and-signals.md), [ADR-0011](.please/docs/decisions/0011-graph-query-tools.md)): `resolve.rs` (name resolution), `resolve/covering.rs` (covering test), `resolve/query_index.rs`, `imports.rs`, `query.rs` and `query/impact.rs` (the `def` / `neighbors` / `impact` answers). | none |
| `shape/` | `ShapeOptions` for opt-in output shaping; today only `signals` ([ADR-0012](.please/docs/decisions/0012-search-output-shaping.md)). | none |
| `mcp.rs`, `mcp/` | Transport-free MCP core: the session `IndexCache` (`mcp/cache.rs`), `repo` resolution and multi-repo merge (`mcp/repo.rs`), per-call content (`mcp/content.rs`), model and grammar revalidation (`mcp/models.rs`, `mcp/grammars.rs`), the tool handlers (`mcp/tools.rs`, `mcp/graph_tools.rs`) and the shared search tail (`mcp/shaped_output.rs`). | `mcp.py` |
| `stats.rs` | Token-savings telemetry, append-only `~/.csp/savings.jsonl`; best-effort writes. | `stats.py` |
| `utils.rs` | `format_results` / `result_to_dict` (the snake_case wire format), `max_snippet_lines` capping, `is_git_url`, `resolve_chunk`, `render_graph`. | `utils.py` |

`crates/csp/src/indexing/` in more detail:

- `create.rs` builds an index: walk, read and hash, chunk, sparse-encode and graph extraction run on
  a rayon pool (`create/workers.rs`, `CSP_INDEX_WORKERS`), then results are applied serially in walk
  order and embedded in one batch (`create/rows.rs`).
- `file_walker.rs` and `files.rs` decide which files are indexed (`.gitignore`, `.cspignore`,
  extension and content-type tables, the 1 MB `CSP_MAX_FILE_BYTES` cap); `file_sizes.rs` keeps
  per-file sizes for telemetry.
- `dense.rs` loads Model2Vec through `model2vec-rs`, or a deterministic stub embedder when the
  model cannot load; `dense/backend.rs` is the cosine vector store.
- `lexical.rs` chooses the sparse leg ([ADR-0006](.please/docs/decisions/0006-shimmer-sparse-retriever.md)):
  `shimmer.rs` + `sparse_index.rs` for Shimmer, `sparse.rs` for `enrich_for_sparse` and the BM25
  fallback. `model_cache.rs` caches model loads and retries a failed one after five minutes.
- `index.rs` is `CspIndex`; `index/` holds its persisted files (`manifest.rs`, `chunks_file.rs`,
  `graph_file.rs`), the embedder check (`model_kind.rs`) and `merge.rs`.
- `cache.rs` (cache keys, content hash, `clear`) and `cache_orchestrator.rs` (build or reuse)
  implement the global cache ([ADR-0002](.please/docs/decisions/0002-index-storage-cache-model.md));
  `types.rs` and `grammars.rs` drive incremental reindex ([ADR-0005](.please/docs/decisions/0005-per-file-hash-manifest-incremental-reindex.md));
  `source.rs` normalizes source identity for every key.

### `crates/csp/src/bin/csp` (binary)

- `main.rs`: argument parsing, content resolution, dispatch, exit codes.
- `search.rs`: `search` / `find-related` bodies; `graph.rs`: `def` / `neighbors` / `impact` bodies.
- `mcp_server.rs`, `mcp_http.rs`, `mcp_http/token.rs`: MCP transports and the HTTP bearer token
  (`CSP_MCP_TOKEN`, `CSP_MCP_TOKEN_FILE`).
- `init.rs`, `init_skill.rs`, `init_pointer.rs` and the templates in `agents/`: `csp init`. The
  skill template `agents/skill.md` must stay byte-identical to `plugins/csp/skills/csp-search/SKILL.md`.
- `file_types.rs`, `clear.rs`: the `file-types` and `clear` subcommands.

## Data Flow

### Building an index

1. **Resolve the source.** A local path, or a git URL shallow-cloned (`git clone --depth 1`, optional
   `--ref`) into a temporary directory by `CspIndex::from_git`.
2. **Reuse or rebuild.** `cache_orchestrator.rs` keys the global cache at `~/.csp/index/` by
   normalized source, content selection and ref, and compares a content hash of the file set. A
   matching cache is loaded; a stale one is rebuilt incrementally from the per-file manifest (only
   files whose content hash changed are re-chunked, re-embedded and re-encoded); a changed chunker
   fingerprint, model, retriever or schema forces a full rebuild. Git URL caches are not refreshed
   until `csp clear index`.
3. **Chunk.** tree-sitter grammars come from `tree-sitter-language-pack`, downloaded on first use
   ([ADR-0004](.please/docs/decisions/0004-rust-grammar-coverage-language-pack.md)); the static musl
   binary links a curated set instead ([ADR-0007](.please/docs/decisions/0007-static-grammars-in-musl-binary.md)).
   A file whose grammar cannot load is line-chunked and recorded as `missingGrammar`, then
   re-chunked once the grammar loads. The musl binary cannot `dlopen` downloaded grammar files,
   so there only its compiled-in grammars ever load.
4. **Encode.** Dense vectors from Model2Vec (stub on failure). Sparse: chunk text enriched with the
   file stem three times and the last three directory parts, then encoded with Shimmer (BM25 on
   failure). The manifest records the model kind and retriever so a fallback-built auto-cache is
   never served as the real thing, and is rebuilt once the models load. An index saved with
   `csp index -o` keeps the retriever it was built with; loading a Shimmer one with `--index`
   fails if its model cannot be loaded.
5. **Graph facts.** Per file: symbols, call sites with their enclosing symbol, imports and a test
   flag, stored in `graph.json`. Edges are resolved by name across the index after every build,
   load and merge, and are never persisted.
6. **Persist.** `manifest.json`, `chunks.json`, `graph.json`, `vectors.bin`, `args.json` and the
   sparse file (`sparse_index.bin` or `bm25.json`), under schema `INDEX_SCHEMA_VERSION`.

### Answering a query

`crates/csp/src/search.rs`, in this order:

1. Dense and sparse retrieval, each over-fetching `top_k * 5` candidates.
2. Each list converted to RRF scores (`k = 60`), then blended with `alpha` from
   `ranking/weighting.rs`: `0.3` for symbol-like queries, `0.5` otherwise.
3. Multi-chunk file boost (`FILE_COHERENCE_BOOST_FRAC = 0.3`).
4. Query-type boost: definition, stem match, embedded symbol (`ranking/boosting.rs`).
5. Top-k rerank with path penalties (test files `0.3`, re-export files `0.5`, compat/examples
   directories `0.3`, `.d.ts` `0.7`), applied only when `alpha < 1.0`, and file-saturation decay
   (`0.3` per extra chunk beyond one per file).

`find_related` embeds the seed chunk and returns its nearest dense neighbors in the same language,
with no ranking adjustments.
Each result may then get a `covering_test`: the nearest test reaching it within two hops over edges
of confidence at least `0.8`. The MCP/CLI tail (`mcp/shaped_output.rs`) records savings and renders
the wire JSON, applying `max_snippet_lines` (MCP default `10`, CLI default full chunk, `0` for
location only) and, when asked, each result's `signals` list.

### Graph queries

`def` lists every definition of an exact name. `neighbors` returns the direct callers, callees,
test callers, imports and importers of one symbol (by name, or by file and line). `impact` walks
callers breadth-first (default depth 3, range 1–10; default minimum confidence 0.8). Edges are
matched by name, so they can miss or over-match. The CLI and MCP print the same bytes, and the graph
tools record no savings.

## Architecture Invariants

**Upstream semble is the parity oracle.** Ports are checked against the Python source, not the
README or memory (ADR-0003). Every deliberate divergence (Shimmer with a BM25 fallback, the content
hash cache, AST definition detection, the call graph, output shaping, and more) is recorded in
`.please/docs/references/semble.md` §6 and, when it is a decision, in an ADR. A change that adds a
divergence updates that file.

**No graph signal feeds ranking.** The call graph only produces `covering_test` and the graph
queries. A caller boost and seed expansion were built, measured and removed (ADR-0010), so the
ranking is exactly what it was before the graph existed. Do not read graph data in `search.rs` or
`ranking/` without a new ADR and a benchmark run.

**Opt-in output leaves the default bytes unchanged.** With `signals` off, output is byte-identical
to a build without the feature, and a traced run takes the same code path and scores as an untraced
one (`ranking/signals.rs`). Span merge and the snippet budget failed their gate and were removed
(ADR-0012). `covering_test` is the one additive key that appears by default; it is omitted when no
test reaches a result and never moves a result.

**RRF fusion, not raw-score blending.** Both legs become `1 / (k + rank)` before the alpha blend, so
the alpha defaults stay valid across queries. Path penalties apply only when the sparse leg
contributes. Score maps use `IndexMap` so ties break in upstream's insertion order.

**Two serializations, never mixed.** CLI and MCP output is the snake_case wire dict from
`utils::format_results` (`file_path`, `start_line`, `end_line`), mirroring upstream. On-disk
`chunks.json` and the Node SDK use the camelCase `ChunkDict` (`filePath`, `startLine`, `endLine`).

**Network only while acquiring an index.** Three things can reach the network: the Hugging Face Hub
download of the dense and Shimmer models (on first load, then cached; loading also happens in
`load_from_disk`), `git clone` for git URL sources, and tree-sitter grammar downloads during
chunking. A model or grammar failure degrades rather than aborts (stub embedder, BM25, line
chunking), except that an explicit `--index` built with Shimmer fails without its model; a failed
clone is an error. Querying a loaded `CspIndex` does no network I/O.

**One global cache, guarded.** Auto-cached indexes live under `~/.csp/index/` (0700 directories),
never in the repository (ADR-0002). The cache key JSON and the content-hash byte stream are frozen:
changing either strands or rebuilds every existing cache. `csp clear index` removes only that
directory; explicit `csp index -o` directories are never touched.

**Bump the version when persisted data changes.** Change the persisted layout → bump
`INDEX_SCHEMA_VERSION` in `indexing/index.rs` and add a line to its history comment; a mismatched
cache is rebuilt, never migrated. Change what the chunker emits → bump `CHUNKER_VERSION` in
`chunking/source.rs`, which changes the chunker fingerprint and forces a full rebuild.

**Builds are deterministic.** Parallel indexing applies per-file results serially in walk order, so
the index is identical for any `CSP_INDEX_WORKERS`; covering-test ties break on a fixed key order.

**The library stays transport-free.** clap, tokio and rmcp sit behind the `cli` feature; the SDK
builds without them. CLI and MCP share their handlers (`mcp/shaped_output.rs`, the graph functions)
so the two surfaces cannot drift.

**Two npm channels stay separate.** `npm/` launches the standalone binary; the in-process addon is
`crates/csp-node` as `@pleaseai/csp-sdk` (ADR-0008). Do not turn the launcher into a napi package.

**Public names are load-bearing.** CLI subcommands and flags, MCP tool names and parameters,
`CspIndex` and its methods, and `~/.csp/` paths appear in both READMEs. A rename updates
`README.md`, `README.ko.md` and the matching `docs/` page together.

## Cross-Cutting Concerns

**Errors**: fallible library operations (building, loading, saving, and the `neighbors` and
`impact` graph queries) return `Result<_, String>` with user-facing messages; `search`,
`find_related` and `definitions` return their results directly. The CLI prints
errors to stderr and exits 1 (argument-parsing errors exit 2); MCP tools return the message as tool
text. Untrusted on-disk data (manifest, chunks, graph) is validated on load, and a cached index that
fails validation is rebuilt.

**Configuration**: no config file. Behavior comes from flags, MCP arguments and a few environment
variables, each read where it is used: `CSP_MAX_FILE_BYTES`, `CSP_INDEX_WORKERS`,
`CSP_SPARSE_MODEL_NAME`, `CSP_MCP_TOKEN`, `CSP_MCP_TOKEN_FILE`.

**Telemetry**: one JSONL record per `search` / `find_related` call to `~/.csp/savings.jsonl`;
write failures never reach the caller.

**Testing**: `cargo test --workspace`, with unit tests in sibling `*_tests.rs` files or `tests/`
submodules. Retrieval quality is gated by `csp-bench`; network-dependent grammar tests are
`#[ignore]` and run with `-- --ignored`. The quality gate is `cargo fmt --all && cargo clippy
--all-targets --all-features -- -D warnings && cargo test --workspace`.

---

_Last updated: 2026-12-16. Rewritten for the Rust workspace (#273)._

_Related: `CLAUDE.md` (agent context), `.please/docs/references/semble.md` (module-by-module
upstream mapping), `.please/docs/knowledge/tech-stack.md`, `.please/docs/decisions/` (ADRs)._
