#!/usr/bin/env bash
# Drives the desktop app (`goldman ui`) in a headless sway, against a throwaway server
# over a copy of the fixture database, so a change can be looked at without touching the
# desktop session or the real config. Everything it starts is recorded by PID in $DIR and
# stopped by PID (never pkill -f). Every command targets the headless sway's own Wayland
# display and IPC socket, never $WAYLAND_DISPLAY or $SWAYSOCK of the caller.
#
#   scripts/ui-harness.sh start [sandbox|production]  build vptr, start sway, server, app
#                                                     (HARNESS_FRESH=1: no saved connection, so Connect shows)
#                                                     (HARNESS_SQL=FILE: more rows, run after the fixture loads;
#                                                     scripts/sample-data.sql is a made-up month)
#                                                     (HARNESS_PORT: the server's port; else the first free from 18765)
#                                                     (HARNESS_JOBS=FILE: the server's job history, a jobs.json)
#                                                     (HARNESS_MODEL_PROXY=http://127.0.0.1:PORT: a decision model
#                                                     with a made-up key, reached only through that proxy)
#                                                     (HARNESS_WIDTH, HARNESS_HEIGHT: the window; HARNESS_RENDERER=gles2: the GPU)
#   scripts/ui-harness.sh shot NAME                  screenshot to $DIR/shots/NAME.png
#   scripts/ui-harness.sh keys WTYPE_ARGS...          type keys (e.g. -k bracketleft)
#   scripts/ui-harness.sh move X Y | click [right] | drag X1 Y1 X2 Y2 | scroll N | hscroll N
#   scripts/ui-harness.sh resize W H                  output size
#   scripts/ui-harness.sh theme system|day|dusk|night|auto  write the theme preference and restart the app
#                                                     (light and dark still work: day and night)
#   scripts/ui-harness.sh restart-app                 restart the app (same profile)
#   scripts/ui-harness.sh swaymsg ARGS...             sway IPC on the headless sway
#   scripts/ui-harness.sh cli ARGS...                 the goldman CLI as the throwaway client
#   scripts/ui-harness.sh server-cli ARGS...          the goldman CLI as the server (token, fingerprint)
#   scripts/ui-harness.sh stop                        stop everything it started
#   scripts/ui-harness.sh status
#
# The server's token store is a throwaway GPG key and password store in the state directory,
# holding a made-up token for each linked institution of the database, so Institutions
# lists them. Plaid is never asked: the server is given no client ID or secret.
#
# $GOLDMAN_HARNESS_DIR is the state directory (default /tmp/goldman-harness-$UID-NAME, NAME
# being the checkout's directory, so that two worktrees each run a harness of their own);
# $GOLDMAN_BIN the binary (default target/debug/goldman, built by `cargo build`).
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
DIR="${GOLDMAN_HARNESS_DIR:-/tmp/goldman-harness-$(id -u)-$(basename "$root")}"
BIN="${GOLDMAN_BIN:-$root/target/debug/goldman}"
W0="${HARNESS_WIDTH:-1400}" H0="${HARNESS_HEIGHT:-900}"

pid_of() { [ -f "$DIR/$1.pid" ] && cat "$DIR/$1.pid" || true; }
alive() { local p; p="$(pid_of "$1")"; [ -n "$p" ] && kill -0 "$p" 2>/dev/null; }
need() { alive "$1" || { echo "harness: $1 is not running (start it first)" >&2; exit 1; }; }
display() { cat "$DIR/display"; }
sock() { cat "$DIR/ipc"; }
kill_pid() { local p; p="$(pid_of "$1")"; [ -n "$p" ] && kill "$p" 2>/dev/null || true; rm -f "$DIR/$1.pid"; }

# The environment of everything that belongs to the throwaway profile.
profile_env() {
    export HOME="$DIR/home" XDG_CONFIG_HOME="$DIR/home/.config" XDG_DATA_HOME="$DIR/home/.local/share"
    export XDG_CACHE_HOME="$DIR/home/.cache" GOLDMAN_CONFIG="$DIR/home/.config/goldman/config.toml"
}
server_env() {
    export HOME="$DIR/server" XDG_CONFIG_HOME="$DIR/server/.config" XDG_DATA_HOME="$DIR/server/.local/share"
    export XDG_CACHE_HOME="$DIR/server/.cache" GOLDMAN_CONFIG="$DIR/server/.config/goldman/config.toml"
    # The caller's secrets and password store are never the throwaway server's.
    export PASSWORD_STORE_DIR="$DIR/server/password-store" GNUPGHOME="$DIR/server/gnupg"
    unset PASSWORD_STORE_KEY PASSWORD_STORE_GPG_OPTS GPG_AGENT_INFO
    unset PLAID_CLIENT_ID PLAID_SECRET SMTP_PASSWORD TYPESAFE_API_KEY GCP_HOME_KEY
    unset GOOGLE_APPLICATION_CREDENTIALS GOOGLE_CLOUD_PROJECT
    # These beat the config file: the caller's would be its database and token store.
    unset GOLDMAN_DATABASE GOLDMAN_TOKEN_ENTRY PLAID_ENV
}

