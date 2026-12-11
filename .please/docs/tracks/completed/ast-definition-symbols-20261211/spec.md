# AST-based definition extraction and symbol-level candidates

> Track: ast-definition-symbols-20261211

## Overview

Agents search with csp to find where a symbol is defined. Today csp decides whether a chunk defines a queried symbol by matching a keyword pattern (`class`, `def`, `fn`, `func`, …) against the chunk's text, a pattern ported from upstream semble. The pattern fires on a keyword inside a string or comment, and it misses definitions written in syntax outside its keyword list. csp already parses each supported file into a syntax tree to cut it into chunks, so the information needed to know exactly which symbols a chunk defines is available but unused.

This track is Phase 1 of Epic #129 (issue #131). It records each chunk's definitions while indexing and uses them for the definition boosts, keeping the keyword pattern as a fallback. It also measures symbol-level candidates, entire-graph's indexing unit. Every change is gated on the NDCG@10 retrieval benchmark (#130) and on an index-time budget. Replacing the pattern is a deliberate divergence from upstream semble, which keeps the regex, and it is recorded as one.

## Requirements

### Functional Requirements

- [ ] FR-1: extract, while indexing, the symbols each chunk defines (name, kind and location) from the parse the chunker already makes, for every language csp parses whose grammar exposes definitions; a symbol whose body spans several chunks is attributed to the chunk that contains its name, as the keyword pattern does today
- [ ] FR-2: persist the extracted definitions with the index, so a saved, reloaded or cache-reused index carries the same definitions as a fresh build, and rebuild a cached index written without them (an explicitly saved index in the older format keeps today's schema-mismatch error on load)
- [ ] FR-3: decide whether a chunk defines a queried symbol from its extracted definitions, for both the symbol-query definition boost and the half-strength boost for symbols embedded in natural-language queries, keeping today's multipliers (×3 for a definition, ×1.5 when the file stem also matches, ×0.5 for an embedded symbol)
- [ ] FR-4: fall back to the existing keyword-pattern detection for any chunk whose definitions were not extracted: its language has no definition extraction, or its file was chunked without a successful parse. A chunk from a successfully parsed file whose extraction found no definitions gets no definition boost and does not fall back
- [ ] FR-5: evaluate symbol-level candidates (a whole symbol plus its leading doc comment, when it is at most about 80 lines) as a benchmark variant, and adopt them only with a measured NDCG@10 gain and mean result tokens no higher than the baseline's, otherwise reject them with the numbers recorded
- [ ] FR-6: report the change in index time and index size on the benchmark corpus against the baseline
- [ ] FR-7: record the divergence from upstream semble (definition detection, and symbol-level candidates if adopted) in the upstream reference analysis

### Non-functional Requirements

- [ ] NFR-1: keep total index time on the benchmark corpus within 2× the baseline
- [ ] NFR-2: keep benchmark runs reproducible: two consecutive runs of the same build produce identical results files

## Acceptance Criteria

- [ ] AC-001 (FR-3): If a chunk mentions the queried symbol only inside a string literal or a comment (for example the text `"class Foo"` in a test fixture), then the system shall not apply the definition boost to that chunk for the query `Foo`.
- [ ] AC-002 (FR-1, FR-3): When a chunk defines a symbol with syntax outside the keyword list (for example `const fetchUser = async () => {…}` in TypeScript), the system shall apply the definition boost to that chunk for the query `fetchUser`.
- [ ] AC-003 (FR-3): When a natural-language query embeds a CamelCase symbol that a chunk defines (for example "where is SessionStore created"), the system shall apply the half-strength definition boost to that chunk based on its extracted definitions.
- [ ] AC-004 (FR-4): When a chunk comes from a file chunked without a successful parse, the system shall detect its definitions with the keyword pattern, giving the same boost as today.
- [ ] AC-005 (FR-2): When an index is saved and loaded back, or an unchanged file's chunks are reused by an incremental rebuild, the system shall return the same results for a symbol query as a freshly built index.
- [ ] AC-006 (FR-2): If a cached index was written by csp 0.1.16 or earlier, which records no definitions, then the system shall rebuild it instead of searching it with definitions missing.

## Success Criteria

- [ ] SC-1: the AST definition boost scores at least the regex boost's NDCG@10 on the benchmark, both overall (baseline 0.8572) and for the symbol query category (baseline 0.9499), or the re-recorded baseline values when the baseline is re-recorded (see Assumptions); per-category and per-language deltas are reported (issue #131)
  - Outcome (accepted exception): symbol 0.9533 vs 0.9499, but overall 0.857166 vs 0.857212 (−0.000046, deterministic). The user accepted the overall deficit; see the plan's Decision Log and ADR-0009.
- [ ] SC-2: total index time on the benchmark corpus is at most 2× the baseline (Epic #129, confirmed for this track)
- [ ] SC-3: symbol-level candidates are measured and either adopted with an NDCG@10 gain and no increase in mean result tokens, or rejected with the numbers recorded (issue #131)
- [ ] SC-4: the index-time increase is reported (issue #131)

## Out of Scope

- Call-graph edges, caller boost, seed expansion and covering tests (#132, Phase 2)
- Per-result signals, span merge and snippet budgets (#133, Phase 3)
- New MCP tools such as `def`, `neighbors` and `impact` (#134, Phase 4)
- Showing extracted definitions in CLI, MCP or SDK output
- Re-tuning the boost multipliers beyond keeping today's values, unless the benchmark shows a retune is needed to pass SC-1; any retune is measured and recorded
- Changing chunk boundaries, unless symbol-level candidates are adopted under FR-5

## Assumptions

- v0.1.16 (released 2026-12-11) shipped index schema 5, so persisting definitions needs a new index format version; existing caches rebuild once on first use (AC-006).
- The baseline is `benchmarks/results/csp-default.json`. If anything that changes ranking landed after it was recorded, the baseline is re-recorded at this track's base commit before any comparison.
- Index time is compared as the benchmark harness's total per-repo index time over the full corpus, release build, same machine, baseline and candidate run back to back.
- "Definition" covers the kinds a grammar marks as definitions (functions, methods, classes, structs, interfaces, types, enums, traits, modules and namespaces). Variables count only where they bind a function or class, as in AC-002. The plan settles the exact set per language.
- Upstream semble keeps the regex. Everything this track does not deliberately change stays at upstream parity.
