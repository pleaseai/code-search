#!/usr/bin/env bash
# Build the static musl `csp` binary with every tree-sitter grammar compiled in
# (issue #83). Used by release-rust.yml and musl-smoke.yml so both build it the
# same way. Needs zig + cargo-zigbuild on PATH.
#
# Why the grammars are compiled in: tree-sitter-language-pack downloads grammar
# shared libraries at runtime and dlopens them, but a fully static musl binary
# cannot dlopen (musl's static dlopen is a stub that fails with "Dynamic loading
# not supported"), so every grammar lookup fell back to line chunking.
# TSLP_LINK_MODE=static + TSLP_LANGUAGES=all make the crate's build script link
# all of its grammars into the binary instead.
#
# Why -UNDEBUG: zig cc defines NDEBUG at -O2/-O3 (gcc does not), and the `just`
# grammar's scanner refuses to compile without assertions. Undefining it makes
# the musl C build match the gcc-built gnu legs.
#
# Usage: scripts/build-musl.sh [target]   (default: x86_64-unknown-linux-musl)
set -euo pipefail

target="${1:-x86_64-unknown-linux-musl}"
cflags_var="CFLAGS_${target//-/_}"

export TSLP_LINK_MODE=static
export TSLP_LANGUAGES=all
export "$cflags_var=${!cflags_var:-} -UNDEBUG"

cargo zigbuild --release --locked -p code-search-please --target "$target"
