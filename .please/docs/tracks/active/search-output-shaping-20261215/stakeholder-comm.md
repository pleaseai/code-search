## Acknowledgment

Hello. We have received this request, and here is how we understand it.

**Request**: Let agents ask `search` (and `find_related`) for more compact output. Each result can say which ranking adjustments moved it. Nearby hits in the same file can come back as one span. A size budget can keep code for the top results and return only locations for the rest. The aim is fewer tokens and fewer follow-up file reads.

**Current status**: Specified and planned as part of the symbol and call-graph epic (#129).

**Impact**: None on existing users. Every option is off by default, and with no option set, search output and ranking stay exactly as they are today.

**Next steps**: We will build the three options, then measure each one on the retrieval-quality benchmark. Span merge and the snippet budget will ship only if they cut tokens per query without losing the first relevant hit more often. We will post the measured numbers with the change.

If any part of this does not match what you had in mind, please let us know. Thank you.
