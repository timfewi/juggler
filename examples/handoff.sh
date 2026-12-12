#!/usr/bin/env bash
# Run in a fresh project without a model, a daemon or a real deployment.
set -euo pipefail
binary=$(realpath "${1:-$(command -v juggler)}")
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
export XDG_STATE_HOME="$tmp/state"
mkdir "$tmp/project"
cd "$tmp/project"
mkdir src
echo 'version=21' > src/release.conf

"$binary" focus release >/dev/null
"$binary" tree source src >/dev/null
"$binary" run preflight --on source -- grep -qx version=21 src/release.conf
before=$("$binary" brief)
echo "$before"
[[ $before == *'"status":"passed"'* ]]

echo 'version=22' > src/release.conf
after=$("$binary" brief)
echo "$after"
[[ $after == *'"status":"stale"'* && $after == *'"invalidated_by":"source"'* ]]
