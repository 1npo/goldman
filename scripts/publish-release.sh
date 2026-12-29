#!/usr/bin/env bash
# What the release job of .github/workflows/release.yaml does after writing the notes:
# tags this commit v<VERSION> and creates the GitHub Release with the assets. It
# publishes for real; nothing else should run it.
#
#   scripts/publish-release.sh VERSION NOTES ASSET...
#
# It needs GH_TOKEN with permission to write contents, and writes released=true or
# released=false to GITHUB_OUTPUT: true when this commit's Release of VERSION is
# published, by this run or an earlier one (crates.io waits for it).
#
#   Published Release    Tag        What it does
#   yes                  any        nothing
#   no                   none       tags and releases
#   no                   present    deletes the tag, then tags and releases
#
# A version older than the newest published Release, or no answer from GitHub, fails
# and touches nothing. A tag is deleted only for VERSION, and only after GitHub has
# said VERSION has no published Release. Only one of these may run at a time.
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/github-releases.sh

usage="usage: scripts/publish-release.sh VERSION NOTES ASSET..."
version=${1:?$usage}
notes=${2:?$usage}
shift 2
tag="v$version"

fail() {
    echo "::error::$*" >&2
    exit 1
}

released() { echo "released=$1" >>"${GITHUB_OUTPUT:-/dev/stdout}"; }

# The commit the tag points at on origin; nothing if origin has no such tag.
tagged_commit() {
    local refs
    refs=$(git ls-remote origin "refs/tags/$tag" "refs/tags/$tag^{}") || return 1
    # An annotated tag names its commit on the ^{} line, which comes last.
    awk 'END { print $1 }' <<<"$refs"
}

delete_tag() { git push origin ":refs/tags/$tag"; }

[ $# -gt 0 ] || fail "$usage"
for file in "$notes" "$@"; do
    [ -f "$file" ] || fail "No such file: $file. Nothing was changed."
done

status=0
release_published "$version" || status=$?
case $status in
    0)
        tagged=$(tagged_commit) ||
            fail "$tag is released, but its tag can't be read from origin. Re-run this job."
        if [ "$tagged" = "$(git rev-parse HEAD)" ]; then
            echo "$tag is already released from this commit"
            released true
        else
            echo "::warning::$tag is already released from another commit, so this commit isn't released. To release it, bump the version."
            released false
        fi
        exit 0
        ;;
    1) ;;
    *) fail "Can't tell whether $tag's Release is published, so nothing was changed. Re-run this job when GitHub answers." ;;
esac

newest=$(newest_release) ||
    fail "Can't tell which version was released last, so nothing was changed. Re-run this job when GitHub answers."
[ "$newest" != "$version" ] ||
    fail "GitHub lists $tag's Release but doesn't return it, so nothing was changed. Check the repository's releases, then re-run this job."
if [ -n "$newest" ] && [ "$(printf '%s\n' "$version" "$newest" | sort -V | head -n1)" = "$version" ]; then
    fail "$version is older than the newest Release, v$newest, so it isn't released and nothing was changed. To release, bump the version above $newest."
fi

tagged=$(tagged_commit) || fail "Can't read the tags on origin, so nothing was changed. Re-run this job."
if [ -n "$tagged" ]; then
    echo "$tag is tagged but has no published Release; deleting the tag"
    delete_tag || fail "Can't delete the tag $tag on origin. Re-run this job."
fi

# -f: the checkout may still have the tag that was just deleted.
git -c user.name="github-actions[bot]" \
    -c user.email="41898282+github-actions[bot]@users.noreply.github.com" \
    tag -f -a "$tag" -m "$tag"
git push origin "refs/tags/$tag" ||
    fail "Can't push the tag $tag, so nothing was released. Fix the cause the log shows, then re-run this job or push the fix."

# gh makes a draft, uploads the assets, and publishes it last.
if gh release create "$tag" --verify-tag --title "goldman $version" --notes-file "$notes" "$@"; then
    released true
    exit 0
fi

# gh failed, but publishing may have gone through all the same: ask before cleaning up.
status=0
release_published "$version" || status=$?
case $status in
    0)
        echo "gh reported an error, but $tag's Release is published"
        released true
        ;;
    1)
        delete_tag ||
            fail "Creating the Release failed, and the tag $tag couldn't be deleted. Re-run this job: it deletes the tag and tries again."
        fail "Creating the Release failed, so the tag $tag was deleted. Fix the cause, then re-run this job or push the fix."
        ;;
    *)
        fail "Creating the Release failed, and GitHub can't say whether it is published, so the tag $tag was kept. Re-run this job: if there is no Release, it deletes the tag and tries again."
        ;;
esac