start_sway() {
    alive sway && return
    printf 'output HEADLESS-1 resolution %sx%s\n' "$W0" "$H0" > "$DIR/sway.conf"
    # Sway says which display and IPC socket are its own: another harness may be
    # starting a sway of its own at the same moment.
    printf 'exec sh -c '\''printf "%%s\\n" "$WAYLAND_DISPLAY" "$SWAYSOCK" > "%s"'\''\n' "$DIR/sway.env" >> "$DIR/sway.conf"
    echo "$W0" > "$DIR/w"; echo "$H0" > "$DIR/h" # a size left from a resize is gone
    rm -f "$DIR/sway.env"
    (
        unset SWAYSOCK I3SOCK
        export WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER="${HARNESS_RENDERER:-pixman}" WAYLAND_DISPLAY=
        exec sway -c "$DIR/sway.conf" > "$DIR/sway.log" 2>&1
    ) < /dev/null > /dev/null 2>&1 &
    echo $! > "$DIR/sway.pid"
    local n=0
    until [ -f "$DIR/sway.env" ] && [ "$(wc -l < "$DIR/sway.env")" -ge 2 ]; do
        n=$((n+1)); [ $n -gt 50 ] && { echo "harness: sway did not start; see $DIR/sway.log" >&2; exit 1; }
        sleep 0.2
    done
    sed -n 1p "$DIR/sway.env" > "$DIR/display"
    sed -n 2p "$DIR/sway.env" > "$DIR/ipc"
}

build_vptr() {
    local out="$DIR/vptr-build"; mkdir -p "$out"
    [ -x "$DIR/vptr" ] && [ "$DIR/vptr" -nt "$root/scripts/vptr.c" ] && return
    local x="$root/scripts/wlr-virtual-pointer-unstable-v1.xml"
    wayland-scanner client-header "$x" "$out/vptr-protocol.h"
    wayland-scanner private-code "$x" "$out/vptr-protocol.c"
    gcc -Wall -I"$out" -o "$DIR/vptr" "$root/scripts/vptr.c" "$out/vptr-protocol.c" $(pkg-config --cflags --libs wayland-client)
}

start_pointer() {
    alive vptr && return
    build_vptr
    rm -f "$DIR/vptr.fifo"; mkfifo "$DIR/vptr.fifo"
    # A writer held open so the daemon never sees EOF between commands.
    (WAYLAND_DISPLAY="$(display)" exec "$DIR/vptr" < "$DIR/vptr.fifo" > "$DIR/vptr.log" 2>&1) &
    echo $! > "$DIR/vptr.pid"
    (exec 3> "$DIR/vptr.fifo"; while kill -0 "$(pid_of vptr)" 2>/dev/null; do sleep 1; done) > /dev/null 2>&1 &
    echo $! > "$DIR/vptr-holder.pid"
    sleep 0.5
    ptr "extent $(cat "$DIR/w" 2>/dev/null || echo $W0) $(cat "$DIR/h" 2>/dev/null || echo $H0)"
}
ptr() { echo "$1" > "$DIR/vptr.fifo"; }

seed() {
    # The fixture database as the server's sandbox (or production) database.
    local environment="$1" name="goldman-sandbox.db"
    [ "$environment" = production ] && name="goldman.db"
    mkdir -p "$DIR/server/.local/share/goldman"
    rm -f "$DIR/server/.local/share/goldman/$name"
    python3 -I - "$root/crates/goldman/tests/fixtures/fixture-db/goldman.sql" "$DIR/server/.local/share/goldman/$name" ${HARNESS_SQL:+"$HARNESS_SQL"} <<'PY'
import sqlite3, sys
fixture, database, *more = sys.argv[1:]
con = sqlite3.connect(database)
for path in [fixture, *more]:
    con.executescript(open(path).read())
con.commit()
PY
    rm -f "$DIR/server/.local/share/goldman/jobs.json"
    if [ -n "${HARNESS_JOBS:-}" ]; then cp "$HARNESS_JOBS" "$DIR/server/.local/share/goldman/jobs.json"; fi
}

