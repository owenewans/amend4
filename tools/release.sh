#!/bin/sh
set -eu

cd "$(dirname "$0")/.."

number=${1:-}
number=${number#v}

if ! printf '%s\n' "$number" | grep -qxE '(0|[1-9][0-9]*)(\.(0|[1-9][0-9]*)){2}'; then
    echo "usage: tools/release.sh 0.2.0" >&2
    exit 1
fi

git fetch -q origin '+refs/heads/*:refs/remotes/origin/*' '+refs/tags/*:refs/tags/*'

if [ -n "$(git status --porcelain)" ]; then
    echo "commit the changes first" >&2
    exit 1
fi

if [ "$(git rev-parse HEAD)" != "$(git rev-parse '@{upstream}')" ]; then
    echo "push the branch first" >&2
    exit 1
fi

last=$(git tag --merged HEAD | grep '^dj' | while read -r name; do printf '%s' "$name" | base64 -d; echo; done | sort -V | tail -n 1)

if [ -n "$last" ] && [ "$(printf '%s\n' "$last" "v$number" | sort -V | tail -n 1)" = "$last" ]; then
    echo "the last release is $last" >&2
    exit 1
fi

name=$(printf 'v%s' "$number" | base64 -w 0)

git tag "$name"
git push -q origin "refs/tags/$name"

echo "v$number is $name"
