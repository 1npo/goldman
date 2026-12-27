#!/usr/bin/env bash
# Times the desktop app's Transactions page with over 2000 transactions in a window of 1127x1233
# (SPEED_WIDTH, SPEED_HEIGHT), in the headless harness (scripts/ui-harness.sh): the sidebar's
# slide, the command palette, scrolling, and changing pages. Fails when one is slower than its limit in
# crates/goldman/ui/js/speed-check.js. Run it after a change to the shell, to tables, or to
# the Transactions page; it needs what the harness needs, so CI doesn't run it.
#
#   cargo build && scripts/ui-speed.sh        ($GOLDMAN_BIN: another binary)
#
# Its files stay in /tmp/goldman-speed-$UID, and the next run uses them again.
set -euo pipefail
cd "$(dirname "$0")/.."
work="/tmp/goldman-speed-$(id -u)"
mkdir -p "$work"
export GOLDMAN_HARNESS_DIR="$work/harness" GOLDMAN_UI_SPEED_CHECK=1
export HARNESS_WIDTH="${SPEED_WIDTH:-1127}" HARNESS_HEIGHT="${SPEED_HEIGHT:-1233}"
export HARNESS_RENDERER="${HARNESS_RENDERER:-gles2}" HARNESS_SQL="$work/more.sql"
# Each of the fixture's posted transactions 60 times more: over 2000, some years of them.
cat > "$HARNESS_SQL" <<'SQL'
WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 60)
INSERT INTO transactions
SELECT t.transaction_id || '-x' || i, t.account_id, t.lineage_id || '-x' || i, NULL, t.amount_cents,
    t.currency, t.date, t.authorized_date, t.period_date, t.name, t.merchant_name, t.plaid_pfc_primary,
    t.plaid_pfc_detailed, t.pending, t.raw_json, t.first_seen_at, t.updated_at, t.removed_at
FROM transactions t, n WHERE t.removed_at IS NULL AND t.pending = 0;
SQL
trap 'scripts/ui-harness.sh stop > /dev/null 2>&1 || true' EXIT
timeout 90 scripts/ui-harness.sh start > "$work/start.txt" 2>&1 < /dev/null || { cat "$work/start.txt" >&2; exit 1; }

log="$GOLDMAN_HARNESS_DIR/app.log"
for _ in $(seq 120); do
    grep -q 'SPEED done\|SPEED error' "$log" && break
    sleep 1
done
{ grep -o 'SPEED .*' "$log" || true; } | awk '
    $2 == "window" || $2 == "error" { sub(/^SPEED /, ""); print; next }
    $2 == "done" { done = 1; next }
    { bad = $3 + 0 > $4 + 0; if (bad) slow = 1
      printf "%-28s %8s  (limit %s)%s\n", $2, $3, $4, bad ? "  TOO MUCH" : "" }
    END { if (!done) print "The check did not finish."; exit !done || slow }'
