# shellcheck shell=bash
# Sourced by version-is-new.sh, publish-release.sh, and release-notes.sh: asks GitHub's
# API which releases of this repository are published. A version is released only when
# its GitHub Release is published; a tag alone doesn't count.
#
# The repository is GITHUB_REPOSITORY, else the one origin points at. A token in
# GH_TOKEN or GITHUB_TOKEN is used when there is one; the repository is public, so
# asking needs none.

releases_repo() {
    if [ -n "${GITHUB_REPOSITORY:-}" ]; then
        echo "$GITHUB_REPOSITORY"
        return
    fi
    git remote get-url origin |
        sed -E 's#/$##; s#\.git$##; s#^.*[:/]([^/:]+/[^/]+)$#\1#'
}

# github_get PATH FILE: saves the answer to GET /repos/<repo>PATH in FILE and prints
# the HTTP status, 000 if there was no answer.
github_get() {
    local token="${GH_TOKEN:-${GITHUB_TOKEN:-}}"
    # The token goes in on stdin: the process list shows arguments.
    if [ -n "$token" ]; then printf 'Authorization: Bearer %s\n' "$token"; fi |
        curl -sS --max-time 30 -o "$2" -w '%{http_code}' \
            -H 'Accept: application/vnd.github+json' -H @- \
            "https://api.github.com/repos/$(releases_repo)$1" || true
}

# release_published VERSION: 0 published, 1 not published, 2 can't tell (the reason is
# on stderr). "Not published" is only ever GitHub's own answer.
release_published() {
    local body status result=2
    body=$(mktemp)
    status=$(github_get "/releases/tags/v$1" "$body")
    case $status in
        200) result=0 ;;
        404)
            # A wrong or unreadable repository answers 404 to everything.
            status=$(github_get "" "$body")
            [ "$status" != 200 ] || result=1
            ;;
    esac
    [ "$result" != 2 ] || echo "GitHub answered HTTP $status for $(releases_repo)" >&2
    rm -f "$body"
    return "$result"
}

# newest_release [BELOW]: prints the highest version X.Y.Z with a published release,
# only those lower than BELOW if it is given, or nothing if there is none. 2: can't tell.
newest_release() {
    local body status result=0
    body=$(mktemp)
    status=$(github_get "/releases?per_page=100" "$body")
    if [ "$status" != 200 ]; then
        echo "GitHub answered HTTP $status for $(releases_repo)" >&2
        result=2
    else
        # A token with write access also lists drafts, which aren't releases yet.
        python3 -I - "$body" "${1:-}" <<'PY' || result=2
import json
import re
import sys


def parts(version):
    match = re.fullmatch(r'v?(\d+)\.(\d+)\.(\d+)', version)
    return tuple(map(int, match.groups())) if match else None


with open(sys.argv[1], encoding='utf-8') as file:
    releases = json.load(file)
below = parts(sys.argv[2])
found = [
    version
    for release in releases
    if not release['draft']
    and (version := parts(release['tag_name']))
    and (below is None or version < below)
]
if found:
    print('.'.join(map(str, max(found))))
PY
    fi
    rm -f "$body"
    return "$result"
}
