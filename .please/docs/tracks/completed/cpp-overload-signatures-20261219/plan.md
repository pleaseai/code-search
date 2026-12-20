# Plan: C++ calls link to the wrong overload when only another overload is defined

> Track: cpp-overload-signatures-20261219
> Spec: [spec.md](./spec.md)

## Overview

- **Source**: /please:plan
- **Track**: cpp-overload-signatures-20261219
- **Issue**: #301
- **Created**: 2026-12-19
- **Approach**: Store a normalized parameter signature on each C++ function symbol, and let a declaration yield only to a same-owner definition with an equal signature, plus a narrow fallback for a class member with one out-of-line definition.
- **Plan Depth**: standard
- **Planned At**: b174530

## Context

### Problem

See spec.md Root Cause. The fix records parameter data at chunking time and compares it in `prefer_definitions` at resolve time.

### Non-Goals

Considered and not built:
- A `friend` special case: a lone `friend void g(int);` plus a sole out-of-line `X::g(char)` would take the member fallback. Rare; T004 pins today's friend behavior. Revisit on a real report.
- `Default` on `GraphSymbol`: only 8 literals need the field, and it would allow a nameless symbol. Revisit if a later field touches many more.
- Guarding the fallback's counts against narrowing hiding a sibling overload: no current narrowing step splits one class's members. Revisit if one filters by something other than owner or file.

### STOP Conditions

- The tree-sitter-cpp grammar lacks the node kinds the design assumes (`parameter_list`, `parameter_declaration`, `optional_parameter_declaration`, `variadic_parameter_declaration`, `type_qualifier` and `ref_qualifier` on `function_declarator`). They were not checked against the runtime-downloaded grammar. Stop and report the real kinds.

## Architecture Decision

**Where the signature comes from.** A new `chunking/cpp_signature.rs` computes it from the `function_declarator` (reached through the `declarator` field when `def_node` is a whole `function_definition`). `chunking/core.rs` calls it beside `span.declaration` (~360) for C++ declarations and definitions alike. It applies the spec's FR-2 and FR-4 rules on tree-sitter tokens. A parameter list with an `ERROR` node gives `None`, so a macro-mangled list keeps the owner-only rule instead of a wrong signature. Equality is the only contract, so tests compare two spellings, never a literal string.

**Where it is stored.** The signature goes on `SymbolSpan` and on `GraphSymbol`, as `#[serde(rename = "sig", default, skip_serializing_if = "Option::is_none")] signature: Option<String>`. A graph without C++ functions keeps its bytes. `INDEX_SCHEMA_VERSION` goes from 11 to 12, so an index built before this change is rebuilt instead of read as signature-less (FR-5).

**Match rule.** A declaration `c` is dropped from the candidates when either of these holds:
- **(a) Signature match.** Some C++ definition `d` has `owner_of(d) == owner_of(c)`, and either side's signature is `None` or both are equal. A `None` signature keeps the #297 rule unchanged.
- **(b) Member fallback.** All of these hold:
  - `c` has a signature.
  - `c`'s parent symbol is a `class`, `struct` or `union`. A `namespace` (the csp supplement's `@definition.namespace`) or no parent is not enough.
  - Among the candidates with `c`'s owner there is exactly one declaration and one C++ definition.
  - That definition has `GraphSymbol.owner` set.

`scope_owner` (`chunking/graph.rs:284`) sets `owner` for C++ only when the name sits in a `qualified_identifier`, so an in-class definition (AC-011) never qualifies.

Rejected alternatives:
- **Arity only.** It fixes neither repro.
- **Re-reading the source at resolve time.** The resolver only has `FileGraph` facts.
- **The fallback for every owner.** Free functions share owner `None`, which re-creates the bug.
- **Typedef and namespace resolution.** This is out of scope (spec).

## Tasks

- [x] T001 Store a normalized parameter signature on C++ function symbols (file: crates/csp/src/chunking/cpp_signature.rs) [FR-2, FR-4]
  Validation: parsed C++ gives equal signatures when only parameter names, default values, spacing or comments differ, for `(void)` vs `()`, and for `Args&&... args` vs `Args&&...`. It gives different signatures for `int` vs `const char*`, `size_t` vs `std::size_t`, `f(int)` vs `f(int) const` vs `f(int) &`, and `f(int)` vs `f(int, ...)`. A parameter list with an `ERROR` node gives no signature. A `GraphSymbol` serializes `sig` only when it is set and round-trips equal.
  Method: `cargo test -p code-search-please --lib cpp_signature -- --ignored` (grammar-backed) plus a serde round-trip unit test next to `the_declaration_mark_is_stored_only_when_set`
  STOP: the grammar's node kinds differ from the design (see Context → STOP Conditions)
