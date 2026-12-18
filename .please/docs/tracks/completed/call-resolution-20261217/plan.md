# Plan: Call resolution beyond bare names

> Track: call-resolution-20261217
> Spec: [spec.md](./spec.md)

## Overview

- **Source**: /please:plan
- **Track**: call-resolution-20261217
- **Issue**: #275
- **Created**: 2026-12-17
- **Approach**: keep every call line on an edge; then narrow bare-name candidates by stored qualifier and receiver facts before `pick()`, falling back to the full list.
- **Plan Depth**: standard
- **Planned At**: 3a80295

## Context

### Problem

`resolve()` matches `call.name` in `by_name`, `pick()` sets confidences, and the `best` map keeps one line per edge. The facts cannot support narrowing: `CallSite` holds only `name`, `line` and `caller`; Rust `Foo::bar()` is not captured; Rust `impl` methods and C++ out-of-line `A::f` have no parent type; import aliases are dropped.

Ranking never reads edges (`search.rs:342`). `chunker_fingerprint()` does not hash the graph queries, so a change to stored call facts needs an `INDEX_SCHEMA_VERSION` bump (now 7).

### Non-Goals

Considered and not built:
- A cap on `call_lines`, unless a `neighbors` response grows by several KB from it.
- A stored receiver-kind enum; only the resolver can tell a type from a module.

### STOP Conditions

- NDCG@10, recall@10 or any per-query result file differs from the pre-step run.
- A language's ambiguous share rises above its 0.1.17 baseline, or its `unresolved_calls` over the call forms captured at 0.1.17 rises for any reason other than a call narrowed to its own caller (recursion).
- Index time exceeds 1.3× the pre-step run, or `graph.json` grows over 10%.

## Architecture Decision

**Step 1.** `Edge` gains `lines` (sorted, deduplicated): every line of every call that produced the edge, at any confidence. `line` stays the first. `CallEntry.call_lines` is always serialized (AC-002). CLI and MCP get it through `render_graph`; the SDK and `index.d.ts` add it by hand. Rejected: max-confidence lines only. That can drop `call_line` from its own list.

**Step 2, schema 8.**
- `CallSite.qualifier` is the raw receiver or scope text, set only for a plain dotted or `::` path. It is capped at 128 chars by dropping whole leading segments, so the last segment Q is never cut; a single segment longer than the cap gives no qualifier.
- `GraphSymbol.owner` is the owning type where `parent` cannot give it: the Rust `impl` target and the C++ out-of-line scope.
- `FileGraph.aliases` maps alias to specifier.
- `extract_graph` keeps one call per name node, and the bundled tags patterns match first. So when a later match on an already-seen name node carries `@qualifier`, the qualifier is set on the existing site rather than dropped.

A new `graph/resolve/narrow.rs` filters the candidates by the qualifier's last segment Q:
1. If Q is a type, namespace or module the partition defines, keep the candidates owned by Q. The owner is `owner`, else the name of a parent whose kind is not `function` or `method`.
2. If Q is an alias, or the stem of an imported file, keep the candidates in those files.
3. If a rule leaves nothing, or no rule applies, keep the bare-name list. This covers AC-007 and AC-013. A call form first captured in step 2 (Rust `Foo::bar()`) that no rule narrows gets no edge, as at 0.1.17, so the fallback adds no 1/k fan-out from calls such as `HashMap::new()`.

One survivor gets 1.0 through `pick()`. Rust `A::new()` tries rule 1, then rule 2. Rejected: file or module matching only, which cannot separate two types in one file.

**Step 3, schema 9.** `FileGraph.bindings` holds `{name, ty, scope}`. They come from declared locals, parameters and fields, and from constructor assignments. `self`, `this`, `Self` and `cls` resolve to the caller's owner through the parent chain. A bare receiver is looked up in the caller's scope chain, then in the owner's fields; `this.x` and `self.x` look up fields only. The type found becomes Q for rule 1. Rejected: one bump for both steps (unused extraction in PR 2).

