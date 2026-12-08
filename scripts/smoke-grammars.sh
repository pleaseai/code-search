#!/usr/bin/env bash
# Grammar smoke test for a built `csp` binary (issue #83).
#
# Indexes a tiny corpus in a few common languages and fails if the binary falls
# back to line chunking for any of them ("could not load tree-sitter grammar").
# A fully static musl binary cannot dlopen the downloaded grammar libraries, so
# without this check it ships working but silently degraded.
#
# Usage: scripts/smoke-grammars.sh <path-to-csp-binary>
set -euo pipefail

bin="${1:?usage: $0 <path-to-csp-binary>}"
bin="$(cd "$(dirname "$bin")" && pwd)/$(basename "$bin")"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/corpus"

cat >"$work/corpus/webhook.ts" <<'EOF'
import { createHmac, timingSafeEqual } from 'node:crypto'

/** Verify the HMAC-SHA256 signature on an incoming webhook request. */
export function verifyWebhookSignature(body: string, signature: string, secret: string): boolean {
  const expected = createHmac('sha256', secret).update(body).digest('hex')
  return timingSafeEqual(Buffer.from(expected), Buffer.from(signature))
}
EOF
cat >"$work/corpus/retry.py" <<'EOF'
import time


def retry(fn, attempts=3, delay=0.5):
    """Call fn, retrying with exponential backoff on failure."""
    for i in range(attempts):
        try:
            return fn()
        except Exception:
            time.sleep(delay * 2**i)
    raise RuntimeError("retries exhausted")
EOF
cat >"$work/corpus/lib.rs" <<'EOF'
/// Parse a comma-separated list of integers, skipping blanks.
pub fn parse_ints(input: &str) -> Vec<i64> {
    input
        .split(',')
        .filter_map(|s| s.trim().parse().ok())
        .collect()
}
EOF
cat >"$work/corpus/main.go" <<'EOF'
package main

import "fmt"

// Greet returns a greeting for name.
func Greet(name string) string {
	return fmt.Sprintf("hello, %s", name)
}
EOF

# The index cache is keyed by source path, and the corpus lives in a fresh temp
# dir, so a cached index from an earlier run cannot skip chunking.
"$bin" search "webhook signature verification" "$work/corpus" \
  --top-k 1 >"$work/out.json" 2>"$work/err.log" || {
  echo "::error::csp search exited non-zero" >&2
  cat "$work/err.log" >&2
  exit 1
}
cat "$work/err.log" >&2
cat "$work/out.json"
echo

if grep -q "could not load tree-sitter grammar" "$work/err.log"; then
  echo "::error::$bin fell back to line chunking — tree-sitter grammars failed to load" >&2
  exit 1
fi
if ! grep -q '"file_path":"webhook.ts"' "$work/out.json"; then
  echo "::error::expected webhook.ts as the top hit" >&2
  exit 1
fi
echo "grammar smoke test passed: $bin"
