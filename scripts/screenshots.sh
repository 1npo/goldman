#!/usr/bin/env bash
# Retakes the screenshots in docs/images/: Budgets in day, dusk and night for the README,
# and for the gallery (docs/user-guide/screenshots.md) each sidebar page and Connect, in
# night. All 936x961, from the UI harness (scripts/ui-harness.sh) over the made-up data of
# scripts/sample-data.sql.
#
#   scripts/screenshots.sh
#
# Everything runs in network and host-name namespaces of its own, where the only
# interface is loopback: the Connect page searches the LAN, and must find neither your
# server nor your machine's name. Dates in the images are relative to today.
#
# Needs what the harness needs (sway, wtype, grim, gcc with wayland-client, gpg), and
# util-linux's unshare.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
images="$root/docs/images"
harness="$root/scripts/ui-harness.sh"

if [ "${1:-}" != --isolated ]; then
    "$root/scripts/capped.sh" cargo build --locked --manifest-path "$root/Cargo.toml" -p goldman
    exec unshare --map-current-user --keep-caps --net --uts "$0" --isolated
fi

# Never go on with a way out: run by hand, --isolated does nothing.
[ -z "$(ip -o link show up)" ] || { echo "screenshots: not in a network of its own (run it with no arguments)" >&2; exit 1; }
ip link set lo up
hostname laptop

# A fixed place, since the System page shows its paths. Only one this script made is removed.
export GOLDMAN_HARNESS_DIR=/tmp/goldman-demo
if [ -e "$GOLDMAN_HARNESS_DIR" ]; then
    [ -O "$GOLDMAN_HARNESS_DIR" ] && [ -f "$GOLDMAN_HARNESS_DIR/.screenshots" ] ||
        { echo "screenshots: $GOLDMAN_HARNESS_DIR exists and this script did not make it" >&2; exit 1; }
    rm -rf -- "$GOLDMAN_HARNESS_DIR"
fi
mkdir -m 700 "$GOLDMAN_HARNESS_DIR"
touch "$GOLDMAN_HARNESS_DIR/.screenshots"
trap '"$harness" stop > /dev/null' EXIT

export TZ=UTC LANG=en_US.UTF-8 LC_ALL=en_US.UTF-8
export HARNESS_WIDTH=936 HARNESS_HEIGHT=961 HARNESS_PORT=24443
export GOLDMAN_BIN="$root/target/debug/goldman"
unset GOLDMAN_DATABASE GOLDMAN_LOG_LEVEL GOLDMAN_TOKEN_ENTRY GOLDMAN_UI_SPEED_CHECK PLAID_ENV

# The fixture has a bank that needs a login: without its banner, the pages are clearer.
sql="$GOLDMAN_HARNESS_DIR/screenshots.sql"
cat "$root/scripts/sample-data.sql" - > "$sql" <<'SQL'
UPDATE items SET status = 'ok', error_code = NULL WHERE status = 'login_required';
SQL

h() { "$harness" "$@"; }
# The pointer rests on the title bar's empty middle, where it opens no tooltip.
park() { h move 600 20; }
click() { h move "$1" "$2"; h click; }
shot() {
    park
    sleep "${2:-2}"
    # Messages stay until closed, and the focused row shows its tooltip: Escape hides the
    # tooltip first, then closes the messages.
    h keys -k Escape
    h keys -k Escape
    click 130 720 # the sidebar's empty space, so the keys leave no focus ring behind
    park
    sleep 1
    h shot "$1" > /dev/null
    cp "$GOLDMAN_HARNESS_DIR/shots/$1.png" "$images/$1.png"
    echo "docs/images/$1.png"
}
# No title bar: the app draws its own window buttons.
borderless() { h swaymsg border none > /dev/null; sleep 1; }
# The sidebar's theme buttons, which change the theme without restarting the app.
theme() {
    case "$1" in day) click 39 929 ;; dusk) click 84 929 ;; night) click 129 929 ;; esac
    sleep 1.5
}

mkdir -p "$images"
echo night > "$GOLDMAN_HARNESS_DIR/theme"
HARNESS_SQL="$sql" h start > /dev/null
borderless
# A rule with several conditions, for the Rules page.
h cli rules add name "CREDIT CRD" credit-card-payments --kind contains \
    --and "amount between 50.." --or "name contains CARD PAYMENT" > /dev/null

# The harness's server has no Pub/Sub to pull from, and says so after a few tries: wait for
# that, then dismiss the banner, so that it can't arrive halfway through.
echo "waiting for the server's webhook warning..."
for _ in $(seq 60); do
    h cli rules list 2>&1 | grep -q 'cannot pull webhooks' && break
    sleep 2
done
h keys 2
sleep 2
h keys 1
sleep 2
click 888 105
sleep 1

click 130 720 # off the heading the keys above focused
sleep 1
shot budgets-night
theme day
shot budgets-day
theme dusk
shot budgets-dusk
theme night

h keys 2
shot transactions
h keys 3
shot balances 4
h keys 4
shot analytics 4
h keys 5
shot alerts
h keys 6
shot institutions 8 # after the toast that Plaid could not be asked
h keys g -s 300 y
shot categories
h keys g -s 300 r
shot rules
h keys g -s 300 s
shot system 4
h keys -M ctrl -k comma -m ctrl
shot settings

# Connect, as a new device first sees it.
h stop > /dev/null
rm -f "$GOLDMAN_HARNESS_DIR/theme"
HARNESS_FRESH=1 HARNESS_SQL="$sql" h start > /dev/null
borderless
theme night
shot connect 8 # after the search of the (empty) network
