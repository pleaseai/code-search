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
cargo run --release -p csp-bench -- sync   # fetch the pinned repos + models (network, idempotent)
cargo run --release -p csp-bench -- run    # score the shipped ranking (~35 s on an M-series Mac)
```

`sync` checks out each repo at its pinned revision under `~/.csp/bench/repos/`
and downloads the pinned embedding model (`minishlab/blink-code-16M-int8`) and
sparse model (`minishlab/shimmer@5340bba`) under `~/.csp/bench/models/` (about
1.3 GB in total). Set `CSP_BENCH_ROOT` to use another directory. Only the
annotations and `repos.json` are committed here; the repository checkouts and
the models stay in that cache. `sync --check` verifies the checkouts (pinned
revision, no local edits) and both models without touching the network.

`run` prints a per-repo table, then the overall, per-language and per-category
NDCG@10 and recall@10. A full run writes `benchmarks/results/csp-<variant>.json`.
Filtered runs (`--repo`, `--language`) only print unless you pass `--output`.
`--verbose` prints each query's matched ranks and top-5 files.

`--per-query <path>` writes a side file with one record per query (repo,
language, category, query text, `ndcg10`, `recall10` and the matched ranks),
ordered by repo name and then annotation order. The results file never carries
per-query data, so it stays byte-reproducible.

None of this runs in `cargo test --workspace`; the crate's unit tests cover the
metric and the dataset parsing offline.

## Measure output shaping

`csp-bench shape` reports, for the baseline and the `signals` row and for both
full code and the 10-line cap, the mean tokens returned per query (chars/4 of
the exact CLI/MCP text), the share of queries whose first relevant hit is fully
contained in the returned code, and the mean content bytes per query (#133).

```bash
cargo run --release -p csp-bench -- shape                        # prints the table
cargo run --release -p csp-bench -- shape --rows baseline        # baseline row only
cargo run --release -p csp-bench -- shape --output /tmp/shaping.json
```

It writes a file only when you pass `--output`, and it never writes
`csp-default.json`. `benchmarks/results/shaping.json` is the evidence for
[ADR 0012](../.please/docs/decisions/0012-search-output-shaping.md): the full
measurement of span merge, the snippet budget and signals, recorded at commit
`cd342ee` before span merge and the budget were removed. Those rows can no
longer be rerun; the file stays unchanged.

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
| `bm25` | The shipped ranking with BM25 as the lexical leg (csp's offline fallback) instead of Shimmer. |
| `regex-defs` | The shipped ranking with extracted definitions dropped, so every chunk takes upstream's keyword pattern for the definition boosts: the ranking before #131, on the current build. |
| `alpha=<x>` | Alpha fixed to any `x` in `[0, 1]`, reranking on. |

`compare` prints overall, per-category and per-language deltas of NDCG@10 and
recall@10 (overall rounded and unrounded), plus the unrounded symbol-category
NDCG@10. With `--fail-on-regression` it exits non-zero when the candidate's
unrounded overall NDCG@10, unrounded overall recall@10 or unrounded
symbol-category NDCG@10 is lower than the base. The comparison is exact, with
no tolerance. When either report predates recall@10 (no recall fields), the
recall check is skipped and `compare` prints a note saying so. It refuses to compare reports that
cover different repos or query counts, different annotations, or a different
model, so a filtered run cannot pass a full-corpus gate. The lexical retriever
is recorded in each report (`retriever`) but does not block a comparison:
comparing retrievers is what the gate is for.

To see which queries moved, pass the two `--per-query` files:

```bash
cargo run --release -p csp-bench -- run --variant bm25 --per-query /tmp/base.json
cargo run --release -p csp-bench -- run --per-query /tmp/cand.json
cargo run --release -p csp-bench -- compare \
  benchmarks/results/csp-bm25.json benchmarks/results/csp-default.json \
  --base-queries /tmp/base.json --candidate-queries /tmp/cand.json
