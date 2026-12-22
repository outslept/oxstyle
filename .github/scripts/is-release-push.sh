#!/usr/bin/env bash
# Print "release_push=true" when this branch push bumps the release version and
# release.yml will build and publish it; otherwise print "release_push=false".
#
# Mirrors the "Decide version and publish mode" step in release.yml: a branch
# push starts a release when napi/package.json has a different version than the
# previous tip and the matching tag does not exist yet.

set -euo pipefail

event_name=${EVENT_NAME:-}
ref_type=${REF_TYPE:-}
before_sha=${BEFORE_SHA:-}

release_push=false

if [[ $event_name == push && $ref_type == branch ]]; then
  version=$(jq -er .version napi/package.json)
  previous_version=""

  if [[ $before_sha =~ ^[0-9a-f]{40}$ && $before_sha != 0000000000000000000000000000000000000000 ]]; then
    if ! git cat-file -e "${before_sha}^{commit}" 2>/dev/null; then
      git fetch --no-tags --depth=1 origin "$before_sha" >/dev/null 2>&1 || true
    fi
    if git cat-file -e "${before_sha}^{commit}" 2>/dev/null; then
      previous_version=$(git show "${before_sha}:napi/package.json" 2>/dev/null | jq -r '.version // empty' || true)
    fi
  fi

  if [[ -n $previous_version && $previous_version == "$version" ]]; then
    :
  elif git ls-remote --exit-code --tags origin "refs/tags/v$version" >/dev/null 2>&1; then
    :
  else
    release_push=true
  fi
fi

echo "release_push=$release_push"
