# Bug Fix: C++ calls link to the wrong overload when only another overload is defined

> Track: cpp-overload-signatures-20261219
> Investigation: [investigation.md](./investigation.md)

## Overview

Since #300, a C++ call to a function that is only declared can be linked to a different overload of the same name that happens to be defined, at full confidence. When `helper(int)` is declared in a header and only `helper(const char*)` is defined elsewhere, `helper(1)` points at the wrong function. Overloaded class members behave the same way. Before #300 such a call stayed on the declaration or was split, so this is a new wrong link. The definition-over-declaration rule from #297 has to tell overloads apart by their parameters.

## Reproduction

1. Index a project with `util.hpp` declaring `int helper(int x);`, `other.cc` defining `int helper(const char* s) { ... }`, and `use.cc` including `util.hpp` and calling `helper(1)` inside `run()`.
2. Ask for the callees of `run` (`csp neighbors --name run`).
3. Repeat with `a.h` declaring `class A { void f(int); void f(const char*); };`, `a.cc` defining only `A::f(const char*)`, and `go.cc` calling `a.f(1)`.

**Expected**: `helper(1)` reaches the `helper(int)` declaration in util.hpp; `a.f(1)` keeps the `f(int)` declaration in a.h as a target.
**Actual**: `helper(1)` links only to other.cc, and `a.f(1)` only to a.cc, each at confidence 1.0.

## Root Cause

The definition-over-declaration rule drops a declaration whenever any definition of the same name and owner is a candidate. The graph keeps no parameter data, so overloads count as one function. See investigation.md Section 2.

## Requirements

### Functional Requirements

- [ ] FR-1: keep a C++ declaration as a call target when no definition of the same owner has the same parameter types, except where FR-3 replaces a class member's declaration
- [ ] FR-2: replace a C++ declaration with a definition of the same owner whose parameter types match, ignoring parameter names, default values and spacing, and reading `(void)` as an empty parameter list
- [ ] FR-3: replace a class member's declaration with its definition when that class has exactly one declaration and one definition of the name and that definition is written outside the class body, even when the parameter spelling differs
- [ ] FR-4: tell apart member overloads that differ only in trailing qualifiers (`const`, `volatile`, `&`, `&&`)
- [ ] FR-5: rebuild an index saved before this change instead of reading it, so no stored graph lacks parameter data

## Acceptance Criteria

- [ ] AC-001 (FR-1): If `helper(int)` is declared and only `helper(const char*)` is defined, then a call `helper(1)` shall have the `helper(int)` declaration among its targets.
- [ ] AC-002 (FR-1): When class `A` declares `f(int)` and `f(const char*)` and only `A::f(const char*)` is defined, a call `a.f(1)` shall keep the `f(int)` declaration as a target.
- [ ] AC-003 (FR-2): When `int same(int a);` is declared and `int same(int b) { ... }` is defined, a call `same(1)` shall link only to the definition, at confidence 1.0.
- [ ] AC-004 (FR-2): When `int g(int x = 3);` is declared and `int g(int x) { ... }` is defined, a call to `g` shall link only to the definition.
- [ ] AC-005 (FR-2): When `void h(void);` is declared and `void h() { ... }` is defined, a call to `h` shall link only to the definition.
- [ ] AC-006 (FR-3): When class `B` declares only `void k(size_t n);` and `void B::k(std::size_t n) { ... }` is the only definition, a call to `k` on a `B` shall link only to the definition.
- [ ] AC-007 (FR-1): If a free function is declared as `int m(size_t n);` and defined as `int m(std::size_t n) { ... }`, then a call to `m` shall keep the declaration among its targets.
- [ ] AC-008 (FR-4): When class `C` declares `void p(int) const;` and `void p(int);` and only `C::p(int) const` is defined, a call to `p` on a `C` shall keep the non-const `p(int)` declaration as a target.
- [ ] AC-009 (FR-5): When an index saved before this change is loaded, csp shall rebuild it rather than read it.
- [ ] AC-010 (FR-2): When class `A` declares `f(int)` and `f(const char*)` and only `A::f(const char*)` is defined, a call `a.f(1)` shall not target the `f(const char*)` declaration.
- [ ] AC-011 (FR-1, FR-3): When class `D` declares `void q(int);` and defines `void q(const char*) { ... }` inside its class body, and no other definition of `q` exists, a call to `q` on a `D` shall keep the `q(int)` declaration as a target.

## Out of Scope

- Picking one overload from the call's argument types.
- Resolving typedefs, `using` aliases or namespaces when comparing parameter types.
- Out-of-line definitions with a nested scope (`ns::A::g(...)`), operators and destructors, which produce no symbol today (investigation.md Section 5 / hypothesis 2).
- C files, where a prototype cannot be told from a definition.
