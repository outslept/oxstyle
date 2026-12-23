#!/usr/bin/env bash

set -euo pipefail

event_name=${EVENT_NAME:-}
ref_type=${REF_TYPE:-}
ref_name=${REF_NAME:-}
before_sha=${BEFORE_SHA:-}
dry_run_input=${DRY_RUN:-false}

version=$(jq -er .version napi/package.json)

if [[ $event_name == push && $ref_type == tag && $ref_name != "v$version" ]]; then
  printf '::error::Expected release tag v%s, got %s\n' "$version" "$ref_name" >&2
  exit 1
fi

run=true

if [[ $event_name == push && $ref_type == branch ]]; then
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
    echo "Version $version was not bumped in this push; skipping release." >&2
    run=false
  elif git ls-remote --exit-code --tags origin "refs/tags/v$version" >/dev/null 2>&1; then
    echo "Tag v$version already exists; skipping release." >&2
    run=false
  fi
fi

dry_run=false
if [[ $event_name == workflow_dispatch && $dry_run_input == true ]]; then
  dry_run=true
fi

publish=false
if [[ $run == true && $dry_run == false ]]; then
  publish=true
fi

release_push=false
if [[ $event_name == push && $ref_type == branch && $run == true ]]; then
  release_push=true
fi

{
  echo "version=$version"
  echo "run=$run"
  echo "publish=$publish"
  echo "release_push=$release_push"
}
