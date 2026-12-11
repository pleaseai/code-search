# ADR 0005 — Incremental reindexing keyed on a per-file content hash (not `mtime_ns`)

- **Status**: Accepted
- **Date**: 2026-09-04
- **Deciders**: csp maintainers
- **Context**: [Issue #84](https://github.com/pleaseai/code-search/issues/84) — parity with upstream semble [#225](https://github.com/MinishLab/semble/pull/225) (partial / incremental reindexing)
- **Builds on**: [ADR 0002](0002-index-storage-cache-model.md) (global `~/.csp/index/` content-hash cache)

## Context

Upstream semble #225 added **partial reindexing**: when a cached index is stale, only the files
that changed since it was built are re-chunked and re-embedded; unchanged files keep their
chunks, their rows in the vector matrix, and their BM25 postings. Upstream detects change per
file with `mtime_ns` recorded in a `files` manifest (`{mtime_ns, start, count}`), rebuilt the
sparse side around an own incremental `BM25` class (`add_document` / `remove_document` /
`set_doc_order`, JSON persistence of per-document term counts + document order), and
validates the cached artifacts' alignment in `load_previous_for_incremental` before reusing them.

Before this decision csp rebuilt the **whole** index whenever the whole-tree content hash in the
manifest mismatched the live tree (ADR 0002). csp never used mtimes: the cache-validity oracle
is a sha256 over `(path, bytes)` of every indexable file, chosen in ADR 0002 because mtimes are
unreliable across `git checkout`, copies, CI caches, and container mounts.

## Decision

Port the incremental machinery from #225, but key the per-file manifest on a **per-file content
hash** instead of `mtime_ns`:

- `IndexManifest.files: {indexed_path → {hash, start, count}}` where `hash` is the sha256 (hex)
  of the file bytes at index time (`indexing::cache::sha256_hex`). `start`/`count` are the
  file's chunk range in the global chunk list, exactly as upstream.
- The whole-tree `contentHash` stays as the **fast path**: when it matches, the cache is loaded
  as before with no per-file work. Only on a mismatch does `load_or_build_index` call
  `load_previous_for_incremental` and seed `CspIndex::from_path_with_previous` with the
  previous chunks / vectors / manifest / BM25 index.
- `create_index_from_path` reads every file once (it already had to for the whole-tree hash),
  hashes it, and reuses the previous rows when the hash matches the manifest entry; otherwise it
  re-chunks, re-embeds, and replaces that file's BM25 postings. Files missing from the new walk
  have their postings removed. Rows are **moved** out of the previous index (no vector copies),
  and reused rows are not re-normalised, so they stay bit-identical.
- `Bm25Index` becomes the id-keyed incremental index from upstream `bm25.py` with stable chunk
  ids `"{indexed_path}:{slot}"` (`indexing::types::make_chunk_id`). `bm25.json` now persists
  `{version: 2, documents, docOrder}`; postings are rebuilt on load, and a document order that
  does not describe exactly the persisted documents is rejected.
- `INDEX_SCHEMA_VERSION` is bumped to **2**. `load_from_disk` rejects any other version (it
  already did) and additionally rejects component count mismatches between chunks, vectors, and
  the BM25 document order. `load_previous_for_incremental` fails closed on any structural
  inconsistency (missing/empty `files`, non-tiling or overlapping ranges, chunk paths that do
  not match their range, BM25 order ≠ manifest-derived ids, model/chunk-size/schema mismatch),
  so a full rebuild is always the fallback.

## Alternatives considered

1. **`mtime_ns` like upstream** — rejected: it contradicts the ADR 0002 oracle and would make
   the per-file decision disagree with the whole-tree decision (a `git checkout` that restores
   identical bytes bumps mtimes and would force needless re-embedding; a same-second edit could
   be missed). One oracle, one answer.
2. **Reuse the whole-tree hash only (status quo)** — rejected: any single-file edit re-embeds
   the entire repository, which is the cost #225 exists to remove.
3. **Store per-file hashes only, drop the whole-tree hash** — rejected: the whole-tree hash is a
   single string compare on the hit path and avoids loading chunks/vectors/BM25 at all when
   nothing changed; keeping both costs one extra hex string per file in the manifest.

## Consequences

- A stale cache now costs roughly `O(changed files)` embedding work plus one hash pass over the
  tree, instead of a full re-embed. The hit path is unchanged.
- Existing v1 caches are rebuilt once (schema bump), then benefit from incremental reuse.
- BM25 **scoring** (updated by [#97](https://github.com/pleaseai/code-search/issues/97),
  2026-12-09): `Bm25Index::get_scores` weights each query term by its query count, as
  upstream's last BM25 scorer does (`bm25.py` at `22a6c4c^`), and keeps the Lucene IDF with
  the `(k1+1)` numerator. Upstream's class dropped that factor, but it is a global constant and
  so rank-neutral; it is the only remaining csp adaptation (semble.md §6.1 item 10). When this
  ADR was written csp still de-duplicated query terms, which ordered documents differently from
  upstream for queries with a repeated token; #97 closed that parity gap.
- Git sources (`from_git`) are URL+ref keyed and never take the incremental path, matching
  upstream (which only seeds `from_path`).

## Amendment — chunker fingerprint and missing-grammar re-chunk (2026-12-08, [#94](https://github.com/pleaseai/code-search/issues/94))

Per-file reuse keyed on bytes alone kept stale chunks when the bytes stayed the same but the
chunker did not: a chunking-heuristic fix, a `tree-sitter-language-pack` upgrade, a musl build
that now compiles grammars in ([ADR 0007](0007-static-grammars-in-musl-binary.md)), or a grammar
that was not downloaded yet when the file was indexed offline
([ADR 0004](0004-rust-grammar-coverage-language-pack.md)). Two keys close that gap:

- **`chunkerFingerprint`** (manifest, `indexing::grammars::chunker_fingerprint`): sha256 of
  `CHUNKER_VERSION` (`chunking/source.rs`; bump it whenever unchanged input can chunk
  differently), `LANGUAGE_PACK_VERSION` (the crate is pinned with `=`; a test checks the
  constant against `Cargo.lock`), and the csp languages whose grammar is compiled into the
  binary. `manifest_compatible` fails closed when it differs, so both `try_reuse` and
  `load_previous_for_incremental` reject the cache and it is rebuilt in full. Grammars
  downloaded at runtime are deliberately not part of it: a download must not rebuild every
  cache, and the per-file key below covers them.
- **`files.<path>.missingGrammar`** (`FileManifestEntry.missing_grammar`, omitted when unset):
  the language whose pack grammar could not be loaded, so the file was line-chunked. It is set
  only for that cause (`core::AstFailure::NoGrammar`), not for files without a pack language
  (covered by the fingerprint) or for a parse failure (deterministic for the same grammar).

**Rule for a `missingGrammar` file.** Its grammar counts as available when it loads from a
registry that never downloads: compiled in, or already in the language pack's on-disk cache
and loadable (`grammars::grammar_available_offline`). A downloaded library that cannot be
loaded, such as a glibc grammar under the static musl binary, is not available, so such files
are not re-chunked on every run. The check runs once per language per index build or reuse
check (`files_to_rechunk`), before the walk, and never touches the network, so the query path
stays offline. When the grammar is available, the file is re-chunked even though its hash
matches; otherwise its rows and its `missingGrammar` are carried over and it is checked again
next time. `try_reuse` applies the same check, so an unchanged tree also rebuilds (incrementally)
once a grammar it lacked becomes available. A grammar is downloaded only when csp chunks a new
or changed file of that language, as before; a fallback file that is merely reused never
triggers a download.

`INDEX_SCHEMA_VERSION` goes 3 → 4 instead of defaulting the new fields, so every existing cache
rebuilds once. A missing `chunkerFingerprint` alone would already force that rebuild in a new
binary; the bump is for the other direction. An older csp (schema 3) ignores unknown keys, so
without the bump it would reuse a new cache and, on its next incremental rebuild, write the
manifest back without `chunkerFingerprint` or `missingGrammar`. The bump makes it reject the
cache instead. Old caches are rebuilt in place under the same cache key, so no orphan entry is
left behind.

## Amendment — persisted per-file sizes (2026-12-09, [#93](https://github.com/pleaseai/code-search/issues/93))

Token-savings telemetry needs each returned file's UTF-16 length (`file_chars`; its size in
bytes since the #243 amendment below). It used to be
read lazily from the source at search time (#92), which drifted from the indexed content once the
source changed and was unavailable for a git index reloaded from cache or a moved source.

- **`files.<path>.chars`** (`FileManifestEntry.chars`, omitted when unset): the UTF-16 length of
  the file's lossily decoded text (bytes since #243, see below), computed while the indexer reads
  the file to hash it. It is recorded for every file, reused ones included, so an incremental rebuild refreshes all entries,
  updates changed files and drops removed ones with the rest of the manifest.
- **Why the manifest:** the size is per-file metadata keyed exactly like the hash it describes,
  and `manifest.json` is written last by `save`, after the chunks, sparse index and vectors. A
  separate file could be left out of step with them by an interrupted write; a field in
  `chunks.json` would repeat the size on every chunk.
- **No schema bump.** Schema 5 (#168) is unreleased, so it is extended in place. A schema-5
  manifest without `chars` (a dev build between #208 and #93) still loads; its files have no size
  and report `file_chars` 0 until the index is rebuilt. Such a build ignores the new key, so on
  its own incremental rebuild it writes the manifest back without sizes; the same entries are
  sized again by the next rebuild from a current build.
- `FileSizes` is now the captured map plus a merged index's parts; the lazy read, its path guards
  and its `Mutex` memo are gone.

## Amendment — unit of `chars` (2026-12-11, [#243](https://github.com/pleaseai/code-search/issues/243))

The #93 amendment took its unit, UTF-16 code units, from the removed TypeScript port (JS
`String.length`), not from upstream. Upstream semble sizes a file with `st_size` in
`_compute_file_sizes` (bytes) and counts a snippet with `len()` in `save_search_stats` (code
points), so csp recorded different `file_chars`/`snippet_chars` for non-ASCII text and its
savings ratio drifted from upstream's. Both now match upstream:

- **`files.<path>.chars`** is the file's size in bytes: the length of the raw bytes the indexer
  already reads to hash the file. It no longer depends on how the text decodes.
- **`snippet_chars`** (in `~/.csp/savings.jsonl`, not in the manifest) counts code points. A
  snippet capped by `max_snippet_lines` counts like upstream's
  `len("\n".join(content.splitlines()[:n]))`, using the line splitter that caps the delivered
  snippet.
- **No schema bump.** Schema 5 is still unreleased, so the field's meaning changes in place. An
  index built by an earlier dev build keeps UTF-16 sizes until its next rebuild; every rebuild,
  incremental or full, re-sizes all entries.
- **No migration of `savings.jsonl`.** Records written before the change keep the old unit and
  are summed with new ones as they are; the two agree for ASCII text.
- The cache key's content hash still folds in a `"<utf16-len>:<path>"` prefix
  (`indexing::cache`). That is a hash input, not telemetry, and stays frozen.
