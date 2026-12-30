#!/usr/bin/env bash
# Prints the GitHub Release notes for VERSION: the components that changed since the
# previous release (server, client, CLI, UI, relay, code they share), whether the API version moved,
# and the commits. The previous release is the newest published GitHub Release below
# VERSION, so a tag left by a failed release doesn't count. The release workflow runs
# it; it works locally too, on HEAD and with the tags fetched.
#
#   scripts/release-notes.sh 0.38.0
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/github-releases.sh

version="${1:?usage: scripts/release-notes.sh VERSION}"
previous=$(newest_release "$version") || {
    echo "Can't tell which version was released before $version. Re-run when GitHub answers." >&2
    exit 1
}
previous=${previous:+v$previous}
if [ -n "$previous" ] && ! git rev-parse -q --verify "refs/tags/$previous^{commit}" >/dev/null; then
    echo "The tag $previous isn't in this checkout: git fetch --tags" >&2
    exit 1
fi
range="${previous:+$previous..}HEAD"

src=crates/goldman/src
# Paths that make up each component. A change anywhere else (docs, CI, tests) names none.
declare -A paths=(
    [Server]="$src/server $src/services $src/domain $src/storage $src/sync.rs $src/doctor.rs crates/goldman/migrations crates/goldman/templates/email deploy/goldman-server.service"
    [Client]="$src/client $src/mdns.rs"
    [CLI]="$src/cli crates/goldman/templates/link"
    [UI]="crates/goldman/ui $src/ui crates/goldman/tauri.conf.json crates/goldman/capabilities crates/goldman/icons deploy/goldman.desktop"
    [Relay]="relay"
    [Shared]="$src/config $src/system $src/secrets.rs $src/logging.rs $src/lib.rs $src/error.rs $src/main.rs"
)

changed=()
for component in Server Client CLI UI Relay Shared; do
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
cat <<NOTES
### Downloads

| | With the desktop app | Server and CLI only |
|---|---|---|
| Debian, Ubuntu (amd64) | \`goldman_${version}_amd64.deb\` | \`goldman-headless_${version}_amd64.deb\` |
| Linux (x86_64) | \`goldman-${version}-linux-x86_64.tar.gz\` | \`goldman-headless-${version}-linux-x86_64.tar.gz\` |
| Windows (x86_64) | \`goldman-${version}-windows-x86_64.zip\` | \`goldman-headless-${version}-windows-x86_64.zip\` |

The app's Linux builds need WebKitGTK 4.1 (the .deb installs it); on Windows it uses WebView2, part of Windows 10 and 11. See [Installation](https://github.com/1npo/goldman/blob/main/docs/USER_GUIDE.md#installation).

NOTES
echo "### Commits${previous:+ since $previous}"
echo
git log --no-merges --format='- %s' "$range"