- [x] T002 Bump the index schema to 12 so pre-change indexes are rebuilt (file: crates/csp/src/indexing/index.rs) [FR-5, AC-009]
  Validation: an index whose manifest says schema 11 is rebuilt on load, not read; the constant's doc comment gains a v12 line naming the signature field; the tests that hard-code the version agree with 12.
  Method: `cargo test -p code-search-please --lib indexing`
- [x] T003 [TDD] Match a C++ declaration to a definition by owner and signature, with the class-member fallback (file: crates/csp/src/graph/resolve/narrow.rs) (depends on T001) [FR-1, FR-2, FR-3, FR-4, AC-001, AC-002, AC-003, AC-004, AC-005, AC-006, AC-007, AC-008, AC-010, AC-011]
  Validation: resolver tests built from hand-made facts pass for AC-001 through AC-008, AC-010 and AC-011. With a `None` signature on either side, the #297 owner-only result is unchanged. The fallback stays off when the class has two declarations of the name, or when the parent is a namespace. A nested `ns::A::f` owner resolves without panicking.
  Method: `cargo test -p code-search-please --lib declaration_tests`
- [x] T004 Prove the fix end to end on parsed C++, including a friend declaration (file: crates/csp/src/chunking/graph/tests/headers.rs) (depends on T003) [AC-001, AC-002, AC-003]
  Validation: an `#[ignore]` grammar test indexes the investigation's fixtures and checks three callees. `run` reaches the util.hpp `helper(int)` declaration, `go` keeps a.hpp line 3, and `keep` links only to s.cc line 1 at confidence 1.0. A `friend void g(int);` with a matching free `g(int)` definition is a declaration with a signature, and the call keeps today's target.
  Method: `cargo test -p code-search-please --lib chunking -- --ignored` plus `/tmp/loop-301/run.sh target/rust-1.94.1/debug/csp` exits 0

## Key Files

- `crates/csp/src/chunking/cpp_signature.rs`
- `crates/csp/src/chunking/core.rs`
- `crates/csp/src/chunking/graph.rs`
- `crates/csp/src/graph/mod.rs`
- `crates/csp/src/graph/resolve/narrow.rs`
- `crates/csp/src/graph/resolve/declaration_tests.rs`
- `crates/csp/src/indexing/index.rs`
- `crates/csp/src/chunking/graph/tests/headers.rs`

Also add `signature: None` to the `GraphSymbol` literals in `chunking/graph/tests.rs`, `graph/query/graph_query_tests.rs`, `graph/resolve/{narrow_tests,tests}.rs`, `indexing/index/tests.rs`, `mcp/graph_tools/graph_tools_tests.rs` and `mcp/tools/tests.rs`. The compiler confirms the list.

## Verification

- [ ] Gate passes on the 1.94.1 toolchain with `CARGO_TARGET_DIR=target/rust-1.94.1`: `cargo fmt --all && cargo clippy --all-targets --all-features -- -D warnings && cargo test --workspace`, `cargo test -p code-search-please --lib chunking -- --ignored`, `bun run lint`.
- [ ] `/tmp/loop-301/run.sh <csp>` prints PASS.
- [ ] `/verify` passes before the Rust commit.

## Review Focus

- A comment inside a parameter list (`f(int /*n*/)`) must give the same signature as without it (T001).
- A parameter pack, named or not (`Args&&... args`), must keep its `...` and drop only the name (T001).
- An unnamed array or function-pointer parameter (`int[]`, `int (*)(int)`) must equal its named spelling (T001).
- A parameter list a macro broke into an `ERROR` node must give no signature, so the call keeps the owner-only rule (T001).
- A declaration inside `namespace ns { }` with one `ns::f` definition of another overload must keep its link (T003).

## Progress

- [x] (2026-12-19 12:00 KST) T001 Store a normalized parameter signature on C++ function symbols
  Evidence: `cargo test -p code-search-please --lib cpp_signature -- --ignored` → 8 passed; chunking `--ignored` → 50 passed; workspace tests green