# A throwaway key and password store, holding a made-up access token for each linked
# institution in the server's database.
seed_tokens() {
    local environment="$1" database="$2" key=harness@goldman.invalid
    command -v gpg > /dev/null || { echo "harness: no gpg, so Institutions is empty" >&2; return; }
    mkdir -p -m 700 "$GNUPGHOME"
    gpg --batch --list-secret-keys "$key" > /dev/null 2>&1 ||
        gpg --batch --quiet --pinentry-mode loopback --passphrase '' --quick-generate-key "$key" default default never
    mkdir -p "$PASSWORD_STORE_DIR/goldman"
    echo "$key" > "$PASSWORD_STORE_DIR/.gpg-id"
    python3 -I - "$database" "$environment" <<'PY' |
import json, sqlite3, sys
database, environment = sys.argv[1:]
con = sqlite3.connect(database)
items = {}
for item_id, institution_id, name, at in con.execute(
        "SELECT item_id, institution_id, institution_name, updated_at FROM items "
        "WHERE source = 'plaid' AND status <> 'removed' ORDER BY item_id").fetchall():
    accounts = [
        {"account_id": a, "name": n, "mask": m, "type": t, "subtype": s, "official_name": o}
        for a, n, m, t, s, o in con.execute(
            "SELECT account_id, name, mask, type, subtype, official_name FROM accounts "
            "WHERE item_id = ? ORDER BY account_id", (item_id,))
    ]
    items[item_id] = {
        "access_token": "access-harness-" + item_id, "environment": environment,
        "institution_id": institution_id, "institution_name": name,
        "accounts": accounts, "linked_at": at,
    }
print(json.dumps({"version": 1, "items": items}))
PY
        gpg --batch --yes --quiet --trust-model always -r "$key" -o "$PASSWORD_STORE_DIR/goldman/token.json.gpg" --encrypt
}

port_free() { ! (exec 3<> "/dev/tcp/127.0.0.1/$1") 2> /dev/null; }

# $HARNESS_PORT, else the first free port from 18765.
pick_port() {
    local p
    if [ -n "${HARNESS_PORT:-}" ]; then
        port_free "$HARNESS_PORT" || { echo "harness: port $HARNESS_PORT is in use" >&2; return 1; }
        echo "$HARNESS_PORT"
        return
    fi
    for p in $(seq 18765 18799); do
        if port_free "$p"; then echo "$p"; return; fi
    done
    echo "harness: no free port from 18765 to 18799" >&2
    return 1
}

start_server() {
    alive server && return
    case "${HARNESS_MODEL_PROXY:-}" in
        ''|http://127.0.0.1:*) ;;
        *) echo "harness: HARNESS_MODEL_PROXY must be http://127.0.0.1:PORT" >&2; exit 2 ;;
    esac
    local environment="$1" port name=goldman-sandbox.db
    port="$(pick_port)"
    server_env
    mkdir -p "$DIR/server/.config/goldman"
    # A made-up subscription: with this machine's Google credentials, the real one's
    # webhooks would be pulled.
    printf '[plaid]\nenvironment = "%s"\n[server]\nbind = "127.0.0.1"\nport = %s\n[pubsub]\nsubscription = "goldman-harness"\n' "$environment" "$port" > "$GOLDMAN_CONFIG"
    seed "$environment"
    [ "$environment" = production ] && name=goldman.db
    seed_tokens "$environment" "$DIR/server/.local/share/goldman/$name"
    (
        # A decision model that can only fail or wait: a made-up key, and every request
        # sent to a local proxy instead of the model's service.
        if [ -n "${HARNESS_MODEL_PROXY:-}" ]; then
            export TYPESAFE_API_KEY=harness-made-up
            export HTTPS_PROXY="$HARNESS_MODEL_PROXY" https_proxy="$HARNESS_MODEL_PROXY"
            unset NO_PROXY no_proxy ALL_PROXY all_proxy
        fi
        exec "$BIN" server > "$DIR/server.log" 2>&1
    ) &
    echo $! > "$DIR/server.pid"
    local n=0
    until grep -q 'Certificate fingerprint' "$DIR/server.log" 2>/dev/null; do
        n=$((n+1))
        if [ $n -gt 100 ] || ! alive server; then
            echo "harness: server did not start; see $DIR/server.log" >&2; exit 1
        fi
        sleep 0.2
    done
    sed -n 's/.*(SHA-256): //p' "$DIR/server.log" | head -1 > "$DIR/fingerprint"
    "$BIN" server token revoke harness-app > /dev/null 2>&1 || true
    "$BIN" server token add harness-app 2>/dev/null | grep -Eo '[A-Za-z0-9_-]{20,}' | head -1 > "$DIR/token"
    # The client's own profile: config pins the server like `goldman connect` would.
    profile_env
    mkdir -p "$(dirname "$GOLDMAN_CONFIG")"
    if [ "${HARNESS_FRESH:-}" = 1 ]; then rm -f "$GOLDMAN_CONFIG" "$(dirname "$GOLDMAN_CONFIG")/client-token"; return; fi
    printf '[client]\nurl = "https://127.0.0.1:%s"\nfingerprint = "%s"\ntheme = "%s"\n' "$port" "$(cat "$DIR/fingerprint")" "$(cat "$DIR/theme" 2>/dev/null || echo day)" > "$GOLDMAN_CONFIG"
    ( umask 077; cp "$DIR/token" "$(dirname "$GOLDMAN_CONFIG")/client-token" )
}

