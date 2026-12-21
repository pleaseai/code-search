# Plan: Swift calls are credited to the wrong method

> Track: swift-method-spans-20261221
> Spec: [spec.md](./spec.md)

## Overview

- **Source**: /please:plan
- **Track**: swift-method-spans-20261221
- **Issue**: #293
- **Created**: 2026-12-21
- **Approach**: narrow a Swift member's span from the enclosing type to the member's own declaration, where csp picks each definition's span node
- **Testing**: tdd
- **Plan Depth**: lightweight
- **Planned At**: 658ad33

## Context

### Problem

The bundled Swift tags query captures the whole `class_declaration` (`protocol_declaration` for protocols) as the `@definition.method` node of every member, and that match reaches `extract_symbols()` before the member's own `function_declaration` match. So every member spans its whole type (investigation.md §1–2). Once the members shrink, a call in a computed property falls to the enclosing type, or to no caller in an extension or at top level, which is FR-3 with no new symbol.

### STOP Conditions

- The narrowed span changes the chunk `Definition`s (name, kind or line) of any language, including Swift. Only graph spans may move.

## Architecture Decision

Narrow the span in `extract_symbols()` (`crates/csp/src/chunking/core.rs`), where `span_node` is already chosen and C/C++ declarators are already widened to their `function_definition` (`c_function_definition`, #294). When a `method` definition node is a Swift `class_declaration` or `protocol_declaration`, the span node becomes the ancestor of the name node whose parent is the type's `class_body` or `protocol_body`. Gating on those node kinds keeps every other grammar unchanged, and the kind stays `method`.

Rejected: a csp-owned Swift tags file (it forks the upstream query, and a supplement cannot help because the class-wide match still arrives first), and keeping the narrowest match per name for every language (it changes which kind wins in other grammars, such as Rust's `method` over `function`).

## Tasks

- [ ] T001 Credit each Swift call to the member whose body holds it (file: crates/csp/src/chunking/core.rs) [FR-1, FR-2, FR-3, AC-001, AC-002, AC-003, AC-004, AC-005, AC-006, AC-007, AC-010, AC-011]
  Validation: on real Swift grammar fixtures, each call's caller is the enclosing member for a class method calling `self.b()`, a struct sibling call (edge kept, not dropped as recursion), `init`/`deinit`/`subscript` bodies, an extension with two methods, a nested type's method and an enum method calling a sibling. A call in a class's computed property names the class. A call in an extension's computed property or a top-level computed variable has no caller. A protocol requirement spans only its own declaration. Swift chunk `Definition`s are unchanged, and the `[DEBUG-7c3e]` probe is gone (`grep -rF '[DEBUG-7c3e]' crates` finds nothing).
  Method: `cargo test -p code-search-please --lib -- --ignored swift` (toolchain 1.94.1), then the full gate: `cargo fmt --all --check && cargo clippy --all-targets --all-features -- -D warnings && cargo test --workspace`
- [ ] T002 Rebuild indexes that hold the old Swift spans (file: crates/csp/src/indexing/index.rs) [FR-4, AC-008]
  Validation: `INDEX_SCHEMA_VERSION` is 13, with a v13 line in its doc comment naming #293, and an index saved at v12 loads as stale and is rebuilt.
  Method: the existing schema-version load tests in `cargo test --workspace`
- [ ] T003 Prove the fix on the bench corpus (file: benchmarks/src/run.rs) (depends on T001) [AC-009, AC-012]
  Validation: run `csp-bench run --per-query` on 658ad33 and on the head, back to back. The four #293 calls (Alamofire `Request.swift:622`, SnapKit `ConstraintMaker.swift:201`, Vapor `RoutesBuilder+WebSocket.swift:14` and `Service.swift:68`) get their enclosing member, type or no caller, per FR-2 and FR-3. Swift unresolved calls are no higher than on 658ad33. The per-query file is byte-identical (no graph signal reaches ranking, ADR-0010). The numbers are recorded in this plan's Progress.
  Method: `csp-bench run --per-query` plus `csp-bench compare --fail-on-regression`, with a scratch per-call caller dump for the four calls that is reverted before commit
  STOP: Swift unresolved calls rise, or any other language's edge or unresolved counts move.

## Key Files

- `crates/csp/src/chunking/core.rs` - `extract_symbols()`, the `span_node` choice next to `c_function_definition()`
- `crates/csp/src/chunking/graph/tests.rs` - the real-grammar caller tests (`c_and_cpp_body_calls_belong_to_their_function` is the pattern); the `[DEBUG-7c3e]` probe at the end of the file
- `crates/csp/src/indexing/index.rs` - `INDEX_SCHEMA_VERSION`

## Verification

- [ ] T001–T003 pass their `Method:` checks; the bench numbers are in Progress.

## Progress

## Decision Log

- 2026-12-21: a call in a computed property goes to the enclosing type, or to no caller in an extension or at top level, instead of becoming a new property symbol. Properties are not graph symbols in any language (`DEFINITION_KINDS`), so this keeps Swift consistent with the others.

## Surprises & Discoveries