Step 2 adds ADR-0013, which amends ADR-0010 §2 (name-only resolution) and §3 (schema). Edges stay unpersisted and no ranking signal is added.

## Tasks

### Step 1: all call lines (PR 1)

- [x] T001 [TDD] Accumulate every call line on a resolved edge (file: crates/csp/src/graph/resolve.rs) [FR-1, AC-001]
  Validation: calls on lines 5, 9 and 12 to one callee yield one edge with lines [5, 9, 12] and line 5. (A lower-confidence call cannot reach the same edge; see the Decision Log.)
  Method: `cargo test -p code-search-please graph::resolve`
- [x] T002 Show `call_lines` in `neighbors` and `impact` through CLI and MCP (file: crates/csp/src/graph/query.rs) (depends on T001) [FR-2, AC-001, AC-002, AC-011]
  Validation: AC-001, AC-002 and AC-011 hold in CLI and MCP JSON. `call_line` equals `call_lines[0]`. The README (EN and KO), `mcp-server.mdx` and `how-it-works.mdx` samples show the field.
  Method: `cargo test --workspace`
- [x] T003 Expose `callLines` in the Node SDK (file: crates/csp-node/src/graph.rs) (depends on T002) [FR-2]
  Validation: SDK `neighbors` and `impact` return the same lines as the CLI. `index.d.ts`, the SDK README and `library.mdx` document the field.
  Method: `cargo test -p csp-node`, then `bun run build:debug` and `node --test "__test__/*.test.mjs"` in crates/csp-node
- [x] T004 Measure step 1 against a fresh 0.1.17 baseline (file: benchmarks/src/run.rs) [FR-8, NFR-2, AC-008, AC-010]
  Validation: the runs on `main` and after step 1 give identical NDCG@10, recall@10 and per-query files. The PR body carries the per-language ambiguous table (AC-008, AC-010).
  Method: `cargo run --release -p csp-bench -- run --per-query <run>.queries.json --output <run>.json` once with `<run>` as `<base>` and once as `<step>`, then `compare <base>.json <step>.json --fail-on-regression --base-queries <base>.queries.json --candidate-queries <step>.queries.json`, which must report every query as same (no up, no down)

### Step 2: qualifiers (PR 2)

- [x] T005 Add qualifier, owner and alias facts at schema 8, with ADR-0013 (file: crates/csp/src/graph/mod.rs) [NFR-1, AC-009]
  Validation: an index saved at schema 7 is rebuilt, not read (AC-009). ADR-0013 records the amendment.
  Method: `cargo test -p code-search-please cache_orchestrator`
- [x] T006 Capture qualifiers and owners for Java, C# and C++ in `csp-graph-java.scm`, `csp-graph-csharp.scm` and `csp-graph-cpp.scm` (file: crates/csp/src/chunking/queries/csp-graph-java.scm) (depends on T005) [FR-3, FR-7, AC-012]
  Validation: snippets give the right qualifier for `Foo.bar()`, `obj.bar()`, `ns::Foo::bar()` and `this.bar()` and owner `A` for a C++ `A::f`; `a().b()`, `super.f()` and `List<A>.of()` give none; each name node still yields one call.
  Method: `cargo test -p code-search-please chunking::graph`, plus the `--ignored` supplements table test
- [x] T007 Capture qualifiers, owners and aliases for TypeScript, Python and Rust in `csp-graph-typescript.scm`, `csp-graph-python.scm` and `csp-graph-rust.scm`, plus cheap qualifiers in the other `csp-graph-*.scm` supplements (file: crates/csp/src/chunking/queries/csp-graph-rust.scm) (depends on T005) [FR-3, FR-7, AC-012]
  Validation: snippets give qualifiers for `y.f()`, `self.f()`, `Foo::bar()` (newly captured) and `A::new()`, owner `Foo` for an `impl Foo` method, and aliases for `import x as y` and `use a::b as c` (the Rust `use_as_clause` pattern, which today captures only `path` as `@import`, also captures its `alias` identifier); non-path receivers give none; the table test names the languages left without qualifiers.
  Method: `cargo test -p code-search-please chunking::graph`, plus the `--ignored` table test
