## Bug Investigation Report

### 1. Reproduction Status

Reproduced (deterministic, every run).

**Reproduction Path:**

1. `crates/csp/src/chunking/core.rs` `extract_symbols()` - runs the Swift tags query (bundled by `tree-sitter-language-pack` 1.9.1). Its pattern `(class_declaration (class_body [(function_declaration name: …) (subscript_declaration …) (init_declaration "init" @name) (deinit_declaration "deinit" @name)])) @definition.method` captures the **whole type** as the definition node of every member. `protocol_declaration` has the same pattern over `protocol_body`.
2. `QueryCursor` yields matches in start order, so for each member name the class-wide match (starting at the type) arrives before the narrower `(function_declaration …) @definition.function` match for the same name.
3. `extract_symbols()` keeps the first match per name node (`seen.insert(start)`), so the narrower match is dropped, and `SymbolSpan::new` (`crates/csp/src/chunking/graph.rs`) takes `start_byte`/`end_byte` from the class-wide node.
4. `crates/csp/src/chunking/graph.rs` `extract_graph()` sorts the spans by start byte, then by end byte descending. All members of one type now share one range, so `innermost()` picks the last of them for **every** call in the type, and `parent` chains the members to each other.
5. **Failure point:** `CallSite.caller` names the wrong member. When that member has the callee's name (`self.t()` inside `s()` credited to `t`), receiver narrowing (#292) resolves the call to the caller itself, and `pick()` drops it as recursion.

Probe output (class `C` with `a()`, `b()`, computed `p`, `init()`; protocol `P`; `extension C { func e() }`; struct `S { s(); t() }`):

```
sym a method line 2 span 1-14     sym b method line 5 span 1-14     sym init method line 11 span 1-14
call b line 3 caller init         call helper line 6 caller init    call b line 9 caller init
call setup line 12 caller init    call t line 25 caller t           (protocol q span 15-17)
```

### Feedback Loop

- **Loop type:** failing test
- **How to run:** `CARGO_TARGET_DIR=<repo>/target/rust-1.94.1 cargo test -p code-search-please --lib debug_7c3e -- --ignored --nocapture` (toolchain 1.94.1; downloads the Swift grammar)
- **Pass/fail criteria:** each call's printed caller is the member whose body contains it (`b`@3 → `a`, `helper`@6 → `b`, `b`@9 → `C`, `setup`@12 → `init`, `t`@25 → `s`); any other caller = bug present
- **Reproduction rate:** N/A (deterministic)
- **Debug tag:** `[DEBUG-7c3e]` (the probe test `debug_7c3e_swift_probe` at the end of `crates/csp/src/chunking/graph/tests.rs`; remove it before commit)
- **Bypass approved:** no

### Hypothesis Ranking

- **Ranked list:**
  1 · The class-wide `@definition.method` match is the first match per member name, so the member's span is the whole type · Narrowing that span to the member declaration makes each call's caller the enclosing member.
  2 · Spans are right, but `innermost()` picks the wrong span · Fixing `innermost()` alone fixes the caller with spans unchanged.
  3 · Distinct members are merged into one symbol by the per-name dedup · Distinct members show as one symbol in the output.
- **Per-hypothesis verdict:** 1 confirmed: every member of `C` spans lines 1-14, as does every member of `S` (23-28). 2 refuted: the spans themselves are type-wide, and `innermost()` behaves correctly for the spans it gets. 3 refuted: `a`, `b` and `init` are separate symbols.
- **Confirmed hypothesis:** 1.
- **User intervention:** no

### 2. Root Cause Analysis

**Problem Location:**

- File: `crates/csp/src/chunking/core.rs`
- Function: `extract_symbols()`
- Lines: the per-name dedup (`seen.insert(start)`) and the `span_node` choice before `SymbolSpan::new`

**Root Cause:**
For Swift, the first `@definition.method` match for a member is the bundled pattern whose definition node is the enclosing `class_declaration` (`protocol_declaration` for protocols). `extract_symbols()` uses that node as the span (`core.rs`, `span_node = definition.unwrap_or(def_node)`), so every member of a type covers the whole type. `innermost()` (`graph.rs`) then resolves every call in the type to one member. A csp supplement cannot fix this, because supplements are appended after the bundled query and the class-wide match still arrives first.

### 3. Proposed Solutions

**Recommended:** when a `method` definition node is a Swift `class_declaration` or `protocol_declaration`, narrow the span node to the member declaration: the ancestor of the name node whose parent is the type's `class_body` or `protocol_body`. This lands in `extract_symbols()` next to the existing C/C++ `c_function_definition` span narrowing (`core.rs`, the `span_node` choice). It keeps the `method` kind, the chunk `Definition`s and every other language unchanged, and it covers `init`, `deinit`, `subscript` and protocol requirements without listing them one by one.

**Alternatives considered:**

- A csp-owned Swift tags file that replaces the bundled one. Rejected: it forks the upstream query (and its property captures), so grammar updates stop reaching csp.
- Keep the narrowest span per name instead of the first match, for every language. Rejected: it changes which match wins in other grammars (Rust deliberately keeps `method` over `function`), and Swift members would become `function`s.

### 4. Testing Requirements

- **Bug scenario:** the Feedback Loop above. Its check becomes the regression test (call in method A → caller A).
- **Edge cases** (Swift files parsed by the AST chunker with the Swift graph query; a file chunked by lines has no graph facts, so its calls have no caller):
  - call inside a computed property → caller is the enclosing type (properties are not graph symbols in any language)
  - top-level computed variable → no caller
  - call inside `init` / `deinit` / `subscript` → that member
  - an `extension` with two or more methods → each call keeps its own method
  - a type nested in a type → the nested type's member, not the outer type's
  - protocol requirement (no body) → its span is its own declaration line, not the protocol
  - `struct` and `enum` members → the member (enums use `enum_class_body`; verify they are already right and stay right)

### 5. Similar Code Patterns

- `crates/csp/src/chunking/core.rs` `c_function_definition()` - the C/C++ narrowing of a declarator to its `function_definition` (#298) is the same kind of span correction.
- The bundled Swift `@definition.property` pattern has the same class-wide shape, but `property` is not one of `DEFINITION_KINDS`, so it produces no symbol.
