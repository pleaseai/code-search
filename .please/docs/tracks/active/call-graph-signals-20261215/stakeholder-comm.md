## Acknowledgment

Hello. We have picked up the request in #132, and this is how we understand it.

**Request**: Teach csp how code connects: which functions call which, what each file imports, and which test exercises a piece of code. Use that to rank heavily used code higher, to pull in code closely tied to a strong result, and to show the test that covers each result.

**Current status**: Scoped and planned. The previous step, which records the symbols each part of the code defines, is done (#131).

**Impact**: Search results should better reflect how central a piece of code is, and agents will see the covering test for a result without a second search. The new ranking signals only ship if they hold or improve search quality on the benchmark, and indexing must stay within twice its current time. Any signal that doesn't pass is left out, and its measurements are recorded.

**Next steps**: Implementation starts now. We'll share the benchmark results with the pull request.

Let us know if any of this doesn't match what you had in mind. Thank you.
