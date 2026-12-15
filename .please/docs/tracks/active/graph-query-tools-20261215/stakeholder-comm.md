## Acknowledgment

Hello. We've picked up your request, and here is how we understand it.

**Request**: Let agents and command-line users ask csp directly where a symbol is defined, what it calls and is called by, and what might break if it changes, instead of piecing that together from search results.
**Current status**: Scoped and planned; implementation is next.
**Scope**: Three new queries, `def`, `neighbors` and `impact`, available as MCP tools, CLI subcommands and library methods. They use the call graph csp already builds, so existing search results and ranking don't change, and existing indexes don't need rebuilding.
**Next steps**: We'll build and test the three queries, update the agent guidance and docs, and follow up when a pull request is ready for review.

Not included this round: bindings in the Node SDK, and smarter call matching (for example, telling apart methods of the same name on different classes).

Let us know if anything here doesn't match what you need. Thank you.
