# ADR 0007 — The musl release binary statically links a curated set of tree-sitter grammars

- **Status**: Accepted
- **Date**: 2026-12-08
- **Deciders**: csp maintainers
- **Context**: [Issue #83](https://github.com/pleaseai/code-search/issues/83) — the musl asset falls back to line chunking
- **Amends**: [ADR 0004](0004-rust-grammar-coverage-language-pack.md) (grammars downloaded at runtime), for the `x86_64-unknown-linux-musl` release target only

## Context

ADR 0004 gets grammars from `tree-sitter-language-pack`. The pack downloads
`libtree_sitter_<lang>.so` on first use and `dlopen`s it. The `csp-linux-x64-musl` release
asset is a fully static binary, and musl's static `dlopen` is a stub that fails with "Dynamic
loading not supported" without opening the file. The pack drops that error
(`LanguageRegistry::get_language` calls `load_from_dir(..).is_ok()`) and returns
`LanguageNotFound`. So every language fell back to line chunking, with the misleading warning
"Language 'typescript' not found". The downloaded libraries are glibc builds
(`NEEDED libc.so.6`) as well.

The musl asset matters beyond Alpine: the gnu assets are built on `ubuntu-latest` (glibc
2.39) and do not start on older hosts such as Ubuntu 22.04, so there the musl binary is the
only standalone option.

## Decision

Build the musl asset with the pack's own static mode, `TSLP_LINK_MODE=static`, and set
`TSLP_LANGUAGES` to a curated list of 55 grammars, which are compiled into the binary. Any
other language keeps the fallback it had before: line chunking, with the existing warning.
The build and the list live in `scripts/build-musl.sh`, which both `release-rust.yml` and
the PR check use.

- **The list.** It has the code languages most common in the repositories csp is pointed
  at:
  - TypeScript/TSX/JavaScript, Python, Rust, Go, Java, Kotlin, C, C++, C#, Ruby, PHP, Swift,
    Scala, Dart, Lua, Bash, SQL, Elixir, Erlang, Haskell, Zig, OCaml, R, Julia, Perl,
    Objective-C, Groovy, Clojure, Elm, Solidity, Vue, Svelte, PowerShell, Nix, and Gleam.
  - The docs and config formats csp indexes: Markdown, reStructuredText, YAML, JSON, TOML,
    INI, XML, HTML, CSS, SCSS, Dockerfile, HCL/Terraform, GraphQL, Protobuf, Make, CMake, and
    `go.mod`.

  Every name is a pack grammar that csp's `EXTENSION_TO_LANGUAGE` maps to. F# (11 MB of
  parse tables) and LaTeX (4 MB) were left out: they are large and rare in the codebases csp
  targets. SQL (11 MB) stays because migrations and queries are common.
- **Adding a language.** Append its pack name (a key of the crate's
  `language_definitions.json` that `EXTENSION_TO_LANGUAGE` maps to) to the `grammars` array
  in `scripts/build-musl.sh`. An unknown name fails the build. TypeScript, Python, Rust, and
  Go must stay, because the smoke test uses them.
- **`-UNDEBUG`.** The script also passes `-UNDEBUG` in the target's `CFLAGS`. zig cc defines
  `NDEBUG` at `-O2`/`-O3` (gcc does not), and some grammar scanners (for example `just`)
  refuse to compile without assertions. Undefining it makes the musl C build match the
  gcc-built gnu legs, so adding such a grammar later does not break the build.
- **Other targets.** The other release targets keep the download model from ADR 0004.
- `scripts/smoke-grammars.sh` indexes a TypeScript, Python, Rust, and Go corpus with the
  built binary. It fails on the fallback warning, and also when a chunk does not start at a
  top-level declaration, which catches line chunking even when no warning is printed. It
  samples those four grammars as a proxy for the static build as a whole and does not test
  every grammar. It gates the musl leg of `release-rust.yml`, so a binary that fails it is
  never uploaded, and the path-filtered `musl-smoke.yml` PR check.

## Consequences

### Positive

- The musl binary chunks by syntax again for the listed languages, and it needs no network
  access or writable cache dir for them.
- A regression fails CI instead of shipping silently.

### Negative

- The musl binary chunks fewer languages than the glibc, macOS, and Windows binaries (55 vs.
  the pack's 306). Other languages are chunked by line there, with a warning. README and
  the installation docs say so.
- The binary grows from 10.9 MB to 85.4 MB (4.9 MB to 11.2 MB gzipped), almost all of it
  grammar parse tables. The npm tarball grows by the gzipped amount, and `install.sh`
  downloads the raw binary.
- A cold musl build takes about 10 minutes (measured in a linux/amd64 container), so
  `musl-smoke.yml` is path-filtered.
- The musl and gnu binaries now resolve grammars differently, so a grammar bug can show up
  in one and not the other.

### Neutral

- The napi SDK's `linux-x64-musl` `.node` is unaffected and unchanged. Node on Alpine is
  dynamically linked, so `dlopen` works, and musl's loader resolves the glibc grammar's
  `libc.so.6` dependency to itself.

## Alternatives considered

- **Dynamically linked musl binary.** Rejected: it would need musl's loader on the host
  (absent on glibc distros such as Ubuntu 22.04), and the downloaded grammars are glibc
  builds.
- **Build the gnu asset on an older glibc and drop or deprecate musl.** Rejected for this
  fix: Alpine users still need a musl binary, and the npm wrapper and `install.sh` already
  route musl hosts to it. Building gnu on an older glibc remains a separate improvement.
- **All 306 grammars (`TSLP_LANGUAGES=all`).** This was the first version of this change.
  Rejected on size: the binary was 398 MB (33.4 MB gzipped), with 365 MB of it parse tables,
  and a cold build took about 19 minutes. Most of that size comes from grammars csp's users
  rarely need (ABL alone is 65 MB of archive, Gnuplot 24 MB, SystemVerilog 22 MB).
- **`TSLP_ALLOW_FAILED_GRAMMARS=1` to skip grammars that fail to build.** Rejected: it would
  silently drop a listed grammar that fails to build in a future pack version.

## References

- `tree-sitter-language-pack` 1.9.1: `build.rs` (`TSLP_LINK_MODE`, `TSLP_LANGUAGES`),
  `src/registry.rs` (`get_language`), `src/download.rs` (`platform_key`).
- `scripts/build-musl.sh`, `scripts/smoke-grammars.sh`, `.github/workflows/musl-smoke.yml`.