- [x] T008 [TDD] Narrow candidates by qualifier, falling back to the bare name (file: crates/csp/src/graph/resolve/narrow.rs) (depends on T005) [FR-4, FR-6, AC-003, AC-004, AC-007, AC-013, AC-012]
  Validation: AC-003, AC-004, AC-007, AC-013 and AC-012's qualified case hold in all six languages' fact shapes; a type defined in two files still splits; lookups stay in the caller's partition; a C++ namespace qualifier never drops an existing link.
  Method: `cargo test -p code-search-please graph::resolve`
- [x] T009 Measure step 2 and record the follow-up languages (file: docs/src/content/docs/how-it-works.mdx) (depends on T006, T007, T008) [FR-8, NFR-2, AC-008, AC-010]
  Validation: no language's ambiguous share is above its baseline, and NDCG@10, recall@10 and the per-query files equal the step 1 run (AC-008, AC-010). The docs describe qualifier narrowing.
  Method: `cargo run --release -p csp-bench -- run --per-query <run>.queries.json --output <run>.json` once with `<run>` as `<base>` and once as `<step>`, then `compare <base>.json <step>.json --fail-on-regression --base-queries <base>.queries.json --candidate-queries <step>.queries.json`, which must report every query as same (no up, no down)

### Step 3: receiver types (PR 3)

- [x] T010 Extract same-file bindings for locals, parameters, fields and constructor assignments at schema 9 (file: crates/csp/src/chunking/graph.rs) [FR-5, NFR-1, AC-009]
  Validation: snippets in the six languages give bindings for a constructor-assigned local, a typed parameter and a field. An index saved at schema 8 is rebuilt.
  Method: `cargo test -p code-search-please chunking::graph`, plus `cache_orchestrator`
- [x] T011 [TDD] Narrow method calls by receiver type, including `self` and `this` (file: crates/csp/src/graph/resolve/narrow.rs) (depends on T010) [FR-5, FR-6, AC-005, AC-006, AC-014, AC-013, AC-012]
  Validation: AC-005, AC-006, AC-014, AC-013 and AC-012's `self`/`this` case hold in all six languages; a binding wins over a same-named type; `cls` and a closure inside a method find the enclosing class.
  Method: `cargo test -p code-search-please graph::resolve`
- [x] T012 Measure step 3 and update the docs and ADR-0013 (file: docs/src/content/docs/how-it-works.mdx) (depends on T011) [FR-8, NFR-2, AC-008, AC-010]
  Validation: no language's ambiguous share is above its baseline, and NDCG@10, recall@10 and the per-query files equal the step 2 run (AC-008, AC-010). The docs and the ADR describe receiver narrowing, and the docs list the languages left without receiver support as follow-ups (FR-7).
  Method: `cargo run --release -p csp-bench -- run --per-query <run>.queries.json --output <run>.json` once with `<run>` as `<base>` and once as `<step>`, then `compare <base>.json <step>.json --fail-on-regression --base-queries <base>.queries.json --candidate-queries <step>.queries.json`, which must report every query as same (no up, no down)

## Key Files

- `crates/csp/src/graph/resolve.rs`, with `resolve/narrow.rs` (new)
- `crates/csp/src/graph/mod.rs` (fact types)
- `crates/csp/src/chunking/graph.rs`, `crates/csp/src/chunking/queries/csp-graph-*.scm`
- `crates/csp/src/graph/query.rs`, `crates/csp/src/graph/query/impact.rs`
- `crates/csp/src/indexing/index.rs` (`INDEX_SCHEMA_VERSION`)
- `crates/csp-node/src/graph.rs`, `crates/csp-node/index.d.ts`
- `benchmarks/src/run.rs`

