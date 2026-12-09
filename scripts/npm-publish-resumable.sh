#!/usr/bin/env bash
# Publish npm packages so that a failed release can be re-run (issue #189).
#
# For each package directory given, in order:
#   1. read `name` and `version` from its package.json;
#   2. skip it if that exact version is already on the registry;
#   3. otherwise `npm publish ./<dir> --access public` (a relative dir always
#      gets a `./` prefix, see local_path), up to NPM_PUBLISH_ATTEMPTS
#      times. Before each retry it waits and checks the registry again, because
#      a failed attempt may still have published (e.g. a Sigstore tlog 409 after
#      the upload went through). After the last failed attempt it waits
#      NPM_PUBLISH_SETTLE_DELAY seconds and checks one final time.
#
# Every directory is tried even if an earlier one failed, so one bad package
# doesn't hold back the rest. The script exits 1 if any package is still not
# on the registry. Publish platform packages in one call and the wrapper in a
# second call, so the wrapper only goes out once every platform package is up.
#
# Auth and provenance are whatever `npm publish` picks up from the environment
# (in CI: npm Trusted Publishing via the job's OIDC id-token).
#
# Usage: scripts/npm-publish-resumable.sh <package-dir>...
#
# Environment (defaults suit CI; the tests set the delays to 0):
#   NPM_PUBLISH_ATTEMPTS       publish attempts per package        (default 3)
#   NPM_PUBLISH_RETRY_DELAYS   seconds before each retry           (default "15 45")
#   NPM_PUBLISH_SETTLE_DELAY   seconds before the last registry check (default 30)
set -euo pipefail

if [ "$#" -eq 0 ]; then
  echo "usage: $0 <package-dir>..." >&2
  exit 2
fi

attempts="${NPM_PUBLISH_ATTEMPTS:-3}"
read -r -a retry_delays <<< "${NPM_PUBLISH_RETRY_DELAYS:-15 45}"
settle_delay="${NPM_PUBLISH_SETTLE_DELAY:-30}"

# Prints "<name> <version>" from <dir>/package.json.
read_package() {
  node -e '
    const pkg = JSON.parse(require("fs").readFileSync(process.argv[1], "utf8"))
    if (!pkg.name || !pkg.version) throw new Error(process.argv[1] + ": missing name or version")
    console.log(pkg.name + " " + pkg.version)
  ' "$1/package.json"
}

# True when <name>@<version> is on the registry. Depending on the npm version,
# `npm view` either prints nothing or fails (E404) for a missing version, and it
# also fails on network errors, so compare the output instead of the exit status.
is_published() {
  local found
  found="$(npm view "$1@$2" version --prefer-online 2> /dev/null || true)"
  [ "$found" = "$2" ]
}

# Seconds to wait before retry <n> (1-based); past the list, reuse its last entry.
retry_delay() {
  local i=$(($1 - 1)) n=${#retry_delays[@]}
  if ((n == 0)); then
    echo 0
  elif ((i < n)); then
    echo "${retry_delays[i]}"
  else
    echo "${retry_delays[n - 1]}"
  fi
}

# Publishes one package directory. Returns 0 once <name>@<version> is on the
# registry, 1 if it still isn't after every attempt.
publish_one() {
  local dir="$1" pkg name version attempt delay
  pkg="$(read_package "$dir")" || {
    echo "::error::cannot read name and version from $dir/package.json"
    return 1
  }
  read -r name version <<< "$pkg"

  if is_published "$name" "$version"; then
    echo "$name@$version already published, skipping"
    return 0
  fi

  for ((attempt = 1; attempt <= attempts; attempt++)); do
    echo "publishing $name@$version from $dir (attempt $attempt/$attempts)"
    if npm publish "$dir" --access public; then
      echo "$name@$version published"
      return 0
    fi

    if ((attempt < attempts)); then
      delay="$(retry_delay "$attempt")"
      echo "::warning::npm publish of $name@$version failed (attempt $attempt/$attempts); checking the registry again in ${delay}s"
    else
      delay="$settle_delay"
      echo "::warning::npm publish of $name@$version failed (attempt $attempt/$attempts); last registry check in ${delay}s"
    fi
    sleep "$delay"
    if is_published "$name" "$version"; then
      echo "$name@$version is on the registry despite the failed attempt, continuing"
      return 0
    fi
  done

  echo "::error::$name@$version is not on the registry after $attempts publish attempts"
  return 1
}

# Prints <dir> as a path npm can only read as a local folder (issue #192).
# npm reads a bare `owner/repo` as a GitHub shorthand (EALLOWGIT) and a bare
# `name` as a registry package; a trailing slash happened to avoid the first,
# but stripping it for display must not hand npm `npm/darwin-arm64`.
local_path() {
  local dir="${1%/}"
  case "$dir" in
    /* | . | .. | ./* | ../*) echo "$dir" ;;
    *) echo "./$dir" ;;
  esac
}

failed=()
for dir in "$@"; do
  # An empty dir (or `/`) would otherwise become `./` and publish the cwd.
  if [ -z "${dir%/}" ]; then
    echo "::error::empty package dir argument '$dir'"
    failed+=("'$dir'")
  elif ! publish_one "$(local_path "$dir")"; then
    failed+=("$dir")
  fi
done

if [ "${#failed[@]}" -gt 0 ]; then
  echo "::error::not published: ${failed[*]}" >&2
  exit 1
fi
