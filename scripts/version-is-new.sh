#!/usr/bin/env bash
# Is this version still to be released? A version is released only when its GitHub
# Release is published; a tag alone doesn't count. The release workflow asks before it
# builds anything.
#
#   scripts/version-is-new.sh [VERSION]    # default: the version in Cargo.toml
#
# Exit 0: not released. 1: released. 2: can't tell.
set -uo pipefail
cd "$(dirname "$0")/.."
source scripts/github-releases.sh

version=${1:-$(python3 -c "import tomllib; print(tomllib.load(open('Cargo.toml', 'rb'))['workspace']['package']['version'])")} || exit 2

status=0
release_published "$version" || status=$?
case $status in
    0) exit 1 ;;
    1) exit 0 ;;
    *)
        echo "Can't tell whether v$version is released." >&2
        exit 2
        ;;
esac
