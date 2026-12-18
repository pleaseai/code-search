# Plan: Receiver narrowing for C++ out-of-line methods and Kotlin

> Track: more-receivers-20261218
> Spec: [spec.md](./spec.md)

## Overview

- **Source**: /please:plan
- **Track**: more-receivers-20261218
- **Issue**: #294
- **Created**: 2026-12-18
- **Approach**: widen C/C++ function symbol spans to the whole definition so body calls get their function as caller, read `this->x` as `this.x`, and give Kotlin the qualifier, owner and binding facts the step 3 resolver already uses; one schema bump (9 → 10), one PR.
- **Plan Depth**: standard
- **Planned At**: 26d2334

## Context

### Problem

`extract_symbols` (`chunking/core.rs:311-366`) takes a symbol's byte range from its `@definition.*` node. The C and C++ tags queries mark the `function_declarator` as that node, so a C/C++ function spans only its signature, and `innermost(spans, call_start)` (`chunking/graph.rs:436`) gives a body call the enclosing class or no caller. An out-of-line `void A::f()` already gets `owner: A` from `scope_owner`, but no body call reaches it. `plain_qualifier` rejects `this->x`.

Kotlin methods already sit inside their class span, and calls in a Kotlin function already have that function as caller. What Kotlin lacks is facts: `csp-graph-kotlin.scm` captures only imports, so its calls carry no qualifier, and it has no bindings.

Span ranges feed only the graph (`Definition` carries no range), so chunks and search are untouched. `graph.json` stores the lines, so `INDEX_SCHEMA_VERSION` goes 9 → 10.

### Non-Goals

Considered and not built:
- Cross-file field lookup for `this->x.f()` when class `A` is declared in a header: lookups stay in the caller's file by design (ADR-0013). Evidence to revisit: the measurement shows most C++ out-of-line files miss their class.
- Kotlin extension functions (`fun Repo.save()`) owned by their receiver type, and `this` inside them naming that type. Evidence to revisit: Kotlin ambiguity stays high after T004 and the residue is mostly extension calls.

### STOP Conditions

