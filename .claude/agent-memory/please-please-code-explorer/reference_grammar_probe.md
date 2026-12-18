---
name: reference-grammar-probe
description: How to dump tree-sitter parse trees / find bundled tags queries for csp's grammars when no node-types.json is on disk
metadata:
  type: reference
---

csp's grammars come from `tree-sitter-language-pack =1.9.1`. No `node-types.json` is shipped anywhere on disk.

The paths and toolchain name below are from a macOS (x86_64) machine. On Linux or Windows the parser cache and the rustup toolchain directory differ (`rustup which --toolchain 1.94.1 cargo` finds the toolchain).

- Bundled tags queries: `target/rust-1.94.1/debug/build/tree-sitter-language-pack-*/out/_parsers/parsers/<lang>/queries/tags.scm` (also embedded in `queries_generated.rs` beside it). Pack grammar pins are in the crate's `language_definitions.json` (kotlin = fwcd/tree-sitter-kotlin rev c8ac3d26).
- Parser dylibs are cached at `~/Library/Caches/tree-sitter-language-pack/v1.9.1/libs/`.
- To see real node kinds and field names: make a scratch crate in /tmp with `tree-sitter = "0.26"` and `tree-sitter-language-pack = "=1.9.1"`, build with `PATH=~/.rustup/toolchains/1.94.1-x86_64-apple-darwin/bin:$PATH CARGO_TARGET_DIR=/tmp/x cargo build --offline` (about 45 s), then call `get_language(name)` and walk the tree printing `field_name_for_child`. Delete it afterwards.
- A built debug `csp` (`target/rust-1.94.1/debug/csp def <name> <dir>`) is a quick way to see symbol kind and start/end lines for a scratch source dir.

**Why:** answering "what node does the grammar use for X" otherwise means guessing from highlights.scm.
**How to apply:** Kotlin grammar has no field names (match children by position); one-line bodies such as `interface I { fun g() }` or `object O { fun f() {} }` parse wrongly, so test sources should be multi-line.
