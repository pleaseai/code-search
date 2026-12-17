# ADR 0013 — Resolve calls by name and qualifier

- **Status**: Accepted
- **Date**: 2026-12-17
- **Deciders**: csp maintainers
- **Context**: [Issue #275](https://github.com/pleaseai/code-search/issues/275); track `call-resolution-20261217`
- **Amends**: [ADR 0010](0010-call-graph-edges-and-signals.md) §2 (name-only resolution) and §3 (schema)
- **Builds on**: [ADR 0011](0011-graph-query-tools.md) (the graph queries read the same edges)

## Context

ADR 0010 resolves a call by its bare name. A call such as `a.run()` and one such as `b.run()`
match every `run` the index defines, so common names fan out to 1/k edges across unrelated
types. The call site already shows the receiver or scope (`Foo::bar()`, `mod.fn()`), but the
stored facts drop it.

## Decision

1. **Store three new facts, at schema 8.**
   - `CallSite.qualifier`: the raw receiver or scope text, set only for a plain dotted or `::`
     path. It is capped at 128 chars by dropping whole leading segments, so the last segment is
     never cut. A single segment longer than the cap gives no qualifier.
   - `GraphSymbol.owner`: the owning type where `parent` cannot give it, such as a Rust `impl`
     target or a C++ out-of-line scope.
   - `FileGraph.aliases`: import alias name to import specifier, in a deterministic map.
   - Empty fields are not serialized, so a file without them writes the same `graph.json` bytes.
   - `CallSite.qualifier` and its `qualified_only` provenance flag are stored under the keys
     `q` and `qo`, because they repeat on every qualified call. With full key names `graph.json`
     grew 12.9% on the benchmark corpus, over the track's 10% budget.
   - `INDEX_SCHEMA_VERSION` goes 7 → 8, so every older cache rebuilds.
2. **Narrow by the qualifier's last segment Q.** Candidates are filtered in this order:
   1. If Q is a type, namespace or module the partition defines, keep the candidates it owns.
   2. If Q is an import alias, keep the candidates in the files it resolves to. Otherwise, if Q
      is the stem of an imported file, keep the candidates in that file. An alias names its file
      exactly, so a same-named imported file never adds candidates beside it.
   3. If a rule leaves nothing, or none applies, keep the bare-name candidates.
3. **An unnarrowed new call form gets no edge.** A call form first captured in this step (for
   example Rust `Foo::bar()`) that no rule narrows gets no edge, as at 0.1.17. The fallback
   therefore adds no 1/k fan-out from calls such as `HashMap::new()`.
4. **Edges stay unpersisted and no ranking signal is added.** Edges are re-resolved from the
   stored facts on every load, and search ranking is unchanged.
5. **Step 3 amends this.** Receiver-type bindings (declared locals, parameters, fields,
   constructor assignments) arrive at schema 9 and supply Q for rule 1.

## Alternatives considered

- **Matching on file or module only**: rejected. It cannot separate two types in one file.
- **One schema bump for qualifiers and bindings**: rejected. It would ship unused extraction in
  the first PR.
- **Falling back to bare-name edges for new call forms**: rejected. It fans out common
  constructors and std calls.

## Consequences

- Cached indexes from 0.1.17 rebuild once.
- Rule 2 can mis-narrow a local named like an imported module until step 3's binding-first
  precedence.
- Dynamic dispatch and untyped receivers still resolve by name until step 3.
