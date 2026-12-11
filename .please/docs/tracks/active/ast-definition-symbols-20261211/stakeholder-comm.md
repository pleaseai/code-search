## Acknowledgment

Hello. We've picked up your request (#131) and want to confirm how we understand it.

**Request**: When someone searches for a symbol by name, csp should recognize the place where that symbol is actually defined more reliably. Today it can mistake a mention inside a string or comment for a definition, and it can miss definitions written in styles it doesn't look for. We'll also test whether searching whole symbols, with their doc comments, gives better results than today's fixed-size pieces of code.

**Current status**: The scope is written up and approved for planning. Work hasn't started yet.

**Impact**: Symbol lookups should find definitions more accurately. The change only ships if search quality doesn't go down on our benchmark (overall and for symbol searches) and indexing stays within twice today's time. Whole-symbol results are adopted only if they improve quality without making results longer to read. Existing cached indexes will rebuild once, automatically, after the update.

**Next steps**: We'll plan the work, measure it against the benchmark, and report the results, including the numbers if whole-symbol results are rejected.

Let us know if any of this doesn't match what you had in mind. Thank you.
