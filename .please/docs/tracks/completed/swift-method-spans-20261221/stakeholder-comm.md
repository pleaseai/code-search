## Acknowledgment

Hello. We have received your report, and here is how we understand it.

**What you reported**: In Swift code, csp's call graph sometimes says a call comes from the wrong method. A call made inside one method of a class or struct can show up as coming from a different method of the same type. When that other method has the same name as the one being called, the call is dropped entirely.

**Current status**: Reproduced. A small Swift class shows the problem every time.

**Impact**: Caller and impact lookups (`csp neighbors`, `csp impact`, and the matching MCP tools) can return the wrong callers for Swift classes, structs, extensions and protocols, or miss a caller. Search ranking is not affected.

**Next steps**: We are preparing a fix. After it lands, indexes in csp's cache are rebuilt automatically the next time they are loaded. An index you saved yourself with `csp index --out` will report a schema-version mismatch, so run `csp index` again for it.

Please let us know if anything here does not match what you saw. Thank you.

## Resolution

Hello. The problem you reported has been fixed, and here is a summary.

**What was wrong**: For Swift code, csp treated every method, initializer, deinitializer and subscript in a class, struct, enum, extension or protocol as if it covered the whole type. So one method ended up named as the caller of every call in that type, and a call whose name matched that method was dropped.

**What changed**: Each Swift method now covers only its own declaration, so a call is credited to the method it is written in. A call in a computed property goes to the enclosing class, struct, enum or protocol. In an extension or at the top level it has no caller.

**What to expect**: `csp neighbors` and `csp impact` (and the matching MCP tools) now list the right callers for Swift methods. For example, a method that calls a sibling method on the same type shows up as that sibling's caller. Indexes in csp's cache are rebuilt automatically the first time they are loaded. An index you saved yourself with `csp index --out` reports a schema-version mismatch when loaded with `--index`; run `csp index` again to rebuild it. Search results do not change.

**Release status**: The fix is in pull request #304, which is under review. It will ship in a release after it is merged.

Sorry for the trouble this caused. Please let us know if you see anything else that looks wrong. Thank you.
