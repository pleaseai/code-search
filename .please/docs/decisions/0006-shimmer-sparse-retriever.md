# ADR 0006 — Shimmer learned sparse retrieval, with BM25 as the offline fallback

- **Status**: Accepted
- **Date**: 2026-12-07
- **Deciders**: csp maintainers
- **Context**: [Issue #142](https://github.com/pleaseai/code-search/issues/142) — parity with upstream semble [#341](https://github.com/MinishLab/semble/pull/341) (`22a6c4c`, "replace BM25 with Shimmer")
- **Builds on**: [ADR 0002](0002-index-storage-cache-model.md) (global `~/.csp/index/` cache), [ADR 0005](0005-per-file-hash-manifest-incremental-reindex.md) (incremental reindex contract)

## Context

semble #341 replaced the BM25 leg of hybrid search with
[Shimmer](https://huggingface.co/minishlab/shimmer), a learned sparse model loaded through
model2vec's `SparseStaticModel`. The same change retuned three ranking constants: the file stem
is repeated 3× (was 2×) in the text the sparse leg indexes, `FILE_COHERENCE_BOOST_FRAC` went
0.2 → 0.3, and `FILE_SATURATION_DECAY` went 0.5 → 0.3. The alpha weights (0.3 symbol / 0.5 NL)
did not change. Upstream loads the model from the Hugging Face Hub and **raises** when it can't
be downloaded; it persists the index as `index.npz`.

csp targets behavioural parity with upstream (ADR 0003), but it also ships a dense stub
fallback so that `csp search` keeps working when the embedding model can't be fetched. Shimmer
adds a second network dependency on the first run.

Shimmer's model is small: a 30,000 × 30,000 CSR code matrix with about 76k non-zeros, plus the
tokenizer (about 1.2 MB on disk). model2vec-rs 0.6 has no sparse support, but its
`StaticTokenizer` is the tokenizer Python model2vec 0.12.1 itself calls.

## Decision

1. **Shimmer is the default lexical leg.** csp ports the encoder (`indexing::shimmer`) and
   upstream's inverted index (`indexing::sparse_index::SparseIndex`) to Rust and applies the
   three retuned constants globally, in the one ranking path, regardless of retriever.
   - Encoder settings follow semble: document weights use `max_length = None`, the norm
     coefficient is overridden to `1.0` (the model's `config.json` says 2.0), and query tokens
     whose own code value is 0 are dropped.
   - Arithmetic is f32 and accumulates in ascending token order. A committed fixture generated
     with model2vec 0.12.1 checks the encoder to a 1e-5 relative tolerance; it currently matches
     to 1e-7. The check is an `#[ignore]` test because it needs the real model.
   - The model loads by Hub id through `hf-hub`, which reads the HF cache first (the same cache
     model2vec-rs uses for the dense model), or from a local directory. `CSP_SPARSE_MODEL_NAME`
     overrides `minishlab/shimmer`. As with the dense model, the runtime does not pin a
     revision; csp-bench pins `5340bba`.
2. **BM25 is the offline fallback; this diverges from upstream.** When the sparse model can't
   be loaded, `lexical::load_retriever` prints one warning and returns `Retriever::Bm25`. Index
   build and search then use the pre-#341 `Bm25Index` with today's constants. The warning is
   `csp: could not load sparse model '<id>': <error>. Falling back to BM25 …`, matching the
   dense stub fallback's. The outcome is cached per model name for the process, so the warning
   appears once.
   - Why diverge: failing hard would turn a first run without network access into a broken
     `csp search`, and the dense side already sets the precedent that a degraded index beats no
     answer. The cost is that an offline first run gets BM25 ranking (0.8547 vs 0.8572; see
     below), not an error.
3. **The retriever is part of the cache key.** `IndexManifest` records `retriever`
   (`"shimmer"` | `"bm25"`) and `sparseModelId`. `manifest_compatible` requires both to match
   the current process's retriever, so a BM25 fallback cache is never served as Shimmer, and is
   rebuilt the first time the model loads. An incremental rebuild never reuses postings from the
   other retriever. `load_from_disk` loads the model the manifest names. If that model can't be
   loaded, it errors instead of serving Shimmer postings with BM25.
4. **csp-native persistence, schema v3.** Shimmer indexes persist as `sparse_index.bin` next to
   the other index artifacts (ADR 0002 layout), not as NumPy `.npz`. The format is
   little-endian:
   - the magic `CSPSPIX\0` and a format version `u32` = 1;
   - `vocab_size`, `n_docs` and `n_postings` as `u64`;
   - the document ids, each a `u64` length followed by UTF-8 bytes;
   - `offsets` as `(vocab_size + 1) × u64`, `docs` as `n_postings × u32`, and `weights` as
     `n_postings × f32`.

   Load validates the magic, version, lengths, unique document ids, monotonic offsets,
   posting document bounds, the vocabulary size against the loaded model, and that no bytes
   trail. BM25 indexes keep
   `bm25.json`. `INDEX_SCHEMA_VERSION` goes 2 → 3, so every schema-2 cache rebuilds.
5. **The incremental contract is unchanged (ADR 0005).** `SparseIndex` supports
   `add_document`, `remove_document` and a strict `set_doc_order` that errors unless the order
   lists every live document exactly once. Upstream's `SparseIndex.merge`, used by its parallel
   build (#114), is not ported.

## Measurements

csp-bench uses semble's annotated corpus: 1,251 queries over 63 repos and 19 languages, with
`blink-code-16M-int8@fab6ed2` and `shimmer@5340bba`. All runs are reproducible byte for byte.

| Run | Lexical leg | Constants | NDCG@10 | architecture | semantic | symbol |
|-----|-------------|-----------|--------:|-------------:|---------:|-------:|
| (a) baseline, csp `e4147c8` | BM25 | pre-#341 | 0.8500 | 0.7939 | 0.8427 | 0.9518 |
| (b) new default | Shimmer | #341 | **0.8572** | 0.8046 | 0.8555 | 0.9499 |
| (c) offline fallback | BM25 | #341 | 0.8547 | 0.8011 | 0.8500 | 0.9454 |

`csp-bench compare (a) (b) --fail-on-regression` passes with a gain of +0.0072. The retuned
constants account for +0.0047 (a → c) and Shimmer for +0.0025 (c → b). Symbol queries dip
slightly (−0.0019 a → b). Upstream's matching run, `semble-hybrid-570abf22479d`, scores 0.8556
on the same corpus. csp scores the same as upstream on 47 of 63 repos, and the rest differ
through chunking (`benchmarks/README.md`).

## Consequences

- **Positive:** NDCG@10 rises from 0.8500 to 0.8572, matching upstream's direction and size.
  Repeated query tokens are now weighted the way upstream does (`sqrt(count)`), which closes the
  BM25 query-term-frequency gap on the default path (semble.md §6.1 item 10). The model adds no
  new crates to `Cargo.lock`, because `hf-hub` and `safetensors` were already transitive
  dependencies.
- **Negative:**
  - The first run needs network access, or an HF cache, for one more model (about 1.2 MB).
  - Offline users silently get slightly worse ranking; only the stderr warning tells them.
  - csp keeps two lexical index implementations instead of upstream's one.
- **Follow-ups:**
  - `SparseIndex::merge` for a parallel build (#114).
  - Revisit the fallback if upstream adds one of its own.

## Later changes

- **2026-12-07, #159: failed model loads are retried.** The "cached per model name for the
  process" behavior in decision 2 now applies to successful loads only. The dense and sparse
  model caches share one `indexing::model_cache::ModelCache`. A failed load is remembered with its
  time. Lookups within `RETRY_INTERVAL` (5 minutes) get the fallback without another attempt or
  warning, and the first lookup after it loads again. A short CLI run still makes one attempt and
  prints one warning per model, and a long-running `csp mcp` loads the model again within minutes
  of it becoming loadable. Recovery covers the model, not indexes already built with the fallback:
  an index the MCP session cache holds keeps its BM25 or stub legs until that entry is rebuilt or
  evicted (#166). `load_or_build_index` resolves each model once per call, so one build never
  mixes fallback and recovered vectors. Upstream's `functools.cache` does not cache exceptions, so
  upstream retries on every call; it can, because it raises instead of falling back.
- **2026-12-08, #166: indexes built with a fallback are rebuilt or rejected.** The `csp mcp`
  session cache now compares each entry's dense model kind, retriever, and sparse model id with
  the models a build would use now, under the same cooldown as the source-fingerprint check (git
  URL entries included), and rebuilds an entry that differs. So an index the session cache or the
  auto-cache built offline is rebuilt once the retry loads the models. An index saved with
  `csp index -o` is never rebuilt: it keeps its retriever, and loading it through `--index` fails
  when its embedder differs from the query model. `CspIndex::load_from_disk` checks the manifest's
  `modelKind` against the model that loaded, before any stub stands in for a dimension mismatch,
  and fails on a mismatch (or on real vectors whose model now has another dimension), telling the
  user to rebuild with `csp index`; a cached index that fails it is rebuilt by
  `load_or_build_index`. A manifest without `modelKind` is not checked.