## Verification

- [ ] Before each Rust commit: `cargo fmt --all && cargo clippy --all-targets --all-features -- -D warnings && cargo test --workspace` (toolchain 1.94.1).
- [ ] Each step's PR body shows the per-language ambiguous table beside the baseline, with NDCG@10 and recall@10 (FR-8).
- [ ] Steps 2 and 3 pass the `-- --ignored` extraction table test.
- [ ] `docs/` changes pass `bun run typecheck && bun run build && bun run check`; README EN and KO stay in sync.

## Review Focus

- Non-path receivers (`a().b()`, `super.f()`, `List<A>.of()`) yield no qualifier (T006, T007).
- A binding shadows a same-named type (T011).
- Merged-index lookups stay in the caller's partition (T008).
- `cls` and closures find the enclosing class (T011).
- A C++ namespace qualifier drops no existing link (T008).

## Progress

- [x] (2026-12-17 12:00 KST) T001 Accumulate every call line on a resolved edge
  Evidence: `cargo test -p code-search-please graph::resolve` → 21 passed incl. every_call_line_is_kept_on_one_edge (lines [5, 9, 12], line 5); `cargo test --workspace` all green; clippy -D warnings clean
- [x] (2026-12-17 16:00 KST) T002 Show `call_lines` in `neighbors` and `impact` through CLI and MCP
  Evidence: `cargo test --workspace` → 593 lib + 104 CLI + integration tests passed; new tests assert call_lines [5, 9, 12] in neighbors and [5, 12] in impact, JSON `call_lines` in MCP; docs `bun run typecheck && build && check` ok
- [x] (2026-12-17 17:00 KST) T003 Expose `callLines` in the Node SDK
  Evidence: `cargo test -p csp-node` → 11 passed; `bun run build:debug` + `node --test "__test__/*.test.mjs"` → 14 pass, 0 fail (incl. callLines [5, 7, 8] in neighbors and impact); `cargo test --workspace` green
- [x] (2026-12-17 16:20 KST) T004 Measure step 1 against a fresh 0.1.17 baseline
  Evidence: `csp-bench run --per-query` on 3a80295 (baseline) and on the step 1 head → results JSON byte-identical (and identical to the committed `benchmarks/results/csp-default.json`), all 1,251 per-query records byte-identical, per-language call-graph table identical (NDCG@10 0.8572, recall@10 0.9657). No code change was needed in `benchmarks/src/run.rs`.
- [x] (2026-12-17 18:00 KST) T005 Add qualifier, owner and alias facts at schema 8, with ADR-0013
  Evidence: `cargo test -p code-search-please cache_orchestrator` → 0 failed incl. load_or_build_rebuilds_a_schema_7_cache; `cargo test --workspace` green (598 lib + 104 CLI); clippy -D warnings clean; empty fields serialize to `{}` (test)
- [x] (2026-12-17 19:00 KST) T006 Capture qualifiers and owners for Java, C# and C++
  Evidence: `cargo test -p code-search-please chunking::graph` → 7 passed, 2 ignored; with `-- --ignored` → 2 passed (supplements table + java_csharp_and_cpp_calls_carry_qualifiers_and_owners, real grammars); `cargo test --workspace` green; clippy -D warnings clean
- [x] (2026-12-17 20:00 KST) T007 Capture qualifiers, owners and aliases for TypeScript, Python and Rust, plus cheap qualifiers elsewhere
  Evidence: `cargo test -p code-search-please chunking::graph` → 9 passed, 3 ignored; `-- --ignored` → 3 passed (supplements table, java/csharp/cpp, rust/typescript/cheap-languages, real grammars); `cargo test --workspace` green; clippy -D warnings clean
