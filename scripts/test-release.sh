#!/usr/bin/env bash
# Tests version-is-new.sh, publish-release.sh, and release-notes.sh, each case on a
# throwaway git repository and remote, with stand-ins for gh and curl that play GitHub.
# Nothing reaches the network. CI and ci-check.sh run it.
#
#   scripts/test-release.sh
set -uo pipefail
scripts=$(cd "$(dirname "$0")" && pwd)

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# Nothing from this machine or the CI job: no git config, token, repository, or output.
unset GH_TOKEN GITHUB_TOKEN GITHUB_OUTPUT GIT_DIR GIT_WORK_TREE
export HOME="$tmp" GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 TZ=UTC
export GIT_AUTHOR_NAME=test GIT_AUTHOR_EMAIL=test@example.com
export GIT_COMMITTER_NAME=test GIT_COMMITTER_EMAIL=test@example.com
export GITHUB_REPOSITORY=example/goldman

# --- Stand-ins -----------------------------------------------------------------------

mkdir "$tmp/bin"

# GitHub's state is in $FAKE: `published` and `drafts` list versions, one a line; a
# file `down` means no answer, `limited` a 403, and `no-repo` a 404 for everything.
cat >"$tmp/bin/curl" <<'STUB'
#!/usr/bin/env bash
out="" url="" auth=none
while [ $# -gt 0 ]; do
    case $1 in
        -o) out=$2; shift ;;
        -w | --max-time) shift ;;
        -H) case $2 in Authorization:*) auth=$2 ;; esac; shift ;;
        https://*) url=$1 ;;
    esac
    shift
done
echo "$auth" >>"$FAKE/auth"
if [ -e "$FAKE/down" ]; then printf 000; exit 7; fi
: >"$out"
if [ -e "$FAKE/limited" ]; then printf 403; exit 0; fi
path=${url#https://api.github.com/repos/example/goldman}
if [ -e "$FAKE/no-repo" ] || [ "$path" = "$url" ]; then printf 404; exit 0; fi
case $path in
    "") printf 200 ;;
    /releases/tags/v*)
        if grep -qxF "${path#/releases/tags/v}" "$FAKE/published"; then printf 200; else printf 404; fi
        ;;
    "/releases?per_page=100")
        python3 -I - "$FAKE" >"$out" <<'PY'
import json
import pathlib
import sys

fake = pathlib.Path(sys.argv[1])
print(json.dumps([
    {'tag_name': f'v{version}', 'draft': draft}
    for name, draft in (('drafts', True), ('published', False))
    for version in (fake / name).read_text().split()
]))
PY
        printf 200
        ;;
    *) printf 404 ;;
esac
STUB

# `gh release create`, doing what $FAKE/gh-does says: publish (default), fail,
# fail-after-publishing, or fail-and-go-down.
cat >"$tmp/bin/gh" <<'STUB'
#!/usr/bin/env bash
echo "$*" >>"$FAKE/gh"
tag=$3
case $(cat "$FAKE/gh-does" 2>/dev/null) in
    fail) exit 1 ;;
    fail-after-publishing) echo "${tag#v}" >>"$FAKE/published"; exit 1 ;;
    fail-and-go-down) touch "$FAKE/down"; exit 1 ;;
esac
# --verify-tag: the tag must be on the remote already.
git ls-remote --exit-code origin "refs/tags/$tag" >/dev/null || exit 1
echo "${tag#v}" >>"$FAKE/published"
STUB

chmod +x "$tmp/bin/curl" "$tmp/bin/gh"
export PATH="$tmp/bin:$PATH"

# --- Fixtures and assertions ---------------------------------------------------------

