## Resolution report

Hello. The change requested in #131 is ready for review.

**What the problem was**: when you searched for a symbol name, csp guessed which results *define* it by looking for words like `class` or `def` in front of the name. That guess was fooled by the same words inside strings or comments, and it missed definitions written without one of those words, such as `const fetchUser = async () => …`.

**How it was solved**: csp now reads definitions from the same syntax tree it already builds when it splits files into chunks. Languages that csp cannot parse this way keep the old behaviour. Search output (CLI, MCP and SDK) looks exactly as before.

**What to expect**: symbol searches rank the defining code slightly better than before. Overall search quality on the benchmark is effectively unchanged (0.8572 either way at four decimals). Your automatic index cache rebuilds once the first time you search after upgrading. An index you saved yourself with `csp index --out` must be rebuilt with that command before `--index` can load it again.

**Release status**: PR #265 is in review. The change ships in the next release after it is merged.

If you notice a symbol search that got worse, please let us know. Thank you.
