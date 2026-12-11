# Reference Analysis — Model2Vec (`model2vec` / `model2vec-rs`)

> Analysis of [MinishLab/model2vec](https://github.com/MinishLab/model2vec) (Python) and its Rust
> inference crate [MinishLab/model2vec-rs](https://github.com/MinishLab/model2vec-rs). **This is a
> direct dependency, not a port source** — Model2Vec *is* csp's dense-retrieval leg. semble and csp
> both default to the `minishlab/blink-code-16M-int8` static model (`DEFAULT_MODEL_NAME` in upstream
> `utils.py` and in `crates/csp/src/indexing/dense.rs`, semble#332/#333). The csp Rust port wires
> the official `model2vec-rs` `StaticModel`, with a deterministic stub fallback when the model
> can't be loaded (offline / missing weights / bad path). This doc captures how the
> embeddings are produced, which model csp uses, the published benchmarks, and the Rust crate's
> API/limits.
>
> **Analyzed at**: GitHub READMEs + HF model cards, 2026-12-11 (first analyzed 2026-06-19; the
> `potion-*` tables in §2–§3 are kept from that pass as model-family background). `model2vec-rs`
> `0.6.0` (the version in `Cargo.lock`; the workspace pins `"0.6"`). Both projects MIT. Sources in §6.

---

## 1. What Model2Vec is

A method (and toolkit) that **distills a sentence-transformer into a static embedding model**:
each vocabulary token gets one precomputed vector; encoding a string is a **vocab→vector lookup +
mean pooling**, *not* a transformer forward pass. Result: ~50× smaller, up to ~500× faster on CPU,
with a modest quality drop. No GPU, no API key, deterministic. This is exactly why semble/csp can
do "single-digit-millisecond" search on a laptop — the dense signal is a matrix gather, not
inference.

**Distillation pipeline** (`distill()`, ~30s on CPU, no training data needed):
1. **Vocabulary forward pass** — run the vocab through the teacher (e.g. `BAAI/bge-base-en-v1.5`)
   to get one embedding per token.
2. **Token→vector table + mean pooling** — store the table; inference pools token vectors.
3. **Post-processing** — **PCA** (dim reduction), **Zipf weighting** (down-weight frequent tokens),
   and **tokenlearn / POTION** (the training trick that lifted the `potion-*` generation above
   plain distillation).

---

## 2. Models

### 2.1 The default: `blink-code-16M-int8`

`minishlab/blink-code-16M-int8` is the default model of both semble and csp. Per its HF card:

- It is the **int8 build of `blink-code-16M`**: 4× smaller, and it "scores almost the same as the
  float32 model". The card's benchmark numbers (§3) are all for the float32 model.
- `blink-code-16M` is a single **62,500 × 256** token embedding table (**16.0M** parameters, **16MB**
  in int8) with **mean pooling**. 256-dim output, matching what `dense.rs` expects.
- It **supersedes `potion-code-16M-v2`** (same size, better on every benchmark the card reports).
- Training: a 62,500-token uncased WordPiece tokenizer trained on CornStack queries/docs plus the
  CoIR train splits; **CodeRankEmbed** distilled into it with Model2Vec (PCA to 256 dims, SIF
  weighting); then **Tokenlearn** on CornStack; **contrastive training** (in-batch negatives plus
  one hard negative per pair) on CoIR-train and CornStack hard-negative triplets, decontaminated
  against the CoIR test sets; finally **weight averaging** (20% Tokenlearn model, 80% contrastive).
- The int8 build loads **only with `model2vec` and `model2vec-rs`**: Sentence Transformers doesn't
  support int8 weights.
- License: MIT.

### 2.2 The "potion" family (background, not the default)

Earlier Model2Vec pre-trained models, kept for context. None of them is csp's or semble's default.

| Model | Params | Dim | Task | Notes |
|---|---|---|---|---|
| `potion-base-2M` | 1.8M | — | general | smallest |
| `potion-base-4M` | 3.7M | — | general | |
| `potion-base-8M` | 7.5M | 256 | general | `model2vec-rs` README's example model |
| `potion-base-32M` | 32.3M | 512 | general | "most performant static model" |
| `potion-retrieval-32M` | 32.3M | 512 | retrieval | retrieval-tuned `potion-base-32M` |
| `potion-multilingual-128M` | 128M | — | 101 langs | multilingual |
| `potion-code-16M` | 16M | 256 | code | vocab ≈ 62.5k |
| `potion-code-16M-v2` | 16M | 256 | code | semble's default from semble#219 until semble#332/#333; superseded by `blink-code-16M` |

`potion-code-16M` is distilled from **`CodeRankEmbed`** (137M teacher), then **tokenlearn on
CornStack pairs**, **contrastive fine-tune (MultipleNegativesRankingLoss)**, and **post-SIF
re-regularization** (per its own card, read in the 2026-06-19 pass).

---

## 3. Benchmarks (and what they mean for csp)

**General-text MTEB** (from the model2vec results README):

| Model | MTEB avg | Retrieval (NDCG@10) |
|---|---|---|
| `potion-base-32M` | 52.13 | 32.67 |
| `potion-base-8M` | 51.08 | — |
| `potion-retrieval-32M` | — | 35.06 |

(General-text numbers are for the `potion` family; the blink card reports none.)

**Code retrieval** (from the `blink-code-16M-int8` HF card: float32 `blink-code-16M`, nDCG@10,
mteb 2.27.1). Means only; the card has the per-task tables:

| Model | CoIR (10 tasks) | RTEB(Code) | CodeEditSearch |
|---|---|---|---|
| **`blink-code-16M`** | **46.82** | **34.67** | **49.58** |
| BM25 | 42.31 | 29.90 | 44.39 |
| `potion-code-16M-v2` | 40.67 | 29.21 | 46.50 |
| `potion-code-16M` | 38.78 | 27.34 | 45.06 |

The card notes the potion-code models ship a 512-token tokenizer cap that mteb applies;
`potion-code-16M-v2`'s own card reports 39.08 CoIR with it, against 40.67 here without it. The
`potion-code-16M` card's own figures (37.05 dense, 40.41 with BM25, CodeRankEmbed teacher 59.14,
all 10-task CoIR averages) come from an earlier evaluation and differ from the 38.78 above; don't
mix them with this table.

**Hybrid with BM25** (same card; top 100 from each, per-query min-max scaling, equal-weight average):

| Model | CoIR | RTEB(Code) | CodeEditSearch |
|---|---|---|---|
| **`blink-code-16M` + BM25** | **49.36** | **36.00** | **54.71** |
| `blink-code-16M` | 46.82 | 34.67 | 49.58 |
| BM25 | 42.31 | 29.90 | 44.39 |

> **The load-bearing line for csp**: the model's own card reports **dense-only 46.82 → +BM25 hybrid
> 49.36 CoIR (+2.54)**, and +1.33 on RTEB(Code) and +5.13 on CodeEditSearch. The Model2Vec authors
> themselves measure that pairing the static dense model with a sparse leg beats dense alone. That
> supports csp/semble's choice of a sparse leg and is the direct counter-argument to a dense-only
> engine like [cocoindex-code](cocoindex.md), but it does not benchmark csp's own pipeline: the card
> fuses BM25 with min-max averaging, while csp fuses with RRF plus adaptive alpha and defaults to
> Shimmer, with BM25 only as the offline fallback
> ([ADR-0006](../decisions/0006-shimmer-sparse-retriever.md)).

---

## 4. `model2vec-rs` — the Rust inference crate (what csp wires)

- **Crate**: `model2vec-rs` `0.6.0` (crates.io), Rust, MIT. **Inference-only**. Its README
  measures ~25× the Python throughput on one thread and ~37× on all cores (encoding 666,808 texts
  with `blink-8m`), with a larger speedup for int8 models.
- **API** — `StaticModel` struct:
  - `from_pretrained(repo_or_path, hf_token, normalize, subfolder)` — load from HF Hub or local path.
  - `from_bytes(tokenizer, model, config, normalize)` — in-memory load (WASM / embedded); also
    `from_owned` / `from_borrowed` / `from_shared` and their `_i8` variants.
  - `encode(&[String])` — default params; `encode_with_args(.., max_length, batch_size, normalize)`
    — custom; `encode_flat` — one row-major `Vec<f32>`.
  - `quantize_int8()` — quantize an f32 model to int8 at load time.
- **Formats**: `safetensors` with **f32 / f16 / i8** weights; int8 models (like
  `blink-code-16M-int8`) stay int8 in memory. Tokenization via `onig` (default) or `fancy-regex`.
  Feature flags `local-only`, `wasm`, and an opt-in `cli` for single/batch encode.
- **Does NOT do**: distillation, training, fine-tuning, dynamic embeddings — those stay in the
  Python `model2vec`. The Rust crate is purely the lookup+pool inference path.

```rust
let model = StaticModel::from_pretrained("minishlab/blink-code-16M-int8", None, None, None)?;
let embeddings = model.encode(&["where do we embed chunks".to_string()]);
```

### How csp uses it

`crates/csp/src/indexing/dense.rs` exposes a `Model` enum: a **real** path
(`Static { StaticModel }`, loaded via `model2vec-rs` `StaticModel::from_pretrained`) **and** a
deterministic stub used only as a fallback when the model can't be loaded (offline / missing weights
/ bad path) or in tests. The stub reproduces its golden vectors bit-for-bit; they were captured
from the removed TS stub (see [semble.md §4.6](semble.md)).
`SelectableBasicBackend` does cosine kNN over the resulting matrix. With the real
`blink-code-16M-int8` weights loaded (the `DEFAULT_MODEL_NAME`), the dense leg is the model
benchmarked in §3 (int8 rather than the card's float32); the sparse leg (Shimmer, or BM25 offline)
and ranking are unchanged either way.

---

## 5. Relevance map (Model2Vec → csp)

| Model2Vec concept | csp counterpart |
|---|---|
| `StaticModel` (Python) / `model2vec-rs::StaticModel` (Rust) | `dense.rs` `Model` enum (real + stub) |
| `blink-code-16M-int8` (256-dim) | the default embedding model of semble and csp (`DEFAULT_MODEL_NAME`) |
| vocab→vector lookup + mean pooling | `embed_chunks` dense matrix build |
| cosine over embeddings | `SelectableBasicBackend` kNN |
| dense-only vs. +BM25 hybrid (49.36 CoIR) | csp's RRF fusion of dense + sparse (Shimmer; BM25 offline), the whole point |

---

## 6. Sources

- `MinishLab/model2vec` (method, distill/encode, potion models) — <https://github.com/MinishLab/model2vec>
- MTEB results table — <https://github.com/MinishLab/model2vec/blob/main/results/README.md#mteb-results>
- `MinishLab/model2vec-rs` (Rust inference crate; README at `v0.6.0`) — <https://github.com/MinishLab/model2vec-rs/blob/v0.6.0/README.md>
- `minishlab/blink-code-16M-int8` card (default model; CoIR / RTEB(Code) / CodeEditSearch + hybrid numbers, training recipe) — <https://huggingface.co/minishlab/blink-code-16M-int8>
- `minishlab/potion-code-16M` card (background: its own CoIR + hybrid numbers, training recipe) — <https://huggingface.co/minishlab/potion-code-16M>
