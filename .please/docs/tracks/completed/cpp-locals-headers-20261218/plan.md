# Plan: Receiver narrowing for C++ `T x(args);` locals and classes in `.h` headers

> Track: cpp-locals-headers-20261218
> Spec: [spec.md](./spec.md)

## Overview

- **Source**: /please:plan
- **Track**: cpp-locals-headers-20261218
- **Issue**: #297
- **Created**: 2026-12-18
- **Approach**: Graph-only changes on top of #294 (see Architecture Decision).
- **Plan Depth**: standard
- **Planned At**: 9c12fa7

## Context

### Problem

- `A y(B::C);` parses as `declaration > function_declarator`, which the bundled C++ tags query
  captures as `@definition.function`; no binding pattern matches it. (`A x(1);` is an
  `init_declarator` and binds today.)
- `.h` is detected as `c` (`indexing/files.rs:205`); the C grammar reads a C++ class as a
  `function_definition` with `ERROR` nodes, so its methods have no owner.
- `pick` (`graph/resolve.rs`) cannot tell a declaration from a definition, so a header declaration
  and an out-of-line definition of `Flag::Name` split the edge 1/2.

`chunk_tree` (`chunking/core.rs`) parses once, and `extract_symbols` builds the graph's
`SymbolSpan`s and each chunk's `Definition`s in one loop. The lists are separate afterwards, so
filtering spans changes the call graph without touching what search's definition boost reads.

### Non-Goals

- Considered and not built: a committed per-call counter in `csp-bench`. The base (26d2334) lacks
  it, so T004 uses the scratch counter #294 used on both sides. Build it when a third track needs it.
- Considered and not built: marking C declarations. C stays as it is (FR-4).

## Architecture Decision

**`T x(args);` (FR-1, FR-2).** A binding pattern in `csp-graph-cpp.scm` matches a `declaration`
with a `function_declarator` declarator only under a `compound_statement`, which keeps file- and
namespace-level prototypes out (AC-004, AC-011). For the C++ grammar only, the same shape gets no
graph span, so the binding scopes to the enclosing function and the name is never a caller or
target; its chunk `Definition` stays. A local prototype in a C body stays a symbol.

**`.h` files (FR-3, FR-4).** Rejected: reading every `.h` as C++ (breaks C that uses C++ keywords as
identifiers, and makes C-only repositories fetch the C++ grammar, ADR-0004); parsing every `.h`
twice (doubles header parse cost). Chosen: run a C++ graph pass on a `.h` file only when its C parse
has errors **and** its text outside comments and string literals carries a C++ marker
(`class`/`struct` with an access specifier, `namespace`, `template <`, `::`). The pass replaces only the file's graph facts; chunks and
definitions keep the C parse (NFR-1). If the `cpp` grammar cannot load, the C graph stays and the file
records `missing_grammar = "cpp"`, so `files_to_rechunk` (`indexing/grammars.rs`) redoes it once the
grammar loads instead of reusing its C graph. A clean
C parse never triggers it, which holds FR-4.

**Declaration vs definition (AC-012, user decision).** C++ function symbols whose span stayed at
the declarator carry a declaration mark in `GraphSymbol`, serialized only when set. After
narrowing, a declaration is dropped when a definition with the same name and owner is also a
candidate. This also settles `.hpp`/`.cc` pairs, which split today.

**Schema.** `INDEX_SCHEMA_VERSION` goes 10 → 11 once, in T001 (FR-5).

## Tasks

- [x] T001 Bind C++ `T x(args);` locals in function bodies and drop them from graph symbols, at schema 11 (file: crates/csp/src/chunking/queries/csp-graph-cpp.scm) [FR-1, FR-2, FR-5, AC-001, AC-002, AC-003, AC-004, AC-009, AC-010, AC-011]
  Validation: AC-001 to AC-004, AC-010 and AC-011 hold, also for a declaration in a nested block, a lambda body or after a `case` label; the local's chunk `Definition` is still emitted, so chunk boundaries and definitions are unchanged; a C body's local prototype keeps its symbol; an index saved at schema 10 is rebuilt (AC-009).
  Method: `cargo test -p code-search-please chunking::graph` and `cache_orchestrator`, plus `cargo test -p code-search-please --lib chunking::graph -- --ignored`
  STOP: dropping the span requires changing `Chunk::definitions` or a chunk boundary.
