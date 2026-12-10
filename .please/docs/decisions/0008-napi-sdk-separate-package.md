# ADR 0008 — Ship the napi-rs SDK as a separate npm package, `@pleaseai/csp-sdk`

- **Status**: Accepted
  - This ADR records a decision that was already implemented in [#56](https://github.com/pleaseai/code-search/pull/56) (2026-06-23). Until now it lived only in `CLAUDE.md` ("SDK packaging decision").
- **Date**: 2026-12-10
- **Deciders**: csp maintainers
- **Amends**: [ADR 0003](0003-rewrite-in-rust.md), for its library contract ("Library contract: defer, keep the seam") only
- **Relates to**: [ADR 0001](0001-native-tree-sitter.md) (its rule that a new NAPI dependency needs its own ADR)

## Context

ADR 0003 dropped the JS-importable library API (`import { CspIndex }`) for the Rust rewrite. It
kept the `csp` core crate as the seam a napi-rs layer could later sit on, and rejected napi-rs as
the *primary* artifact because that conflicts with single-binary distribution.

From the first Rust release (0.1.0, [#41](https://github.com/pleaseai/code-search/pull/41)) until
[#56](https://github.com/pleaseai/code-search/pull/56), the only package on npm was the
`@pleaseai/csp` CLI and MCP launcher, so Node code could reach csp only by running it as a
separate process. The TypeScript implementation had a JS `CspIndex` API, but it was never
published ([#42](https://github.com/pleaseai/code-search/pull/42) marked it private). The SDK exists so
JS callers can search in-process: no subprocess, no JSON round-trip, native objects back
(`crates/csp-node/README.md`).

Two earlier constraints bear on how it ships:

- [ADR 0001](0001-native-tree-sitter.md), written for the TypeScript line, required any further
  NAPI / node-gyp dependency to get its own ADR. The SDK is a NAPI add-on.
- `npm/` is the Biome-style launcher for the standalone Rust binary. On non-Windows installs, its
  postinstall (`npm/csp/install.js`) copies the resolved platform binary over the `bin/csp.js`
  Node launcher, so `.bin/csp` execs native code with no Node process on the hot path. On
  Windows, when postinstall is skipped, or when the copy fails, the Node launcher stays as the
  fallback. The Homebrew formula installs the same binary and needs no Node runtime at all
  (`CLAUDE.md`).

## Decision

**Ship the napi-rs bindings as their own npm package, `@pleaseai/csp-sdk`, built from
`crates/csp-node` over the shared `crates/csp` core. Keep `npm/` as the standalone-binary launcher
and do not convert it to napi.**

- `crates/csp-node` holds the `#[napi]` bindings. It is a workspace member with
  `publish = false`; only its npm package ships.
- The SDK surface mirrors the README library contract around `CspIndex`. Calls that build or load
  an index (`fromPath`, `fromGit`, `loadFromDisk`) are async and run on the libuv worker pool;
  calls on a built index (`search`, `findRelated`, `save`, `stats`, and the later multi-repo
  `merge` and `sources` from [#213](https://github.com/pleaseai/code-search/pull/213)) are sync.
  `inner` is held behind `Arc` so a later move to async stays cheap. `index.d.ts` is the complete
  surface.
- `@pleaseai/csp` (CLI + MCP, `npm/`) and `@pleaseai/csp-sdk` (in-process library) are separate
  distribution channels. Both build from the one `crates/csp` core.

## Consequences

### Positive

- Node and Bun programs embed csp search in-process and get native objects back.
- The standalone binary (Homebrew, GitHub Releases, `cargo install`) keeps the no-runtime install
  that ADR 0003 chose. The npm launcher still needs Node or Bun to install, and keeps its
  copy-over-shim startup path untouched.
- Search behavior cannot drift between channels, because both use the same `crates/csp` core.

### Negative

- A second release pipeline to maintain. `.github/workflows/release-sdk.yml` cross-compiles the
  addon for six targets (darwin arm64/x64, linux x64/arm64-gnu, linux x64-musl, win32 x64),
  assembles per-platform packages (`@pleaseai/csp-sdk-*`) with `napi create-npm-dir` and
  `napi artifacts`, and publishes them, then the wrapper, with npm Trusted Publishing (OIDC).
  `release-please.yml` calls it on each release.
- Seven npm packages (the wrapper plus six platform packages) each need a trusted publisher set up
  on npm by a maintainer before publishing works. That setup is still open in
  [#184](https://github.com/pleaseai/code-search/issues/184).
- The addon's type surface has to be kept in step with the build. `index.d.ts` is committed as the
  authoritative type surface, and the `sdk-node` job in `.github/workflows/rust.yml` builds the
  addon, fails if the exports in the committed `index.d.ts` differ from the generated ones, and
  runs the Node tests in `crates/csp-node/__test__/`.

### Neutral

- release-please keeps the SDK version in lockstep with the rest of the repo
  (`crates/csp-node/package.json#version` is an `extra-files` entry).
- The napi crates (`napi`, `napi-derive`, `napi-build`) are used only by `crates/csp-node`; the
  core and the CLI do not depend on them.

## Alternatives considered

- **Convert the `npm/` launcher to napi, so one package serves the CLI, MCP and library.**
  Rejected: the launcher would then need a Node runtime on the CLI hot path and would lose the
  copy-over-shim startup and the no-runtime Homebrew story (`CLAUDE.md`).
- **Keep deferring the JS library API (ADR 0003's position).** ADR 0003 left this open until real
  demand appeared. #56 added the SDK; neither it nor the repo records what demand prompted that.
  _TODO: record the demand that ended the deferral, if a maintainer knows it._

## References

- `CLAUDE.md` — "SDK packaging decision: keep the two distribution channels separate"
- `crates/csp-node/README.md`, `crates/csp-node/package.json`, `crates/csp-node/index.d.ts`
- `.github/workflows/release-sdk.yml`, `.github/workflows/rust.yml` (`sdk-node` job)
- [#56](https://github.com/pleaseai/code-search/pull/56) — removed the TypeScript implementation and added the SDK
- [#185](https://github.com/pleaseai/code-search/pull/185) — fixed the SDK publish (no double platform publish, ship `index.js`)
- [#184](https://github.com/pleaseai/code-search/issues/184) — npm trusted-publisher setup for the SDK packages