# A repository at version 1.1.0 with two commits, both on its remote, and a GitHub that
# has released 1.0.0 from the first.
setup() {
    local dir
    dir=$(mktemp -d "$tmp/case.XXXXXX")
    export FAKE="$dir/github"
    mkdir -p "$FAKE" "$dir/repo/scripts" "$dir/repo/crates/goldman/src"
    echo 1.0.0 >"$FAKE/published"
    : >"$FAKE/drafts"
    git init -q --bare "$dir/origin.git"
    git init -q -b main "$dir/repo"
    cd "$dir/repo" || exit 1
    git remote add origin "$dir/origin.git"
    cp "$scripts"/{github-releases.sh,version-is-new.sh,publish-release.sh,release-notes.sh} scripts/
    echo 'pub const API_VERSION: u32 = 1;' >crates/goldman/src/lib.rs
    printf '[workspace.package]\nversion = "1.0.0"\n' >Cargo.toml
    git add -A && git commit -qm "First release"
    git tag -a v1.0.0 -m v1.0.0
    printf '[workspace.package]\nversion = "1.1.0"\n' >Cargo.toml
    git commit -qam "Bump version to 1.1.0"
    git push -q origin main v1.0.0
    echo notes >"$dir/notes.md"
    echo asset >"$dir/asset"
    notes=$dir/notes.md asset=$dir/asset
}

publish() {
    export GITHUB_OUTPUT="$FAKE/output"
    : >"$FAKE/output"
    scripts/publish-release.sh "${1:-1.1.0}" "$notes" "$asset" >"$FAKE/log" 2>&1
}

# The commit the remote's tag points at, or nothing.
remote_tag() {
    git ls-remote origin "refs/tags/$1" "refs/tags/$1^{}" | awk 'END { print $1 }'
}

# A tag on the first commit that no release came of, as a dead runner leaves it.
stale_tag() {
    git tag -a "$1" -m "$1" HEAD~1
    git push -q origin "$1"
}

failures=0
case_name=""

check() {
    local what=$1
    shift
    if ! "$@"; then
        echo "FAIL $case_name: $what"
        [ ! -s "$FAKE/log" ] || sed 's/^/    | /' "$FAKE/log"
        failures=$((failures + 1))
    fi
}
is() { [ "$1" = "$2" ] || { echo "    expected '$2', got '$1'"; return 1; }; }
says() { grep -qF -- "$1" "$FAKE/log"; }
gh_calls() { wc -l 2>/dev/null <"$FAKE/gh" || echo 0; }
released() { cat "$FAKE/output"; }
asked() {
    local status=0
    scripts/version-is-new.sh "$@" >"$FAKE/log" 2>&1 || status=$?
    echo "$status"
}

# --- version-is-new.sh ---------------------------------------------------------------

test_version_without_a_release_is_new_even_if_tagged() {
    setup
    stale_tag v1.1.0

    check "exit 0" is "$(asked)" 0
}

test_released_version_is_not_new() {
    setup

    check "exit 1" is "$(asked 1.0.0)" 1
}

test_no_answer_or_the_wrong_repository_cannot_tell() {
    local state
    for state in down limited no-repo; do
        setup
        touch "$FAKE/$state"

        check "exit 2 when $state" is "$(asked)" 2
    done
}

test_a_token_is_sent_when_there_is_one() {
    setup

    asked >/dev/null
    check "no token sent without one" is "$(sort -u "$FAKE/auth")" none
    : >"$FAKE/auth"
    GH_TOKEN=t0ken asked >/dev/null
    check "token sent" is "$(sort -u "$FAKE/auth")" "Authorization: Bearer t0ken"
}

test_repository_comes_from_origin_outside_actions() {
    setup
    local url
    for url in git@github-host:owner/name.git https://github.com/owner/name ssh://git@github.com/owner/name.git; do
        git remote set-url origin "$url"

        check "repository of $url" is "$(unset GITHUB_REPOSITORY && source scripts/github-releases.sh && releases_repo)" owner/name
    done
}

# --- publish-release.sh --------------------------------------------------------------

test_new_version_is_tagged_and_released() {
    setup

    check "succeeds" publish
    check "tags this commit" is "$(remote_tag v1.1.0)" "$(git rev-parse HEAD)"
    check "creates the release" is "$(cat "$FAKE/gh")" \
        "release create v1.1.0 --verify-tag --title goldman 1.1.0 --notes-file $notes $asset"
    check "reports released" is "$(released)" released=true
}

test_running_again_after_publishing_changes_nothing() {
    setup
    publish

    check "succeeds" publish
    check "one release" is "$(gh_calls)" 1
    check "reports released" is "$(released)" released=true
}

test_release_of_another_commit_is_left_alone() {
    setup

    check "succeeds" publish 1.0.0
    check "tag unmoved" is "$(remote_tag v1.0.0)" "$(git rev-parse HEAD~1)"
    check "no release made" is "$(gh_calls)" 0
    check "reports not released" is "$(released)" released=false
}

