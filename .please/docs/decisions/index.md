# Decisions Index

> Auto-maintained by /please:plan.

| ADR | Title | Date | Status |
|-----|-------|------|--------|
| [0001](0001-native-tree-sitter.md) | Use Native Tree-sitter Bindings via `@kreuzberg/tree-sitter-language-pack` | 2026-05-28 | Superseded |
| [0002](0002-index-storage-cache-model.md) | Index Storage & Caching Model: Global `~/.csp/index/` Content-Hash Cache | 2026-06-18 | Accepted |
| [0003](0003-rewrite-in-rust.md) | Rewrite `@pleaseai/csp` from TypeScript/Bun to Rust | 2026-06-18 | Accepted (Amended) |
| [0004](0004-rust-grammar-coverage-language-pack.md) | Rust grammar coverage via `tree-sitter-language-pack` (downloaded parsers) | 2026-06-20 | Accepted (Amended) |
| [0005](0005-per-file-hash-manifest-incremental-reindex.md) | Incremental reindexing keyed on a per-file content hash (not `mtime_ns`) | 2026-09-04 | Accepted |
| [0006](0006-shimmer-sparse-retriever.md) | Shimmer learned sparse retrieval, with BM25 as the offline fallback | 2026-12-07 | Accepted |
| [0007](0007-static-grammars-in-musl-binary.md) | The musl release binary statically links a curated set of tree-sitter grammars | 2026-12-08 | Accepted |
| [0008](0008-napi-sdk-separate-package.md) | Ship the napi-rs SDK as a separate npm package, `@pleaseai/csp-sdk` | 2026-12-10 | Accepted |
| [0009](0009-ast-definition-detection.md) | Detect symbol definitions from the parse tree, with the keyword pattern as fallback | 2026-12-11 | Accepted |
| [0010](0010-call-graph-edges-and-signals.md) | Persist call-graph edges and report covering tests; ship no graph-based ranking signal | 2026-12-15 | Accepted (Amended) |
| [0011](0011-graph-query-tools.md) | Expose the call graph as def, neighbors and impact queries | 2026-12-15 | Accepted |
| [0012](0012-search-output-shaping.md) | Search output shaping: signals, span merge and snippet budget | 2026-12-15 | Accepted |
| [0013](0013-name-qualified-call-resolution.md) | Resolve calls by name and qualifier | 2026-12-17 | Accepted |
