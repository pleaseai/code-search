## Bug Investigation Report

### 1. Reproduction Status

Reproduced (deterministic).

**Reproduction Path:**

1. `crates/csp/src/graph/resolve.rs:293-310` - `by_name` lists every symbol of a name, so the declarations and definitions of all overloads share one candidate list.
2. `crates/csp/src/graph/resolve.rs:355-375` - the call is narrowed (receiver owner for `a.f(1)`; the whole bare-name partition for `helper(1)`), then handed to `prefer_definitions`.
3. `crates/csp/src/graph/resolve/narrow.rs:352-381` - **failure point**: `prefer_definitions` collects the owners of C++ definitions into `defined: HashSet<Option<&str>>` and drops every declaration whose owner is in it. Parameters are never compared.
4. `crates/csp/src/graph/resolve.rs:223+` - `pick` gets the single surviving overload and links it at confidence 1.0.

### Feedback Loop

- **Loop type:** CLI invocation
- **How to run:** `/tmp/loop-301/run.sh <worktree>/target/rust-1.94.1/debug/csp` (fixtures: `helper(int)` declared in util.hpp, only `helper(const char*)` defined in other.cc; `class A` declaring `f(int)` and `f(const char*)`, only `A::f(const char*)` defined; `same(int a)` declared and `same(int b)` defined). The script is recreated in the plan's first task as a committed `#[ignore]` grammar test.
- **Pass/fail criteria:** exit 0 and `PASS` = fixed; exit 1 = bug present. `run` must include util.hpp, `go` must include a.h:3, `keep` must equal `[s.cc:1 @ 1.0]`.
- **Reproduction rate:** N/A (deterministic)
- **Debug tag:** `[DEBUG-7c31]`
- **Bypass approved:** no

Pre-fix output (HEAD b174530):

```
run:  [{"file_path":"other.cc","line":1,"confidence":1.0}]
go:   [{"file_path":"a.cc","line":2,"confidence":1.0}]
keep: [{"file_path":"s.cc","line":1,"confidence":1.0}]
FAIL (bug present)
```

### Hypothesis Ranking

- **Ranked list:**
  1. · `prefer_definitions` keys definitions by owner only · keying by owner plus normalized signature makes `helper(1)` and `a.f(1)` keep their declarations while `same(1)` still links s.cc.
  2. · Some overload shapes produce no symbol (nested `ns::A::g`, operators, destructors) · adding signatures leaves those cases unchanged.
  3. · Owner `None` merges unrelated free functions across files · a definition in an unrelated file still drops a declaration with matching parameters.
  4. · Mis-marked declarations (`friend`, `= default`/`= delete`) · the one-declaration-one-definition fallback misfires on them.
- **Per-hypothesis verdict:**
  - 1: confirmed. The loop fails on exactly the two overload cases and passes on the same-signature case; `narrow.rs:363-380` keys `defined` by owner alone.
  - 2: unverified, out of scope. The analyzer saw `csp def g` find nothing for a nested out-of-line `ns::A::g`; signatures do not affect symbols that never exist.
  - 3: confirmed as a constraint on the fix. Every free function has owner `None`, so in the `helper` repro the declaration and the wrong definition count as one declaration plus one definition of the same owner. A fallback keyed on that count would re-create the bug.
  - 4: unverified. `= default` / `= delete` parse as `function_definition` (not declarations); a `friend` declaration has no enclosing definition and would be marked a declaration. Needs a test.
- **Confirmed hypothesis:** 1, with 3 shaping the fallback.
- **User intervention:** yes. Decisions: normalize by tokens only; apply the one-declaration-one-definition fallback to class members only (changed from "every owner" after hypothesis 3 showed it re-breaks free functions).

### 2. Root Cause Analysis

**Problem Location:**

- File: `crates/csp/src/graph/resolve/narrow.rs`
- Function: `prefer_definitions()`
- Lines: `352-381`

**Root Cause:**
`prefer_definitions` treats "same owner" as "same function" (`narrow.rs:363-380`). No parameter data exists to tell overloads apart: `GraphSymbol` (`graph/mod.rs:97-111`) and `SymbolSpan` (`chunking/graph.rs:79-88`) carry name, kind, lines, parent, owner and the declaration mark only. The parameter list is reachable at extraction, where `def_node` is the tags-query `function_declarator` and `span.declaration` is set (`chunking/core.rs:352-364`), but nothing keeps it.

### 3. Proposed Solutions

**Recommended:** compute a normalized parameter signature for C++ functions at extraction, store it as an optional `GraphSymbol` field (serialized only when set), and drop a declaration only when a same-owner definition has an equal signature; for class members, also drop it when the owner holds exactly one declaration and one definition of that name. Lands in `chunking/core.rs:~357` (compute from `def_node`'s `parameters` field plus trailing cv/ref qualifiers), `chunking/graph.rs:79-88,~193,~398` (carry), `graph/mod.rs:~110` (store, `sig` key), `graph/resolve/narrow.rs:363-380` (match), and `indexing/index.rs:44` (schema 11 → 12). A `None` signature on either side keeps today's owner-only rule, so hand-built facts and non-C++ symbols are unchanged. It fixes both repros, keeps #297's links, and costs one optional field plus 22 struct-literal updates (`GraphSymbol` has no `Default`).

**Alternatives considered:**

- Compare parameter counts only — `f(int)` and `f(const char*)` have the same arity, so neither repro is fixed.
- Re-read source text at resolve time — the resolver only has `FileGraph` facts, so this threads file contents through resolution; slow and invasive.

Signature shape (tree-sitter-cpp node kinds dumped by the root-cause pass): iterate all children of `parameter_list` (the variadic `...` is an anonymous token); for `parameter_declaration`, `optional_parameter_declaration` and `variadic_parameter_declaration`, keep the node's tokens minus the identifier at the end of the declarator chain and minus `= default-value`; collapse whitespace; a list that is exactly `void` with no declarator equals `()`. Function-pointer parameters normalize to `int (*)(int)`.

### 4. Testing Requirements

- **Bug scenario:** the Feedback Loop above. Its failing checks become the regression test.
- **Edge cases:**
  - `int same(int a);` + `int same(int b) {}` → definition only, 1.0 (names stripped)
  - `int g(int x = 3);` + `int g(int x) {}` → definition (default value stripped)
  - `void h(void);` + `void h() {}` → definition (`(void)` == `()`)
  - `void f(int) const;` and `void f(int);` → different signatures
  - `int f(int, ...);` vs `int f(int);` → different signatures
  - member `void k(size_t n);` + `void B::k(std::size_t n) {}`, the only pair for `B::k` → definition (member fallback)
  - free `int m(size_t n);` + `int m(std::size_t n) {}` → declaration kept, call splits (no free-function fallback)
  - a symbol with no signature (C file, hand-built fact) → today's owner-only behavior
  - `friend void g(int);` → covered by a test before the fallback is trusted for it

### 5. Similar Code Patterns

- `crates/csp/src/graph/resolve/narrow.rs:~124-138` `owner_of` — the owner lookup the new key reuses.
- Other languages (Java, C#, Kotlin) also merge overloads by name in `by_name`, but they have no declaration-drop step, so they split confidence instead of picking a wrong overload.