```

`--base-queries` and `--candidate-queries` go together. Queries are matched by
(repo, query) and counted as up, down or unchanged in NDCG@10 and recall@10,
overall, per category and per language. `compare` fails when the two files do
not cover the same queries.

To evaluate another retriever, implement the `Variant` trait in
`src/variant.rs`. A variant builds its own index from the checkout and answers
queries from it, then registers in `resolve`. The rest of the harness stays the
same.

## Baseline

`results/csp-default.json`, recorded with `minishlab/blink-code-16M-int8@fab6ed2`
and `minishlab/shimmer@5340bba` (#142), with definition boosts driven by
extracted definitions (#131, ADR-0009):

| Scope | NDCG@10 | Recall@10 |
|-------|--------:|----------:|
| **Overall** | **0.8572** | **0.9657** |
| architecture | 0.8036 | 0.9426 |
| semantic | 0.8552 | 0.9698 |
| symbol | 0.9533 | 0.9933 |

Unrounded, the overall NDCG@10 is 0.857166, the overall recall@10 is 0.965691
and the symbol NDCG@10 is 0.953265. Recall@10 is gold-file recall (see
[Scoring](#scoring)); the results files recorded before it carry no recall
fields, and re-recording added only those fields (no NDCG, token or chunk value
changed).

Two consecutive runs produce byte-identical results files.

The call graph (#132, ADR-0010) leaves these files unchanged: it feeds only the
`covering_test` result field, and the two graph ranking signals tried (a caller
boost and seed expansion) were measured and not shipped. Building it takes
about 1.06× the index time and grows the saved index 5.5% (537.4 vs 509.6 MiB).
`run` prints each language's call-graph counts after the index cost, including
the share of edges resolved ambiguously.

`results/csp-regex-defs.json` (`--variant regex-defs`) is the pre-#131 ranking
on the same build; apart from the variant name it is byte-identical to the
baseline recorded before #131. Against it the AST boost scores 0.857166 vs
0.857212 overall (−0.000046, a real but negligible deficit, accepted in #131):
symbol +0.0034, architecture −0.0010, semantic −0.0003, mean result tokens
1964 vs 1973. By language: cpp +0.0211, csharp +0.0061, typescript −0.0045,
kotlin −0.0062, elixir −0.0065, java −0.0111, the rest unchanged. Indexing
takes about the same time (24–33 s vs 31 s summed over the corpus, noisy) and
the saved index grows 1.5% (509.6 vs 502.1 MiB).

Symbol-level candidates (each definition of at most 80 lines as its own chunk)
were measured on the same build and rejected: overall 0.8549, symbol 0.9670,
architecture 0.7971, semantic 0.8515, mean result tokens 2176 (+11%), saved
index 619 MiB (+22%).

Two BM25 reports sit next to it:

| File | Lexical leg | Ranking constants | NDCG@10 |
|------|-------------|-------------------|--------:|
| `csp-bm25-baseline.json` | BM25 | before #142 (stem ×2, coherence 0.2, saturation 0.5), csp `e4147c8` | 0.8500 |
| `csp-bm25.json` | BM25 (`--variant bm25`) | current (stem ×3, coherence 0.3, saturation 0.3), query-frequency weighting (#97), extracted definitions (#131) | 0.8579 |
| `csp-default.json` | Shimmer | current | **0.8572** |

`csp-bm25-baseline.json` is the gate the Shimmer switch had to pass
(`compare csp-bm25-baseline.json csp-default.json --fail-on-regression`).
`csp-bm25.json` measures what the offline fallback scores with today's
constants. #97 adopted upstream's `query_tf` weighting of repeated query
terms; before it, when csp de-duplicated them, the fallback scored 0.8547, which
separated the effect of the retuned constants (+0.0047) from the effect of
Shimmer itself (+0.0025). Before #131 moved the definition boosts onto
extracted definitions, the fallback scored 0.8563 (symbol 0.9454, now 0.9532).

### Against semble

semble's published headline is 0.856, from Shimmer with `blink-code-16M-int8`
([#341](https://github.com/MinishLab/semble/pull/341)). The matching upstream run
is
[`semble-hybrid-570abf22479d.json`](https://github.com/MinishLab/semble/blob/main/benchmarks/results/semble-hybrid-570abf22479d.json),
whose per-category scores are the ones in semble's README. It scores
**0.8556**, so csp is 0.0016 above it.

| Language | Repos | csp | semble @570abf2 | Δ |
|----------|------:|----:|----------------:|--:|
| bash | 3 | 0.8799 | 0.8669 | +0.0130 |
| c | 3 | 0.7617 | 0.7613 | +0.0004 |
| cpp | 3 | 0.8621 | 0.8408 | +0.0213 |
| csharp | 3 | 0.8505 | 0.8447 | +0.0058 |
| elixir | 3 | 0.9173 | 0.9226 | -0.0053 |
| go | 3 | 0.9200 | 0.9200 | +0.0000 |
| haskell | 3 | 0.7156 | 0.7156 | +0.0000 |
| java | 3 | 0.8442 | 0.8553 | -0.0111 |
| javascript | 3 | 0.8978 | 0.8978 | +0.0000 |
| kotlin | 3 | 0.8403 | 0.8234 | +0.0169 |
| lua | 3 | 0.8353 | 0.8353 | +0.0000 |
| php | 3 | 0.8847 | 0.8847 | +0.0000 |
| python | 9 | 0.8684 | 0.8696 | -0.0012 |
| ruby | 3 | 0.9108 | 0.9108 | +0.0000 |
| rust | 3 | 0.8557 | 0.8557 | +0.0000 |
| scala | 3 | 0.9250 | 0.9250 | +0.0000 |
| swift | 3 | 0.8436 | 0.8514 | -0.0078 |
| typescript | 3 | 0.7308 | 0.7375 | -0.0067 |
| zig | 3 | 0.9201 | 0.9098 | +0.0103 |

43 of the 63 repos score exactly the same (47 before #131, which moves the
definition boosts off upstream's keyword pattern; see ADR-0009), and 49 of 63
produce the same number of chunks. Shimmer weighs repeated query tokens the way upstream does, so the
BM25 query-term-frequency divergence (`.please/docs/references/semble.md` §6.1)
no longer applies to the default path. Apart from #131, the remaining differences come from
chunking: 14 repos produce a different number of chunks (for example `zig`
26,252 vs 26,017), so some chunk boundaries differ. csp's grammars come from
the Rust `tree-sitter-language-pack` (ADR-0004), whose parser builds need not
match the Python package semble used; the per-repo cause is not yet traced.

Before #142, the BM25 baseline (0.8500) was 0.0003 below semble's matching
BM25 run,
[`semble-hybrid-41f9d532f71d.json`](https://github.com/MinishLab/semble/blob/main/benchmarks/results/semble-hybrid-41f9d532f71d.json)
(0.8503).

## Scoring

The port follows semble's code, file by file:

- **NDCG@k** (`src/metrics.rs` ← `metrics.py`). Relevance is binary: every
  annotated target, primary or secondary, counts as 1. A rank shared by several
  targets counts once, ranks beyond `k` are ignored, and the ideal DCG uses
  `min(k, n_relevant)` ones.
- **Gold-file recall@10** (`src/metrics.rs`, csp-bench's own; upstream has no
  recall metric). For one query, the gold files are the distinct target paths
  over the primary and secondary targets, the same targets NDCG scores. A gold
  file is found when any of the top 10 results' `chunk.file_path` matches it
  with the target-matching path rule below, at file level: a target's line span
  is ignored. The query's recall@10 is `found / distinct gold files`, and 0 for
  a query with no gold file. It is aggregated exactly like NDCG@10.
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
  when the pinned embedding model can't load (csp would otherwise fall back to
  its stub embedder), when the pinned Shimmer model can't load (csp would
  otherwise fall back to BM25; use `--variant bm25` to score BM25 on purpose),
  or when a tree-sitter grammar the repo needs can't be resolved (csp would
  otherwise fall back to line chunking).

## Data and license

`repos.json` and `annotations/*.json` are vendored verbatim from
[MinishLab/semble@22a6c4c](https://github.com/MinishLab/semble/tree/22a6c4c6ec1a35ada3ac9dac7682df26f302576c/benchmarks).
They are MIT-licensed, Copyright (c) 2026 Thomas van Dongen; see
[`annotations/LICENSE`](annotations/LICENSE). The queries and labels were
generated by semble's authors. To refresh them, replace both from a newer
upstream revision, update `ANNOTATIONS_SOURCE` in `src/run.rs`, and re-record
the baseline.
