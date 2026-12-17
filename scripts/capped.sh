#!/usr/bin/env bash
# Runs a command under this machine's build limits: a hard memory cap with no swap, at
# low priority, in a systemd user scope. Builds and test runs go through it (the push
# hook, windows-check.sh, and by hand: `scripts/capped.sh scripts/ci-check.sh`).
#
# The cap is GOLDMAN_BUILD_MEM_MAX if set, else the first line of .build-mem-max at the
# repository root (not committed: one per machine), else 2000M, which is globule's.
# CLAUDE.md says how to size it.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"

mem_max="${GOLDMAN_BUILD_MEM_MAX:-}"
if [ -z "$mem_max" ] && [ -r "$root/.build-mem-max" ]; then
    mem_max="$(head -n1 "$root/.build-mem-max" | tr -d '[:space:]')"
fi
mem_max="${mem_max:-2000M}"

exec systemd-run --user --scope --quiet -p MemoryMax="$mem_max" -p MemorySwapMax=0 -- \
    nice -n 19 "$@"
