## Acknowledgment

Hello. We have received your report, and here is how we understand it.

**What you reported**: In Swift code, csp's call graph sometimes says a call comes from the wrong method. A call made inside one method of a class or struct can show up as coming from a different method of the same type. When that other method has the same name as the one being called, the call is dropped entirely.

**Current status**: Reproduced. A small Swift class shows the problem every time.

**Impact**: Caller and impact lookups (`csp neighbors`, `csp impact`, and the matching MCP tools) can return the wrong callers for Swift classes, structs, extensions and protocols, or miss a caller. Search ranking is not affected.

**Next steps**: We are preparing a fix. After it lands, existing Swift indexes are rebuilt automatically the next time they are loaded, so you won't need to do anything.

Please let us know if anything here does not match what you saw. Thank you.
