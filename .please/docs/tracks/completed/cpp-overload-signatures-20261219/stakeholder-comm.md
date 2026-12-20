## Acknowledgment

Hello. We have received your report. Here is how we understand it.

**Report**: In C++ code, a call to a function that is only declared can be linked to a different overload of the same name that happens to be defined elsewhere. For example, `helper(1)` points at `helper(const char*)` instead of the `helper(int)` declaration. Overloaded class members behave the same way. The wrong link is reported with full confidence.

**Current status**: Reproduced. We confirmed the behavior on small C++ projects for free functions and for class members.

**Impact and severity**: Moderate. Call graph answers (`neighbors`, `impact`) for C++ projects can send you to the wrong overload when only some overloads are defined, and they give no sign that the link is uncertain. Search results and other languages are not affected. This started with the recent change that prefers definitions over declarations.

**Next steps**: We will tell overloads apart by their parameter types, so a declaration is only replaced by a definition with matching parameters. Cached indexes built before the fix are rebuilt automatically the next time they are loaded; an index saved with `csp index -o` must be rebuilt with `csp index`. We will report back when the fix is ready for review.

If anything above does not match what you saw, please let us know. Thank you.

## Resolution

Hello. The issue you reported is fixed, and the fix is waiting for review.

**What was wrong**: When a C++ function had several overloads and only some of them were defined, `csp` treated a definition as the target for every call to that name. A call such as `helper(1)` was then linked, at full confidence, to `helper(const char*)` even though only `helper(int)` matches it. Overloaded class members had the same problem.

**What we changed**: `csp` now compares parameter lists. A declaration is replaced by a definition only when the definition has the same owner and the same parameters. Parameter names, default values, spacing, `const` on a by-value parameter, and `(void)` versus `()` do not count as differences.

**How to check it**: Re-index a C++ project and ask for the callees of a function that calls a declared-only overload (`csp neighbors --name run`). `helper(1)` now reaches the `helper(int)` declaration, and `a.f(1)` keeps the `f(int)` declaration as a target. A call whose declaration and definition match still goes straight to the definition.

**Known limits**: Some spellings of the same type are still compared as written, for example `char const*` and `const char*`, or a renamed template parameter. In those cases the declaration stays a target next to the definition rather than being linked to the wrong function. We are tracking these in #303. `csp` also does not pick an overload from the call's argument types, so other overloads' definitions can still appear as targets.

**Upgrading**: The index format changed. Cached indexes rebuild automatically the next time they are loaded. An index you saved yourself with `csp index -o` and load with `--index` needs to be rebuilt with `csp index`.

**Release status**: PR #302 is in review. The fix will be included in a release after it merges.

Sorry for the trouble this caused. If you see anything else that looks wrong, please let us know. Thank you.