test_tag_without_a_release_is_applied_again() {
    setup
    stale_tag v1.1.0
    git tag -d v1.1.0 >/dev/null

    check "succeeds" publish
    check "tag moved to this commit" is "$(remote_tag v1.1.0)" "$(git rev-parse HEAD)"
    check "reports released" is "$(released)" released=true
}

test_checkout_that_already_has_the_old_tag_works() {
    setup
    stale_tag v1.1.0

    check "succeeds" publish
    check "tag moved to this commit" is "$(remote_tag v1.1.0)" "$(git rev-parse HEAD)"
}

test_failure_before_publishing_deletes_the_tag() {
    setup
    echo fail >"$FAKE/gh-does"

    check "fails" eval '! publish'
    check "tag deleted" is "$(remote_tag v1.1.0)" ""
    check "not reported released" is "$(released)" ""

    rm "$FAKE/gh-does"
    check "the next run releases" publish
    check "tagged" is "$(remote_tag v1.1.0)" "$(git rev-parse HEAD)"
}

test_error_after_publishing_keeps_the_tag() {
    setup
    echo fail-after-publishing >"$FAKE/gh-does"

    check "succeeds" publish
    check "tag kept" is "$(remote_tag v1.1.0)" "$(git rev-parse HEAD)"
    check "reports released" is "$(released)" released=true
}

test_failure_with_no_answer_afterwards_keeps_the_tag() {
    setup
    echo fail-and-go-down >"$FAKE/gh-does"

    check "fails" eval '! publish'
    check "tag kept" is "$(remote_tag v1.1.0)" "$(git rev-parse HEAD)"
    check "says to re-run" says "Re-run this job"
}

test_no_answer_touches_nothing() {
    local state
    for state in down limited no-repo; do
        setup
        stale_tag v1.1.0
        touch "$FAKE/$state"

        check "fails when $state" eval '! publish'
        check "tag untouched" is "$(remote_tag v1.1.0)" "$(git rev-parse HEAD~1)"
        check "no release made" is "$(gh_calls)" 0
        check "says nothing changed" says "nothing was changed"
    done
}

test_version_older_than_the_newest_release_is_refused() {
    setup
    echo 1.10.0 >>"$FAKE/published"
    stale_tag v1.1.0

    check "fails" eval '! publish'
    check "tag untouched" is "$(remote_tag v1.1.0)" "$(git rev-parse HEAD~1)"
    check "no release made" is "$(gh_calls)" 0
    check "names the newest" says "older than the newest Release, v1.10.0"
}

test_draft_does_not_count_as_newest() {
    setup
    echo 2.0.0 >"$FAKE/drafts"

    check "succeeds" publish
}

test_missing_asset_touches_nothing() {
    setup

    check "fails" eval '! scripts/publish-release.sh 1.1.0 "$notes" "dist/*" >"$FAKE/log" 2>&1'
    check "not tagged" is "$(remote_tag v1.1.0)" ""
}

# --- release-notes.sh ----------------------------------------------------------------

test_notes_start_from_the_newest_published_release_not_the_newest_tag() {
    setup
    # 1.0.1 and this version were tagged by runs that never published.
    stale_tag v1.0.1
    git tag -a v1.1.0 -m v1.1.0
    git push -q origin v1.1.0

    check "succeeds" eval 'scripts/release-notes.sh 1.1.0 >"$FAKE/log" 2>&1'
    check "since 1.0.0" says "### Commits since v1.0.0"
    check "lists the commit" says "- Bump version to 1.1.0"
}

test_notes_fail_without_an_answer() {
    setup
    touch "$FAKE/down"

    check "fails" eval '! scripts/release-notes.sh 1.1.0 >"$FAKE/log" 2>&1'
}

tests=$(declare -F | awk '$3 ~ /^test_/ { print $3 }')
for case_name in $tests; do
    "$case_name"
    cd "$tmp" || exit 1
done

count=$(wc -w <<<"$tests")
if [ "$failures" -ne 0 ]; then
    echo "test-release: $failures failed checks in $count tests"
    exit 1
fi
echo "test-release: $count tests passed"
