# Receiver narrowing for C++ out-of-line methods and Kotlin

> Track: more-receivers-20261218

## Overview

Step 3 of #275 (#292, ADR-0013 §5) links a method call to the method of its receiver's type when
that type is written in the same file. It covers Java, C#, C++, TypeScript, Python and Rust. Two
gaps in that coverage matter most for agents reading `neighbors` and `impact` (#294):

- **C and C++ function bodies have the wrong caller.** A C or C++ function's symbol spans only its
  signature, not its body. So a call inside a function body is attributed to the enclosing class
  (an inline method) or to no caller at all (a free function or an out-of-line method such as
  `void A::f() { ... }`). `neighbors` and `impact` therefore name the class, or nothing, instead of
  the function that makes the call. It also means `this` inside an out-of-line method has no owner,
  so `this->g()` there is resolved by bare name only. A field reached through `this->`
  (`this->repo.save()`) is never read either, because `this->repo` is not a qualifier csp
  understands.
- **Kotlin calls carry no receiver at all.** Kotlin call sites are recorded without their qualifier,
  so neither step 2 (qualifier narrowing) nor step 3 (receiver types) applies. Every Kotlin method
  call is matched by its bare name, even though most Kotlin declarations state their type.

This track closes both gaps (user decision on scope, 2026-12-18). For C and C++, calls in a function
body are attributed to that function (user decision: fix attribution, not a narrowing-only
workaround). For Kotlin, calls gain their qualifier and receiver types gain the same bindings
step 3 gives the other languages.

The step 3 rules stay: a receiver type that owns no candidate falls back to qualifier narrowing,
then to the bare name, so no call loses a link it has today. The one exception is a recursive C or
C++ call: once FR-1 makes its function the caller, it follows the existing recursion rule and gets
no edge unless a same-file overload or a single imported definition is the target. Search ranking does not change: no
ranking signal reads the call graph (ADR-0010). Like the rest of the graph, this is a csp-only
extension with no counterpart in upstream semble.

## Requirements

### Functional Requirements

- [ ] FR-1: attribute a call inside a C or C++ function or method body to that function or method as
  its caller, for inline methods, free functions and out-of-line methods alike (user decision).
- [ ] FR-2: resolve `this` inside a C++ out-of-line method `A::f` to the type `A` named in the
  method's qualified name, so `this->g()` narrows to `A`'s methods named `g`.
- [ ] FR-3: read a C++ field reached through `this->` (`this->x.f()`) like `this.x.f()` in other
  languages: narrow by the type of field `x` of the caller's owner. Other languages' qualifiers,
  such as PHP `$this->x`, stay as they are today.
- [ ] FR-4: record the qualifier of a Kotlin call (`x.f()`, `this.x.f()`, `A.f()`, `pkg.A.f()`), so
  Kotlin calls take part in qualifier narrowing (step 2) and receiver narrowing (step 3).
- [ ] FR-5: attribute Kotlin functions declared in a class, object, interface or companion object to
  that type as their owner, so a receiver type can pick them. A companion object's functions are
  owned by its enclosing class, so `A.f()` narrows to them.
- [ ] FR-6: resolve a Kotlin method call on `this`, or on a local, parameter or property whose type
  is known in the same file, to that type's methods: `val`/`var` with a declared type, `val x = A(..)`
  constructor calls, function parameters `x: A`, primary-constructor properties
  (`class C(val repo: Repo)`) and class-body properties.
- [ ] FR-7: let a bare Kotlin receiver name read a property of the enclosing class (Kotlin has an
  implicit `this`), as Java, C# and C++ already do.
- [ ] FR-8: rebuild an index cached by the previous format the first time it is loaded, since the
  stored call facts change.

### Non-functional Requirements

- [ ] NFR-1: search results stay the same: on the benchmark corpus, NDCG@10 and recall@10 are
  unchanged and every per-query result is identical.
- [ ] NFR-2: the stored call graph grows by at most 10% over the size before this track (the per-step
  budget ADR-0013 applies), measured on the benchmark corpus.

## Acceptance Criteria

- [ ] AC-001 (FR-1): When a C++ free function `void run() { save(); }` calls `save`, the system shall
  list `run` as the caller of `save` in `neighbors` and `impact`.
- [ ] AC-002 (FR-1): When a method `g` defined inline in the body of `class A`
  (`class A { void g() { h(); } };`) calls `h()`, the system shall list `g`, not `A`, as the caller
  of `h`.
- [ ] AC-003 (FR-2): When two classes `A` and `B` both define `g`, and the out-of-line method
  `void A::f() { this->g(); }` calls it, the system shall link the call to `A::g` only.
- [ ] AC-004 (FR-3): When class `A` declares a field `Repo repo;`, two types define `save`, and
  `void A::f() { this->repo.save(); }` calls it, the system shall link the call to `Repo`'s `save`
  only.
- [ ] AC-005 (FR-3): The system shall not change the qualifier recorded for a PHP call
  `$this->x->f()`.
- [ ] AC-006 (FR-4, FR-6): When two Kotlin classes define `save`, and a function declares
  `val repo: Repo = makeRepo()` and calls `repo.save()`, the system shall link the call to `Repo`'s
  `save` only.
- [ ] AC-007 (FR-6): When a Kotlin function declares `val r = Repo()` and calls `r.save()`, the system
  shall link the call to `Repo`'s `save` only.
- [ ] AC-008 (FR-6, FR-7): When a Kotlin class `class Service(val repo: Repo)` calls `repo.save()` or
  `this.repo.save()` in one of its methods, the system shall link both calls to `Repo`'s `save` only.
- [ ] AC-009 (FR-5, FR-6): When a Kotlin method of class `A` calls `this.g()` and two classes define
  `g`, the system shall link the call to `A`'s `g` only.
- [ ] AC-010 (FR-6): If a Kotlin receiver's type owns no method of the called name (a factory such as
  `val r = makeRepo()` with no declared type), then the system shall link the call exactly as it does
  today.
