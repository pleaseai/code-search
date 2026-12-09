#!/usr/bin/env bash
# Tests for scripts/npm-publish-resumable.sh against a fake `npm` on PATH.
# Nothing touches the real registry.
#
# The fake keeps a registry in a temp dir (one file per published name@version)
# and reads a per-package plan of publish outcomes, one word per attempt:
#   ok        publish succeeds
#   fail      publish fails, nothing is published
#   fail-pub  publish fails, but the version is on the registry afterwards
#   fail-lag  like fail-pub, but the next `npm view` doesn't see it yet
# Publishing a version that is already on the registry fails (E403), as on npm.
#
# Usage: scripts/test-npm-publish-resumable.sh   (needs node)
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
script="$here/npm-publish-resumable.sh"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

mkdir -p "$work/bin"
cat > "$work/bin/npm" << 'FAKE'
#!/usr/bin/env bash
set -euo pipefail
reg="$FAKE_NPM_STATE/registry"
case "$1" in
  view)
    spec="$2"
    echo "view $spec" >> "$FAKE_NPM_STATE/calls"
    key="${spec//\//__}"
    if [ -f "$reg/$key.lag" ]; then
      rm "$reg/$key.lag"
      exit 0
    fi
    if [ -f "$reg/$key" ]; then
      echo "${spec##*@}"
    fi
    ;;
  publish)
    read -r name version <<< "$(node -p 'const p = require(require("path").resolve(process.argv[1], "package.json")); p.name + " " + p.version' "$2")"
    key="${name//\//__}@$version"
    echo "publish $name@$version" >> "$FAKE_NPM_STATE/calls"
    if [ -f "$reg/$key" ]; then
      echo "npm error code E403 (cannot publish over $name@$version)" >&2
      exit 1
    fi
    plan="$FAKE_NPM_STATE/plan/${name//\//__}"
    outcome="ok"
    if [ -s "$plan" ]; then
      outcome="$(head -n 1 "$plan")"
      tail -n +2 "$plan" > "$plan.next" && mv "$plan.next" "$plan"
    fi
    case "$outcome" in
      ok) touch "$reg/$key" ;;
      fail) ;;
      fail-pub) touch "$reg/$key" ;;
      fail-lag) touch "$reg/$key" "$reg/$key.lag" ;;
    esac
    if [ "$outcome" != ok ]; then
      echo "npm error code TLOG_CREATE_ENTRY_ERROR (simulated: $outcome)" >&2
      exit 1
    fi
    ;;
  *)
    echo "fake npm: unexpected command: $*" >&2
    exit 64
    ;;
esac
FAKE
chmod +x "$work/bin/npm"

failures=0
case_dir=""

# new_case <title>: fresh registry, plans and package dirs.
new_case() {
  echo "== $1"
  case_dir="$work/case-$RANDOM$RANDOM"
  mkdir -p "$case_dir/state/registry" "$case_dir/state/plan" "$case_dir/pkgs"
  : > "$case_dir/state/calls"
}

# pkg <dir-name> <package-name> <version>
pkg() {
  mkdir -p "$case_dir/pkgs/$1"
  printf '{"name":"%s","version":"%s"}\n' "$2" "$3" > "$case_dir/pkgs/$1/package.json"
}

# published <name@version>: already on the registry before the run.
published() { touch "$case_dir/state/registry/${1//\//__}"; }

# plan <package-name> <outcome>...
plan() {
  local name="$1"
  shift
  printf '%s\n' "$@" > "$case_dir/state/plan/${name//\//__}"
}

# run <expected-exit> <dir-name>...: runs the script on the named dirs.
run() {
  local expected="$1" status=0 dir
  shift
  local dirs=()
  for dir in "$@"; do dirs+=("$case_dir/pkgs/$dir"); done
  PATH="$work/bin:$PATH" FAKE_NPM_STATE="$case_dir/state" \
    NPM_PUBLISH_RETRY_DELAYS="0 0" NPM_PUBLISH_SETTLE_DELAY=0 \
    "$script" "${dirs[@]}" > "$case_dir/out" 2>&1 || status=$?
  sed 's/^/   | /' "$case_dir/out"
  if [ "$status" -ne "$expected" ]; then
    echo "   FAIL: exit $status, expected $expected"
    failures=$((failures + 1))
  fi
}

# expect_publishes <name@version>...: the publish calls made, in order.
expect_publishes() {
  local got want
  got="$(sed -n 's/^publish //p' "$case_dir/state/calls" | tr '\n' ' ')"
  want="$*"
  [ -n "$want" ] && want="$want "
  if [ "$got" != "$want" ]; then
    echo "   FAIL: publish calls were [${got% }], expected [${want% }]"
    failures=$((failures + 1))
  fi
}

# expect_on_registry <name@version>...
expect_on_registry() {
  local spec
  for spec in "$@"; do
    if [ ! -f "$case_dir/state/registry/${spec//\//__}" ]; then
      echo "   FAIL: $spec is not on the registry"
      failures=$((failures + 1))
    fi
  done
}

new_case "fresh release: every package is published"
pkg a @x/a 1.0.0
pkg b @x/b 1.0.0
run 0 a b
expect_publishes @x/a@1.0.0 @x/b@1.0.0
expect_on_registry @x/a@1.0.0 @x/b@1.0.0

new_case "re-run after a partial publish: existing version skipped, the rest published"
pkg a @x/a 1.0.0
pkg b @x/b 1.0.0
published @x/a@1.0.0
run 0 a b
expect_publishes @x/b@1.0.0
expect_on_registry @x/a@1.0.0 @x/b@1.0.0

new_case "publish fails once, then succeeds on retry"
pkg a @x/a 1.0.0
plan @x/a fail ok
run 0 a
expect_publishes @x/a@1.0.0 @x/a@1.0.0
expect_on_registry @x/a@1.0.0

new_case "publish fails but the version is on the registry afterwards: no retry"
pkg a @x/a 1.0.0
plan @x/a fail-pub
run 0 a
expect_publishes @x/a@1.0.0
expect_on_registry @x/a@1.0.0

new_case "publish fails, registry lags: retry hits E403, then the version shows up"
pkg a @x/a 1.0.0
plan @x/a fail-lag
run 0 a
expect_publishes @x/a@1.0.0 @x/a@1.0.0
expect_on_registry @x/a@1.0.0

new_case "persistent failure: 3 attempts, the other packages still go out, exit 1"
pkg a @x/a 1.0.0
pkg b @x/b 1.0.0
plan @x/a fail fail fail
run 1 a b
expect_publishes @x/a@1.0.0 @x/a@1.0.0 @x/a@1.0.0 @x/b@1.0.0
expect_on_registry @x/b@1.0.0

new_case "unreadable package.json fails instead of being skipped"
mkdir -p "$case_dir/pkgs/broken"
run 1 broken
expect_publishes

if [ "$failures" -gt 0 ]; then
  echo "$failures assertion(s) failed" >&2
  exit 1
fi
echo "all npm-publish-resumable tests passed"
