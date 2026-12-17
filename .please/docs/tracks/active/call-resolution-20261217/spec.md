# Call resolution beyond bare names: all call lines, qualifiers and receiver types

> Track: call-resolution-20261217

## Overview

csp links each call in the index to the definition it calls (#132, ADR-0010), and agents read those
links through `neighbors` and `impact` (#134) and through each search result's covering test. Today a
call is matched to definitions by its bare name only. Three gaps follow:

- **Qualified calls collide.** `Foo::bar`, `pkg.Func` and `obj.method` are matched by their last
  segment, so a call to one `bar` links to every `bar` in the index.
- **Method calls ignore the receiver.** A call such as `this.save()` cannot be tied to the type it
  belongs to, so in large Java, C# and C++ code most links are ambiguous. On the 0.1.17 benchmark
  corpus the ambiguous share of links runs from 51.4% (JavaScript) to 99.6% (SourcePawn), and is 96.9% for Java.
- **Repeated calls lose their lines.** When one function calls another several times, the link keeps
  only the first call's line, so `neighbors` cannot show the other call sites.

An ambiguous link is split evenly across its candidates and gets a low confidence, so `neighbors` and
`impact` return many low-confidence callers on large codebases, and the covering test is found only
for unique or locally resolved names (a test reaches a result only through edges of confidence 0.8 or
more, and `covering_test` is left out when none does).

This track narrows each call to the right definition in three steps, shipped and measured one at a
time in this order:

1. Keep every call line on a link, and show them in `neighbors` and `impact`.
2. Use a call's qualifier (module path, type name, import alias) to narrow its candidates before
   falling back to the bare name.
3. Resolve method calls whose receiver has a type known in the same file (`self`/`this`, locals
   assigned from a constructor, and typed parameters, locals and fields) to that type's methods.

Steps 2 and 3 cover Java, C#, C++, TypeScript, Python and Rust first, the languages with the most
ambiguous links. Other languages get qualifier support where their grammar makes it cheap; the rest
are listed as follow-ups (user decision).

Search ranking does not change: no ranking signal reads the call graph (ADR-0010). Like the graph
itself, this is a csp-only extension with no counterpart in upstream semble.

## Requirements

### Functional Requirements

- [ ] FR-1: record every line on which a caller calls a callee, not only the first, for each link
  between two symbols.
- [ ] FR-2: show all call lines of each caller and callee in `neighbors` output, and of each caller
  in `impact` output, as a new list next to the existing call line, across the CLI, the MCP tools
  and the Node SDK (user decision). The existing call line keeps its meaning: the first call.
- [ ] FR-3: record, for each call, the qualifier it is written with (a module path, type name,
  import alias or receiver expression), so resolution can use it.
- [ ] FR-4: narrow a qualified call's candidates to definitions that the qualifier names (a type,
  module or imported alias) before falling back to bare-name matching.
- [ ] FR-5: resolve a method call on `self`/`this`, or on a local, parameter or field whose type is
  known in the same file (from a constructor assignment or a declared type), to that type's method
  of the called name (user decision: typed parameters and fields included). A call that its
  qualifier (FR-4) or receiver type narrows to one candidate is linked with full confidence (1.0);
  one narrowed to several candidates is split across them as today.
- [ ] FR-6: fall back to today's bare-name matching whenever a qualifier or receiver type does not
  identify any candidate, so no call loses a link it has today. A call form first captured by this
  track (such as Rust `Foo::bar()`) had no link before, so when no rule narrows it, it still gets none.
- [ ] FR-7: cover Java, C#, C++, TypeScript, Python and Rust for FR-3 to FR-5, add qualifier support
  for other languages whose call syntax already exposes the qualifier, and list each language left
  without qualifier or receiver support as a follow-up (user decision).
- [ ] FR-8: report, after each step, the share of ambiguous links per language on the benchmark
  corpus against the 0.1.17 baseline.

### Non-functional Requirements

- [ ] NFR-1: rebuild an index written by an older format instead of reading it, when the stored
  call facts change shape (an index format version bump), unless the change is shown to read older
  indexes correctly.
- [ ] NFR-2: leave which results search returns, their order and scores, and benchmark NDCG@10 and
  recall@10 unchanged; only each result's covering test may change.

## Acceptance Criteria

- [ ] AC-001 (FR-1, FR-2): When a function calls the same callee on three different lines,
  `neighbors` for the callee shall list that caller once, with all three lines in its call-line list
  and the first of them as its call line.
- [ ] AC-002 (FR-2): When a caller calls a callee once, its call-line list shall hold exactly that
  call's line.
- [ ] AC-011 (FR-2): When `impact` reaches a caller that calls the target on several lines, its
  entry shall list all those lines in its call-line list and the first of them as its call line.
- [ ] AC-003 (FR-4): When a call `Foo::bar()` (or `Foo.bar()`) is made and two types `Foo` and `Baz`
  each define `bar`, the system shall link the call to `Foo`'s `bar` only.
- [ ] AC-004 (FR-4): When a call is qualified by an import alias (`import x as y; y.f()`), the system
  shall link it to `f` in the module the alias imports.
- [ ] AC-005 (FR-5): When a method of class `A` calls `this.save()` (or `self.save()`) and classes
  `A` and `B` both define `save`, the system shall link the call to `A`'s `save` only.
- [ ] AC-006 (FR-5): When a function assigns `x = new A()` (or the language's constructor form) and
  then calls `x.save()`, the system shall link the call to `A`'s `save`.
- [ ] AC-014 (FR-5): When a method calls `save()` on a parameter or a field declared in the same
  file with type `A` (`void f(A a) { a.save(); }`, a field `A repo` used as `repo.save()` or
  `this.repo.save()`), and classes `A` and `B` both define `save`, the system shall link the call
  to `A`'s `save` only.
- [ ] AC-007 (FR-6): If a call's qualifier names no type, module or alias the index defines (for
  example a call on a library object), then the system shall resolve it by bare name as it does
  today.
- [ ] AC-013 (FR-6): If a call's qualifier or receiver names a type the index defines but that type
  defines no member of the called name (for example an inherited method), then the system shall
  resolve it by bare name as it does today.
- [ ] AC-008 (FR-8): When a step lands, its report shall give the per-language ambiguous share
  beside the 0.1.17 baseline, and no language's share shall be higher than its baseline.
- [ ] AC-009 (NFR-1): If an index saved before the format change is loaded, then the system shall
  rebuild it rather than read call facts without the new fields as if they were complete.
- [ ] AC-010 (NFR-2): When the benchmark runs after each step, NDCG@10 and recall@10 shall equal the
  pre-step values exactly.
- [ ] AC-012 (FR-7): When a qualified call and a `self`/`this` method call are made in each of Java,
  C#, C++, TypeScript, Python and Rust, the system shall narrow each as FR-4 and FR-5 state.

## Out of Scope

- Cross-file type inference: receiver types inferred from other files, return types, generics, or
  dataflow beyond a constructor assignment or a declared type in the same file (fields inherited
  from a type in another file are not looked up).
- Any ranking signal that reads the call graph (ADR-0010 still holds).
- Qualifier and receiver support for the languages FR-7 leaves as follow-ups.
- Changes to how imports are resolved, beyond reading an import alias to narrow a qualified call.

## Assumptions

- The benchmark corpus and its per-language ambiguous share, as `csp-bench run` already reports it,
  are the measure for FR-8; the 0.1.17 baseline is re-measured on the same corpus before step 1.
- "Ambiguous" keeps its current meaning: a link with confidence below 1.0.
- Adding the call-line list to `neighbors` and `impact` output is an additive change; clients that
  ignore unknown fields keep working, so the default output may gain the field.
- Each step ships as its own pull request against `main`, in the order step 1, step 2, step 3
  (user decision).
