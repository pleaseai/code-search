## Acknowledgment

Hello. We have received your request and understand it as follows.

**Request**: When csp shows what calls a method, or what a change might affect, many calls in C++ and Kotlin code are still matched only by the method's name. In C and C++, calls inside a function's body are also credited to the surrounding class, or to no function at all, instead of the function that makes them. You asked csp to recognize the object a method is called on in these cases, as it already does for Java, C#, TypeScript, Python and Rust.

**Current status**: Accepted and planned. This round covers two cases: C++ methods defined outside their class (including fields reached through `this->`), and Kotlin. Other languages and cases from the request stay open for later rounds.

**Impact**: In C and C++ projects, `neighbors` and `impact` will name the function that actually makes each call. In C++ and Kotlin projects, fewer callers will be listed as uncertain. Search results and their order do not change.

**Next steps**: We will deliver both parts in this round and report how much the share of uncertain links dropped in each language.

Please let us know if any of this does not match what you need. Thank you.

## Resolution

Hello. The two cases planned for this round are done, and here is where they stand.

**What was wrong**: In C and C++ code, csp credited a call inside a function to the surrounding class, or to no function at all, so `neighbors` and `impact` could not name the real caller. C++ methods defined outside their class could not tell which object a call such as `this->repo.save()` was made on. Kotlin calls were matched by method name alone.

**What we changed**:
- In C and C++, every call inside a function body is now credited to that function. The exception is a C++ function defined with a namespace-qualified class name, such as `ns::A::h()`, which csp does not yet recognize as a function.
- A C++ method defined outside its class now follows `this->` calls and fields to the right type.
- Kotlin calls now use the declared type of the variable, parameter or property they are made on, the same way Java and C# calls already did.

Search results and their order do not change.

**How to check**: After upgrading, run `csp neighbors` or `csp impact` on a C, C++ or Kotlin function. Calls inside a function's body list that function as the caller. In Kotlin, a call like `repo.save()` on a variable declared as `Repo` links to `Repo.save` only. Cached indexes rebuild automatically the first time you use them. A saved index passed with `--index` has to be rebuilt once with `csp index`.

**Results by language** (share of call links that remain uncertain, before → after):
- **Kotlin**: 79.0% → 76.3%.
- **C**: 89.2% → 88.7%.
- **C++**: 94.2% → 95.5%. This share went up, not down. Calls that used to be grouped per class or per file are now listed under each function, which roughly triples the number of C++ links. Counted per call, the uncertain share is almost flat (67.1% → 67.3%). Three C++ gaps remain: local variables written as `Type name(args);`, classes declared in `.h` header files, and functions defined as `ns::A::h()`. We are tracking the first two separately, and the third stays open for a later round.

A few rarer Kotlin patterns, such as anonymous objects and nested classes, are also tracked for a later round.

**Release status**: PR #298 is in review and will ship in the next release after it merges.

The other cases in your request, such as receivers with no declared type and the remaining languages, stay open for later rounds. Please let us know if anything does not work as described. Thank you.
