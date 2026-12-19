## Acknowledgment

Hello. We have received your report. Here is how we understand it.

**Report**: In C++ code, a call to a function that is only declared can be linked to a different overload of the same name that happens to be defined elsewhere. For example, `helper(1)` points at `helper(const char*)` instead of the `helper(int)` declaration. Overloaded class members behave the same way. The wrong link is reported with full confidence.

**Current status**: Reproduced. We confirmed the behavior on small C++ projects for free functions and for class members.

**Impact and severity**: Moderate. Call graph answers (`neighbors`, `impact`) for C++ projects can send you to the wrong overload when only some overloads are defined, and they give no sign that the link is uncertain. Search results and other languages are not affected. This started with the recent change that prefers definitions over declarations.

**Next steps**: We will tell overloads apart by their parameter types, so a declaration is only replaced by a definition with matching parameters. Indexes built before the fix will be rebuilt automatically the next time they are loaded. We will report back when the fix is ready for review.

If anything above does not match what you saw, please let us know. Thank you.
