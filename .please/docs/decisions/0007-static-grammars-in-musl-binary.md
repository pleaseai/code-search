# ADR 0007 — The musl release binary statically links every tree-sitter grammar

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

Build the musl asset with the pack's own static mode: `TSLP_LINK_MODE=static` and
`TSLP_LANGUAGES=all`, which compile all 306 grammars into the binary. The build lives in
`scripts/build-musl.sh`, shared by `release-rust.yml` and the PR check.

- The script also passes `-UNDEBUG` in the target's `CFLAGS`. zig cc defines `NDEBUG` at
  `-O2`/`-O3` (gcc does not), and the `just` grammar's scanner refuses to compile without
  assertions. Undefining it makes the musl C build match the gcc-built gnu legs.
- The other release targets keep the download model from ADR 0004.
- `scripts/smoke-grammars.sh` indexes a TypeScript, Python, Rust, and Go corpus with the
  built binary. It fails on the fallback warning, and also when a chunk does not start at a
  top-level declaration, which catches line chunking even when no warning is printed. It
  samples those four grammars as a proxy for the static build as a whole and does not test
  every grammar. It gates the musl leg of `release-rust.yml`, so a binary that fails it is
  never uploaded, and the path-filtered `musl-smoke.yml` PR check.

## Consequences

### Positive

- The musl binary chunks by syntax again, and it needs no network access or writable cache
  dir for any grammar.
- A regression fails CI instead of shipping silently.

### Negative

- The binary grows from 10.9 MB to 398 MB (4.9 MB to 33.4 MB gzipped), almost all of it
  grammar parse tables in `.rodata`. The npm tarball grows by the gzipped amount, and
  `install.sh` downloads the full raw binary.
- A cold musl build takes about 19 minutes (measured in a linux/amd64 container), so the
  musl leg is now the slowest release leg and `musl-smoke.yml` is path-filtered.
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
- **Statically link only csp's mapped languages.** Rejected: `TSLP_LANGUAGES=all` needs no
  list to keep in sync with `EXTENSION_TO_LANGUAGE`, and the extra grammars are few.
- **`TSLP_ALLOW_FAILED_GRAMMARS=1` to skip `just`.** Rejected: it would silently drop any
  grammar that fails to build in a future pack version.

## References

- `tree-sitter-language-pack` 1.9.1: `build.rs` (`TSLP_LINK_MODE`, `TSLP_LANGUAGES`),
  `src/registry.rs` (`get_language`), `src/download.rs` (`platform_key`).
- `scripts/build-musl.sh`, `scripts/smoke-grammars.sh`, `.github/workflows/musl-smoke.yml`.
