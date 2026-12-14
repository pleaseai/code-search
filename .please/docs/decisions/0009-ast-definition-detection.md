# ADR 0009 — Detect symbol definitions from the parse tree, with the keyword pattern as fallback

- **Status**: Accepted
- **Date**: 2026-12-11
- **Deciders**: csp maintainers
- **Context**: [Issue #131](https://github.com/pleaseai/code-search/issues/131) (Epic [#129](https://github.com/pleaseai/code-search/issues/129)); track `ast-definition-symbols-20261211`
- **Builds on**: [ADR 0003](0003-rewrite-in-rust.md) (upstream semble is the parity oracle), [ADR 0004](0004-rust-grammar-coverage-language-pack.md) (grammars from `tree-sitter-language-pack`), [ADR 0005](0005-per-file-hash-manifest-incremental-reindex.md) (incremental reindex contract)

## Context

Upstream semble decides whether a chunk *defines* a queried symbol with a regex: a definition
keyword (`class`, `def`, `fn`, `func`, `struct`, `enum`, `trait`, `type`, …, plus SQL DDL)
followed by the name. That decision drives the ×3 symbol-definition boost, its ×1.5 stem
variant, and the ×0.5 embedded-symbol boost for natural-language queries. The regex has two
failure modes:

- **False positives**: `class Foo` inside a string literal or comment counts as a definition.
- **False negatives**: definitions without a listed keyword never count, for example
  `const fetchUser = async () => …` in JavaScript/TypeScript, and neither do forms where
  something sits between the keyword and the name, such as Kotlin's generic
  `fun <T> withTimeout`.

csp already parses a file with tree-sitter to find chunk boundaries whenever a usable grammar
is available, and the language pack bundles a `tags.scm` query for many of those grammars,
which captures definitions as `@definition.<kind>` / `@name`. Languages without a usable
grammar or query keep the keyword pattern.

## Decision

1. **Extract definitions during chunking.** `chunking::core::try_chunk_with_definitions` runs
   the grammar's tags query on the tree it already parsed and assigns each definition to the
   chunk that contains its name (`Definition { name, kind, line }`). Kinds kept: class,
   constructor, enum, extension, function, interface, macro, method, mixin, module, namespace,
   object, struct, trait, type, union.
   - TypeScript/TSX run the JavaScript query plus tree-sitter-typescript's own `tags.scm`
     (vendored verbatim), which is how that grammar composes its tags upstream.
   - csp appends small supplement queries (`chunking/queries/csp-<lang>.scm`) for definition
     forms the keyword pattern recognises but the bundled query misses: TypeScript
     `type`/`enum`/`namespace`, Java `enum`/`record`/`@interface`, Scala abstract `def`, C#
     `struct`/`enum`/`record`/`namespace`, C++ `namespace`. For code that parses cleanly,
     extraction should never know less than the fallback it replaces; definitions inside a
     parse error are the known exception (see Consequences).
2. **Three states per chunk.** Not extracted (no tags query for the language, a query that
   fails to compile, or line-fallback chunking) → `None`, and the ranking uses upstream's
   keyword regex exactly as before. Parsed with no definitions → `Some([])`, no definition
   boost. Parsed with definitions → `Some([...])`, which match the queried symbol by exact name
   or by the last segment of a `.`/`::`-qualified name.
3. **Multipliers stay** ×3 / ×1.5 / ×0.5. Only the "does this chunk define it" decision changes.
4. **Persistence.** Definitions are stored on each `chunks.json` entry next to `ChunkDict`, not
   inside it. `INDEX_SCHEMA_VERSION` goes 5 → 6, so every schema-5 cache rebuilds. CLI, MCP and
   SDK output do not change.
5. **Symbol-level candidates are rejected** (see Alternatives considered).

## Alternatives considered

- **Language-pack `process()`**: rejected because it parses every file a second time.
- **A hand-written node-kind table per language**: rejected because it duplicates what each
  grammar's own `tags.scm` already encodes, and csp would have to maintain it for every grammar.
- **Symbol-level candidates** (each definition of at most 80 lines, plus its leading comments,
  as its own chunk): measured and rejected (numbers under Measurements).
- **Regex fallback for chunks that overlap a parse error**: measured and reverted (see
  Consequences, known limitation).

## Measurements

Full corpus (63 repos, 19 languages), release builds, back to back. Two runs of each build are
byte-identical. The `regex-defs` benchmark variant drops the extracted definitions after
indexing, which reproduces the pre-#131 baseline byte for byte on the new build.

| NDCG@10 | regex boost (before) | AST boost (adopted) | Δ |
|---|---:|---:|---:|
| overall (unrounded) | 0.857212 | 0.857166 | −0.000046 |
| symbol | 0.9499 | 0.9533 | +0.0034 |
| architecture | 0.8046 | 0.8036 | −0.0010 |
| semantic | 0.8555 | 0.8552 | −0.0003 |
| mean result tokens | 1973 | 1964 | −9 |

By language: cpp +0.0211, csharp +0.0061, typescript −0.0045, kotlin −0.0062, elixir −0.0065,
java −0.0111; the other 13 languages are unchanged. Summed indexing time was 24–33 s against
31 s (noise-dominated, far below the 2× budget). The saved index grows 1.5% (509.6 vs
502.1 MiB).

The overall deficit is real (the builds are deterministic) but negligible, and the user
accepted it in exchange for the precision gain. The remaining per-query losses are the
intended semantics rather than extraction defects. For example, an embedded `toString` now
matches every Java `toString` method. Kotlin's generic `withTimeout` is now a definition.
In ecto and zod, two files define the same name and their order changes.

Symbol-level candidates on the same build: overall 0.8549, symbol 0.9670, architecture
0.7971, semantic 0.8515, mean result tokens 2176 (+11%), saved index 619 MiB (+22%). The
adoption rule required NDCG@10 to rise without tokens rising, so the mode was removed.

## Consequences

- csp diverges from upstream here on purpose: `.please/docs/references/semble.md` §4.3, §4.12
  and §6.1 record it. Upstream remains the oracle for everything else, and the keyword
  fallback keeps upstream behaviour for languages without a tags query (bash, php, haskell, zig,
  and every other grammar the pack ships no query for).
- **Known limitation**: tree-sitter wraps a definition it cannot parse in an `ERROR` node,
  where the tags query cannot see it. A C++ `struct` that follows an unexpanded macro line
  (`NLOHMANN_JSON_NAMESPACE_BEGIN`) is one example. Such a chunk counts as "parsed, no
  definitions". Treating chunks that overlap an `ERROR`/`MISSING` node as not extracted fixed
  that case but lowered overall NDCG@10 to 0.856455, because macro-heavy C++ (abseil, fmt)
  regained the regex false positives. That change was reverted.
- Adding a definition form means extending a supplement query (with a test that it compiles
  and captures). A supplement that fails to compile disables extraction for that language, so
  the test is mandatory.
- `Chunk` gains a public `definitions` field. Library users who build `Chunk` literals must
  add `definitions: None`.