start_app() {
    alive app && return
    profile_env
    ( cd "$DIR"; exec env WAYLAND_DISPLAY="$(display)" GDK_BACKEND=wayland \
        "$BIN" ui > "$DIR/app.log" 2>&1 ) &
    echo $! > "$DIR/app.pid"
    sleep 3
}

cmd="${1:-}"; shift || true
case "$cmd" in
start)
    environment="${1:-sandbox}"
    mkdir -p "$DIR/shots" "$DIR/home" "$DIR/server"
    start_sway
    start_server "$environment"
    start_app
    start_pointer
    echo "harness up: display $(display), dir $DIR"
    ;;
shot)
    name="${1:?name}"; mkdir -p "$DIR/shots"
    WAYLAND_DISPLAY="$(display)" grim "$DIR/shots/$name.png"
    echo "$DIR/shots/$name.png"
    ;;
keys)
    # wtype needs a pause first so the app sees its virtual keyboard before the strokes.
    WAYLAND_DISPLAY="$(display)" wtype -s 1200 "$@" -s 300
    ;;
move) need vptr; ptr "move $1 $2" ;;
click) need vptr; ptr "click ${1:-left}" ;;
drag) need vptr; ptr "move $1 $2"; sleep 0.2; ptr "down left"; sleep 0.2
      for i in 1 2 3 4 5 6 7 8; do ptr "move $(( $1 + ($3-$1)*i/8 )) $(( $2 + ($4-$2)*i/8 ))"; sleep 0.05; done
      ptr "up left" ;;
scroll) need vptr; ptr "scroll $1" ;;
hscroll) need vptr; ptr "hscroll $1" ;;
resize)
    need sway
    "$0" swaymsg output HEADLESS-1 resolution "${1}x${2}" > /dev/null
    echo "$1" > "$DIR/w"; echo "$2" > "$DIR/h"
    alive vptr && ptr "extent $1 $2"
    ;;
swaymsg) swaymsg -s "$(sock)" "$@" ;;
theme)
    case "${1:-}" in
        light) set -- day ;;
        dark) set -- night ;;
        system|day|dusk|night|auto) ;;
        *) echo "usage: theme system|day|dusk|night|auto" >&2; exit 2 ;;
    esac
    echo "$1" > "$DIR/theme"; profile_env
    python3 -I - "$GOLDMAN_CONFIG" "$1" <<'PY'
import re, sys
p, t = sys.argv[1:]
s = open(p).read()
s = re.sub(r'(?m)^theme = .*\n', '', s)
s = s.replace('[client]\n', '[client]\ntheme = "%s"\n' % t, 1)
open(p, 'w').write(s)
PY
    "$0" restart-app ;;
restart-app) kill_pid app; sleep 1; start_app ;;
cli) profile_env; exec "$BIN" "$@" ;;
server-cli) server_env; exec "$BIN" "$@" ;;
stop)
    for n in app vptr-holder vptr server sway; do kill_pid "$n"; done
    # The throwaway key store's own agent, named by its home directory.
    if [ -d "$DIR/server/gnupg" ]; then gpgconf --homedir "$DIR/server/gnupg" --kill all > /dev/null 2>&1 || true; fi
    sleep 1
    rm -f "$DIR/vptr.fifo"
    echo stopped
    ;;
status)
    for n in sway server app vptr; do if alive $n; then echo "$n: running ($(pid_of $n))"; else echo "$n: stopped"; fi; done ;;
*) sed -n '2,38p' "$0" | sed 's/^# \{0,1\}//'; exit 2 ;;
esac
