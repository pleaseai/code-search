# Retrieval-quality benchmark

`csp-bench` scores csp's ranking with NDCG@10 on semble's annotated corpus:
1,251 queries over 63 repositories in 19 languages, each pinned to an exact
commit. It is a Rust port of semble's
[`benchmarks/`](https://github.com/MinishLab/semble/tree/main/benchmarks)
quality harness. Use it as the gate for ranking changes: a change lands only if
it does not lower the score.

## Run it

```bash
mise run bench:quality
```

That runs two steps, which you can also call yourself:

```bash
cargo run --release -p csp-bench -- sync   # fetch the pinned repos + model (network, idempotent)
cargo run --release -p csp-bench -- run    # score the shipped ranking (~35 s on an M-series Mac)
```

`sync` checks out each repo at its pinned revision under `~/.csp/bench/repos/`
and downloads the pinned embedding model under `~/.csp/bench/models/` (about
1.3 GB in total). Set `CSP_BENCH_ROOT` to use another directory. Only the
annotations and `repos.json` are committed here; the repository checkouts and
the model stay in that cache. `sync --check` verifies the checkouts (pinned
revision, no local edits) and the model without touching the network.

`run` prints a per-repo table, then the overall, per-language and per-category
NDCG@10. A full run writes `benchmarks/results/csp-<variant>.json`. Filtered
runs (`--repo`, `--language`) only print unless you pass `--output`.
`--verbose` prints each query's matched ranks and top-5 files.

None of this runs in `cargo test --workspace`; the crate's unit tests cover the
metric and the dataset parsing offline.

## Compare ranking variants

A variant is a ranking pipeline evaluated on the same build and corpus. Pick
one with `--variant` or `CSP_BENCH_VARIANT`:

```bash
cargo run --release -p csp-bench -- variants         # list the built-ins
cargo run --release -p csp-bench -- run --variant unranked
CSP_BENCH_VARIANT=alpha=0.7 mise run bench:quality
cargo run --release -p csp-bench -- compare \
  benchmarks/results/csp-default.json benchmarks/results/csp-unranked.json --fail-on-regression
```

| Variant | Pipeline |
|---------|----------|
| `default` | The shipped ranking: `CspIndex::search` (adaptive alpha, reranking on). |
| `sparse` / `semantic` / `balanced` | Alpha fixed to 0.0 / 1.0 / 0.5, reranking on (semble's ablation modes). |
| `unranked` | Adaptive alpha, reranking off. |
| `alpha=<x>` | Alpha fixed to any `x` in `[0, 1]`, reranking on. |

`compare` prints overall, per-category and per-language deltas, and with
`--fail-on-regression` exits non-zero when the candidate's overall NDCG@10 is
lower than the base (compared unrounded). It refuses to compare reports that
cover different repos or query counts, different annotations, or a different
model, so a filtered run cannot pass a full-corpus gate.

To evaluate a different retriever (for example a learned sparse index in place
of BM25, #142), implement the `Variant` trait in `src/variant.rs`. A variant
builds its own index from the checkout and answers queries from it, then
registers in `resolve`. The rest of the harness stays the same.

## Baseline

`results/csp-default.json`, recorded at csp `e4147c8` with
`minishlab/blink-code-16M-int8@fab6ed2`:

| Scope | NDCG@10 |
|-------|--------:|
| **Overall** | **0.8500** |
| architecture | 0.7939 |
| semantic | 0.8427 |
| symbol | 0.9518 |

Two consecutive runs produce byte-identical results files.

### Against semble

semble's published headline is now 0.856. That number comes from a different
retriever: semble replaced BM25 with its learned sparse model Shimmer in
[#341](https://github.com/MinishLab/semble/pull/341), which csp has not ported
yet (#142). The earlier 0.855 used BM25 with the `potion-code-16M-v2` model.

The comparable upstream run is
[`semble-hybrid-41f9d532f71d.json`](https://github.com/MinishLab/semble/blob/main/benchmarks/results/semble-hybrid-41f9d532f71d.json):
BM25 with `blink-code-16M-int8`, the same pipeline csp ships, on the same
annotations (unchanged since semble #259). It scores **0.8503**, so csp is
0.0003 below it.

| Language | Repos | csp | semble @41f9d53 | Δ |
|----------|------:|----:|----------------:|--:|
| bash | 3 | 0.8681 | 0.8505 | +0.0176 |
| c | 3 | 0.7553 | 0.7532 | +0.0021 |
| cpp | 3 | 0.8430 | 0.8438 | -0.0008 |
| csharp | 3 | 0.8466 | 0.8518 | -0.0052 |
| elixir | 3 | 0.8986 | 0.8998 | -0.0012 |
| go | 3 | 0.8960 | 0.9021 | -0.0061 |
| haskell | 3 | 0.7776 | 0.7776 | +0.0000 |
| java | 3 | 0.8338 | 0.8341 | -0.0003 |
| javascript | 3 | 0.9038 | 0.9038 | +0.0000 |
| kotlin | 3 | 0.7982 | 0.7912 | +0.0070 |
| lua | 3 | 0.8245 | 0.8265 | -0.0020 |
| php | 3 | 0.8467 | 0.8467 | +0.0000 |
| python | 9 | 0.8748 | 0.8758 | -0.0010 |
| ruby | 3 | 0.9069 | 0.9069 | +0.0000 |
| rust | 3 | 0.8428 | 0.8424 | +0.0004 |
| scala | 3 | 0.9195 | 0.9216 | -0.0021 |
| swift | 3 | 0.8439 | 0.8582 | -0.0143 |
| typescript | 3 | 0.7225 | 0.7347 | -0.0122 |
| zig | 3 | 0.8986 | 0.8838 | +0.0148 |

34 of the 63 repos score exactly the same, and 50 of 63 produce the same number
of chunks. The remaining per-repo differences come from known divergences
listed in `.please/docs/references/semble.md` §6:

- **BM25 query-term frequency.** csp de-duplicates query tokens; upstream
  multiplies each term by its query frequency (§6.1 item 10). This reorders
  results for queries whose identifier tokens repeat.
- **Chunking.** 13 repos produce a different number of chunks (for example
  `zig` 26,252 vs 26,017, `kotlinx-coroutines` 1,597 vs 1,569), so some chunk
  boundaries differ. csp's grammars come from the Rust
  `tree-sitter-language-pack` (ADR-0004), whose parser builds need not match
  the Python package semble used; the per-repo cause is not yet traced.

## Scoring

The port follows semble's code, file by file:

- **NDCG@k** (`src/metrics.rs` ← `metrics.py`). Relevance is binary: every
  annotated target, primary or secondary, counts as 1. A rank shared by several
  targets counts once, ranks beyond `k` are ignored, and the ideal DCG uses
  `min(k, n_relevant)` ones.
- **Target matching** (`src/data.rs` ← `data.py`). A result covers a target
  when either path is a `/`-suffix of the other, and, for span targets, the
  chunk's lines overlap the span.
- **Aggregation** (`src/run.rs` ← `run_benchmark.py`). Each repo's score is
  the mean over its queries. The overall score and each language's score are
  means over repos. A category's score is the mean, over the repos that have
  that category, of the repo's per-category mean. Aggregates are rounded to 4
  decimals.

The harness differs from upstream in three ways:

- **No latency.** Upstream times each query 5 times. csp-bench does a single
  pass so that results files are reproducible; use `crates/csp/benches` for
  speed.
- **Strict corpus.** Upstream silently skips repos without a checkout. csp-bench
  fails when a selected repo is missing, at the wrong revision, or has local
  edits (modified or untracked files). It reports edited checkouts and never
  cleans them up.
- **Strict environment.** The run fails instead of scoring a degraded index:
  when the pinned model can't load (csp would otherwise fall back to its stub
  embedder), or when a tree-sitter grammar the repo needs can't be resolved
  (csp would otherwise fall back to line chunking).

## Data and license

`repos.json` and `annotations/*.json` are vendored verbatim from
[MinishLab/semble@22a6c4c](https://github.com/MinishLab/semble/tree/22a6c4c6ec1a35ada3ac9dac7682df26f302576c/benchmarks).
They are MIT-licensed, Copyright (c) 2026 Thomas van Dongen; see
[`annotations/LICENSE`](annotations/LICENSE). The queries and labels were
generated by semble's authors. To refresh them, replace both from a newer
upstream revision, update `ANNOTATIONS_SOURCE` in `src/run.rs`, and re-record
the baseline.
