#!/usr/bin/env bash
# Claude Code PreToolUse hook for Bash: blocks `git push` until scripts/ci-check.sh
# passes. Reads the hook JSON on stdin; exit 2 blocks the call and shows stderr to
# Claude. Any other command passes straight through.
set -uo pipefail
cd "$(dirname "$0")/.."

command=$(jq -r '.tool_input.command // empty')
if ! grep -Eq '(^|[;&|[:space:]])git[[:space:]]+(-[^[:space:]]+[[:space:]]+)*push([[:space:]]|$)' <<<"$command"; then
    exit 0
fi

if output=$(scripts/ci-check.sh 2>&1); then
    exit 0
fi
{
    echo "Blocked: the CI checks fail, so this push would fail CI. Fix them first."
    echo "$output" | tail -60
} >&2
exit 2
