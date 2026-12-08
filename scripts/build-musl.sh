#!/usr/bin/env bash
# Build the static musl `csp` binary with a curated set of tree-sitter grammars
# compiled in (issue #83, ADR-0007). Used by release-rust.yml and musl-smoke.yml
# so both build it the same way. Needs zig + cargo-zigbuild on PATH.
#
# Why the grammars are compiled in: tree-sitter-language-pack downloads grammar
# shared libraries at runtime and dlopens them, but a fully static musl binary
# cannot dlopen (musl's static dlopen is a stub that fails with "Dynamic loading
# not supported"), so every grammar lookup fell back to line chunking.
# TSLP_LINK_MODE=static + TSLP_LANGUAGES=<list> make the crate's build script
# link the listed grammars into the binary instead. Languages outside the list
# still fall back to line chunking on musl, with the usual warning.
#
# Why -UNDEBUG: zig cc defines NDEBUG at -O2/-O3 (gcc does not), and some
# grammar scanners (e.g. `just`) refuse to compile without assertions.
# Undefining it makes the musl C build match the gcc-built gnu legs.
#
# Usage: scripts/build-musl.sh [target]   (default: x86_64-unknown-linux-musl)
set -euo pipefail

# The grammars linked into the musl binary. To add one, append its
# tree-sitter-language-pack name (a key of the crate's language_definitions.json
# that csp's EXTENSION_TO_LANGUAGE maps to); the build fails on an unknown name.
# typescript/python/rust/go must stay: scripts/smoke-grammars.sh tests them.
grammars=(
  # Code
  typescript tsx javascript python rust go java kotlin c cpp csharp ruby php
  swift scala dart lua bash sql elixir erlang haskell zig ocaml r julia perl
  objc groovy clojure elm solidity vue svelte powershell nix gleam
  # Docs and config
  markdown rst yaml json toml ini xml html css scss dockerfile hcl terraform
  graphql proto make cmake gomod
)

target="${1:-x86_64-unknown-linux-musl}"
cflags_var="CFLAGS_${target//-/_}"

export TSLP_LINK_MODE=static
TSLP_LANGUAGES="$(
  IFS=,
  echo "${grammars[*]}"
)"
export TSLP_LANGUAGES
export "$cflags_var=${!cflags_var:-} -UNDEBUG"

cargo zigbuild --release --locked -p code-search-please --target "$target"