- NDCG@10, recall@10 or any per-query result differs from the run on `26d2334`.
- A language's ambiguous share rises, or its unresolved calls rise for a reason other than a call now attributed to its own recursive caller.
- Index time exceeds 1.3× the `26d2334` run, or `graph.json` grows over 10% (31.51 MiB after #292).

## Architecture Decision

**C/C++ attribution (FR-1).** Widen in code, next to `scope_owner` in `extract_symbols`: when a function or method's definition node is a `function_declarator`, climb through `pointer_declarator`, `reference_declarator`, `parenthesized_declarator` and `attributed_declarator`, and use the parent `function_definition` when its `declarator` field is that chain. `line` stays the name's line. A prototype (no `function_definition`) and a declarator inside a parameter list keep today's span. Rejected: a supplement pattern in `csp-cpp.scm`, which misses C (no C supplement) and depends on the first-match dedup order.

Body calls, parameters and locals then land in the function, so the C++ `@binding.scope` parameter patterns become redundant (keep them, fix their comment). Inline methods keep the class as parent, so implicit-`this` field lookups still reach the class. Class-level edges split into per-method edges, and self-recursive calls lose their bogus file- or class-level edge under the recursion rule (`graph/resolve.rs:250-264`).

**`this->` (FR-2, FR-3).** `this` already resolves through `receiver_owner` once the caller is `A::f` (`Owner::Named("A")`). `plain_qualifier` rewrites a leading literal `this->` to `this.`, so `this->x` becomes the two-segment `this.x` that `receiver_names` and `receiver_types` already read. Only the prefix: `p->x.f()` stays unqualified, so `x` is never read as an owner name. PHP has no graph supplement and its `$this->` starts with `$`, so no language gate is needed.

**Kotlin (FR-4 to FR-7).** Positional patterns, since the grammar has no field names:
- Qualifier: `(call_expression (navigation_expression (_) @qualifier (navigation_suffix (simple_identifier) @name))) @reference.call`. The bundled patterns match first, so `qualified_only` stays false and an unnarrowed call falls back as in Java.
- Owner: a function in a named `companion_object` gets the enclosing class as `owner` (a `scope_owner` rule); an unnamed companion has no symbol, so its parent is already the class.
- Bindings, following `csp-graph-java.scm`: a typed `property_declaration` local, `val x = A(..)` restricted to a capitalized callee with `#match?` (as Rust), parameters under `function_declaration` only (a `secondary_constructor` has no symbol, so its parameters would land in the class), `class_parameter` with `binding_pattern_kind` and class-body properties as `@binding.field`, top-level properties as `@binding.name`, untyped lambda parameters as a typeless name.
- `IMPLICIT_THIS` gains `kotlin`; `WITHOUT_QUALIFIERS` loses it.

One PR with one schema bump: the two halves touch the same extraction and test files, and two bumps would rebuild every cache twice.

## Tasks

- [x] T001 Attribute C and C++ body calls to their function by widening function spans, at schema 10 (file: crates/csp/src/chunking/core.rs) [FR-1, FR-8, AC-001, AC-002, AC-011, AC-012, AC-013]
  Validation: AC-001, AC-002, AC-012 and AC-013 hold; `def` reports a C++ function's whole body as its line range while `line` is unchanged; a prototype and a function-pointer parameter keep their declarator span; an index saved at schema 9 is rebuilt (AC-011).
  Method: `cargo test -p code-search-please chunking::graph` and `cache_orchestrator`, plus `cargo test -p code-search-please --lib chunking::graph -- --ignored`
  STOP: any chunk boundary or search output changes.
- [x] T002 Narrow `this` and `this->x` inside C++ out-of-line methods (file: crates/csp/src/chunking/graph.rs) (depends on T001) [FR-2, FR-3, AC-003, AC-004, AC-005]
  Validation: AC-003 and AC-004 hold end to end; `this->x.f()` records qualifier `this.x`; `p->x.f()` and a PHP `$this->x->f()` text give no qualifier (AC-005).
  Method: `cargo test -p code-search-please chunking::graph` and `graph::resolve`, plus the `--ignored` end-to-end receivers test
- [x] T003 Capture Kotlin call qualifiers and companion owners (file: crates/csp/src/chunking/queries/csp-graph-kotlin.scm) [FR-4, FR-5]
  Validation: `x.f()`, `this.x.f()`, `A.f()` and `pkg.A.f()` carry their qualifiers; `q!!.f()` and `super.f()` carry none; each name node still yields one call; a function in a named companion object is owned by the enclosing class; `kotlin` leaves `WITHOUT_QUALIFIERS`.
  Method: `cargo test -p code-search-please chunking::graph`, plus the `--ignored` qualifiers table test
- [x] T004 Bind Kotlin receivers and read Kotlin fields through implicit `this` (file: crates/csp/src/graph/resolve/narrow.rs) (depends on T003) [FR-6, FR-7, AC-006, AC-007, AC-008, AC-009, AC-010]
  Validation: AC-006 to AC-010 hold end to end; a lambda parameter binds with no type; a secondary-constructor parameter does not become a class field; `S.kt` reads a field through a bare name in the resolver's implicit-`this` test.
  Method: `cargo test -p code-search-please graph::resolve`, plus `cargo test -p code-search-please --lib chunking::graph -- --ignored` with multi-line Kotlin sources
- [x] T005 Measure against `26d2334` and update ADR-0013 and the docs (file: docs/src/content/docs/how-it-works.mdx) (depends on T002, T004) [NFR-1, NFR-2, SC-1, SC-2]
  Validation: compare reports every query as same with identical NDCG@10 and recall@10; the per-language call-graph table records C++, Kotlin and every other language against its `26d2334` value (target: C++ below 94.2% and no language above its old value; the measured C++ 95.5% is the exception the user accepted with follow-up #297, see Decision Log); `graph.json` within 10%; ADR-0013 §5 and its consequences, `how-it-works.mdx` and the stale comments (`csp-graph-cpp.scm`, `scope_owner`) describe the new behavior.
  Method: `cargo run --release -p csp-bench -- run --per-query <run>.queries.json --output <run>.json` on `26d2334` and on the head, then `compare <base>.json <head>.json --fail-on-regression --base-queries <base>.queries.json --candidate-queries <head>.queries.json`; docs: `bun run typecheck && bun run build && bun run check` in `docs/`

## Key Files

- `crates/csp/src/chunking/core.rs` (`extract_symbols`)
- `crates/csp/src/chunking/graph.rs` (`plain_qualifier`, `scope_owner`), `crates/csp/src/chunking/graph/bindings.rs`
- `crates/csp/src/chunking/queries/csp-graph-kotlin.scm`, `crates/csp/src/chunking/queries/csp-graph-cpp.scm`
- `crates/csp/src/graph/resolve/narrow.rs` (`IMPLICIT_THIS`)
- `crates/csp/src/chunking/graph/tests/receivers.rs`, `crates/csp/src/chunking/graph/tests/qualifiers.rs`, `crates/csp/src/graph/resolve/receiver_tests.rs`
- `crates/csp/src/indexing/index.rs` (`INDEX_SCHEMA_VERSION`), `crates/csp/src/indexing/cache_orchestrator/tests.rs`
- `.please/docs/decisions/0013-name-qualified-call-resolution.md`, `docs/src/content/docs/how-it-works.mdx`

## Verification

- [x] Before each Rust commit: `cargo fmt --all && cargo clippy --all-targets --all-features -- -D warnings && cargo test --workspace` (toolchain 1.94.1).
- [x] `cargo test -p code-search-please --lib chunking::graph -- --ignored` passes (real C, C++ and Kotlin grammars).
- [x] The PR body shows the per-language call-graph table beside the `26d2334` run, with NDCG@10, recall@10 and `graph.json` size.
- [x] `docs/` changes pass the docs gate; README EN and KO stay in sync if either changes.

## Review Focus

- A `function_declarator` inside a parameter list (`void f(int cb(int))`) and a prototype keep their declarator span (T001).
- `p->x.f()` gives no qualifier, so `x` is never read as a type name (T002).
- Kotlin receivers that are not plain paths (`q!!.f()`, `a().f()`, `this@Outer.f()`) give no qualifier (T003).
- Secondary-constructor parameters stay out of the class's fields (T004).

## Progress

- [x] (2026-12-18 11:54 KST) T001 Attribute C and C++ body calls to their function (5dddfb1)
  Evidence: `cargo test --workspace` → lib 649 passed, 0 failed; `cargo test -p code-search-please --lib cache_orchestrator` → 25 passed incl. `load_or_build_rebuilds_a_schema_9_cache`; `cargo test -p code-search-please --lib chunking::graph -- --ignored` → 8 passed incl. `c_and_cpp_body_calls_belong_to_their_function` (AC-001, AC-002, AC-012, AC-013) and `a_cpp_function_span_covers_its_body_but_a_prototype_keeps_its_declarator`.
  Note: schema literals in `index/tests.rs:293` and `index/tests/retriever.rs:32` also moved 9 → 10; the `graph.rs` comments at 84 and 238-240 describe owners, not spans, so they stay.
- [x] (2026-12-18 12:20 KST) T002 Narrow `this` and `this->x` inside C++ out-of-line methods (3290181)
  Evidence: `cargo test --workspace` → lib 649 passed, 0 failed; `cargo test -p code-search-please --lib chunking::graph` → 15 passed; `graph::resolve` → 59 passed; `chunking::graph -- --ignored` → 9 passed incl. `cpp_this_calls_in_out_of_line_methods_narrow_to_their_type` (AC-003, AC-004; fails with 2 candidates when the `this->` rewrite is removed). `only_plain_paths_are_qualifiers` covers `this->x` → `this.x`, `p->x` and `$this->x` → none (AC-005).
  Note: PHP has no graph supplement (`csp-graph-php.scm` does not exist), so the real PHP grammar records no calls and AC-005 is proven at the qualifier level only.
- [x] (2026-12-18 12:50 KST) T003 Capture Kotlin call qualifiers and companion owners (bc06a7b)
  Evidence: `cargo test --workspace` → lib 649 passed, 0 failed; `cargo test -p code-search-please --lib chunking::graph -- --ignored` → 11 passed incl. `kotlin_calls_carry_qualifiers_and_companion_owners` (`x`, `this.x`, `A`, `pkg.A` qualified; `q!!`, `super`, `a()`, `this@Service` none; one call per name node; named-companion function owned by its class); `kotlin` removed from `WITHOUT_QUALIFIERS`.
- [x] (2026-12-18 13:10 KST) T004 Bind Kotlin receivers and read Kotlin fields through implicit `this` (aff7ad6)
  Evidence: `cargo test --workspace` → lib 649 passed, 0 failed; `graph::resolve` → 59 passed (incl. `S.kt` case); `chunking::graph -- --ignored` → 12 passed incl. `kotlin_receivers_narrow_to_their_declared_type` (AC-006, AC-007, AC-008, AC-010, parameter, class-body property, lambda parameter, secondary-constructor parameter) and `a_kotlin_this_call_narrows_to_its_class` (AC-009). The AC-006 case fails (2 candidates, 0.5) with the supplement reverted.
- [x] (2026-12-18 13:35 KST) T005 Measure against `26d2334` and update ADR-0013 and the docs
  Evidence: `csp-bench run --per-query` on `26d2334` and on the head (aff7ad6), run back to back → per-query files byte-identical (1251 same); NDCG@10 0.8572, recall@10 0.9657 on both. Index time 19.7 s → 19.6 s; graph.json 31.51 → 33.16 MiB (+5.2%). Ambiguous edge share: kotlin 79.0% → 76.3%, c 89.2% → 88.7%, cpp 94.2% → 95.5% (STOP condition, see Decision Log); every other language unchanged. Edges: c 50,439 → 85,879, cpp 66,633 → 228,301, kotlin 15,366 → 14,354. Per-call classes (scratch dump, reverted): cpp sure 20,286 → 20,149, ambiguous 41,438 → 41,450, unresolved 23,453 → 23,578, per-call ambiguous share 67.1% → 67.3%; c per-call share 73.6% both; kotlin sure 3,619 → 3,803, ambiguous 3,006 → 2,841, unresolved 3,957 → 3,938. Unresolved rises are recursion now attributed to its own caller (c 134 of 134, cpp 129 of 130; the other is `max` in `str_format/bind.cc`). ADR-0013 gains §6 and the scoping consequence; `how-it-works.mdx` describes C++ `this->`, function-scoped C/C++ locals, Kotlin receivers and the remaining gaps; docs typecheck, build and check pass.
- [x] (2026-12-18 17:03 KST) Review-stage commits (SHA: `ec6586e`, `7cb5937`, `15d989e`, `e60ec9c`, `7b7bebf`, `c18c20e`)

## Decision Log

- 2026-12-18: Phase 3 designed inline from one exploration pass; the seams were unambiguous.
- 2026-12-18: Scope is C++ out-of-line methods and Kotlin (user decision); C/C++ caller attribution is fixed rather than worked around for narrowing (user decision).
- 2026-12-18: One PR and one schema bump (9 → 10) for both halves.
- 2026-12-18: T001 may update the C++ case of `bindings_for_constructor_locals_parameters_and_fields` from class scope `S` to the function: the old expectation encoded the declarator-only span (user decision).
- 2026-12-18 (T005): STOP fired for C++ (ambiguous edge share 94.2% → 95.5%, SC-1 not met as worded). User accepted with follow-up #297: the edge share rises mostly because per-function callers split file- and class-level edges, the per-call share moves 67.1% → 67.3%, and the 134 C++ calls that went sure → ambiguous were sure only through a binding borrowed from another function. The gaps they expose (`T x(args);` binds nothing; `.h` is read as C, so header classes give no owner) go to #297.

## Surprises & Discoveries

- `T x(args);` in a C++ function body (e.g. `absl::ScopedMockLog test_sink(arg);`) parses as a function prototype, so it is a symbol and binds nothing.
- `.h` maps to C (`indexing/files.rs:205`, as upstream), so a C++ class declared in a header gives its methods no owner and a receiver of that type falls back.
- `void ns::A::h() {}` gives no symbol at all (only the in-class prototype is one), so its body calls have no caller; the old docs said "no owner".
- An in-class prototype plus an out-of-line definition in the same file gives two owned candidates, so `this->g()` there links both at 0.5 (T002).

## Outcomes & Retrospective

### What Was Shipped

- C and C++ function and method symbols span their whole definition, so a body call names its function as the caller and its parameters and locals scope to it. A function that returns a function pointer spans its body too, while prototypes and function-pointer parameters keep the declarator span.
- A leading C++ `this->` reads as `this.`, so `this->g()` and `this->repo.save()` narrow in out-of-line methods.
- Kotlin gets call qualifiers for plain-path receivers, companion owners and receiver bindings (typed locals, capitalized constructor calls, parameters, constructor and class-body properties, top-level properties, lambda parameters), and joins the implicit-`this` languages. `vararg` parameters and constructor properties stay untyped. Inside a named companion, `this.x` and `this.g()` resolve against the companion.
- Index schema 9 → 10. Search results are byte-identical, and `graph.json` grows 5.2%. The ambiguous edge share falls for Kotlin (79.0% → 76.3%) and C (89.2% → 88.7%) and rises for C++ (94.2% → 95.5%, accepted with follow-up #297).

### What Went Well

- The T005 STOP rule caught the C++ edge-share rise before it shipped unexplained. A per-call breakdown showed the rise is mostly the edge split from per-function callers (per-call share 67.1% → 67.3%), which made the accept-or-rework decision quick and evidence-based.
- Each review round's validators probed with the real binary (`csp neighbors` on scratch `.kt` files). That turned speculative findings into confirmed or refuted ones and kept fixes small and test-backed.

### What Could Improve

- Adding Kotlin to the implicit-`this` languages exposed scope edge cases: anonymous objects, nested non-`inner` classes, lambdas with a receiver, and `init`/accessor locals. Review found them one per round over six rounds. A short up-front list of the language's scope-introducing constructs, checked against `field_scope`/`innermost`, would have surfaced them at plan time.
- The first companion fix (`receiver_owner`) regressed `this.g()`. Splitting "whose methods `this` names" from "whose fields `this` reads" (`receiver_owner` vs `receiver_scope`) was the right model from the start.

### Tech Debt Created

- Issue #297: C++ `T x(args);` locals bind nothing, and C++ classes in `.h` files get no owner.
- Issue #299: Kotlin scope edge cases (anonymous-object properties, nested non-`inner` classes, lambdas with a receiver and member extensions, `init`/secondary-constructor/accessor locals, `vararg` detection by text, enum companions) and C functions returning a pointer to an array.