- [x] (2026-12-19 13:30 KST) T003 Match a C++ declaration to a definition by owner and signature, with the class-member fallback
  Evidence: `cargo test -p code-search-please --lib declaration_tests` → 25 passed (8 of the 13 new tests failed first, then passed after the change)
- [x] (2026-12-19 14:30 KST) T004 Prove the fix end to end on parsed C++, including a friend declaration
  Evidence: `cargo test -p code-search-please --lib chunking -- --ignored` → all passed (incl. 2 new overloads tests); `/tmp/loop-301/run.sh target/rust-1.94.1/debug/csp` → PASS, exit 0 (fixture header is a.hpp)
- [x] (2026-12-19 13:00 KST) T002 Bump the index schema to 12 so pre-change indexes are rebuilt
  Evidence: `cargo test -p code-search-please --lib indexing` → 298 passed; new `a_cache_one_schema_behind_is_rebuilt` covers INDEX_SCHEMA_VERSION - 1
- [x] (2026-12-20 18:55 KST) Review-stage commits (SHA: `d58f773`, `fd2fec1`, `8b59389`)

## Decision Log

- Decision: the T004 fixture uses `a.hpp` instead of `a.h`.
  Rationale: a `.h` file whose class has only declarations parses cleanly as C, and #300 keeps such a file on the C pass, so it has no owner, declaration mark or signature. That case was failing before this track and is not part of #301.
  Date/Author: 2026-12-19 / implement-executor
- Decision: stop the review-fix loop after round 3 and document the remaining parameter spellings instead of normalizing them one by one.
  Rationale: rounds 1-3 each found more equivalent spellings: top-level `const` (fixed), pointer cv and array/function decay (fixed), then decay under a pointer, `const` on a function-pointer parameter, pointer-to-member names, `(void)` in callback types, renamed template parameters, cv order and `unsigned` vs `unsigned int` (not fixed). A missed spelling leaves the declaration as a co-target next to its definition, the pre-#297 behavior, not a wrong link. A spelling-blind pairing rule for free functions would bring back AC-001's bug. The remaining spellings, GNU `__attribute__` on a parameter and the quadratic `prefer_definitions` cost go to a follow-up.
  Date/Author: 2026-12-19 / user (review Step 3)

## Surprises & Discoveries

- Observation: the investigation's `go` repro used `a.h`, so its failure came from the header heuristic (`wants_cpp_graph` needs a C parse error), not from `prefer_definitions`. The `helper` and `same` repros were real overload bugs.
  Evidence: the C grammar parses `class A { public: void f(int); };` with `has_error` false; `run.sh` with `a.hpp` prints PASS.

## Outcomes & Retrospective

### What Was Shipped

- C++ function symbols carry a normalized parameter signature (`sig` in `graph.json`). Names, defaults, comments, spacing, top-level cv on a by-value parameter, array/function adjustment next to the name and `(void)` are ignored.
- `prefer_definitions` drops a declaration only for a same-owner definition with an equal signature, or when either signature is unknown. A class member with exactly one declaration and one out-of-line definition still pairs.
- `INDEX_SCHEMA_VERSION` 11 → 12. Cached indexes rebuild. A saved `--index` directory fails with `Index schema version mismatch: expected 12, got 11` until it is rebuilt (proven with the real binary).
- The docs page states which spellings still differ.

### What Went Well

- Writing the 13 resolver tests first caught 8 failures before the change, and the end-to-end repro (`/tmp/loop-301/run.sh`) stayed the acceptance check throughout.
- The review loop found two real normalization gaps (top-level cv, pointer cv and array/function adjustment) and one false docs claim, all fixed before the PR left draft.

### What Could Improve

- Each review round found more equivalent spellings. Normalizing one spelling at a time never converges. The follow-up (#303) should choose between a canonical type printer and accepting co-targets, not add more special cases.
- The spec's reproduction step 3 used `a.h`. That case hits the `.h` header heuristic, not this bug. Checking a repro against the header rule before writing the spec would have kept the C-pass case out of scope from the start.

### Tech Debt Created

- Remaining equivalent spellings (`char const*` vs `const char*`, renamed template parameters, `unsigned` vs `unsigned int`, decay under a pointer, cv on a function-pointer parameter, pointer-to-member names, `(void)` in callback types), GNU `__attribute__` on a parameter, multi-dimension arrays: #303.
- `prefer_definitions` is quadratic in the number of same-name symbols: #303.
- A `.h` header whose class has only declarations stays on the C pass, so it has no owner, declaration mark or signature: #303.

