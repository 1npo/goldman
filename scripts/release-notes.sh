#!/usr/bin/env bash
# Prints the GitHub Release notes for VERSION: the components that changed since the
# previous release tag (server, client, CLI, UI, relay), whether the API version moved,
# and the commits. The release workflow runs it; it works locally too.
#
#   scripts/release-notes.sh 0.21.0
set -euo pipefail
cd "$(dirname "$0")/.."

version="${1:?usage: scripts/release-notes.sh VERSION}"
previous=$(git describe --tags --abbrev=0 --match 'v[0-9]*' HEAD 2>/dev/null || true)
range="${previous:+$previous..}HEAD"

src=crates/goldman/src
# Paths that make up each component. A change anywhere else (docs, CI, tests) names none.
declare -A paths=(
    [Server]="$src/server $src/services $src/domain $src/storage $src/sync.rs $src/doctor.rs crates/goldman/migrations crates/goldman/templates/email deploy"
    [Client]="$src/client $src/mdns.rs"
    [CLI]="$src/cli crates/goldman/templates/link"
    [UI]="crates/goldman/ui $src/ui"
    [Relay]="relay crates/goldman-relay"
)

changed=()
for component in Server Client CLI UI Relay; do
    # shellcheck disable=SC2086 # the path lists split on spaces on purpose
    if [ -n "$(git diff --name-only "${previous:-$(git hash-object -t tree /dev/null)}" HEAD -- ${paths[$component]})" ]; then
        changed+=("$component")
    fi
done

api_now=$(sed -n 's/^pub const API_VERSION: u32 = \([0-9]*\);/\1/p' "$src/lib.rs")
api_before=""
if [ -n "$previous" ]; then
    api_before=$(git show "$previous:$src/lib.rs" 2>/dev/null |
        sed -n 's/^pub const API_VERSION: u32 = \([0-9]*\);/\1/p' || true)
fi

echo "## goldman $version"
echo
if [ ${#changed[@]} -eq 0 ]; then
    echo "**Components changed**: none (documentation, tests, or build only)"
else
    echo "**Components changed**: $(IFS=,; echo "${changed[*]}" | sed 's/,/, /g')"
fi
echo
if [ -z "$api_before" ]; then
    echo "**API**: v$api_now"
elif [ "$api_before" = "$api_now" ]; then
    echo "**API**: v$api_now, unchanged. Clients and servers of any release with API v$api_now work together."
else
    echo "**API**: v$api_before → v$api_now. Upgrade the server and every client together."
fi
echo
echo "### Commits${previous:+ since $previous}"
echo
git log --no-merges --format='- %s' "$range"
