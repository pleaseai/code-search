#!/usr/bin/env bash
# Grammar smoke test for a built `csp` binary (issue #83).
#
# Indexes a corpus of TypeScript, Python, Rust, and Go files and fails if any of
# them was chunked by lines instead of by syntax. A fully static musl binary
# cannot dlopen the downloaded grammar libraries, so without this check it
# ships working but silently degraded.
#
# Two checks, because the chunker can fall back without warning (for example
# when a language is not reported as supported):
#   1. stderr has no "could not load tree-sitter grammar" warning;
#   2. every chunk starts at a top-level declaration. Each fixture holds a dozen
#      short functions (well past the ~750-char chunk target, so it splits into
#      several chunks): AST chunking splits between functions, while line
#      chunking cuts through function bodies.
#
# Usage: scripts/smoke-grammars.sh <path-to-csp-binary>   (needs jq)
set -euo pipefail

bin="${1:?usage: $0 <path-to-csp-binary>}"
bin="$(cd "$(dirname "$bin")" && pwd)/$(basename "$bin")"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
corpus="$work/corpus"
mkdir -p "$corpus"

for n in $(seq 1 12); do
  cat >>"$corpus/steps.ts" <<EOF
export function step$n(input: number): number {
  const scaled = input * $n + 17
  const shifted = scaled - Math.floor(scaled / 3)
  const mixed = (shifted ^ 0x5f) + $n
  return mixed % 1000003
}

EOF
  cat >>"$corpus/steps.py" <<EOF
def step_$n(value):
    scaled = value * $n + 17
    shifted = scaled - scaled // 3
    mixed = (shifted ^ 0x5F) + $n
    return mixed % 1000003


EOF
  cat >>"$corpus/steps.rs" <<EOF
pub fn step_$n(input: u64) -> u64 {
    let scaled = input * $n + 17;
    let shifted = scaled - scaled / 3;
    let mixed = (shifted ^ 0x5f) + $n;
    mixed % 1_000_003
}

EOF
done
{
  printf 'package steps\n\n'
  for n in $(seq 1 12); do
    cat <<EOF
func Step$n(input int) int {
	scaled := input*$n + 17
	shifted := scaled - scaled/3
	mixed := (shifted ^ 0x5f) + $n
	return mixed % 1000003
}

EOF
  done
} >"$corpus/steps.go"

"$bin" index "$corpus" --out "$work/index" >/dev/null 2>"$work/err.log" || {
  echo "::error::csp index exited non-zero" >&2
  cat "$work/err.log" >&2
  exit 1
}
cat "$work/err.log" >&2

if grep -q "could not load tree-sitter grammar" "$work/err.log"; then
  echo "::error::$bin fell back to line chunking — tree-sitter grammars failed to load" >&2
  exit 1
fi

# One line per problem: a file missing from the index, a file that did not split
# into several chunks, or a chunk whose first non-blank line is not a top-level
# declaration (a line-chunking cut).
problems="$(jq -r '
  def first_line: .content | split("\n") | map(select(test("\\S"))) | (.[0] // "");
  ((["steps.go", "steps.py", "steps.rs", "steps.ts"] - (map(.filePath) | unique))[]
    | "\(.): not indexed"),
  (group_by(.filePath)[]
    | if length < 2 then "\(.[0].filePath): only \(length) chunk(s)"
      else .[] | first_line as $line
        | select($line | test("^(package |export function |def |pub fn |func )") | not)
        | "\(.filePath):\(.startLine): chunk starts mid-declaration: \($line)"
      end)
' "$work/index/chunks.json")"

if [ -n "$problems" ]; then
  echo "$problems" >&2
  echo "::error::$bin chunked by lines, not by syntax — tree-sitter grammars did not load" >&2
  exit 1
fi
echo "grammar smoke test passed: $bin ($(jq length "$work/index/chunks.json") syntax-bounded chunks)"
