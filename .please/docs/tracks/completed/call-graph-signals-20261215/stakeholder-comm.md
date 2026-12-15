## Acknowledgment

Hello. We have picked up the request in #132, and this is how we understand it.

**Request**: Teach csp how code connects: which functions call which, what each file imports, and which test exercises a piece of code. Use that to rank heavily used code higher, to pull in code closely tied to a strong result, and to show the test that covers each result.

**Current status**: Scoped and planned. The previous step, which records the symbols each part of the code defines, is done (#131).

**Impact**: Search results should better reflect how central a piece of code is, and agents will see the covering test for a result without a second search. The new ranking signals only ship if they hold or improve search quality on the benchmark, and indexing must stay within twice its current time. Any signal that doesn't pass is left out, and its measurements are recorded.

**Next steps**: Implementation starts now. We'll share the benchmark results with the pull request.

Let us know if any of this doesn't match what you had in mind. Thank you.

## Resolution

Hello. Here is where the request in #132 stands.

**What was asked**: Teach csp how code connects, use that to rank heavily used code higher and to pull in code tied to a strong result, and show the test that covers each result.

**What we built**: csp now records which functions call which as it indexes a project. Each search result can now name the nearest test that exercises it, so an agent sees the covering test without a second search. Results with no such test simply leave the field out.

**What we left out, and why**: We built both ranking ideas and measured them on the search-quality benchmark. Neither made a meaningful difference. The best setting of the "rank heavily used code higher" signal gained less than a tenth of a percent, and only at the very edge of its settings. The "pull in related code" signal moved four queries out of 1,251, two up and two down. We decided not to ship either, so search ranking is exactly as before. The measurements are recorded so the ideas can be revisited later with better call resolution.

**What to expect**: Search results and their order are unchanged. Results gain an optional `covering_test` field. Indexing takes about the same time, and the saved index is about 5% larger. Automatic caches are rebuilt once on first use. An index saved explicitly with `csp index --out` must be rebuilt before `--index` can load it.

**Release status**: PR #267 is in review. The change ships in the next release after it merges.

Let us know if anything here doesn't match what you need. Thank you.