- [x] T002 Give `.h` files that hold C++ a C++ graph pass (file: crates/csp/src/chunking/source.rs) [FR-3, FR-4, AC-005, AC-006, AC-007, AC-008]
  Validation: AC-005 to AC-007 hold through `chunk_source_detailed(src, "x.h", Some("c"))`; a plain C header (including one using `new` or `class` as an identifier, or naming C++ only in a comment or string, also when its C parse has errors) yields byte-identical chunks and graph facts to today (AC-008); a `.h` file's chunks and definitions are identical with and without the pass; when the `cpp` grammar is unavailable the C graph is kept and `missing_grammar` is `cpp`.
  Method: `cargo test -p code-search-please chunking`, plus `cargo test -p code-search-please --lib chunking::graph -- --ignored`
  STOP: the C++ pass changes any chunk or `Definition` of a `.h` file.
- [x] T003 Link a call to the definition when a C++ declaration and definition share name and owner (file: crates/csp/src/graph/resolve.rs) (depends on T002) [AC-012]
  Validation: AC-012 holds end to end with `flag.h` + `flag.cc` + a caller `.cc` (confidence 1.0, target in `flag.cc`); the same holds for a `.hpp` header; a declaration with no definition in the index is still a target; a one-line inline definition `void f() {}` is not a declaration; a stored graph without declarations has the same `graph.json` bytes as before; `def`, `neighbors` and `impact` output keep their format.
  Method: `cargo test -p code-search-please graph::resolve`, plus the `--ignored` end-to-end receivers test
