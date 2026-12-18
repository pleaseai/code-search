## Acknowledgment

Hello. We have received your request and understand it as follows.

**Request**: When csp shows what calls a method, or what a change might affect, many calls in C++ and Kotlin code are still matched only by the method's name. In C and C++, calls inside a function's body are also credited to the surrounding class, or to no function at all, instead of the function that makes them. You asked csp to recognize the object a method is called on in these cases, as it already does for Java, C#, TypeScript, Python and Rust.

**Current status**: Accepted and planned. This round covers two cases: C++ methods defined outside their class (including fields reached through `this->`), and Kotlin. Other languages and cases from the request stay open for later rounds.

**Impact**: In C and C++ projects, `neighbors` and `impact` will name the function that actually makes each call. In C++ and Kotlin projects, fewer callers will be listed as uncertain. Search results and their order do not change.

**Next steps**: We will deliver both parts in this round and report how much the share of uncertain links dropped in each language.

Please let us know if any of this does not match what you need. Thank you.
