# @pleaseai/csp-sdk

In-process native (napi-rs) SDK for [csp](https://github.com/pleaseai/code-search) — fast, accurate hybrid code search for agents.

This package binds the Rust `csp` core (`crates/csp`) **directly** through a Node-API addon, so JS callers run search in-process: no subprocess, no JSON round-trip, native objects back.

> **This is the library channel.** The `csp` **CLI + MCP server** ship separately as [`@pleaseai/csp`](https://www.npmjs.com/package/@pleaseai/csp) — a thin launcher that execs the standalone Rust binary (and the Homebrew formula, which needs no Node runtime). Use this SDK when you want to embed search in a Node/Bun program; use `@pleaseai/csp` to run the CLI or an MCP server. Both are built from the same `crates/csp` core ([ADR-0008](https://github.com/pleaseai/code-search/blob/main/.please/docs/decisions/0008-napi-sdk-separate-package.md)).

## Usage

```ts
import { CspIndex, ContentType } from '@pleaseai/csp-sdk'

// Build entrypoints run on a worker thread and return a Promise.
const index = await CspIndex.fromPath('./my-project', { content: [ContentType.Code] })

for (const { chunk, score } of index.search('parse config file', { topK: 5 })) {
  console.log(score.toFixed(3), chunk.location)
}

// Persist (sync) / reload (async)
index.save('./.csp-index')
const reloaded = await CspIndex.loadFromDisk('./.csp-index')

// Rebuild after edits, reusing the unchanged files of the saved index
const updated = await CspIndex.fromPath('./my-project', { content: [ContentType.Code], indexDir: './.csp-index' })
updated.save('./.csp-index')

// Related chunks (sync, per-query)
const [top] = reloaded.search('auth middleware')
reloaded.findRelated(top.chunk, { topK: 10 })

// Search several repos at once (sync). Paths come back as `<label>/<path>`.
const api = await CspIndex.fromPath('./api')
const web = await CspIndex.fromPath('./web')
const both = CspIndex.merge([{ source: './api', index: api }, { source: './web', index: web }])
both.search('auth middleware')[0].chunk.filePath // e.g. 'web/src/auth.ts'
both.sources // { api: '/abs/path/api', web: '/abs/path/web' }
```

`fromPath` / `fromGit` / `loadFromDisk` are async (`Promise<CspIndex>`) — the heavy indexing / clone / disk read runs off the Node event loop. `merge` / `search` / `findRelated` / `definitions` / `neighbors` / `impact` / `save` / `stats` are synchronous.

`merge` takes `{ source, index }` objects (`source` is the path or git URL the index was built from). Each repo's paths get a `<label>/` prefix, the label being the source's basename (`-2`, `-3`, … on a repeated name), and `sources` maps each label back to its source in merge order (empty on an index that wasn't merged; JS lists integer-like labels such as `123` first). The inputs are copied and stay usable. It throws on an empty list, the same repo twice, or indexes built with different models or sparse retrievers; `save` throws on a merged index.

`indexDir` is only read: when the index there was built with other settings (model, retriever, chunker, or `content`), `fromPath` ignores it and builds in full, and nothing is written until you call `save`. `fromGit` rejects `indexDir`.

### Call-graph queries

`definitions`, `neighbors` and `impact` answer questions about the call graph built with the index. All three are synchronous and return plain objects with camelCase fields.

```ts
// Where is it defined?
index.definitions('parseConfig')
// { name: 'parseConfig', definitions: [{ name, kind, filePath, line, startLine, endLine }] }

// Direct callers, callees, tests and imports. A target is `{ name }` or `{ filePath, line }`.
const [group] = index.neighbors({ name: 'parseConfig' }, { limit: 20 }).groups
group.callers // [{ name, kind, filePath, line, startLine, endLine, callLine, callLines, confidence }]
group.tests // callers that live in test files
group.importedBy // files that import the definition's file
index.neighbors({ filePath: 'src/config.ts', line: 2 }) // the symbol at that line

// What may break? Transitive callers, nearest first.
const { groups } = index.impact({ name: 'parseConfig' }, { depth: 2, minConfidence: 0.8, limit: 50 })
groups[0].callers // each caller also has `distance`, `test` and `via` ({ name, filePath, line })
```

- **Target**: exactly `{ name }`, or `{ filePath, line }` together. Anything else throws `Pass either name, or filePath and line.`
- **`neighbors` options**: `limit` (default 50, at least 1) caps each list.
- **`impact` options**: `depth` (1 to 10, default 3), `minConfidence` (0 to 1, default 0.8) and `limit` (default 50, at least 1, per definition). The result echoes the values it used. An out-of-range option throws, e.g. `depth must be between 1 and 10, got 0`.
- **`omitted`**: what the `limit` cut. On `neighbors` it maps a list name (`callers`, `callees`, `tests`, `imports`, `importedBy`) to the number of entries dropped, and is `{}` when nothing was cut. On an `impact` group it is a number, `0` when nothing was cut.
- **`message`**: set on a result when the target matched nothing, such as an unknown symbol. A file target outside any symbol returns its imports under `file`.

The full type surface is in [`index.d.ts`](https://github.com/pleaseai/code-search/blob/main/crates/csp-node/index.d.ts).

## Develop

This crate (`csp-node`) is a member of the workspace Cargo build. The Rust side compiles like any crate:

```bash
cargo build -p csp-node                    # compile the bindings
cargo clippy -p csp-node --all-targets -- -D warnings
```

The `.node` addon + the JS loader (`index.js`) are produced by `@napi-rs/cli`, which reads `package.json` and the colocated `Cargo.toml`:

```bash
cd crates/csp-node
bun install                # @napi-rs/cli
bun run build              # napi build --platform --release  → csp-sdk.<triple>.node + index.js
```

`bun run test` runs the Node tests in `__test__/` against the built addon (build it first, e.g. `bun run build:debug`).

`index.d.ts` is committed as the authoritative type surface; `napi build` regenerates it with the same shape. The compiled `*.node`, generated `index.js`, and per-platform `npm/` packages are gitignored.

## Publish

Cross-compilation targets mirror the binary release (`release-rust.yml`): darwin arm64/x64, linux x64/arm64-gnu + x64-musl, win32 x64. Publishing builds each target on CI, assembles the per-platform packages with `napi create-npm-dir` + `napi artifacts`, and publishes them with `npm publish` (see below). release-please keeps the version in lockstep (`crates/csp-node/package.json#version` is an `extra-files` entry).

## CI / release

Cross-compilation and publishing run in [`release-sdk.yml`](https://github.com/pleaseai/code-search/blob/main/.github/workflows/release-sdk.yml). It runs when `release-please.yml` creates a release (`workflow_call`), or by manual dispatch with `publish: true`.

1. A per-target build matrix produces the `csp-sdk.<triple>.node` artifacts. Each leg also uploads the generated JS loader (`index.js`), which is gitignored and identical for every target. The publish job takes it from any leg that built, after checking that the copies match.
2. The publish job runs `napi create-npm-dir -t .` and `napi artifacts` to place each addon in its `npm/<platform>/` package.
3. It publishes each platform package that has an addon with [`scripts/npm-publish-resumable.sh`](https://github.com/pleaseai/code-search/blob/main/scripts/npm-publish-resumable.sh) (`npm publish --access public`). The script skips a version that is already on npm and retries transient failures, so re-running a partly failed publish only publishes what is missing.
4. It sets the wrapper's `optionalDependencies` to exactly those packages at the release version. The committed `0.0.0` values are placeholders.
5. It publishes the wrapper `@pleaseai/csp-sdk` the same way, once every platform package is on npm.

Auth is npm Trusted Publishing (OIDC). A maintainer must create each package on npm once, then add a trusted publisher for `pleaseai/code-search` with the workflow `release-please.yml`, plus `release-sdk.yml` for manual-dispatch publishes. See [#184](https://github.com/pleaseai/code-search/issues/184).
