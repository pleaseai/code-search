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
# Like npm-package-arg, the fake reads a publish spec as a local folder only if
# it starts with `.`, `/` or `~/` or has more than one slash: a bare
# `owner/repo` fails with EALLOWGIT and a bare `name` as a registry spec.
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
    spec="$2"
    echo "publish-spec $spec" >> "$FAKE_NPM_STATE/calls"
    # Classify the spec like npm-package-arg: only a leading `.`, `/` or `~/`
    # (or a slash outside the `owner/repo` shape) makes it a local folder.
    case "$spec" in
      .* | /* | '~/'*) ;;
      */*)
        if [[ "$spec" =~ ^[^/]+/[^/]+$ ]]; then
          echo "npm error code EALLOWGIT" >&2
          echo "npm error Refusing to fetch \"github:$spec\"" >&2
          exit 1
        fi
        ;;
      *)
        echo "npm error code E404 (\"$spec\" is a registry spec, not a folder)" >&2
        exit 1
        ;;
    esac
    read -r name version <<< "$(node -p 'const p = require(require("path").resolve(process.argv[1], "package.json")); p.name + " " + p.version' "$spec")"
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

# run <expected-exit> <dir-name>...: runs the script on the named dirs, by
# absolute path.
run() {
  local expected="$1" dir
  shift
  local dirs=()
  for dir in "$@"; do dirs+=("$case_dir/pkgs/$dir"); done
  run_rel "$expected" "${dirs[@]}"
}

# run_rel <expected-exit> <dir>...: runs the script from inside the case's
# pkgs dir with the dirs passed verbatim, as the release workflows do
# (e.g. `npm/darwin-arm64/`).
run_rel() {
  local expected="$1" status=0
  shift
  (cd "$case_dir/pkgs" &&
    PATH="$work/bin:$PATH" FAKE_NPM_STATE="$case_dir/state" \
      NPM_PUBLISH_RETRY_DELAYS="0 0" NPM_PUBLISH_SETTLE_DELAY=0 \
      "$script" "$@") > "$case_dir/out" 2>&1 || status=$?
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

# expect_publish_specs <spec>...: the arguments the publish calls got, in order.
expect_publish_specs() {
  local got want
  got="$(sed -n 's/^publish-spec //p' "$case_dir/state/calls" | tr '\n' ' ')"
  want="$*"
  [ -n "$want" ] && want="$want "
  if [ "$got" != "$want" ]; then
    echo "   FAIL: publish specs were [${got% }], expected [${want% }]"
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

new_case "relative dirs as release-sdk.yml passes them: npm gets ./ paths, never owner/repo"
pkg npm/darwin-arm64 @x/sdk-darwin-arm64 1.0.0
pkg npm/linux-x64-gnu @x/sdk-linux-x64-gnu 1.0.0
run_rel 0 npm/darwin-arm64/ npm/linux-x64-gnu/
expect_publish_specs ./npm/darwin-arm64 ./npm/linux-x64-gnu
expect_publishes @x/sdk-darwin-arm64@1.0.0 @x/sdk-linux-x64-gnu@1.0.0
expect_on_registry @x/sdk-darwin-arm64@1.0.0 @x/sdk-linux-x64-gnu@1.0.0

new_case "relative dirs as release-please.yml passes them, plus . and a one-segment dir"
pkg npm/dist/@x__cli-darwin-arm64 @x/cli-darwin-arm64 1.0.0
pkg csp @x/cli 1.0.0
printf '{"name":"%s","version":"%s"}\n' @x/root 1.0.0 > "$case_dir/pkgs/package.json"
run_rel 0 npm/dist/@x__cli-darwin-arm64 csp .
expect_publish_specs ./npm/dist/@x__cli-darwin-arm64 ./csp .
expect_on_registry @x/cli-darwin-arm64@1.0.0 @x/cli@1.0.0 @x/root@1.0.0

new_case "empty dir argument fails instead of publishing the current directory"
printf '{"name":"%s","version":"%s"}\n' @x/root 1.0.0 > "$case_dir/pkgs/package.json"
run_rel 1 ""
expect_publishes

new_case "unreadable package.json fails instead of being skipped"
mkdir -p "$case_dir/pkgs/broken"
run 1 broken
expect_publishes

if [ "$failures" -gt 0 ]; then
  echo "$failures assertion(s) failed" >&2
  exit 1
fi
echo "all npm-publish-resumable tests passed"
