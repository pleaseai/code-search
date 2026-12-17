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
5. **Receiver types supply Q for rule 1 (step 3, schema 9).**
   - `FileGraph.bindings` (key `b`) stores `{name, ty, scope}` for declared locals, parameters,
     fields and constructor assignments (`x = new A()`, `x = A()`, `let x = A::new()`). The type
     is reduced to its outermost name: no references, pointers, generic arguments or nullable
     `?`. A binding is stored only for a name some call in the same file uses as its receiver,
     because lookups never leave the file. A Rust `let x = A::f()` binds `x` to `A` only when `f` is
     `new`, `default`, `from`, `new_*` or `with_*`; other associated functions can return
     another type. An untyped parameter (Python and TypeScript parameters, Java, C# and Rust
     lambda or closure parameters), a Python or TypeScript `*args`, `**kwargs` or `...rest`
     (typed or not, since it holds a collection), and a name declared with an inferred or
     non-plain type (`var`, `auto`, `A[]`) are stored with an unknown type: it shadows an outer
     `x` without naming a type, so it stops the lookup and the call is not narrowed by type.
     When a constructor assignment also gives the name a type (`var x = new A()`), that typed
     binding sits in the same scope and wins. Lambdas and closures own no scope, so their
     parameters share the enclosing one, where a typed binding of the same name wins.
   - `self`, `this`, `Self` and `cls` name the caller's owner, found up its parent chain.
     `self.x`, `this.x` and `cls.x` name the type of the owner's field `x`, read from the class
     the caller sits in (by symbol, so two nested classes of the same name keep their own
     fields). A bare `x` names the nearest binding in the caller's scope chain, then the owner's
     field, then a file-level one. Only Java, C# and C++ let a bare name reach a field, so in
     Python, Rust and TypeScript the chain skips class scopes and the owner's fields; it still
     reads enclosing functions, namespaces and modules.
   - The receiver type is tried before rule 1 and wins over a type of the same name. When the
     type owns no candidate, rules 1 to 3 run on the qualifier as written, so the fallback is
     unchanged. `super` never narrows.
   - Bindings are read for Java, C#, C++, TypeScript, Python and Rust. JavaScript, Kotlin,
     Scala, Swift, Go, Ruby, Lua, Elixir and C carry no bindings yet.
   - `INDEX_SCHEMA_VERSION` goes 8 → 9.

## Alternatives considered

- **Matching on file or module only**: rejected. It cannot separate two types in one file.
- **One schema bump for qualifiers and bindings**: rejected. It would ship unused extraction in
  the first PR.
- **Falling back to bare-name edges for new call forms**: rejected. It fans out common
  constructors and std calls.

## Consequences

- Cached indexes from 0.1.17 rebuild once, and those from schema 8 rebuild once more.
- A typed local named like an imported module now narrows by its type first. An untyped one
  can still be mis-narrowed by rule 2.
- Untyped receivers (`var`/`auto` without a constructor, function results, closure
  parameters) and dynamic dispatch still resolve by the qualifier or the bare name.
- A name bound to several types in one scope (`x = A()` and later `x = B()`) narrows every
  call on it to all of those types; the true type is among them, so no correct edge is lost.
- A factory call (`auto x = make_widget()`, Python `x = helper()`) binds the callee's name,
  which owns no candidate, so the call falls back to rules 1 to 3.
- A call inside a lambda whose untyped parameter shares a name with a typed binding of the
  enclosing function narrows by that outer type, because the lambda owns no scope.
- C++ out-of-line methods (`void A::f() { this->g(); }`) have no caller symbol, so `this`
  falls back there, and `this->x.f()` carries no qualifier.