- [x] (2026-12-17 21:00 KST) T008 Narrow candidates by qualifier, falling back to the bare name
  Evidence: RED `cargo test -p code-search-please graph::resolve` → 10 failed, 28 passed (new narrow_tests, no narrowing yet); GREEN → 38 passed, 0 failed; `cargo test --workspace` green (618 lib, 104 CLI); clippy -D warnings clean
- [x] (2026-12-17 17:23 KST) T009 Measure step 2 and record the follow-up languages
  Evidence: `csp-bench run --per-query` on the step 2 head vs the step 1 run → `compare --fail-on-regression` reports 1251 same, 0 up, 0 down; per-query file byte-identical; NDCG@10 0.8572, recall@10 0.9657. Ambiguous share rises nowhere (javascript 51.4→46.4%, rust 93.9→91.2%, csharp 92.0→91.1%, java 96.9→96.6%, cpp 95.3→94.6%, python 69.3→69.0%, ruby 80.0→79.6%, swift 94.8→94.3%, typescript 92.2→91.6%; c, go, elixir, kotlin, lua, scala, sourcepawn unchanged). Unresolved calls fall in java, csharp, python, ruby and typescript. Split by call form (scratch per-call count, reverted; re-run after the review fixes): the forms 0.1.17 already captured are never more often unresolved than at step 1 in any language (cpp 21,504 → 21,504, rust 8,679 → 8,669), and the totals rise in cpp and rust only by the newly captured forms (cpp 2,068 new calls, 1,949 unresolved; rust 7,642 new calls, 5,726 unresolved), which got no edge at 0.1.17 either. The re-run's per-query file is byte-identical to steps 1 and 2. graph.json 27.95 → 30.37 MiB (+8.7%) after 70576a2; index time 21.4 s → 23.8 s (1.11×). how-it-works.mdx describes qualifier narrowing and lists the follow-ups; docs typecheck, build and check pass.
- [x] (2026-12-17 19:38 KST) T010 Extract same-file bindings for locals, parameters, fields and constructor assignments at schema 9
  Evidence: `cargo test -p code-search-please --lib chunking::graph` → 13 passed, 4 ignored, incl. offline Python bindings (locals, typed and `Optional[..]` parameters, class-body, `self.x = A()` and `self.x: A` fields) and binding_types_keep_the_outer_plain_name; `-- --ignored` → 4 passed incl. bindings_for_constructor_locals_parameters_and_fields for Java, C#, C++, TypeScript and Rust (real grammars); `cargo test -p code-search-please cache_orchestrator` → 24 passed incl. load_or_build_rebuilds_a_schema_8_cache; `cargo test --workspace` green (630 lib + 104 CLI); `cargo test -p code-search-please --lib graph -- --ignored` → 6 passed; clippy -D warnings clean