- [ ] AC-011 (FR-8): When an index cached by the previous format is loaded, the system shall rebuild
  it before answering a query.
- [ ] AC-012 (FR-1): When an out-of-line method `void A::f() { h(); }` calls `h`, the system shall
  list `f`, not `A` or no caller, as the caller of `h`.
- [ ] AC-013 (FR-1): When a C function `void run(void) { save(); }` calls `save`, the system shall
  list `run` as the caller of `save`.

## Success Criteria

- [ ] SC-1: on the benchmark corpus, the share of ambiguous call links falls for C++ (94.2% after
  #292) and rises for no language; Kotlin's share is measured and recorded, and is expected to fall
  (see Assumptions) (issue #294).
  Outcome (T005): Kotlin (79.0% → 76.3%) and C (89.2% → 88.7%) fell, but C++ rose to 95.5%, so
  SC-1 is not met as worded. The rise comes from splitting class- and file-level edges per function
  (per-call share 67.1% → 67.3%); the user accepted it with follow-up #297 (plan Decision Log).
- [ ] SC-2: NDCG@10 and recall@10 are unchanged (issue #294).

## Out of Scope

- Go, Swift, Scala, PHP, Ruby, JavaScript, Dart and other languages without bindings (stay in #294;
  Swift also waits on its caller-attribution bug, #293).
- Receivers whose type needs return types or flow analysis (`val r = makeRepo()` without a declared
  type, destructured bindings).
- Per-binding positions: reassigned names (`x = A()` then `x = B()`) and lambda parameters that
  shadow an outer typed name (stay in #294).
- The known mis-narrow of an untyped local shadowing a typed field of the same name (ADR-0013).
- C++ definitions with a nested qualified name (`void ns::A::h() {}`), which produce no symbol today,
  unless fixing them falls out of FR-1 at no extra cost.

## Assumptions

- Attributing body calls to their function changes `neighbors` and `impact` output for C and C++
  (the caller becomes the function instead of the class or nothing). This is the intended
  improvement, accepted by the user, and does not affect search ranking (ADR-0010).
- A Kotlin `val x = A()` is treated as a constructor call when `A` names a type; when it names a
  function instead, the type owns no candidate and the call falls back (AC-010), as for Rust and
  Python in step 3.
- The benchmark corpus has enough Kotlin and C++ code for the ambiguous share to move measurably;
  if Kotlin does not move, the track still ships FR-4 to FR-7 with their tests and records the
  measurement.
