#!/usr/bin/env bash
# Claude Code PreToolUse hook for Bash: blocks `git push` of a version bump until
# scripts/ci-check.sh passes. Reads the hook JSON on stdin; exit 2 blocks the call and shows stderr to
# Claude. Any other command passes straight through.
set -uo pipefail
cd "$(dirname "$0")/.."

command=$(jq -r '.tool_input.command // empty')
if ! grep -Eq '(^|[;&|[:space:]])git[[:space:]]+(-[^[:space:]]+[[:space:]]+)*push([[:space:]]|$)' <<<"$command"; then
    exit 0
fi

# CI only runs for a version bump (see .github/workflows/release.yaml), so only a push
# that carries one needs the checks. Documentation and other pushes go straight through.
if ! scripts/version-is-new.sh; then
    exit 0
fi

# ci-check.sh records the tree it passed on; a clean checkout of that tree is done.
tree=$(git rev-parse 'HEAD^{tree}')
if [ -z "$(git status --porcelain)" ] && [ "$(cat target/ci-check-passed 2>/dev/null)" = "$tree" ]; then
    exit 0
fi

# Otherwise run it under the machine's build cap (scripts/capped.sh): a full Rust build
# and test run can take all of a small machine's memory. A fresh build outlasts the
# hook's timeout, so run scripts/ci-check.sh by hand first (it records its pass) and
# then push.
if output=$(scripts/capped.sh scripts/ci-check.sh 2>&1); then
    exit 0
fi
{
    echo "Blocked: the CI checks fail, so this push would fail CI. Fix them first."
    echo "$output" | tail -60
} >&2
exit 2