- [x] (2026-12-17 19:43 KST) T011 Narrow method calls by receiver type, including `self` and `this`
  Evidence: RED `cargo test -p code-search-please --lib graph::resolve` → 7 failed, 46 passed (new receiver_tests; the 3 fallback guards pass before and after); GREEN → 53 passed, 0 failed, existing step-2 narrow_tests unchanged; `cargo test -p code-search-please --lib graph -- --ignored` → 7 passed incl. self_this_and_bound_receivers_resolve_to_their_type_end_to_end (extraction + resolution in Java, C#, C++, TypeScript, Python and Rust; it fails with java [(2, 0.5), (5, 0.5)] when receiver narrowing is disabled); `cargo test --workspace` green (640 lib + 104 CLI); clippy -D warnings clean C++ `this` narrows in inline methods only: an out-of-line `A::f` has no owner and `this->x.f()` carries no qualifier, both open in #294.
- [x] (2026-12-17 22:30 KST) T012 Measure step 3 and update the docs and ADR-0013
  Evidence: `csp-bench run --per-query` on the step 3 head vs the step 2 head a3d8646 → `compare --fail-on-regression` reports every query same (0 up, 0 down); per-query file byte-identical; NDCG@10 0.8572, recall@10 0.9657. Ambiguous share rises nowhere and falls in java 96.6→93.1%, python 69.0→62.8%, rust 91.2→88.8%, csharp 91.1→89.5%, swift 94.3→93.3%, javascript 46.4→45.5%, typescript 91.6→91.0%, cpp 94.6→94.2%; the other languages are unchanged. Unresolved calls fall in java (12,061→11,590), csharp (6,191→6,122), rust (14,394→14,295) and python (13,166→13,149); swift rises by one net (3,060→3,061): four `self.` calls lost their edge and three others gained one. The four are attributed to the wrong caller (#293) and narrow to it, so the exception for a call narrowed to its own caller was applied knowingly (see Decision Log). Index time 23.3 s → 19.2 s; graph.json 31.44 MiB, +3.5% over the 30.37 MiB measured at 70576a2 (the 10% budget is per step); cumulatively about +12.5% over the 0.1.17 baseline (about 27.9 MiB, which 30.37 MiB is +8.7% over per T009). Re-measured after the PR #292 review fixes: compare --fail-on-regression still 0 up, 0 down with a byte-identical per-query file, and the fixes restore edges the earlier head over-narrowed (python +5, rust +148 net). The two local-review fixes (a typed binding wins over a same-scope untyped lambda parameter; namespace and module scopes stay in the bare-name walk) leave the per-query file byte-identical again and graph.json at 31.44 MiB; index time 18.1 s. The second review round (`var`/`auto` and other non-plain types record an unknown type instead of dropping the binding; TypeScript rest and Python `*args`/`**kwargs` parameters bind) keeps it byte-identical with no edge change in any language; graph.json 31.51 MiB (+3.8% over step 2, about +12.9% over 0.1.17), index time 18.9 s. /verify: `this.save()`, `r.save()` (constructor local), `cache.save()` (typed parameter) and `this.repo.save()` (field) each link to their own class at 1.0. ADR-0013 §5 and how-it-works.mdx describe receiver narrowing and the languages without bindings; docs typecheck, build and check pass.

## Decision Log

- 2026-12-17: Step 3 also uses typed parameters and fields (user decision; spec FR-5, AC-014).
- 2026-12-17: Schema 8 for step 2 and 9 for step 3.
- 2026-12-17: `self`/`this` narrowing ships in step 3, per the spec's order.
- 2026-12-17 (T001): T001's "lower-confidence call's line" clause cannot occur: one caller reaches one callee through one name and one candidate list, so all its calls to it share a confidence. Lines still accumulate regardless of confidence.
- 2026-12-17 (plan review FYI): rule 1 counts namespace and module parents as owners; a call narrowed to its own caller is recursion and gets no edge. Rule 2's file-stem match can mis-narrow a local named like an imported module (`config.get()`) until step 3's binding-first precedence; accepted for step 2.
- 2026-12-17 (T009): graph.json grew 12.9% with full key names, over the 10% STOP budget. User chose to shrink and re-measure: `CallSite.qualifier` and `qualified_only` serialize as `q` and `qo` (70576a2), giving +8.7%. Schema stays at 8.
- 2026-12-17 (T010): a binding is stored only when some call in its file uses its name as the receiver (`x.f()`, or `self.x.f()` / `this.x.f()` / `cls.x.f()`), and duplicates are dropped. Lookups never leave the file, so no other binding is read; this keeps `graph.json` growth small. Keys are `b`, `n`, `t`, `s`.
- 2026-12-17 (T010): a declared type wins over the constructor form: the constructor patterns require no declared type (`!type`; Java needs the `var` type, C# `implicit_type`, C++ `auto`), so `A x = new B()` records A only. `var`, `auto`, `dynamic`, `let` and `Self` are never types. The Python form records a plain or dotted callee as written (`y = helper()` gives `helper`); resolution's rule 1 finds no owner named so and falls back.
- 2026-12-17 (T010): TypeScript class fields initialized with `new A()` (no annotation) are recorded too, as the field form of the constructor assignment.
- 2026-12-17 (T010): C++ function symbols span only their declarator, so a call in a body has the class (inline method) or the file (free or out-of-line function) as its caller. A new optional `@binding.scope` capture locates a C++ parameter's scope at its `function_definition`, so parameters and body locals sit where the body's calls are. Free-function parameters therefore share file scope.
- 2026-12-17 (T011): a bare receiver `x` is looked up in the caller and its parents, then in the fields of the caller's owner (found by name among the file's non-function symbols, which covers a Rust `impl` owner and a C++ out-of-line scope), then at file level. The nearest scope that binds `x` decides; several types there keep the candidates owned by any of them. `cls.x` reads a field like `self.x` and `this.x`.
- 2026-12-17 (T011): since the parent chain reaches the class, a bare `x` in a Python method can match a class attribute or a `self.x` field. Python would need `self.x`, but the result is still a subset of today's candidates; accepted.
- 2026-12-17 (PR #292 review): Swift's four lost edges are not true recursion: their caller is misattributed (#293), so the edges they lose were wrong edges already. The recursion exception was applied to them knowingly rather than treated as a blocker; Swift's net change is +1 because three other calls gained an edge.
- 2026-12-17 (PR #292 review): the 10% `graph.json` budget is applied per step against the pre-step head, as T009 applied it to step 2. T012 also records the cumulative growth over the 0.1.17 baseline, which is over 10%.
- 2026-12-17 (PR #292 review): supersedes the T011 entry accepting Python bare-name field matches. Only Java, C# and C++ let a bare `x` reach a field, so elsewhere the scope chain skips class scopes and the owner's fields. Untyped parameters are stored with an unknown type that stops the lookup; Rust `let x = A::f()` binds `A` only for constructor-like names; field lookup uses the enclosing class's symbol index.

## Surprises & Discoveries

- Observation: Swift attributes some calls to the wrong method of the same type (a call on line 622 of Alamofire's `Request.swift` gets caller `cleanup` at line 1093; one in a Vapor computed property gets the `init` above it). The bundled tree-sitter-swift tags query captures the whole `class_declaration` as each method's definition node, so method spans cover the type. With `self.` narrowing to the owner, such a call narrows to its wrongly attributed caller and loses its edge as recursion. Pre-existing bug, filed as #293.
  Evidence: scratch print of unresolved swift calls with several candidates (reverted): four `self.` calls (alamofire, snapkit, vapor ×2), each narrowed to its misattributed caller; `tree-sitter-swift` 0.7.4 `queries/tags.scm` `@definition.method`.

- Observation: C++ (and C) function symbols from the bundled tags query span only the `function_declarator`, so calls in a function body get the class (inline method) or no caller (free or out-of-line function). Receiver bindings follow the calls (`@binding.scope`); `this->f()` in an out-of-line `A::f` has no caller and so no owner. C++ `this->x.f()` gives no qualifier (`->` is not a plain path), so a C++ field is found only through a bare `x.f()`. Follow-ups.
  Evidence: the T010 ignored test's caller-chain check failed for a parameter scoped to `f` while the body's call had caller `S`.

- Observation: C++ `ns::A::h` definitions are not captured by the bundled tags query, so they have no symbol and no owner. T009 lists it as a follow-up.
  Evidence: `void A::f() {}` gives symbol f with owner A; `void ns::A::h() {}` gives no symbol (observed while writing the T006 ignored test).
- Observation: the new per-call qualifier field, not the new call forms, drives graph.json growth; languages that gained qualifiers grew 12–43% under full key names (rust +43%, go +23%, cpp +16%, java +15%).
  Evidence: per-repo graph.json sizes from a temporary print in `benchmarks/src/variant.rs` (not committed), on main 465f436 vs the step 2 head.
