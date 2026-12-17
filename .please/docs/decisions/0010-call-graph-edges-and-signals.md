# ADR 0010 — Persist call-graph edges and report covering tests; ship no graph-based ranking signal

- **Status**: Accepted
  - Amended by [ADR-0013](0013-name-qualified-call-resolution.md). A call written with a qualifier is narrowed by that qualifier before the name rules of §2 apply, and the graph schema of §3 gains the qualifier, owner and alias fields.
- **Date**: 2026-12-15
- **Deciders**: csp maintainers
- **Context**: [Issue #132](https://github.com/pleaseai/code-search/issues/132) (Epic [#129](https://github.com/pleaseai/code-search/issues/129)); track `call-graph-signals-20261215`
- **Builds on**: [ADR 0003](0003-rewrite-in-rust.md) (upstream semble is the parity oracle), [ADR 0005](0005-per-file-hash-manifest-incremental-reindex.md) (incremental reindex contract), [ADR 0009](0009-ast-definition-detection.md) (definitions from the parse tree)

## Context

After #131, csp knows which symbols each chunk defines but nothing about how they relate. Upstream
semble has no relations at all. Issue #132 asked for call and test edges between symbols. It also
asked for two ranking signals built on them: a boost for widely called symbols and an expansion
channel that lets strong results pull in their neighbours. Finally, each result should report the
test that exercises it. Each ranking signal ships only if it passes the retrieval benchmark (#130)
and keeps total index time within 2× the baseline. Adding graph signals is a deliberate
divergence from upstream semble.

## Decision

1. **Extract facts while chunking.** The tree that `chunk_tree` already builds gets one more
   query per language. That query is the bundled tags query recompiled with only its
   `@reference.call` patterns, plus csp supplements (`chunking/queries/csp-graph-<lang>.scm`).
   The supplements add call captures for C, C++, C# and Swift, and import captures for every
   language that has them.
   - Per file, the query records symbols with full line ranges and call sites with their
     innermost enclosing symbol. It also records import specifiers and a test flag (the
     ranking penalties' `is_test_path`).
   - 15 of the 19 benchmark languages yield call sites. bash, haskell, php and zig have no tags
     query, so they have no symbols and no edges.
2. **Resolve by name, index-wide, at build and load.**
   - A call's name that matches exactly one symbol gives an edge of confidence 1.0.
   - Among several matches, the single one in the caller's file gives 0.8. When the caller's
     file defines none of them, the single one in a file it imports gives 0.8. Otherwise each
     of the k matches gets 1/k.
   - The target is chosen with the caller among the candidates, and a self-edge is then
     dropped. So no match, or a recursive call, gives no edge. Calls from test files become `Tests`
     edges.
   - Resolved edges are never persisted. They depend on other files' definitions, so an
     incremental rebuild re-resolves from the stored per-file facts and holds the same edges as
     a full rebuild.
   - A merged multi-repo index resolves each repo separately (by first path segment).
3. **Storage.** `graph.json` holds the per-file facts, keyed like the `files` manifest and
   carried over for unchanged files. `INDEX_SCHEMA_VERSION` goes 6 → 7 and `CHUNKER_VERSION`
   1 → 2, so every older cache rebuilds.
4. **Covering test.** Each result reports the nearest test that reaches it.
   - Search runs breadth-first over callers, up to two hops, over edges of confidence ≥ 0.8.
   - Ties break by hops, then path confidence, then file path, start line and end line, so
     every run of an index returns the same test.
   - It is an optional `SearchResult::covering_test`, written as an additive `covering_test`
     key in CLI and MCP output and omitted when absent. Results in test files get none.
   - It never changes the ranking. The Node SDK output is unchanged.
5. **No graph-based ranking signal ships.** A caller boost and seed expansion were both built,
   tuned against the gate below and removed by user decision (see Measurements). The ranking is
   exactly the pre-#132 ranking; the call graph only feeds the covering test.

## Alternatives considered

- **Persisting resolved edges**: rejected. They go stale on incremental builds. Revisit if
  resolution costs more than about 10% of load time.
- **Import resolution beyond path-suffix matching**: out of scope; unresolved imports are dropped
  and counted.
- **A held-out benchmark split or a minimum gain**: rejected by user decision. The same benchmark
  tunes and gates, and comparisons are exact and unrounded. Seed expansion is the one deliberate
  exception (below).
- **Shipping seed expansion along callers**: it passed the gate, but the user removed it (below).

## Measurements

Full corpus (63 repos, 19 languages, 1251 queries), release builds. The gate for each signal is
that it improves NDCG@10 or gold-file recall@10 without regressing the other, and that overall and
symbol-category NDCG@10 stay at or above the baseline. Every comparison uses exact, unrounded
values. Baseline: NDCG@10 0.857166, recall@10 0.965691, symbol NDCG@10 0.953265. With the graph
built but no signal on, the results reproduce the baseline exactly.

**Caller boost (removed).** Boost = `scale × max_score × ln(1 + min(n, cap)) / ln(1 + cap)`, where
n is the number of distinct non-test callers over edges ≥ `min_confidence`.
- The sweep covered 36 configs: scale {0.01, 0.02, 0.05, 0.1, 0.2, 0.4} × cap {3, 10, 30} ×
  min confidence {0.8, 1.0}.
- 15 passed, all with scale ≤ 0.1. Every config with scale 0.2 or 0.4 failed, with NDCG@10 down
  to 0.843657 (−0.013509). Recall@10 never improved in any config.
- Best: `0.01, 3, 0.8` → 0.858076 (+0.000909), 8 queries up and 1 down. Both scale and cap sit at
  the lower edge of the range.
- Best interior: `0.02, 10, 0.8` → 0.857841 (+0.000675), 10 up and 4 down.
- The T006 STOP rule (passing only at the edge of the tuned range) applied. The user chose to
  remove the boost: its gain was noise-sized and grew as the boost shrank.

**Seed expansion (removed).** The top `seeds` candidates pull in their neighbours over edges ≥
`min_confidence`; a neighbour inherits `share` × its seed's score (× `miss_factor` when its names
match no query keyword), so it never rises above the seed.
- The sweep covered 57 configs over seeds {3, 5, 10, 20}, share {0.3 … 0.9}, miss factor
  {0, 0.25, 0.5, 1}, follow {callees, callers, both} and min confidence {0.8, 1.0}.
- Share 0.3 moves nothing. Share ≥ 0.6 fails for every follow mode, and `callees` and `both`
  fail at every share from 0.4 up.
- `callers` passes for share 0.45–0.58 at every seed count. The miss factor (0 to 0.5) does not
  change the score.
- Best: share 0.52 and 0.55 tie at 0.857205 (+0.000039), recall and symbol unchanged, 2 queries
  up and 2 down. By language, python and typescript gain +0.0004 and c (−0.0002) and cpp
  (−0.0008) lose.
- It passed the gate, and the agreed rule sets no minimum gain. The user overrode that rule once
  and removed it: +0.000039 at 2 up / 2 down is about 23× smaller than the caller boost already
  removed, so shipping it would add an upstream ranking divergence with no measurable effect.

**Final build against the base**, run back to back:

| Metric | Base | Final | Δ |
|---|---:|---:|---:|
| NDCG@10 (unrounded) | 0.857166 | 0.857166 | 0 |
| recall@10 (unrounded) | 0.965691 | 0.965691 | 0 |
| symbol NDCG@10 (unrounded) | 0.953265 | 0.953265 | 0 |
| queries moved (NDCG@10 or recall@10) | | 0 of 1251 | 0 |
| summed index time | 17.1 s | 18.1 s, 17.9 s | ≤ 1.06× |
| saved index size | 509.6 MiB | 537.4 MiB | +5.5% |

The final results and per-query files are byte-identical to the base and to each other, so mean
result tokens are unchanged (1964). An earlier final run that still had seed expansion took
21.7 s and 20.2 s against a 16.9 s base (≤ 1.28×); summed index time is noisy at this scale.

Edges across the corpus are dominated by ambiguous names: an ambiguous name produces one 1/k edge
per candidate. The ambiguous share ranges from 51.4% (javascript) and 61.8% (go) to 96.9% (java) and 99.6% (sourcepawn).
Only edges ≥ 0.8 feed the covering test. `csp-bench run` prints the per-language
table.

## Consequences

- Ranking parity with upstream semble holds: no ranking signal reads the call graph. csp output
  diverges only by the additive `covering_test` key.
- Index size grows and indexing does one more query pass per parsed file (numbers above).
- Name-only resolution is coarse. Most edges in large Java, C# and C++ code are ambiguous, which
  limits the covering test to unique or locally resolved names.
- The edges stay in the index, so a later graph-based ranking signal needs no schema change. It
  should pass the same gate, and this record holds the numbers it has to beat.
