## Acknowledgment

Hello. We have received this request, and here is how we understand it.

**Request**: Let agents ask `search` (and `find_related`) for more compact output. Each result can say which ranking adjustments moved it. Nearby hits in the same file can come back as one span. A size budget can keep code for the top results and return only locations for the rest. The aim is fewer tokens and fewer follow-up file reads.

**Current status**: Specified and planned as part of the symbol and call-graph epic (#129).

**Impact**: None on existing users. Every option is off by default, and with no option set, search output and ranking stay exactly as they are today.

**Next steps**: We will build the three options, then measure each one on the retrieval-quality benchmark. Span merge and the snippet budget will ship only if they cut tokens per query without losing the first relevant hit more often. We will post the measured numbers with the change.

If any part of this does not match what you had in mind, please let us know. Thank you.

## Resolution

Hello. Here is the result of this request.

**What we found**: We built all three options and measured them on the retrieval-quality benchmark (1,251 queries), both with full code and with the 10-line snippet cap that MCP clients use by default.

**What we changed**: `search` and `find_related` can now list, for each result, the ranking adjustments that moved it. Turn it on with `--signals` on the CLI or `signals: true` on the MCP tools. It adds about 89 tokens per query.

The other two options did not meet the bar we set before measuring, so they are not included:

- Merging nearby hits in one file into a single span cost more tokens with full code, though it saved tokens under the 10-line cap.
- Every snippet budget we tested cut tokens sharply, but the first relevant hit lost its code more often.

The full numbers are in ADR-0012.

**What you should expect**: Nothing changes unless you turn on the new option. With no option set, search results, their order and their output are exactly as before.

If you would like one of the rejected options revisited, for example span merge under the 10-line cap only, please let us know. Thank you.
