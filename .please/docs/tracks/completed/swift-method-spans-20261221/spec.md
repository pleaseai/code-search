# Bug Fix: Swift calls are credited to the wrong method

> Track: swift-method-spans-20261221
> Investigation: [investigation.md](./investigation.md)

## Overview

In a Swift class, struct, extension or protocol, every method, initializer and subscript is recorded as covering the whole type. So the call graph credits every call inside the type to one member, usually the last one, instead of the method that makes the call. When that member has the same name as the callee, receiver narrowing (#292) reads the call as recursion and drops it. The four bench cases in #293 (Alamofire, SnapKit, two in Vapor) show this.

## Reproduction

1. Index a Swift file with `class C { func a() { self.b() }  func b() { helper() }  init() { setup() } }`.
2. Ask for the callers of `b` (`csp neighbors`), or read the stored graph.

**Expected**: `b` is called from `a`, `helper` from `b`, and `setup` from `init`.
**Actual**: all three calls are credited to `init`, and every member of `C` spans the whole class.

## Root Cause

For each Swift member, the bundled tags query's first definition match is the one whose node is the enclosing type, and csp keeps the first match per name. So the member's recorded range is the whole type. See investigation.md Section 2.

## Requirements

### Functional Requirements

- [ ] FR-1: record each Swift method, initializer, deinitializer and subscript (in a class, struct, enum, extension or protocol) with the range of its own declaration, not of the enclosing type
- [ ] FR-2: credit a call inside a Swift member's body to that member
- [ ] FR-3: credit a call inside a Swift computed property, or any other member that is not a function, to the enclosing class, struct, enum or protocol, and leave such a call with no caller when it sits in an extension (the extended type is not a graph symbol, see Out of Scope) or in a top-level computed variable
- [ ] FR-4: invalidate indexes stored with the old Swift ranges, so a reload of a cached index rebuilds it

## Acceptance Criteria

- [ ] AC-001 (FR-1, FR-2): When method `a` of a Swift class calls `b` through `self`, the system shall credit the call to `a`, not to `b` or any later member.
- [ ] AC-002 (FR-2): When a Swift struct method `s` calls a sibling `t` through `self`, the system shall credit the call to `s`, so the edge is kept, not dropped as recursion.
- [ ] AC-003 (FR-2): When a call sits in a Swift `init`, `deinit` or `subscript` body, the system shall credit it to that initializer, deinitializer or subscript.
- [ ] AC-004 (FR-2): When a Swift extension declares two methods and each makes a call, the system shall credit each call to its own method.
- [ ] AC-005 (FR-2): When a type is nested in another type, the system shall credit a call in the nested type's method to that method, not to a member of the outer type.
- [ ] AC-006 (FR-3): When a call sits in a computed property of a Swift class, the system shall credit it to the class.
- [ ] AC-007 (FR-1): The system shall record a Swift protocol requirement with the range of its own declaration, not the whole protocol.
- [ ] AC-008 (FR-4): When a cached index stored before this fix is loaded, the system shall treat it as stale and rebuild it. An index saved with `csp index --out` and loaded with `--index` is rejected with a schema-version mismatch and must be rebuilt with `csp index`.
- [ ] AC-009 (FR-2): When the bench corpus is indexed, the system shall credit the four calls listed in #293 (Alamofire `Request.swift:622`, SnapKit `ConstraintMaker.swift:201`, Vapor `RoutesBuilder+WebSocket.swift:14` and `Service.swift:68`) to their enclosing code.
- [ ] AC-010 (FR-3): When a call sits in a computed property of a Swift extension, or in a top-level computed variable, the system shall record the call with no caller.
- [ ] AC-011 (FR-1, FR-2): When a Swift enum method calls a sibling method through `self`, the system shall credit the call to the calling method.
- [ ] AC-012 (FR-2): When the bench corpus is indexed, the system shall report no more unresolved Swift calls than it did before this fix, except calls that name their own caller (a type constructing itself from a property, or a method calling a same-named one), which the rule that a call never links a function to itself leaves unresolved.

## Out of Scope

- An extension's extended type is not itself a graph symbol (`extension C` names a type, not a declaration); a call in an extension method gets the method, which is all this fix needs.
- Making computed properties or other non-function members into graph symbols, in Swift or any language.
- Other grammars whose bundled tags capture a container as a member's definition. This track checks Swift only.