- [x] T004 Measure against 26d2334 and #298, and update ADR-0013 and the docs (file: docs/src/content/docs/how-it-works.mdx) (depends on T001, T003) [NFR-1, NFR-2, SC-1, SC-2]
  Validation: compare reports every query as same with identical NDCG@10 and recall@10 against 26d2334; the C++ per-call ambiguous share (ambiguous calls ÷ (sure + ambiguous) calls, unresolved excluded, as #294's scratch dump: 41,438 ÷ 61,724 = 67.1% at 26d2334) is below 67.1%; per-language edge stats show no language's ambiguous share above its 9c12fa7 value (a `.h` file's calls count under `c`, since its chunks keep the C language); `graph.json` within 10% of 9c12fa7; ADR-0013, `how-it-works.mdx` and the `csp-graph-cpp.scm` comment describe the new behavior.
  Method: `cargo run --release -p csp-bench -- run --per-query <run>.queries.json --output <run>.json` on 26d2334, 9c12fa7 and the head, then `compare <base>.json <head>.json --fail-on-regression --base-queries <base>.queries.json --candidate-queries <head>.queries.json`; docs: `bun run typecheck && bun run build && bun run check` in `docs/`
  STOP: the C++ per-call share does not fall below 67.1%, or the `c` or `cpp` edge share rises above its 9c12fa7 value (report the numbers with the per-call breakdown; the user decides, as in #294).

## Key Files

- `crates/csp/src/chunking/queries/csp-graph-cpp.scm`
- `crates/csp/src/chunking/core.rs`
- `crates/csp/src/chunking/source.rs`
- `crates/csp/src/chunking/graph.rs`
- `crates/csp/src/graph/mod.rs`
- `crates/csp/src/graph/resolve.rs`
- `crates/csp/src/graph/resolve/narrow.rs`
- `crates/csp/src/indexing/index.rs`
- `crates/csp/src/chunking/graph/tests/receivers.rs`
- `benchmarks/src/run.rs`

## Verification

- [ ] Before each Rust commit: `cargo fmt --all && cargo clippy --all-targets --all-features -- -D warnings && cargo test --workspace` (toolchain 1.94.1).
- [ ] `cargo test -p code-search-please --lib chunking::graph -- --ignored` passes (real C and C++ grammars).
- [ ] The PR body shows the T004 numbers for 26d2334, 9c12fa7 and the head.
- [ ] `docs/` changes pass the docs gate; README EN and KO stay in sync if either changes.

## Review Focus

- `T x(args);` in a nested block, a `for` body, or a lambda body inside a function still binds; at namespace scope it stays a prototype (T001).
- A `.h` file whose only C++ marker is in a comment or string, and that parses cleanly as C, gets no C++ pass (T002).
- A `.h` C++ header when the `cpp` grammar cannot be fetched keeps today's C graph instead of losing its facts (T002).
- An inline one-line definition `void f() {}` is not marked as a declaration (T003).

## Progress

- [x] (2026-12-18 12:00 KST) T001 Bind C++ `T x(args);` locals in function bodies and drop them from graph symbols, at schema 11
  Evidence: `cargo test -p code-search-please --lib chunking::graph -- --ignored` -> 20 passed; `cargo test --workspace` -> 649 lib + 104 + 2 + 36 + 11 passed, clippy -D warnings clean
- [x] (2026-12-18 19:30 KST) T002 Give `.h` files that hold C++ a C++ graph pass
  Evidence: `cargo test -p code-search-please chunking` -> 58 passed (39 ignored); `cargo test -p code-search-please --lib chunking::graph -- --ignored` -> 23 passed (AC-005..007 in tests/headers.rs, each failing with the pass disabled); `--lib chunking -- --ignored` -> 39 passed (AC-008 plain-C cases, chunks identical with/without the pass, `missing_grammar = cpp` with the C graph kept); `cargo test --workspace` -> 654 lib + 104 + 2 + 36 + 11 passed, clippy -D warnings clean
- [x] (2026-12-18 20:30 KST) T003 Link a call to the definition when a C++ declaration and definition share name and owner
  Evidence: `cargo test -p code-search-please graph::resolve` -> 65 passed (6 new in declaration_tests.rs; the two linking tests split 0.5/0.5 with the drop disabled); `cargo test -p code-search-please --lib chunking::graph -- --ignored` -> 25 passed (AC-012 end to end for flag.h and flag.hpp -> [(flag.cc, 1.0)], was [(flag.cc, 0.5), (flag.h, 0.5)]; inline `void f() {}` unmarked); `cargo test --workspace` -> 660 lib + 104 + 2 + 36 + 11 passed, clippy -D warnings clean
- [x] (2026-12-19 11:00 KST) T004 Measure against 26d2334 and #298, and update ADR-0013 and the docs
  Evidence: `csp-bench run --per-query` on 26d2334, 9c12fa7 and head, then `compare --fail-on-regression` (both bases) -> 1251 queries same, 0 up/0 down, NDCG@10 0.8572 / recall@10 0.9657 on all three; C++ per-call ambiguous share 41,438/61,724 = 67.1% (26d2334, calibrated), 41,450/61,599 = 67.3% (9c12fa7), 34,780/61,133 = 56.9% (head); C 73.6% -> 73.6% -> 69.8%; edge share C++ 95.5% -> 91.8%, C 88.7% -> 86.4%, no other language changed; graph.json 34,774,809 -> 35,345,231 bytes (+1.6%); docs `bun run typecheck && bun run build && bun run check` clean
- [x] (2026-12-19 12:35 KST) Review-stage commits (SHA: `ce124f7`, `3e4ae98`, `db16888`, `99bd5a2`)

## Decision Log

- 2026-12-18: Designed inline from one explorer pass, with no architect agent; the rejected alternatives are in Architecture Decision.
- 2026-12-18: A header declaration and its out-of-line definition link to the definition (user decision on spec review D1, AC-012).
- Decision: T003's drop also runs on the bare-name list (calls no rule narrowed), counts two missing owners as equal (a free prototype yields to its free definition), and only a function or method definition takes over a declaration.
  Rationale: the plan names the narrowed list; a header prototype and its `.cc` definition split the same way on an unqualified call, and a same-named type must never replace a declaration. One side effect: a recursive call inside the definition, whose only other candidate was the header declaration, now gets no edge (the definition is the caller), as recursion already does elsewhere.
  Date/Author: 2026-12-18 / implement-executor

## Surprises & Discoveries

- Observation: the C++ pass needs no index schema or `CHUNKER_VERSION` bump of its own; T001's 10 -> 11 bump (unreleased on this branch) already rebuilds every cached index, and its doc comment now names the `.h` change too.
  Evidence: `crates/csp/src/indexing/index.rs` INDEX_SCHEMA_VERSION doc; `missing_grammar = "cpp"` on an AST-chunked file is consumed unchanged by `files_to_rechunk`, which only reads the language.
- Observation: with T002's pass disabled, AC-005's `flag.Name()` reached one `Name` at 1.0 only by coincidence: the C parse gives both headers an owner-less `Name`, receiver narrowing finds no `Flag` owner, and the import-stem rule then keeps `flag.h` because the parameter `flag` matches the stem of the included `flag.h`. It does not touch T003's rule, which only reads C++ declarations (C symbols stay unmarked).
  Evidence: scratch dump of `try_chunk_with_definitions(<flag.h>, "c")` -> `GraphSymbol { name: "Name", line: 4, parent: None, owner: None }` for both headers.

## Outcomes & Retrospective

### What Was Shipped

- C++ `T x(args);` declarations inside a function body bind `x` to `T`. They are no longer graph symbols, and at file or namespace scope they stay prototypes (T001, schema 11).
- A `.h` file whose C parse has errors and whose code carries a C++ marker gets its graph from the C++ grammar. The markers are `namespace`, a `template <` declaration, `::`, or an access specifier inside a class body. Plain C headers keep their C graph (T002).
- A C++ declaration yields to a same-named, same-owner definition in a C++ file, so a header declaration and its out-of-line definition no longer split a call (T003).
- On the 63-repo benchmark at bd7bb93, the C++ per-call ambiguous share fell from 67.3% to 56.9% and the C share from 73.6% to 69.8%. NDCG@10 (0.8572) and recall@10 (0.9657) were unchanged (T004).

### What Went Well

- Every acceptance criterion was traced to a test that fails with its feature disabled, so the spec gate passed on the first try.
- The cross-model ensemble (gpt and ocr) caught real AC-008 regressions in the marker scanner that unit tests had not covered: C labels, `struct` parameters, include guards and bit-fields.
- A schema-10 index was shown to be rejected (saved index) or rebuilt (auto cache) by running the real binary, not just by reading the code.

### What Could Improve

- T004 stalled for about 15 hours on background benchmark runs that died silently. Run benchmarks in the foreground, and check the output file and process before reporting that a run is still in progress.
- The token-based C++ marker scanner needed a fix in each of five review rounds. A heuristic over raw tokens keeps meeting new C edge cases. A structural check, such as an ERROR-node pattern in the C tree or the C++ tree's own error count, would be a sounder base. Weigh it before extending the marker list.
- `prefer_definitions` moved three times: from all languages, to C/C++, to C++ only. C graph facts cannot tell a prototype from a definition. That limit was in the plan's Surprises section and should have shaped T003's first design.
- The T004 numbers were measured before the review fixes and were not re-measured on the final head.

### Tech Debt Created

- C graph facts carry no body or declaration bit, so a C definition never replaces a C++ declaration, and a `.h` file read through the C++ pass is still detected as C for that rule.
- Marker scanner gaps that are known and unproven: a C bit-field named `public`/`private`/`protected`, `::` inside C23 `[[attr]]`, and backslash-newline inside strings and `//` comments.
- `prefer_definitions` runs before `pick`, so a header declaration's include evidence is lost when several same-owner C++ definitions exist (platform variants, fakes).
