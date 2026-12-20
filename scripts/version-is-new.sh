#!/usr/bin/env bash
# Exit 0 if the version in Cargo.toml has no tag on the remote yet (a version bump that
# CI will test and release), 1 if it is already tagged (CI does nothing for the push).
# If the remote can't be asked, say it is new: better to check than to skip.
set -uo pipefail
cd "$(dirname "$0")/.."
version=$(python3 -c "import tomllib; print(tomllib.load(open('Cargo.toml', 'rb'))['workspace']['package']['version'])") || exit 0
git ls-remote --exit-code --tags origin "refs/tags/v$version" >/dev/null 2>&1
case $? in
    0) exit 1 ;;   # the tag exists
    *) exit 0 ;;   # no tag (2) or the remote can't be reached
esac
