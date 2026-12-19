# Receiver narrowing for C++ `T x(args);` locals and classes in `.h` headers

> Track: cpp-locals-headers-20261218

## Overview

Track `more-receivers-20261218` (#294, PR #298) made a C or C++ function's symbol cover its body.
A call inside a function now belongs to that function, and a local or parameter is visible only
inside the function that declares it. Before, locals of different functions shared one file- or
class-level scope, so a call could narrow by a binding borrowed from another function. Removing
that leak exposed two older C++ gaps, which now show up as lost narrowing (#297):

- **`T x(args);` declares no typed local.** A declaration such as
  `absl::ScopedMockLog test_sink(absl::MockLogDefault::kDisallowUnexpected);` reads as a function
  declaration to the parser (C++'s "most vexing parse"). So `test_sink` is recorded as a function,
  gets no type, and `test_sink.StartCapturingLogs()` falls back to the bare name.
- **A C++ class in a `.h` file has no methods.** csp reads `.h` files as C, the same as upstream
  semble. A C++ class declared in a header therefore yields no methods owned by that class, so a
  receiver of that type (such as `CommandLineFlag`) owns no candidate and narrowing falls back.

On the benchmark corpus, 134 C++ calls went from sure to ambiguous between the base (26d2334) and the
head of #294. Each was sure at the base only through a binding borrowed from another function. The
per-call C++ ambiguous share moved from 67.1% to 67.3%.

This track closes both gaps for the call graph only. What search reads stays the same: `.h` files
keep the C reading for chunking and search (semble parity), and the definitions search uses are
unchanged. Search ranking does not read the call graph (ADR-0010). The existing fallback rules
stay: a receiver type that owns no candidate falls back to qualifier narrowing, then to the bare
name. Like the rest of the graph, this is a csp-only extension with no counterpart in upstream
semble.

## Requirements

### Functional Requirements

- [ ] FR-1: bind a local declared inside a C++ function body as `T x(args);`, which the parser reads
  as a function declaration, to type `T`, so a call on `x` narrows to `T`'s methods.
- [ ] FR-2: leave such a local out of the call graph's function symbols, so it is never named as a
  caller or offered as a call target.
- [ ] FR-3: read the call graph of a `.h` file that holds C++ code with the C++ rules: functions
  declared or defined in a class are owned by that class, the class's fields bind their types, and
  calls inside inline method bodies are attributed to that method.
- [ ] FR-4: keep the call graph of a `.h` file that holds plain C code as it is today.
- [ ] FR-5: rebuild an index cached by the previous format the first time it is loaded, since the
  stored call facts change.

### Non-functional Requirements

- [ ] NFR-1: search results stay the same: on the benchmark corpus, NDCG@10 and recall@10 are
  unchanged and every per-query result is identical. `.h` files are chunked and searched as before.
- [ ] NFR-2: the stored call graph grows by at most 10% over its size before this track (the
  per-step budget ADR-0013 applies), measured on the benchmark corpus.

## Acceptance Criteria

- [ ] AC-001 (FR-1): When two types `Log` and `Other` both define `Start`, and a function body
  declares `Log sink(Mode::kStrict);` and calls `sink.Start()`, the system shall link the call to
  `Log`'s `Start` only.
- [ ] AC-002 (FR-1): When a function body declares `ns::Log sink(ns::Mode::kStrict);` with a
  namespace-qualified type and calls `sink.Start()`, the system shall narrow by `Log` as it does for
  `ns::Log sink;`.
- [ ] AC-003 (FR-2): When a function `run` declares `Log sink(Mode::kStrict);`, the system shall not
  list `sink` as a function in `def`, `neighbors` or `impact`.
- [ ] AC-010 (FR-2): When a function `run` declares `Log sink(Mode::kStrict);` and calls
  `sink.Start()`, the system shall list `run` as the caller of `sink.Start()`.
- [ ] AC-004 (FR-2): The system shall keep a function prototype declared at file or namespace scope
  (`int helper(Config c);`) as a function symbol.
- [ ] AC-011 (FR-1): The system shall bind no local for a function prototype declared at file or
  namespace scope (`int helper(Config c);`).
- [ ] AC-005 (FR-3): When a header `flag.h` declares `class Flag { public: std::string Name() const; };`,
  another class also declares `Name`, and a `.cc` file calls `flag.Name()` on a parameter
  `const Flag& flag`, the system shall link the call to `Flag`'s `Name` only.
- [ ] AC-012 (FR-3): When `flag.h` declares `Flag::Name`, `flag.cc` defines it out of line as
  `std::string Flag::Name() const { ... }`, and another `.cc` file calls `flag.Name()` on a parameter
  `const Flag& flag`, the system shall link the call to the definition in `flag.cc` only (user
  decision, 2026-12-18).
- [ ] AC-006 (FR-3): When a class in a `.h` file defines an inline method `void g() { h(); }`, the
  system shall list `g` as the caller of `h`.
- [ ] AC-007 (FR-3): When a class in a `.h` file declares a field `Repo repo;` and its inline method
  calls `repo.save()` while two types define `save`, the system shall link the call to `Repo`'s
  `save` only.
- [ ] AC-008 (FR-4): If a `.h` file holds only C code, then the system shall record the same call
  graph for it as before this track.
- [ ] AC-009 (FR-5): When an index cached by the previous format is loaded, the system shall rebuild
  it before answering a query.

## Success Criteria

- [ ] SC-1: on the benchmark corpus, the C++ per-call ambiguous share falls below 67.1% (the share at
  26d2334, before #294) (issue #297).
- [ ] SC-2: search results on the benchmark corpus are unchanged (issue #297).

## Out of Scope

- Reading `.h` files as C++ for chunking, search, or `csp file-types` (the `.h` → C mapping stays,
  for semble parity).
- C++ definitions with a nested qualified name (`void ns::A::h() {}`), which still produce no
  symbol (open since #294).
- `T x(args);` at file or namespace scope, where it is a real function prototype as often as an
  object (AC-004, AC-011).
- Receivers whose type needs return types or flow analysis, reassigned names, and other languages.

## Assumptions

- Inside a function body, `T x(args);` declares an object far more often than a local function
  prototype, so binding it as an object is the right default. A genuine local prototype in a body is
  rare, and binding it as an object costs at most one wrong narrowing for a call on that name.
- A `.h` file holding C++ code can be told apart from a plain C header well enough that FR-4 holds
  on the benchmark corpus. How to tell them apart is a plan decision.
- Giving header classes their methods adds call targets, so some C++ calls that were sure only
  because a header's method was missing may become ambiguous. SC-1 measures the net effect.
