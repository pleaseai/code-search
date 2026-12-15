# Tech Stack — `@pleaseai/csp`

> Deliberate technology choices and their rationale. Changes here precede implementation per `workflow.md`.
> Versions live in the files named below; this page says where each choice is pinned rather than copying numbers
> that drift.

csp is a Rust port of [MinishLab/semble](https://github.com/MinishLab/semble). The TypeScript/Bun implementation
that used to live in `src/` was removed after the rewrite ([ADR-0003](../decisions/0003-rewrite-in-rust.md)). The
Python upstream is the behavioral reference for the port.

## Language & Toolchain

| Layer | Choice | Rationale |
|-------|--------|-----------|
| Language | **Rust**, edition 2021 (`[workspace.package]` in `Cargo.toml`) | One self-contained binary with no Node/Bun runtime, faster indexing, and first-class crates for the core dependencies ([ADR-0003](../decisions/0003-rewrite-in-rust.md)). |
| Toolchain | Channel **1.94.1** with `rustfmt` + `clippy`, pinned in `rust-toolchain.toml` | `rust-toolchain.toml` is the only owner of the Rust channel; `mise.toml` deliberately does not pin `rust`. |
| Workspace | Cargo workspace: `crates/csp`, `crates/csp-node`, `benchmarks` | `crates/csp` is the library plus the `csp` binary (`src/bin/csp/`, behind the default-on `cli` feature), published to crates.io as `code-search-please` because `csp` is taken; the lib name stays `csp`. `crates/csp-node` is the napi-rs SDK. `benchmarks` is `csp-bench`, the unpublished NDCG@10 retrieval-quality harness. |
| Release profile | `lto = true`, `codegen-units = 1`, `strip = true` (`[profile.release]` in `Cargo.toml`) | Single small binary, per ADR-0003's first motivation. |
| Dev tool manager | **mise** (`mise.toml`) pins `node`, `bun`, `hk`, and `mbx` | One command (`mise install`) provisions the JS tooling, the git hooks, and the Cargo build cache CLI. On Intel macOS, `hk` and `mbx` build from crates.io because their release archives have no darwin-x64 binary. |
| JS runtime (tooling only) | Bun ≥ 1.3.10 / Node ≥ 22 (`engines` in `package.json`); dev versions pinned in `mise.toml` and `packageManager` | Used only for repo lint/typecheck, the `npm/` launcher, the SDK build, and the docs site. No implementation code is JavaScript. |

## Core Dependencies

Declared in `[workspace.dependencies]` in `Cargo.toml` and opted into by `crates/csp/Cargo.toml`, except `tree-sitter-language-pack`, which `crates/csp/Cargo.toml` pins directly.

| Concern | Choice | Rationale |
|---------|--------|-----------|
| Dense embeddings | **`model2vec-rs`** | The official MinishLab Rust port of Model2Vec, the same embeddings semble uses. This was the deciding factor for the rewrite ([ADR-0003](../decisions/0003-rewrite-in-rust.md)). |
| Sparse retrieval | **Shimmer** learned sparse model, read through **`hf-hub`** + **`safetensors`**; in-house **BM25** as the offline fallback | Matches upstream semble #341. `model2vec-rs` has no sparse support, so csp fetches the model and reads its CSR codes itself; BM25 covers machines that can't download it ([ADR-0006](../decisions/0006-shimmer-sparse-retriever.md)). |
| AST chunking | **`tree-sitter`** + **`tree-sitter-language-pack`** (pinned exactly in `crates/csp/Cargo.toml`) | Upstream-parity grammar coverage. Every build except the musl release binary downloads parsers on first use; a language with no grammar falls back to line chunking ([ADR-0004](../decisions/0004-rust-grammar-coverage-language-pack.md)). The static musl binary cannot load downloaded parsers, so it compiles in a curated grammar set and falls back to line chunking for every other language ([ADR-0007](../decisions/0007-static-grammars-in-musl-binary.md)). The pack version is part of the index cache fingerprint, so upgrading it also bumps `LANGUAGE_PACK_VERSION`. |
| File walking | **`ignore`** | ripgrep's crate; handles `.gitignore` and `.cspignore` semantics. |
| Index cache | Global `~/.csp/index/`, content-hash keyed (**`sha2`**), incremental reindex on a per-file hash manifest | Keeps indexes out of the repo, keyed by source identity plus content selection; stale files are detected by content hash, not mtime ([ADR-0002](../decisions/0002-index-storage-cache-model.md), [ADR-0005](../decisions/0005-per-file-hash-manifest-incremental-reindex.md)). |
| Parallel indexing | **`rayon`** | Per-file read, hash, chunk, and tokenize run in parallel (upstream semble #295). |
| Ranking patterns | **`regex`**, plus **`fancy-regex`** where a pattern needs lookaround | Boosting's definition patterns use lookbehind/lookahead, which `regex` doesn't support. |
| Serialization | **`serde`** + **`serde_json`** (`preserve_order`) | Wire objects keep insertion order, matching upstream's Python dicts. |
| CLI | **`clap`** (derive) | Behind the `cli` feature, so library consumers don't pull it in. |
| MCP server | **`rmcp`** over stdio, plus its streamable HTTP server on **`hyper`** for `csp mcp --http`; **`tokio`** runtime; **`schemars`** for tool schemas | The official Rust MCP SDK. All of it sits behind the `cli` feature. |
| Errors | **`thiserror`** in the library, **`anyhow`** in the binary | Typed errors at the library seam, ergonomic ones in the CLI. |
| Node SDK bindings | **`napi`** / **`napi-derive`** / **`napi-build`** | Used only by `crates/csp-node`; the core and CLI do not depend on napi. |

## Distribution

The rewrite follows the Biome model: one Rust core, several channels ([ADR-0003](../decisions/0003-rewrite-in-rust.md)).
The napi SDK is a separate channel and package (see the SDK packaging decision in `CLAUDE.md`).

| Channel | What ships | Notes |
|---------|-----------|-------|
| Prebuilt binaries | GitHub Release assets for six targets (macOS arm64/x64, Linux gnu x64/arm64, Linux musl x64, Windows x64) | Built by `.github/workflows/release-rust.yml`. |
| Homebrew | Formula in `pleaseai/homebrew-tap` | Updated by the `update-homebrew-formula` job in `release-please.yml`. No runtime needed. |
| npm launcher | `@pleaseai/csp` (`npm/csp`) plus per-platform binary packages generated at release time | Keeps the `bunx @pleaseai/csp` entrypoint used throughout the README. A `postinstall` (`npm/csp/install.js`) copies the platform binary over the `bin/csp.js` Node launcher, so on macOS and Linux `.bin/csp` runs native code directly. On Windows the npm bin shims invoke `node bin/csp.js`, so `install.js` skips the copy and Windows keeps the Node launcher (and needs Node). Everywhere, the Node launcher remains the fallback when postinstall is skipped. Shared platform resolution lives in `npm/csp/lib/resolve.js`. |
| crates.io | `code-search-please` (library + `csp` binary) | `cargo install code-search-please` yields the CLI. Published from `release-please.yml` via Trusted Publishing, gated on the `CRATES_IO_PUBLISH` repo variable. |
| Node SDK | `@pleaseai/csp-sdk` (`crates/csp-node`), an in-process native addon | Kept separate from the `npm/` launcher so the launcher stays a standalone-binary shim ([ADR-0008](../decisions/0008-napi-sdk-separate-package.md)). Built and published by `.github/workflows/release-sdk.yml` via npm Trusted Publishing. |

These names are **load-bearing**: `CspIndex` and its methods, the `csp` CLI subcommands and flags, and the MCP tools
`search`, `find_related`, `def`, `neighbors` and `impact` appear in the README's setup snippets and in `CLAUDE.md`'s "Public API surface" section.
Renaming any of them requires updating both READMEs.

## Quality Tooling

| Tool | Purpose | Config |
|------|---------|--------|
| **`cargo fmt` / `cargo clippy` / `cargo test`** | The Rust gate: `cargo fmt --all && cargo clippy --all-targets --all-features -- -D warnings && cargo test --workspace` | `rustfmt.toml`; `mise run check` runs the same gate plus the JS checks. Network-gated tests (grammar downloads from GitHub releases, model downloads from Hugging Face) are `#[ignore]`d and run with `-- --ignored` ([ADR-0004](../decisions/0004-rust-grammar-coverage-language-pack.md)). |
| **`hk`** | Git hooks: pre-commit runs eslint on staged JS/TS and `rustfmt` on staged `.rs`; commit-msg checks the conventional-commit format | `hk.pkl`, installed by `mise install`. clippy and tests are left to `mise run check` and CI. |
| **`@pleaseai/eslint-config`** | Lint + format for the repo's JS (the `npm/` launcher and generator) and its JSON, YAML, TOML, and Markdown files | `eslint.config.ts` (wraps `@antfu/eslint-config`: 2-space, single quotes, no semicolons). Ignores `crates/**`, `benchmarks/**`, and `docs/**`. |
| **`tsc --noEmit`** | Typecheck of the root TS config files | `tsconfig.json` (`include` is `eslint.config.ts` only). |
| **Node test runner** | SDK tests (`node --test`) in `crates/csp-node/__test__` against the built addon | `crates/csp-node/package.json`. |

## Docs Site

| Layer | Choice | Rationale |
|-------|--------|-----------|
| Site | `docs/`: [Cloudflare Nimbus](https://nimbus-docs.com) on Astro + Tailwind, `@cloudflare/nimbus-docs` pinned in `docs/package.json` | A standalone package with its own `bun.lock` and gate (`astro check`, `astro build`, `nimbus-docs check`), run by `mise run docs:build`. Root eslint ignores it so the scaffold-owned files stay diffable with `nimbus-docs diff`. |
| Hosting | Cloudflare Pages project `csp-docs`, at `https://code-search.pleaseai.dev` | Deployed by `.github/workflows/docs.yml` (`wrangler pages deploy` on `main`). |

## Repo Automation

| Tool | Purpose | Config |
|------|---------|--------|
| **release-please** | Versioning, `CHANGELOG.md`, GitHub Releases; on a release, triggers the binary, npm, Homebrew, crates.io, and SDK publish jobs | `release-please-config.json`, `.release-please-manifest.json`, `.github/workflows/release-please.yml`. Root `package.json` is the version anchor; `Cargo.toml`, `npm/csp/package.json`, and `crates/csp-node/package.json` are bumped as extra files. |
| **CI workflows** | `rust.yml` (fmt, clippy, tests, SDK build + Node tests; weekly network-gated tests), `ci.yml` (JS typecheck + lint), `musl-smoke.yml` (grammar smoke test of the musl binary), `docs.yml` | `.github/workflows/`. Actions are pinned to full commit SHAs. |
| **SonarQube Cloud** | Static analysis of `crates/` | `sonar-project.properties`, `.github/workflows/sonar.yml`. |
| **Codecov** | Rust coverage (`cargo llvm-cov` LCOV, uploaded from the Sonar workflow); statuses are informational | `codecov.yml`. |
| **CodSpeed** | Performance benchmarks (`crates/csp/benches`, via `codspeed-criterion-compat`) on PRs and `main` | `.github/workflows/codspeed.yml`. |
| **Renovate** | Weekly dependency PRs for bun, Cargo, and GitHub Actions, with a 7-day minimum release age | `.github/renovate.json5`. `mise.toml` and `rust-toolchain.toml` are out of its scope. |
| **Dependabot security updates** | Security fix PRs for vulnerable dependencies | Repository setting; no config file. |

## Repo Layout

Single repository, not a monorepo of published JS packages, despite the `pleaseai/code-search` name. The Cargo
workspace holds the core crate, the SDK crate, and the benchmark harness; `npm/` holds the binary launcher and
`docs/` the docs site. If a future split into `core` / `cli` / `mcp` packages becomes necessary, the seam is the
README's API surface: `CspIndex` and types go to core, the `csp` binary to cli, the MCP server to mcp.

## Out of Scope

- **No TypeScript implementation.** The root `package.json`, `tsconfig.json`, and `eslint.config.ts` exist only for
  repo JS tooling and the release-please version anchor.
- **No napi in the launcher.** `npm/` stays a standalone-binary launcher; the in-process addon is only
  `@pleaseai/csp-sdk`.
- **No Prettier.** ESLint formats JS via the Antfu stylistic rules; `rustfmt` formats Rust.
