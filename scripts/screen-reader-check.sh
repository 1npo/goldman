#!/usr/bin/env bash
# Opens the desktop app on your desktop with Orca reading it, connected to a throwaway
# server with made-up data (docs/developer-guide/screen-reader-checklist.md). Closing the
# window stops everything this started.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
harness="$root/scripts/ui-harness.sh"
export GOLDMAN_HARNESS_DIR="/tmp/goldman-screen-reader-$(id -u)"
command -v orca > /dev/null || { echo "screen-reader-check: Orca is not installed" >&2; exit 1; }
# Seconds when nothing changed; the frontend is embedded, so a stale build is the old app.
(cd "$root" && scripts/capped.sh cargo build --quiet)

orca_pid=
cleanup() {
    [ -z "$orca_pid" ] || kill "$orca_pid" 2> /dev/null || true
    "$harness" stop > /dev/null
}
trap cleanup EXIT
HARNESS_SQL="$root/scripts/sample-data.sql" "$harness" start > /dev/null
# The harness's own unseen copy of the app is not wanted: Orca would know of two.
kill "$(cat "$GOLDMAN_HARNESS_DIR/app.pid")" 2> /dev/null || true
rm -f "$GOLDMAN_HARNESS_DIR/app.pid" # or stop would signal it again, reused or not
# An Orca that is already running is left as it is.
if ! pgrep -x -u "$(id -u)" orca > /dev/null; then
    orca > "$GOLDMAN_HARNESS_DIR/orca.log" 2>&1 &
    orca_pid=$!
fi
"$harness" cli ui
