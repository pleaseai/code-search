## Acknowledgment

Hello. We've picked up your request, and here is how we understand it.

**Request**: Let agents and command-line users ask csp directly where a symbol is defined, what it calls and is called by, and what might break if it changes, instead of piecing that together from search results.
**Current status**: Scoped and planned; implementation is next.
**Scope**: Three new queries, `def`, `neighbors` and `impact`, available as MCP tools, CLI subcommands and library methods. They use the call graph csp already builds, so existing search results and ranking don't change, and existing indexes don't need rebuilding.
**Next steps**: We'll build and test the three queries, update the agent guidance and docs, and follow up when a pull request is ready for review.

Not included this round: bindings in the Node SDK, and smarter call matching (for example, telling apart methods of the same name on different classes).

Let us know if anything here doesn't match what you need. Thank you.

## Resolution

Hello. The three graph queries you asked for are built and ready for review.

**What was missing**: csp already knew which functions call which, but only used that to show a covering test next to search results. Agents had to search and read files to answer "where is this defined", "what calls this" or "what breaks if I change this".
**What we built**: Three queries, `def`, `neighbors` and `impact`, available as MCP tools, `csp` subcommands and library methods. They take a symbol name or a file and line, and return definitions, direct callers, callees, tests and imports, or the transitive callers up to a depth you choose, with each link's confidence and test callers marked.
**How to check it**: Run `csp def <name>`, `csp neighbors --name <name>` or `csp impact --name <name>` in a project, or call the MCP tools of the same names. Search results and ranking are unchanged, and existing indexes work without a rebuild.
**Release status**: Pull request #268 is in review. The queries ship in the next release after it merges.

Call matching is still by name only, so a common name can link to the wrong function, and the Node SDK doesn't expose these queries yet. Let us know if anything doesn't work as you expect. Thank you.
