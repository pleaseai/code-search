# Reference Analysis — MinishLab/semble → Rust port (`crates/csp`)

> Module-by-module analysis of [MinishLab/semble](https://github.com/MinishLab/semble) (the
> Python original) mapped to the **Rust port** under `crates/csp` (the library **and** the
> `csp` binary, `src/bin/csp/`), introduced by [ADR-0003](../decisions/0003-rewrite-in-rust.md). Each section
> captures the load-bearing algorithm + its constants, the Rust-specific structure/idioms, and
> where the port diverges.
>
> **Analyzed at**: upstream semble `136b6f7` (2026-06-18); Rust port baseline `2f2baa2`
> (PR #34 "Rust rewrite foundation"), since advanced by PR #37 (ranking wired + chunk 750).
> **Source of truth**: the **Python upstream** (`MinishLab/semble`) — the Rust port targets
> behavioral equivalence with it, and is the only parity oracle. The former TypeScript `src/`
> has been removed; the golden fixtures ported from its test suite live on in the Rust tests
> (`crates/csp/src/**/tests.rs` and the in-module `#[cfg(test)]` blocks).
> **Upstream layout**: Python `src/semble/`. **Port layout**: `crates/csp/src/` (lib) +
> `crates/csp/src/bin/csp/` (the `csp` binary, behind the `cli` feature).

---

## 1. What semble is

A hybrid **dense + sparse** code-search engine for AI agents that runs entirely on CPU with no
API keys and no GPU. It indexes a local directory or a cloned git repo, then answers
natural-language or symbol queries in single-digit milliseconds. Two retrieval signals:

- **Dense**: [Model2Vec](https://github.com/MinishLab/model2vec) static embeddings
  (`minishlab/potion-code-16M`, 256-dim) — vocab→vector lookup + mean pooling, *not* a
  transformer forward pass. CPU-fast. The Rust port wires the official
  [`model2vec-rs`](https://crates.io/crates/model2vec-rs) `StaticModel`, with a deterministic
  stub fallback (see §4.6).
- **Sparse**: the [Shimmer](https://huggingface.co/minishlab/shimmer) learned sparse model
  (semble #341; model2vec `SparseStaticModel`), ported to Rust as `indexing::shimmer` over
  `model2vec-rs`'s tokenizer. csp keeps BM25 over identifier-aware tokens as the **offline
  fallback** when the Shimmer model can't be loaded (ADR-0006; upstream fails hard).

They are fused with **Reciprocal Rank Fusion** and then reranked with code-specific priors
(definition boosts, path penalties, file-saturation decay).

---

## 2. Pipeline at a glance

```
                       INDEX (once, cached)                          SEARCH (per query)
  ┌────────────────────────────────────────────┐     ┌──────────────────────────────────────────┐
  walk_files  ──► detect_language ──► chunk_source     resolve_alpha(query)  (0.3 symbol / 0.5 NL)
   (.gitignore     (ext→lang map)     (tree-sitter         │
    + .cspignore)                      AST, line-          ├─► dense:  Model::encode → cosine kNN
       │                               fallback)           ├─► sparse: Shimmer encode_query → dot
       ▼                                  │                │        (over-fetch top_k * 5 each)
  Vec<Chunk> ────────┬───────────────────┘                ▼
                     │                              RRF normalize each list  (1/(k+rank), k=60)
       ┌─────────────┴─────────────┐                       ▼
   embed_chunks               enrich_for_sparse     combined = α·rrf_dense + (1-α)·rrf_sparse
   (dense matrix)              ("{content} {stem}           ▼
       │                        {stem} {stem}        rerank (if CODE):
       ▼                        {dir[-3:]}")            boost_multi_chunk_files   (wired)
  SelectableBasicBackend        → Shimmer encode      apply_query_boost          (wired)
  (cosine)                      → SparseIndex          rerank_top_k               (wired, path penalties + saturation)
                                (BM25 if offline)
                                                              ▼
                                                       top_k SearchResult → ~/.csp/savings.jsonl
```

The full ranking in `ranking::{boosting,penalties}` is now **wired** into `search.rs`
(query-type boosts + path penalties + file saturation), matching the upstream
`search.search` pipeline order (see §4.10).

---

## 3. Module map (semble → Rust)

| Upstream `src/semble/` | Rust | Status | Purpose |
|---|---|---|---|
| `types.py` | `csp/src/types.rs` | ported | `Chunk`, `ContentType`, `CallType` enums; `ChunkDict`/`SearchResultDict` serde |
| `tokens.py` | `csp/src/tokens.rs` | ported | identifier-aware tokenizer (BM25 fallback input, query classification) |
| `chunking/core.py` | `csp/src/chunking/core.rs` | ported (real tree-sitter) | node-merge + line-fallback boundary algorithm; `TsNode` bridge |
| `chunking/chunking.py` | `csp/src/chunking/source.rs` | ported | `chunk_source` → `Vec<Chunk>`; char↔line conversion (chunk length 750) |
| `index/file_walker.py` | `csp/src/indexing/file_walker.rs` | ported (`.cspignore`) | gitignore-aware recursive walk (`ignore` crate idioms) |
| `index/files.py` | `csp/src/indexing/files.rs` | ported | ext→language map, content-type sets, file status checks |
| `index/dense.py` | `csp/src/indexing/dense.rs` | ported (real + stub) | `Model` enum, `embed_chunks`, `SelectableBasicBackend` cosine |
| `index/sparse.py` | `csp/src/indexing/sparse.rs` | ported (+ BM25 fallback) | `enrich_for_sparse` (stem ×3), selector→mask; keeps the id-keyed incremental `Bm25Index` (`bm25.json`) that upstream deleted in #341, as the offline fallback |
| `model2vec.sparse.SparseStaticModel` (dependency) | `csp/src/indexing/shimmer.rs` | ported (encoder) | Shimmer document/query encoding over a CSR code matrix; hf-hub/local-dir loading, `CSP_SPARSE_MODEL_NAME`; parity-tested against model2vec 0.12.1 |
| `index/sparse_index.py` | `csp/src/indexing/sparse_index.rs` | ported | incremental inverted index of Shimmer weights (add/remove/strict `set_doc_order`), `sparse_index.bin` |
| — | `csp/src/indexing/lexical.rs` | new | `Retriever` / `LexicalIndex`: Shimmer by default, BM25 fallback with a warning (ADR-0006) |
| `index/types.py` | `csp/src/indexing/types.rs` | adapted (hash, not mtime) | `FileManifestEntry {hash,start,count}`, `PreviousIndex::try_new` alignment checks, `make_chunk_id` |
| `index/create.py` | `csp/src/indexing/create.rs` | ported (incremental) | build sparse + dense + chunks + `files` manifest from a path, reusing a `PreviousIndex`'s unchanged files |
| `index/index.py` | `csp/src/indexing/index.rs` (+ `index/manifest.rs`) | ported | `CspIndex` orchestrator (from_path/from_git/search/find_related/save/load) + `load_or_build_index`; manifest type + validating parser |
| `cache.py` | `csp/src/indexing/cache.rs` + `cache_orchestrator.rs` | adapted | content-hash cache at `~/.csp/index/` (ADR-0002), 0700 perms; `try_reuse` + `load_previous_for_incremental` (ADR-0005) |
| `search.py` | `csp/src/search.rs` | ported (ranking wired) | hybrid RRF + alpha blend; trait seams |
| `ranking/boosting.py` (`resolve_alpha`, `_ALPHA_*`) | `csp/src/ranking/weighting.rs` | ported | adaptive alpha; csp keeps alpha resolution in its own module (upstream folded `weighting.py` into `boosting.py` in #272) |
| `ranking/boosting.py` | `csp/src/ranking/boosting.rs` | ported (wired) | query-type detection + definition/stem/embedded boosts |
| `ranking/penalties.py` | `csp/src/ranking/penalties.rs` | ported (wired) | path penalties + file-saturation rerank |
| `stats.py` | `csp/src/stats.rs` | adapted | `~/.csp/savings.jsonl` read/write + report formatting |
| `mcp.py` | `csp/src/mcp.rs` (core) + `csp/src/bin/csp/mcp_server.rs` (rmcp transport) | ported | MCP `search` / `find_related` tools |
| `cli.py` | `csp/src/bin/csp/main.rs` | adapted (clap) | subcommands: search / find-related / index / savings / clear / init / mcp |
| `utils.py` | `csp/src/utils.rs` | ported | git-URL detection, `format_results` (snake_case wire), `resolve_chunk` |
| `installer/` | `csp/src/bin/csp/agents/*.md` (+ `init`) | adapted | agent config templates wired via `init` |
| — | `csp/src/lib.rs` | new | crate root / public re-exports |

---

## 4. Module deep-dives (algorithm + Rust idiom)

### 4.1 `types.rs` — domain model & two serde shapes

- `Chunk { content, file_path, start_line: u32, end_line: u32, language: Option<String>,
  definitions: Option<Vec<Definition>> }` derives `PartialEq, Eq` (no `Hash` — score maps key
  by **index**, not by `Chunk`; see §4.10). `definitions` is csp-only (#131, ADR-0009): `None`
  when the chunk's definitions were not extracted (keyword-pattern fallback), `Some([])` when it
  was parsed and defines nothing, `Some([..])` otherwise; `Definition { name, kind, line }`. It is
  not part of `ChunkDict`, so equality that should ignore it (an SDK seed rebuilt from a dict)
  uses `Chunk::same_source`.
- `ContentType { Code, Docs, Config }` and `CallType { Search, FindRelated }` are serde enums;
  `ContentType::as_str()` yields the wire value (`"code"`…).
- **Two distinct dict representations** (the single most important port-time structural choice):
  - `ChunkDict` / `SearchResultDict` — **camelCase** (`filePath, startLine, endLine`; both are
    `#[serde(rename_all = "camelCase")]`), used for **on-disk persistence** (`chunk_to_dict` /
    `chunk_from_dict` / `search_result_to_dict`), matching the camelCase public API.
  - `utils::result_to_dict` / `format_results` — **snake_case** (`file_path, start_line,
    end_line`), the **CLI/MCP wire format** (built with the `json!` macro, mirroring upstream
    `utils.format_results`).
- `chunk_from_dict` returns `Result<Chunk, ChunkFromDictError>` (`thiserror`) instead of throwing.
- `chunk_location(chunk)` → `"{file_path}:{start}-{end}"`.

### 4.2 `tokens.rs` — identifier-aware tokenization

Same contract as semble `tokens.py`:
- token regex `[A-Za-z_][A-Za-z0-9_]*`; camel/Pascal splitter
  `[A-Z]+(?=[A-Z][a-z])|[A-Z]?[a-z]+|[A-Z]+|[0-9]+`.
- `split_identifier`: snake → split on `_`; else camel/Pascal split. Returns `[lower]` or
  `[lower, *parts]` (≥2 parts). `HandlerStack → [handlerstack, handler, stack]`.
- `tokenize` flat-maps `split_identifier` over every token match. Original lowercased compound
  is preserved alongside sub-tokens (exact + partial match).

### 4.3 `chunking/` — AST chunking with line fallback

**`core.rs`** (boundary algorithm, byte-based; `RECURSION_DEPTH = 500`, `MIN_CHUNK_SIZE = 50`):
- The merge algorithm is generic over a node trait so tests can drive it with mock nodes; in
  production a **`TsNode` bridge** adapts `tree_sitter::Node` to it.
- `language_for(language)` returns a `tree_sitter::Language` from
  **`tree_sitter_language_pack`** (306 grammars — full upstream parity; semble uses the Python
  package of the same name). Parsers download from GitHub releases on first use and cache on disk;
  unknown language or an offline fetch failure → `None` → line fallback. `is_supported_language`
  uses `has_language` — a **metadata-only** check (no download) — so `chunk_source` gates AST
  chunking before paying for a fetch. 264/265 `EXTENSION_TO_LANGUAGE` names resolve (`wolfram` is
  the sole gap). See [ADR-0004](../decisions/0004-rust-grammar-coverage-language-pack.md) for the
  single-binary ↔ runtime-cache trade-off.
- **Divergence** (intentional, #131, [ADR-0009](../decisions/0009-ast-definition-detection.md)):
  on the tree it already parsed for boundaries, `try_chunk_with_definitions` runs the grammar's
  `tags.scm` query (`tree_sitter_language_pack::get_tags_query`) and records each chunk's
  definitions (`Definition { name, kind, line }`, attributed to the chunk holding the name).
  TypeScript/TSX run the JavaScript query plus tree-sitter-typescript's own `tags.scm`
  (vendored in `chunking/queries/`), and csp appends small supplements (`csp-<lang>.scm`) for
  definition forms the keyword pattern knows but the bundled query misses (TS `type`/`enum`/
  `namespace`, Java `enum`/`record`/`@interface`, Scala abstract `def`, C# `struct`/`enum`/
  `record`/`namespace`, C++ `namespace`). Kinds kept: class, constructor, enum, extension,
  function, interface, macro, method, mixin, module, namespace, object, struct, trait, type,
  union. A chunk's definitions are three-state: not extracted (no tags query, a query that fails
  to compile, or line fallback → `None`), parsed with none (`Some([])`), or some. Upstream does
  not extract definitions; chunk boundaries are unchanged, so `CHUNKER_VERSION` stays 1.
  Known limitation: a definition tree-sitter wraps in an `ERROR` node (a C++ `struct` after an
  unexpanded macro line) is invisible to the query, so its chunk counts as parsed with none;
  falling back to the regex for such chunks was measured and reverted (ADR-0009). Symbol-level
  candidates (one chunk per definition ≤ 80 lines) were measured and rejected.
- `_merge_node_inner` (greedy pack), `_merge_adjacent_chunks`, `chunk_lines` fallback — same
  shape as semble. Byte offsets are converted to char offsets for multibyte safety.
- **Divergence** (intentional, #259): `chunk_lines` splits with `split_lines_keep_ends`, which
  breaks on `\n`, `\r\n` and bare `\r` only. Upstream `chunking/core.py` uses
  `text.splitlines(keepends=True)`, which also breaks on `\v`, `\f`, `\x1c`–`\x1e`, `\x85`,
  `\u2028` and `\u2029`, so for text with those characters line-fallback chunk boundaries (and
  with them `start_line`/`end_line`) can differ. Both sides number lines by counting `\n`. csp
  keeps those characters inside the line so a line-fallback chunk starts and ends on a line that
  editors, `grep -n` and git count; upstream can cut a chunk at a `\f` in the middle of such a
  line (a form feed is a page break in GNU C or Emacs Lisp, not a new line). A bare `\r` is the
  exception: both sides split on it, although `grep -n` and git don't count it as a line break,
  and since numbering counts only `\n` the chunks on either side of it can share a line number
  (see the #263 limitation below).

**`source.rs`** (`chunk_source`):
- `DESIRED_CHUNK_LENGTH_CHARS = 750` (matches upstream `_DESIRED_CHUNK_LENGTH_CHARS`).
  The value is also recorded in the index manifest (`chunk_size`) so a cache built
  with a different target length is auto-invalidated (see §4.9/§4.14).
- AST chunking is gated by `is_supported_language(lang)` (metadata-only, no download); the
  subsequent `chunk(...)` may still return `None` (e.g. an offline grammar fetch failure),
  falling back to line chunking. Char offsets → 1-indexed line numbers; clamps end to avoid the
  zero-length off-by-one.
- **Limitation** (known, #263): `advance_to` turns char offsets into line numbers by counting
  only `\n`, and `chunk_source` runs every chunk boundary through it, AST chunks as well as
  line-fallback chunks. A file whose lines end only in a bare `\r` (classic Mac OS) therefore
  reports `start_line` 1 / `end_line` 1 for every chunk, and in a mixed file the chunks around a
  bare `\r` can share a line number. `\r\n` files are unaffected: their `\n` is counted once.
  Upstream does the same: `chunking/chunking.py` sets `start_line`/`end_line` with
  `bisect_left` over the offsets of `\n` only. It stays as is because such files are rare, and
  counting a bare `\r` would diverge from upstream and need a `CHUNKER_VERSION` bump that
  rebuilds every cached index. Line counting also varies by tool: many editors treat a lone
  `\r` as a line break, `grep -n` and `wc -l` don't. Pinned by the `source.rs` test
  `bare_cr_line_endings_do_not_advance_line_numbers`.

### 4.4 `indexing/file_walker.rs` — gitignore-aware walk

- Default-ignored dirs mirror semble (`.git/ node_modules/ dist/ build/ .next/ …`) with
  **`.csp/`** replacing semble's `.semble/`.
- Applies the search root's `.git/info/exclude` (`load_git_info_exclude`, upstream #330
  `aaeb5f6`), following a linked worktree's `.git` file and `commondir` to the shared git dir;
  only the root's repo is considered, not nested repos.
- Merges `.gitignore` **and `.cspignore`** per directory; skips symlinks; sorts entries for
  determinism. Files are yielded when the suffix matches the content-type extension set (plus the
  negation-pattern re-include rule from upstream).

### 4.5 `indexing/files.rs` — language detection & file gating

- `EXTENSION_TO_LANGUAGE` — `&[(&str, &str)]` table (~350 entries). `detect_language(name)`
  lowercases the suffix and looks it up. Since §4.3 now resolves grammars through
  `tree_sitter_language_pack` (306 grammars), 264/265 of these language names AST-chunk; only
  `wolfram` (and any extension the pack can't fetch) falls back to line chunking.
- Content-type partition: `DOC_LANGUAGES`, `CONFIG_LANGUAGES`, `DATA_LANGUAGES`; code = all minus
  those. `get_extensions(types, extra)` inverts the map; the **`extra`** param (custom extensions)
  is a small Rust-side API addition.
- File gating: `DEFAULT_MAX_FILE_BYTES = 1_000_000`, overridable per process via
  `CSP_MAX_FILE_BYTES` (`get_max_file_bytes()` — upstream `SEMBLE_MAX_FILE_BYTES`, #252; a
  malformed/non-positive value warns once and falls back). `create_index_from_path` collects the
  paths skipped for size and prints one stderr warning (count + first 5 paths). Empty/whitespace
  and too-new (mtime) files are skipped (`FileStatus`).

### 4.6 `indexing/dense.rs` — Model2Vec embeddings (real + stub)

- `Model` is an **enum**: `Static { inner: Arc<StaticModel>, dim }` (real `model2vec-rs`
  `StaticModel::from_pretrained` + `encode`) | `Stub { dim }` (offline/test, the golden stub
  vectors via `stub_embed`, bit-for-bit with the removed TS stub). `Model::encode` /
  `Model::dim` dispatch over the variant.
- `load_model` resolves `minishlab/potion-code-16M` (or env override) and **falls back to the
  stub with a stderr warning** if loading fails; `load_model_with` is the DI seam that keeps unit
  tests offline. `make_stub_model(dim)` for tests. `MODEL_CACHE` is an
  `indexing::model_cache::ModelCache`, shared in kind with the Shimmer cache: successes are kept
  for the process, failures are retried after `RETRY_INTERVAL` (5 min, #159). Upstream's
  `functools.cache` does not cache exceptions, so upstream retries every call (and raises).
- `SelectableBasicBackend` — cosine backend with an optional `selector` (subset of chunk
  indices) for language/path-filtered search; `query()` returns `Result` (errors degrade to
  empty results in the search path, never panic — see §4.10).
- **Status**: per the Rust track, dense + tree-sitter are **no longer stubs** (TD-001 resolved);
  the stub remains only as an offline fallback.

### 4.7 Lexical leg — `shimmer.rs`, `sparse_index.rs`, `lexical.rs`, `sparse.rs`

Upstream #341 replaced BM25 with **Shimmer**, a learned sparse model. Its code matrix `E` is a
CSR vocab×vocab matrix (30,000 × 30,000, ~76k non-zeros, F32 values, I64 indptr, I32 indices);
its diagonal is each token's own code value.

- **`shimmer.rs`** — the encoder (model2vec `SparseStaticModel` with semble's settings:
  `max_length=None`, `norm_coefficient` overridden to `1.0`). Tokens come from
  `model2vec-rs`'s `StaticTokenizer` (the Rust tokenizer Python model2vec 0.12.1 itself
  calls). Document: bag of token counts → `len = bag·diag` → `pooled = (bag@E)^0.7 ·
  max(len,1)^-length_exponent` → saturate `w(k1+1)/(w+k1)` (`k1 = 0.2`,
  `length_exponent = 0.4` from `config.json`). Query: `sqrt(count) · diag^norm_coefficient` per
  distinct token, dropping zero-diagonal tokens. f32 arithmetic in ascending token order;
  matches model2vec 0.12.1 to 1e-7 on the committed fixture (`#[ignore]` parity test,
  `shimmer/fixtures/gen_parity.py`). Models load by hub id through `hf-hub` (HF cache first) or
  from a local directory; `CSP_SPARSE_MODEL_NAME` overrides `minishlab/shimmer`. Loads are
  cached per name, failures included.
- **`sparse_index.rs`** — `SparseIndex` ports upstream's inverted index: postings sorted by token
  (`offsets[t]..offsets[t+1]` into `docs: Vec<u32>` / `weights: Vec<f32>`), keyed on stable chunk
  ids. `add_document` queues encoded weights, `remove_document` drops postings, and
  `set_doc_order(ids)` is **strict** (upstream raises): it rejects an order that does not list
  every live document exactly once, then rebuilds the postings in that order. `get_scores(query,
  mask)` is the sparse dot product. `merge(parts)` (upstream #263, used by `CspIndex::merge`)
  concatenates the parts' postings under `"{label}/{chunk_id}"` ids; unlike upstream, which takes
  the largest vocabulary, it refuses parts loaded with another model (the `Retriever::matches`
  rule) and a repeated merged id. `Bm25Index::merge` is its
  fallback counterpart (upstream's pre-#341 `BM25.merge`), and `LexicalIndex::merge` rejects a
  Shimmer/BM25 mix.
- **`lexical.rs`** — `Retriever::{Shimmer, Bm25}` and `LexicalIndex::{Shimmer(SparseIndex),
  Bm25(Bm25Index)}`. `load_retriever()` resolves the model name, loads it once, and on failure
  prints one `csp: could not load sparse model … Falling back to BM25` warning and returns
  `Bm25` — the way dense falls back to its stub (§6.1 item 11).
- **`sparse.rs`** — `enrich_for_sparse(chunk)` → `"{content} {stem} {stem} {stem} {dir[-3:]}"`
  (stem ×3 since #341; was ×2); `selector_to_mask`. `Bm25Index` (the pre-#341 incremental BM25,
  `bm25.json`) stays as the fallback: documents keyed on chunk ids, `term → {slot → tf}`
  postings, `set_doc_order` aligns `get_scores` output (lenient: unknown ids score 0).

### 4.8 `indexing/create.rs` — index construction

`create_index_from_path(path, options, previous)`: walk → per file: `detect_language`, size
gate, read bytes, **sha256 the bytes**, store path **relative to `display_root`**. If `previous`
has a manifest entry for the path with the same hash, the file's chunks and (already-normalised)
vector rows are **moved** out of the previous index, unless the entry's `missingGrammar` names a
grammar that now loads offline (`indexing::grammars::files_to_rechunk`, one check per language),
in which case the file is re-chunked like a changed one; otherwise the file is decoded, `chunk_source`d,
its old sparse postings removed and new ones added (`reindex_file`), and its chunks embedded. Paths in
the previous manifest that the walk no longer yields have their postings removed. Finally
`set_doc_order(chunk_ids)` and the rows are wrapped via `SelectableBasicBackend::from_normalized`.
Returns chunks + sparse index + dense + a `files: FileManifest` (`{hash, start, count, missingGrammar?, chars?}`
per file; a valid file that yields no chunks gets `count = 0`). A `previous` whose manifest has another
`chunkerFingerprint` never gets here: `load_previous_for_incremental` rejects it, so the build is full. Empty → error. Divergence from upstream: the reuse
key is the content hash, not `mtime_ns` (ADR-0005); the "same vector layout → mutate in place"
special case is unnecessary because rows are moved, never copied. The retriever comes from
`CreateIndexOptions.retriever` (default `load_retriever()`); a `previous` index built by the
other retriever is discarded, and the encoding runs per file in parallel.

### 4.9 `indexing/index.rs` — `CspIndex` orchestrator

The public façade (parallels `SembleIndex`):
- `from_path` (= `from_path_with_previous(path, options, None)`), `from_git` (git clone into a
  tempdir; repo-relative chunk paths), `search` (`QueryOptions`), `find_related` (semantic kNN
  on the seed, same-language, excludes seed), `save` / `load_from_disk` (persists chunks +
  `sparse_index.bin` or `bm25.json` + semantic + `manifest.json` incl. the per-file `files`
  manifest and `retriever` / `sparseModelId`, plus csp-only `chunkerFingerprint` and per-file
  `missingGrammar` (#94, ADR-0005 amendment), and a csp-only per-file `slot` on every
  `chunks.json` entry (#168: orders chunks the chunker split from one long line, which share
  `startLine`) and, since #131, an optional csp-only `definitions` list per entry (the chunk's
  extracted definitions, kept outside `ChunkDict`); `INDEX_SCHEMA_VERSION = 6`; load rejects other
  versions, chunk/vector/sparse-order count mismatches, a malformed `definitions` value, and a
  chunk whose `slot` is not its position among its file's chunks, and
  loads the model the manifest
  names, failing when its kind differs from the manifest's `modelKind` — csp-only, #166). `from_path_with_retriever` is the seam tests use to pin a retriever.
- `merge(Vec<(source, CspIndex)>)` (`index/merge.rs`, upstream #263) — one in-memory index over
  several repos: sources keyed by `source_key` (git URL in its canonical form, any other
  `scheme://` as-is, local path resolved without Windows' `\\?\` prefix and, unlike upstream,
  without `~` expansion) and sorted; labels are basenames without `.git`, repeats `-2`, `-3`…; chunk paths become
  `"{label}/{path}"`; dense rows stacked, sparse indexes merged into one corpus; `sources` maps
  label → source (a resolved path, or a URL as the caller wrote it; empty on an unmerged index). Rejects no parts, a different dense model (csp also
  compares model kind and dimension, not just the id) or sparse retriever/model, and the same repo
  twice. csp-only: the `files` manifest (incl. `missingGrammar`) is re-keyed and re-offset, and
  `file_sizes` delegate per label (`"{label}/{path}"`); `save` refuses a merged index
  (upstream never persists one).
- `load_or_build_index` (`LoadOrBuildOptions`) — the cache-aware entry the CLI/MCP use: load from
  `~/.csp/index/<hash>` on a validated hit; on a miss for a local path, seed the rebuild with
  `load_previous_for_incremental` so unchanged files are reused (ADR-0005), then persist.
- Builds file→indices and language→indices maps for selectors and stats.

### 4.10 `search.rs` — hybrid retrieval & fusion

The heart of ranking. `search(query, model, semantic_index, sparse_index, chunks, top_k, options)`:
1. `resolve_alpha(query, options.alpha)`; `rerank = options.rerank.unwrap_or(true)`.
2. **Over-fetch** `candidate_count = top_k * 5` for both signals.
3. `search_semantic` — `Model::encode([query])` → backend kNN → `score = 1 - distance`.
4. `search_sparse` — `get_scores(query, mask)` (Shimmer encodes the query; BM25 tokenizes it)
   → top-k via `sort_top_k`, drop ≤0; a blank query returns nothing.
5. **RRF** (`rrf_scores`): rank each list by raw score desc (`f64::total_cmp`, stable),
   `1/(RRF_K + rank)`, `RRF_K = 60`, rank from 1.
6. Union of indices, **sorted by `start_line`** to neutralize hash-iteration nondeterminism;
   `combined = α·rrf_semantic + (1-α)·rrf_sparse`.
7. If `rerank`: `boost_multi_chunk_files` → `ranking::boosting::apply_query_boost` →
   `ranking::penalties::rerank_top_k(.., penalise_paths = alpha_weight < 1.0)` — the real
   ranking functions, matching the upstream `search.search` order (path penalties apply only
   when the sparse leg contributes). Else plain sort + truncate.
   **csp addition (#132, [ADR-0010](../decisions/0010-call-graph-edges-and-signals.md))**: when
   `options.graph` carries the index's `CallGraph`, each final result gets `covering_test` from
   `CallGraph::covering_test`. The ranking itself is upstream's with or without a graph.

**Rust idioms / structure**:
- **Trait seams** for testability: `EmbeddingModel`, `VectorBackend`, `SparseBackend`,
  implemented for the concrete `dense::Model`, `SelectableBasicBackend`, and
  `LexicalIndex` / `SparseIndex` / `Bm25Index`.
  Tests inject mocks.
- `Scores = IndexMap<usize, f64>` (see `ranking/mod.rs`) — keyed by **chunk index** into the
  canonical `&[Chunk]`, insertion-ordered. This is the Rust counterpart of upstream's
  `dict[Chunk, float]`, whose insertion order the ranking relies on for tie-breaks (Python's
  `sorted` is stable). Rust can't hash `Chunk` cheaply, so it indexes instead.
- **Error degradation**: a backend `query` failure prints to stderr and returns empty rather
  than panicking — matters for the long-running MCP server.
- `SearchOptions` struct (`alpha`, `selector`, `rerank`, plus csp's `graph`) instead of Python
  kwargs.

> **TD-002 (resolved)**: `ranking::boosting::apply_query_boost` and
> `ranking::penalties::rerank_top_k` are now wired into `search.rs`, so the full ranking
> (query-type boosts + path penalties + file-saturation decay) runs in the search path.
> The duplicate inline `FILE_SATURATION_THRESHOLD`/`DECAY` stub constants in `search.rs` were
> removed; the canonical definitions live only in `ranking/penalties.rs`.

### 4.11 `ranking/weighting.rs` — adaptive alpha

Upstream location: `ranking/boosting.py` (`resolve_alpha`, `_ALPHA_SYMBOL`, `_ALPHA_NL`), moved there from
`ranking/weighting.py` by upstream #272 (`784750c`).

`resolve_alpha(query, alpha)`: explicit wins; else `ALPHA_SYMBOL = 0.3` (sparse-leaning) for symbol
queries vs `ALPHA_NL = 0.5` for NL, decided by `is_symbol_query`.

### 4.12 `ranking/boosting.rs` — query-type detection & boosts (wired)

Ported faithfully (`LazyLock<Regex>` for the static patterns, `RefCell<HashMap>` LRU for
`definition_pattern` cache):
- `SYMBOL_QUERY_RE` / `EMBEDDED_SYMBOL_RE` — symbol vs NL classification.
- `apply_query_boost` (wired into `search.rs`): symbol → `_boost_symbol_definitions` (definition regex per
  keyword set: `class def fn func struct enum trait type …` case-sensitive + SQL DDL
  case-insensitive; `DEFINITION_BOOST_MULTIPLIER = 3.0`, ×1.5 on stem match); NL →
  `_boost_stem_matches` (`STEM_BOOST_MULTIPLIER = 1.0`, ≥0.10 ratio, prefix-match morphology) +
  `_boost_embedded_symbols` (`EMBEDDED_SYMBOL_BOOST_SCALE = 0.5`, `EMBEDDED_STEM_MIN_LEN = 4`).
- **Divergence** (intentional, #131, [ADR-0009](../decisions/0009-ast-definition-detection.md)):
  "does this chunk define the symbol" (`chunk_defines_symbol`, used by the symbol-definition
  boost and the embedded-symbol boost) reads the chunk's extracted definitions when it has them —
  an exact name, or the last segment of a `.`/`::`-qualified one — and falls back to upstream's
  keyword regex only when the chunk was not extracted (`definitions: None`). A parsed chunk with
  no definitions gets no definition boost, so `class Foo` inside a string or comment no longer
  counts, and definitions the keyword list never covered (`const fetchUser = () => …`) now do.
  Multipliers (×3, ×1.5 stem, ×0.5 embedded) are unchanged.
- `boost_multi_chunk_files` (**wired** into search): top chunk per file boosted by
  `max_score * FILE_COHERENCE_BOOST_FRAC` (=0.3 since #341; was 0.2) × (file score sum / max file sum).
- **No graph-based boost (#132, ADR-0010).** A caller boost (best +0.000909 NDCG@10, at the edge
  of its range) and seed expansion along callers (best +0.000039, 2 queries up / 2 down) were
  tuned on the full benchmark and **not shipped**, by user decision; the sweeps are in ADR-0010.

### 4.13 `ranking/penalties.rs` — path penalties & saturation rerank (wired)

`rerank_top_k(scores, chunks, top_k, penalise_paths)` ported and wired into `search.rs`:
- Path penalties (multiplicative): test files/dirs `STRONG_PENALTY = 0.3` (csp also matches Rust
  `test.rs` / `tests.rs` / `*_test.rs` / `*_tests.rs`, §6.1 item 17); compat/legacy +
  examples/docs `0.3`; re-export barrels (`__init__.py`, `package-info.java`)
  `MODERATE_PENALTY = 0.5`; `.d.ts` `MILD_PENALTY = 0.7`.
- File-saturation decay: beyond `FILE_SATURATION_THRESHOLD = 1` per file, ×`FILE_SATURATION_DECAY
  = 0.3 ^ excess` (0.3 since #341; was 0.5); greedy with safe early-exit. Penalties apply only when `alpha_weight < 1.0`.

### 4.14 `indexing/cache.rs` — index cache (ADR-0002)

- Cache home `$HOME/.csp` (override via `CacheLocation`), index root `<home>/index`, per-source
  leaf `<home>/index/<sha256-key>`. `ensure_cache_dir` creates the chain with **0700** perms
  (NFR-003), tightening pre-existing dirs on Unix.
- **Cache key source identity** (`indexing/source.rs` `source_key`, the one normalizer shared with
  the MCP session key, the orphan sweep, `merge`'s duplicate check and the `repo`-list
  de-duplication): a local path is made absolute and canonicalized (symlinks resolved before
  `..`, Windows verbatim prefix stripped), as upstream `cache_key`'s `Path(p).resolve()` does
  (#100, #204). Unlike upstream, `~` is not expanded: the loader opens the path as written, so the
  key must name that same folder. So `.`, `./r/../r`, `r/`, a symlink to `r`,
  and `/abs/r` share one leaf, while `link/../x` (with `link` a symlink) keys the folder it names
  rather than the lexical sibling `x`. A path that doesn't exist yet is normalized purely
  lexically (Python's non-strict `resolve` would still resolve the existing prefix), so it still
  keys deterministically. **Drift (#205,
  csp-only):** upstream keys a git URL verbatim; csp keys anything `is_git_url` accepts by a
  canonical form — scheme and host lower-cased, a trailing `/` and `.git` dropped, the path's
  case kept — so `https://host/o/r`, `…/r/`, `…/r.git` and `https://HOST/o/r` share one leaf,
  one session entry, one `merge` part and one `repo`-list entry, while the repo is still
  cloned from the first spelling given. scp-style remotes get the same treatment among
  themselves but are never mapped onto `ssh://`/`https://`; `file://` URLs (local paths,
  where `r` and `r.git` can differ) and other `scheme://` sources stay verbatim. A `--ref`
  still keys its own leaf. `merge` labels are unchanged (basename without `.git`), and its
  `sources` map lists a URL as the caller wrote it. The keyed form is
  **not** byte-identical to the manifest `sourceId`: `from_path` records bare
  `std::path::absolute`, which keeps `..` segments and symlinks, so `source_is_gone` checks
  both spellings. A key change (#204 moved symlinked sources, and on macOS everything under
  `/tmp` and `/var`, to their `/private/...` form) orphans the old leaf: it is rebuilt once
  under the new key, and `csp clear orphans` removes the stale leaf (#209, below).
- `clear_index_cache` removes only the index dir — never the `~/.csp` home (which also holds
  `savings.jsonl`).
- `clear_orphan_indexes` (← upstream `cli.py::_clear_orphans`, #243) removes per-source leaves
  of two kinds (`OrphanKind`). **Source gone:** the manifest `sourceId` is a local path that is
  now `NotFound`. **Stale key** (csp-only, #209): the source still exists (or is a git URL), but
  the leaf's name differs from the key `resolve_cache_dir` computes today from the manifest's
  `sourceId`, `content` and ref — a leaf left behind by a key change (#204/#205), which no load
  reads again. Same root guard as `clear_index_cache`; a leaf is considered only when its
  directory name has the cache-key shape (32 lowercase hex, mirroring upstream's
  `_SHA_256_REGEX`), so stray directories are never swept. **Drift note:** upstream guards with
  `cache_key(root_path) == dir name` because its key is a hash of the resolved path alone. csp's
  key also folds in the content selection and the `--ref`, which the manifest recorded only
  since #209: the cache write (`load_or_build_index`) now stores `cacheKey: {"source": …, "ref": …}`
  (`source` as `source_key` resolved it, so a retargeted symlink still names the indexed tree — a
  local leaf is judged by it, a git leaf by `sourceId`, since canonicalizing a URL twice strips a
  second `.git`;
  `ref` is `null` without a ref and both are required; an explicit `save` omits it). Without `cacheKey` the ref is unknown, so the
  key is recomputed ref-less and a mismatch counts as stale only for a schema older than
  `INDEX_SCHEMA_VERSION` (unusable anyway — a schema mismatch rebuilds it in place); a
  current-schema leaf without `cacheKey` may be a `--ref` leaf and is kept. A leaf from a newer
  schema, a malformed `cacheKey`, an unreachable local source (its key would fall back to the
  lexical form) and a relative `sourceId` are never judged stale. Git leaves are never "gone"
  (`from_git` re-roots the manifest to the URL, unlike upstream, which stores the temp clone
  dir). Relative `sourceId`s are skipped (they would resolve against the caller's cwd), and
  only a `NotFound` counts as gone — a source that errors for another reason (unreadable
  parent, stale network handle) keeps its cache; an unmounted volume's path is simply absent
  and is swept like upstream. Traversal errors in the index root fail the sweep instead of
  being skipped. Exposed as `csp clear orphans` (stale-key removals print as "stale-key
  index"); not part of `clear all` (matches upstream).
- **Cache validity** (`try_reuse`): a cached index is reused only when the manifest's
  `chunk_size` equals the current `DESIRED_CHUNK_LENGTH_CHARS` (a manifest predating the field
  → `None` → rebuild) **and**, for local sources, the live source-file content hash matches.
  This mirrors upstream `_metadata_matches`, which gained a `chunk_size` check so the 1500→750
  change auto-invalidates stale caches. The same `manifest_compatible` check (schema version,
  chunk size, model id, model kind, retriever kind, sparse model id — upstream keys on
  `sparse_model_path`) gates `load_previous_for_incremental`, which then loads chunks + vectors +
  the sparse index and runs `PreviousIndex::try_new` alignment checks (counts agree, manifest
  ranges tile the chunk list, chunk paths match their range, sparse doc order == manifest-derived
  ids). Any failure → `None` → full rebuild (mirrors upstream fail-closed behaviour).
- **Divergence from upstream**: semble uses the OS cache dir (`~/Library/Caches/semble`, XDG,
  `%LOCALAPPDATA%`) + `SEMBLE_CACHE_LOCATION`; csp fixes a global `~/.csp/index/` per ADR-0002.

### 4.15 `stats.rs` — token-savings telemetry

- Appends JSONL `{ts, call, results, snippet_chars, file_chars}` to `~/.csp/savings.jsonl`
  (`now_secs`, `default_stats_file`). `format_savings_report` renders the colored ASCII report
  (Total saved, efficiency bar, By Period; By Call Type gated behind `--verbose`). `clear_savings`.
- **Divergence**: fixed `~/.csp/savings.jsonl` (not the OS cache dir); no `flock` (sub-4KB
  appends are atomic on POSIX); header is "Csp".
- **Divergence** (#90, #93): `file_chars` sizes come from `indexing::file_sizes::FileSizes`,
  built from the per-file manifest: the indexer records each file's size in bytes
  (`FileManifestEntry::chars`, persisted as `files.<path>.chars` in `manifest.json`) while it reads
  the file to hash it, for reused files too, so a partial reindex refreshes every entry and drops
  removed files. Upstream `_compute_file_sizes` re-reads every indexed file eagerly in
  `SembleIndex.__init__`, so its sizes describe the tree as it is now. csp's describe the indexed
  content, need no search-time I/O, and also work for a git index reloaded from cache and for a
  moved local source. An index written before `chars` existed (a schema-5 dev build) loads with
  no sizes, so its `file_chars` is 0 until it is rebuilt.
- **Units match upstream** (#243): `file_chars` is bytes (upstream `st_size`), `snippet_chars`
  is code points (upstream `len()`), including the `max_snippet_lines`-capped count
  `len("\n".join(content.splitlines()[:n]))`. An index from an earlier dev build holds UTF-16
  sizes until rebuilt, and older `savings.jsonl` records keep UTF-16 counts.
- **Divergence** (capped count, intentional, #259): the cap splits lines with
  `split_lines_keep_ends`, which breaks on `\n`, `\r\n` and bare `\r` only; Python
  `splitlines()` also breaks on `\v`, `\f`, `\x1c`–`\x1e`, `\x85`, `\u2028` and `\u2029`, so for
  text with those the capped count (like the capped snippet itself) can differ. csp keeps this on
  purpose so the cap counts the same lines editors, `grep -n` and git show, except that a bare
  `\r` still ends a line (see §4.3). A negative
  cap records 0 (csp clamps it to `Some(0)`), while upstream's expression falls through to
  `len(content)` although it delivers no content.

### 4.16 MCP — `csp/src/mcp.rs` (core) + `csp/src/bin/csp/mcp_server.rs` (rmcp transport)

Clean two-layer split:
- **`csp::mcp`** (lib) — the unit-tested tool **core**: `search` / `find_related` handler logic,
  in-process LRU `IndexCache` (`CACHE_MAX_SIZE = 10`, `Arc<CspIndex>` so indexes are `Send`
  across tasks), `_get_index` with git-transport guards. Past its revalidation cooldown an entry
  is also checked against the live model kinds (`ModelSignature`, csp-only, #166), so an index
  built with the stub / BM25 fallback is rebuilt once the models recover.
- **Multi-repo `repo`** (upstream #263): `RepoSelection` is `string | string[]` (serde untagged).
  `get_repo_index` (upstream `_get_index`) de-duplicates a list in order (csp-only:
  `source::dedup_sources` compares each entry by its source key — the symlink-resolved path, or a
  git URL's canonical form — so `./r`, `r`, `r/`, and `https://host/o/r` / `…/r.git` collapse,
  each loaded under the first spelling given; upstream compares the raw strings and lets `merge`
  reject the spellings as duplicates). The CLI applies the same `dedup_sources` to its path list
  (upstream's CLI passes them straight to `merge`), loads each survivor like a single path, and
  merges two or more with `CspIndex::merge`. `get_repo_index` rejects an empty list,
  fetches each entry like a single explicit `repo`, and merges two or more through
  `IndexCache::get_merged` (upstream `get_merged`), which reuses the last merge while its parts
  are the same `Arc`s passed under the same spellings in the same order (csp also compares the
  spellings, since two spellings of one URL share a session entry but list differently in `repos`). The memo is dropped whenever one of its parts leaves the
  cache (stale rebuild, LRU, `evict`); upstream clears it only on idle eviction, since a rebuilt
  part already misses its identity check. A merge is memoized only while every part is still
  cached: a list longer than `CACHE_MAX_SIZE` evicts its own first parts, and memoizing it would
  pin them without ever hitting. The memo lives in the one `IndexCache`, so stdio and
  the shared HTTP server behave the same.
- **Per-call `content`** (upstream #247): both tools take `content: Option<ContentSelection>`
  (`code | docs | config | all`); `resolve_content_selection` maps `None` → the server's
  `--content` default and `all` → every `ContentType` (upstream `_resolve_content_selection`).
  `IndexCache` is keyed by `CacheKey { source, content }` where `content` is normalized to enum
  order and de-duplicated (upstream `_CacheKey = (source_key, tuple[ContentType, ...])`), so one
  repo searched as `code` and as `docs` holds two independent session entries; `get` / `evict`
  and fingerprint revalidation all take the content slice. No on-disk change was needed —
  `indexing/cache.rs::resolve_cache_dir` already hashes `sourceId + content + ref` (upstream
  instead added `index-<scope>` sibling dirs in `cache.py`).
- **`csp` bin `mcp_server`** (bin) — **rmcp 1.7** stdio wiring: `CspMcpServer` with
  `#[tool_router]` + `#[tool]` async `search`/`find_related`, `#[tool_handler(router =
  self.tool_router)]` (routes through the stored field; the default `Self::tool_router()` would
  rebuild per call and trip clippy `dead_code`). `run_mcp(path, ref, content)` serves on a tokio
  runtime with `content` as the per-call default. Verified on the wire (initialize / tools/list /
  tools/call).
- **Graph tools** (csp-only, #134, ADR-0011): `def`, `neighbors` and `impact` handlers in
  `mcp/graph_tools.rs`, with the matching `#[tool]` methods in `mcp_server.rs`. They take
  `repo` and `content` like `search`, record no savings stats, and a bad request returns the
  message as the tool text. `SERVER_INSTRUCTIONS` and the tool descriptions say the edges are
  resolved by name without types. Upstream's MCP has only `search` and `find_related`.

### 4.17 `csp/src/bin/csp/main.rs` — CLI (clap)

- `#[derive(Parser)]` with a `Command` `#[derive(Subcommand)]` enum: **search**, **find-related**,
  **index** (build + persist a standalone index), **def** / **neighbors** / **impact** (csp-only graph queries), **savings**, **clear** (`all|index|savings|orphans`),
  **init** (write an agent file), **mcp** (run the stdio server).
- `search` / `find-related` route through `load_or_build_index` (or an explicit `--index` via
  `LoadOptions`). Output is the snake_case wire JSON (`utils::format_results`).
- Both take any number of trailing paths (upstream `nargs="*"`, default `.`). Several are each
  loaded through the auto-cache (so each part is cached under its own key, upstream
  `_maybe_save_index`) and merged with `CspIndex::merge`; the merge is never saved. csp-only:
  `--index` or `--ref` with several paths exits 1 (both name a single source).
- csp-only (#134, ADR-0011): **def**, **neighbors**, **impact** query the call graph. Each loads
  the index like `find-related` (`--content`, `--index`, `--ref`, several paths merged) and
  prints the pretty JSON the MCP tool of the same name returns; an error goes to stderr with
  exit 1.
- **Divergence from upstream**: csp keeps **`init`** (not `install`/`uninstall`), exposes the MCP
  server under an explicit **`mcp`** subcommand (semble starts it from the bare binary), and adds
  `index` / `clear`.

### 4.18 `utils.rs` — helpers

- `is_git_url` (scheme prefixes + scp-style), `resolve_chunk(chunks, file_path, line) ->
  Option<&Chunk>` (interior match preferred, boundary fallback; `\\`/`/` separators compared
  as equal on both sides — upstream #244), `result_to_dict` /
  `format_results` (snake_case wire dict; a top-level `repos` label → source map only for a merged
  index, upstream #263). Model name resolution honors the env override. The `repos` keys come out
  sorted by label, not in upstream's source order: the runtime `serde_json` has no
  `preserve_order`.

---

## 5. Load-bearing constants (semble vs Rust port)

| Constant | semble | Rust | Location |
|---|---|---|---|
| RRF k | `60` | `60` | `search.rs RRF_K` |
| α symbol / NL | `0.3` / `0.5` | `0.3` / `0.5` | `ranking/boosting.py` / `ranking/weighting.rs` |
| candidate over-fetch | `top_k * 5` | `top_k * 5` | `search.rs` |
| desired chunk length | `750` | `750` | `chunking/source.rs` |
| min chunk size | `50` | `50` | `chunking/core.rs` |
| recursion depth | `500` | `500` | `chunking/core.rs` |
| definition boost × | `3.0` | `3.0` | `ranking/boosting.rs` |
| embedded-symbol scale | `0.5` | `0.5` | `ranking/boosting.rs` |
| embedded stem min len | `4` | `4` | `ranking/boosting.rs` |
| stem boost × | `1.0` | `1.0` | `ranking/boosting.rs` |
| file-coherence frac | `0.3` (#341; was `0.2`) | `0.3` | `ranking/boosting.rs` |
| strong / moderate / mild penalty | `0.3` / `0.5` / `0.7` | same | `ranking/penalties.rs` |
| file saturation threshold / decay | `1` / `0.3` (#341; was `0.5`) | `1` / `0.3` | `ranking/penalties.rs` |
| enrichment stem repeats | `3` (#341; was `2`) | `3` | `index/sparse.py` / `indexing/sparse.rs` |
| sparse model | `minishlab/shimmer` (`SEMBLE_SPARSE_MODEL_NAME`) | same (`CSP_SPARSE_MODEL_NAME`); BM25 fallback | `utils.py` / `indexing/shimmer.rs` |
| Shimmer norm coefficient / max length | `1.0` / `None` | `1.0` / `None` | `index/sparse_index.py` / `indexing/shimmer.rs` |
| max file bytes | `1_000_000` | `1_000_000` | `index/files.py` / `indexing/create.rs` |
| default model | `minishlab/blink-code-16M-int8` (semble#332/#333; was `potion-code-16M-v2` from semble#219) | same (real + stub); cache keyed on model_id | `utils.py` / `indexing/dense.rs` |
| MCP in-mem LRU | `10` | `10` | `mcp.py` / `csp::mcp` |
| edge confidence: unique / local-or-imported among several / otherwise | — | `1.0` / `0.8` / `1/k` (csp #132) | `graph/resolve.rs` |
| covering test max hops / min edge confidence | — | `2` / `0.8` (csp #132) | `graph/resolve/covering.rs` |
| cache dir mode | — | `0o700` | `indexing/cache.rs` |

---

## 6. Divergences & drift

### 6.1 Intentional adaptations (Rust port by design)

1. **Score maps keyed by index** — `Scores = IndexMap<usize, f64>` vs Python `dict`
   keyed by the `Chunk` object. Same semantics, different key type.
2. **Trait seams** — `EmbeddingModel`/`VectorBackend`/`SparseBackend` for DI/testability.
3. **`Model` enum** (real `model2vec-rs` `Static` + offline `Stub`), graceful stub fallback.
4. **Two serde shapes** — camelCase `ChunkDict`/`SearchResultDict` (disk persistence) vs
   snake_case `utils::result_to_dict`/`format_results` (CLI/MCP wire).
5. **Error handling** — `Result` + `thiserror`; backend errors degrade instead of panicking.
6. **MCP split** — testable core in `csp::mcp`, rmcp 1.7 transport in the `csp` bin `mcp_server`.
7. **Storage** — fixed `~/.csp/index/` (0700) + `~/.csp/savings.jsonl` (ADR-0002), not the OS
   cache dir / `SEMBLE_CACHE_LOCATION`. `.cspignore` (not `.sembleignore`).
8. **CLI** — clap; `init` (not `install`/`uninstall`); explicit `mcp` subcommand; adds `index`.
9. **Incremental reindex keyed on per-file content hash** (ADR-0005) — upstream #225 records
   `mtime_ns` per file; csp records the sha256 of the file bytes so the per-file decision uses
   the same oracle as the whole-tree `contentHash` fast path (ADR-0002).
10. **BM25 `(k1+1)` numerator (fallback only since #142)** — csp keeps the Lucene `(k1+1)`
    numerator, which upstream's own `BM25` (#225) dropped. It is a single global constant, so it
    is rank-neutral. Query terms are weighted by their query count exactly as upstream does
    (`query_tf`, `Counter(tokens)` in `bm25.py` at `22a6c4c^`): a query that tokenises to a
    repeated token (`getUserById getUser` repeats `get` and `user`) up-weights that term. Until
    [#97](https://github.com/pleaseai/code-search/issues/97) csp de-duplicated query terms
    instead, a live parity gap while BM25 was the default. The default Shimmer path weights
    repeated query tokens the way upstream does (`sqrt(count)`).
11. **BM25 offline fallback** (ADR-0006) — upstream #341 raises when the Shimmer model can't be
    downloaded. csp warns once and indexes/scores with the pre-#341 `Bm25Index`, recording
    `retriever: "bm25"` in the manifest so a fallback cache is never served as Shimmer (and is
    rebuilt once the model is reachable).
12. **Sparse index persistence** — upstream writes `index.npz` (NumPy); csp writes
    `sparse_index.bin`, a little-endian binary layout (magic `CSPSPIX\0`, version, vocab size,
    doc ids, offsets, docs, weights) validated on load (ADR-0006).
13. **Definitions from the parse tree** (#131, ADR-0009) — the definition boosts read each
    chunk's tags-query definitions and use upstream's keyword regex only for chunks that were
    not extracted. Multipliers are unchanged. Full corpus: overall NDCG@10 0.857166 vs 0.857212
    with the regex (−0.000046, accepted), symbol +0.0034. Definitions persist in `chunks.json`
    outside `ChunkDict` (schema 6), so wire output is unchanged.
14. **Call-graph edges and covering tests** (#132, ADR-0010) — upstream has no
    relations. csp extracts symbols, call sites and imports with each file's tags query plus
    `csp-graph-<lang>.scm` supplements, stores them per file in `graph.json` (schema 7), and
    resolves name-based call/test edges index-wide at build and load. Each result reports an
    optional `covering_test` (nearest test within two hops over edges ≥ 0.8), an additive
    snake_case key in CLI/MCP output that upstream does not have. No ranking signal reads the
    graph: a caller boost and seed expansion were measured and removed, so ranking parity holds.
    The benchmark gained gold-file recall@10, which upstream's harness does not report.
15. **Graph query tools** (#134, ADR-0011) — upstream has no graph, so `def`, `neighbors` and
    `impact` are a csp-only extension over the ADR-0010 call graph. They exist as MCP tools, as
    CLI subcommands of the same names and as `CspIndex::definitions` / `neighbors` / `impact`.
    They read the graph and never feed search, so ranking parity holds. Names match exactly and
    case-sensitively, and a line selects the innermost symbol that spans it. `resolve()` also
    builds a name → symbols map and per-file import sets, so `graph.json` and the schema (7) are
    unchanged. The CLI and the MCP tool render the same serde structs through
    `utils::render_graph`, so both print the same pretty JSON (snake_case, like the search
    wire). `impact` walks callers breadth-first over edges ≥ `min_confidence` (default 0.8,
    0–1) up to `depth` (default 3, 1–10), listing each caller once at its shortest distance.
    Lists are capped by `limit` (default 50) and report `omitted`. The Node SDK does not expose
    the queries yet.
16. **Search output signals** (#133, ADR-0012) — upstream semble has no output shaping, so the
    opt-in `signals` list (`--signals` on `csp search` / `csp find-related`, `signals: true` on
    the MCP tools) is a csp-only addition: each result names the ranking adjustments that changed
    its score (nine stable names, in pipeline order). It is off by default, so the default output
    and the ranking are unchanged. `file_coherence` fires on most results, path penalties appear
    only when the sparse leg contributes, and each `find_related` result carries `signals: []`. Span merge and a
    snippet budget were also built and measured under the FR-8 gate and rejected: merge was
    split and failed at full code (+21.8 tokens/query), and the budget lost first-hit
    containment at every pre-registered value. Both were removed. See ADR-0012 and
    `benchmarks/results/shaping.json`.
17. **Rust in-module test files** (#278) — upstream `_TEST_FILE_RE` has no Rust pattern, so a
    Rust file counts as a test there only when it lies under a test directory (`_TEST_DIR_RE`:
    `test/`, `tests/`, `__tests__/`, `spec/` or `testing/`). csp's `TEST_FILE_RE` also matches
    `test.rs`, `tests.rs`, `*_test.rs` and `*_tests.rs`, so they take the strong test-path penalty.
    Through the shared `is_test_path` rule, the call graph also marks them as test files when it
    extracts their graph facts (AST-chunked files only), so calls from them become test edges; a
    result still gets a `covering_test` only when such a test reaches it within two hops over
    edges ≥ 0.8. Since the graph stores the flag per file, `CHUNKER_VERSION` went 2 → 3 so cached
    indexes rebuild. csp-bench: unchanged (results and per-query files byte-identical; overall
    NDCG@10 0.8572, recall@10 0.9657), although tokio and axum hold 7 newly matched files. `*_test.rs` also
    matches non-test sources with that suffix, such as axum's `axum-macros/src/axum_test.rs`
    (the `#[axum_test]` macro).

### 6.2 Open stubs & gaps (verify before claiming runtime parity)

- ~~**TD-002 — ranking not wired**~~ — **closed** by [#37](https://github.com/pleaseai/code-search/pull/37).
  `search.rs` now calls the real `ranking::boosting::apply_query_boost` +
  `ranking::penalties::rerank_top_k` (`penalise_paths = alpha_weight < 1.0`), replacing the
  identity/saturation stubs. Search-ranking is wired end-to-end (parity remains fixture-level
  until the dense/BM25 backends are validated against upstream).
- ~~**Curated tree-sitter set**~~ — **closed** ([ADR-0004](../decisions/0004-rust-grammar-coverage-language-pack.md),
  [#38](https://github.com/pleaseai/code-search/issues/38)). `language_for` now resolves through
  `tree_sitter_language_pack` (306 grammars, full upstream parity; 264/265 `EXTENSION_TO_LANGUAGE`
  names AST-chunk, `wolfram` excepted). Trade-off recorded in ADR-0004: parsers download on first
  use and cache on disk, so AST chunking is no longer fully offline/self-contained — it degrades
  gracefully to line chunking when offline, exactly as an unsupported language already did.

### 6.3 Upstream drift since the review baseline (`eacbe43` → `136b6f7`)

- **Chunk length 750 (reconciled)** — the Rust port now uses `DESIRED_CHUNK_LENGTH_CHARS = 750`
  (was 1500), matching upstream `chunking/chunking.py`. The value is recorded in the index
  manifest as `chunk_size` and validated in `try_reuse`, so the change auto-invalidates stale
  caches (mirrors upstream's added metadata field + cache check).
- **Partial (incremental) reindexing (#225, `204ae4e`) — ported** ([#84](https://github.com/pleaseai/code-search/issues/84),
  ADR-0005): per-file `files` manifest, id-keyed incremental `Bm25Index`, `PreviousIndex`
  reuse in `create_index_from_path`, `load_previous_for_incremental` in the orchestrator,
  `INDEX_SCHEMA_VERSION` 1 → 2. See §4.7 / §4.8 / §4.9 / §4.14 and §6.1 items 9–10 for the
  two intentional deviations (hash vs mtime, scoring scale).
- **Shimmer learned sparse retrieval (#341, `22a6c4c`) — ported** ([#142](https://github.com/pleaseai/code-search/issues/142),
  [ADR-0006](../decisions/0006-shimmer-sparse-retriever.md)): Shimmer encoder + `SparseIndex`,
  retuned constants (stem ×3, coherence 0.3, saturation 0.3), `INDEX_SCHEMA_VERSION` 2 → 3,
  with a BM25 offline fallback upstream does not have (§6.1 items 10–12). csp-bench: 0.8572
  vs the 0.8500 BM25 baseline (upstream 0.8556 on the same corpus). See §4.7.
- **`.git/info/exclude` (#330, `aaeb5f6`) — ported** ([#143](https://github.com/pleaseai/code-search/issues/143)):
  `walk_files` applies the root repo's exclude file after the default dirs and before per-directory
  ignore files, including from a linked worktree. See §4.4.
- **Multi-repo search (#263, `d6a7c2a`) — ported except the SDK binding** ([#114](https://github.com/pleaseai/code-search/issues/114)):
  `CspIndex::merge` + `sources`, `SparseIndex::merge` / `Bm25Index::merge` (§4.7, §4.9); several
  CLI paths (§4.17); the MCP `repo: string | string[]` with a memoized merged entry (§4.16); the
  `repos` key in `format_results` (§4.18); and the agent-template paragraph and workflow step.
  csp-only: `--index` or `--ref` with several CLI paths is an error (both name one source), an
  empty string inside an MCP `repo` list is an error, and the server `--ref` never applies to a
  list entry. Still open: the SDK `CspIndex.merge` binding
  ([#202](https://github.com/pleaseai/code-search/issues/202)).
- **`ranking/weighting.py` removed (#272, `784750c`) — no port change needed**: upstream moved
  `resolve_alpha` and `_ALPHA_SYMBOL` / `_ALPHA_NL` into `ranking/boosting.py`. csp keeps them in
  `ranking/weighting.rs` (same behavior; only the module layout differs). See §3 / §4.11.
- **BM25 query-frequency weighting (`bm25.py` up to `22a6c4c^`) — ported**
  ([#97](https://github.com/pleaseai/code-search/issues/97)): the BM25 fallback weights each query
  term by its count instead of de-duplicating the query, closing the ADR-0005 parity gap. The
  Lucene `(k1+1)` numerator stays (§6.1 item 10). csp-bench `--variant bm25`: 0.8547 → 0.8563.
  The Shimmer path is unchanged.

---

## 7. How to refresh this analysis

1. Update the upstream checkout and diff from the recorded baseline:
   `git -C <semble> log 136b6f7..main --oneline`.
2. Quality gate the Rust side: `cargo fmt --all && cargo clippy --all-targets --all-features --
   -D warnings && cargo test --workspace`.
3. Re-read any changed module and update the matching §4 section + §5 constants table.
4. When a stub gets wired (TD-002) or grammars are added, move the item out of §6.2 and update
   §4.10 / §4.3. Bump the baseline in `index.md` and this file's header.
5. Cross-check against the `upstream-semble-sync-baseline` and `rust-rewrite-track-status`
   memories and `CLAUDE.md` (Rust rewrite section).

---

*Related: [`ARCHITECTURE.md`](../../../ARCHITECTURE.md) (target architecture),
[ADR-0001](../decisions/0001-native-tree-sitter.md) (tree-sitter bindings),
[ADR-0002](../decisions/0002-index-storage-cache-model.md) (cache model),
[ADR-0003](../decisions/0003-rewrite-in-rust.md) (Rust rewrite),
[`../knowledge/tech-stack.md`](../knowledge/tech-stack.md).*
