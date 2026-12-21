# Tech Debt Tracker

> Tracked across all tracks. Updated during implementation and retrospectives.

## Active

| ID | Source Track | Description | Priority | Created |
|----|------------|-------------|----------|---------|
| TD-003 | rust-rewrite-20260618 | MCP server lacks upstream `mcp.serve`'s model pre-warm (`_load_and_prewarm`) and per-source in-flight build dedup (`_IndexCache._tasks`): the session `IndexCache` sits behind one `tokio::sync::Mutex`, so concurrent tool calls serialize. Staleness is covered by fingerprint revalidation (semble#211), not a file watcher | Low | 2026-06-18 |
| TD-005 | ast-definition-symbols-20261211 | A definition tree-sitter wraps in an `ERROR` node (C++ `struct` after an unexpanded macro line) is invisible to the tags query, so its chunk counts as parsed with no definitions and loses the definition boost. Whole-chunk regex fallback was measured and reverted (ADR-0009) | Low | 2026-12-11 |
| TD-006 | call-graph-signals-20261215 | Call edges resolve by name only, so 51.4% (javascript) to 99.6% (sourcepawn) of edges are ambiguous and only unique or locally resolved names feed `covering_test`. Type- or import-aware resolution is the prerequisite for retrying a graph ranking signal (ADR-0010) | Low | 2026-12-15 |
| TD-007 | call-graph-signals-20261215 | bash, haskell, php and zig have no tags query, so they produce no graph facts and no `covering_test`; the Node SDK does not expose `covering_test` | Low | 2026-12-15 |
| TD-008 | graph-query-tools-20261215 | `impact` validates `depth`/`min_confidence`/`limit` only after loading the index, so a bad value on a cold cache builds the index before failing; the Node SDK does not expose `def`/`neighbors`/`impact` (ADR-0011) | Low | 2026-12-15 |
| TD-009 | more-receivers-20261218 | Receiver narrowing gaps after C++ out-of-line and Kotlin support (the C++ `T x(args);` locals and `.h` classes part, #297, resolved by cpp-locals-headers-20261218): Kotlin anonymous-object, nested-class, receiver-lambda, `init`/accessor scopes, text-based `vararg` detection, and C array-returning function spans (#299) | Low | 2026-12-18 |
| TD-010 | cpp-locals-headers-20261218 | C graph facts carry no body/declaration bit, so only C++ definitions replace a C++ declaration and a `.h` read through the C++ pass still counts as C; the token-based C++ header marker scan misses known C edge cases (bit-field named `public`, `::` in C23 `[[attr]]`, backslash-newline in strings/comments); `prefer_definitions` runs before `pick`, so header include evidence is lost when several same-owner C++ definitions exist | Low | 2026-12-19 |
| TD-011 | cpp-overload-signatures-20261219 | C++ signature matching compares some equivalent spellings as written (`char const*` vs `const char*`, renamed template parameters, `unsigned` vs `unsigned int`, decay under a pointer, cv on a function-pointer parameter, pointer-to-member names, `(void)` in callback types, GNU `__attribute__`, multi-dimension arrays), leaving the declaration a co-target; `prefer_definitions` is quadratic in same-name symbols (#303) | Low | 2026-12-20 |
| TD-012 | swift-method-spans-20261221 | A Swift type constructing itself from a property (`static let x = Name(...)` inside `struct Name`) is credited to the type, so the shared rule that a call never links a symbol to itself leaves it unresolved (about 300 such calls on the bench); Swift `extension`s are not graph symbols, so a computed property in one has no caller | Low | 2026-12-21 |

## Resolved

| ID | Source Track | Description | Resolved In | Date |
|----|------------|-------------|-------------|------|
| TD-001 | rust-rewrite-20260618 | Real Model2Vec embeddings (model2vec-rs) + tree-sitter AST chunking wired (was: TS stubs only) | tracks/rust-rewrite-20260618 (post-finalize) | 2026-06-18 |
| TD-002 | rust-rewrite-20260618 | Ranking pipeline wired: `search::search` runs `boost_multi_chunk_files`, `apply_query_boost` and `rerank_top_k` on the live path, with no inline stubs left (was: `ranking::{apply_query_boost, rerank_top_k}` ported but unwired) | PR #37 | 2026-06-20 |
| TD-004 | rust-rewrite-20260618 | Distribution cutover: npm and Homebrew now ship the Rust binary (`release-please.yml` runs `release-rust.yml`, then `publish-npm` and `update-homebrew-formula`; v0.1.15 released through all three) | PR #42 | 2026-12-10 |
