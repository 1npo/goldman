# Getting started

Prerequisites: [rustup](https://rustup.rs/), git, and on Linux a C compiler, `make`, `perl` (SQLite and OpenSSL are built from source), and for the desktop app (the default `ui` feature) WebKitGTK and xdo: `sudo apt install libwebkit2gtk-4.1-dev libxdo-dev`. `cargo build --no-default-features` builds the headless binary without them. The toolchain is pinned in [rust-toolchain.toml](../../rust-toolchain.toml); `rustup toolchain install` in the repository root installs it. The first build takes several minutes, mostly OpenSSL. For the relay, [uv](https://docs.astral.sh/uv/).

```sh
git clone https://github.com/1npo/goldman.git
cd goldman
scripts/capped.sh cargo build       # target/debug/goldman
target/debug/goldman --version      # goldman X.Y.Z (api v1)
scripts/capped.sh scripts/ci-check.sh   # everything CI runs on Linux, under the build cap
```

`scripts/capped.sh` runs a command under the machine's build memory cap (see `CLAUDE.md`, "Size build limits to the machine"). Run every build and test command through it, including those below that are shown without it.

Debug builds keep line tables only (`[profile.dev]` in [Cargo.toml](../../Cargo.toml)); for a debugger session that needs variables, set `CARGO_PROFILE_DEV_DEBUG=full`.

## Run it against a test server

Give the server and the app their own directories, so neither touches your real configuration:

```sh
export XDG_CONFIG_HOME=/tmp/g/server-cfg XDG_DATA_HOME=/tmp/g/server-data
mkdir -p $XDG_CONFIG_HOME/goldman
printf '[plaid]\nenvironment = "sandbox"\n[server]\nbind = "127.0.0.1"\nport = 24999\n' > $XDG_CONFIG_HOME/goldman/config.toml
cargo run -- server token add dev       # prints the token
cargo run -- server &
XDG_CONFIG_HOME=/tmp/g/client-cfg cargo run -- ui   # connect to https://127.0.0.1:24999
```

To give it data, load the fixture database (transactions from September to November 2026, budgets, links) before starting the server. A sandbox server's database is `goldman-sandbox.db` in `$XDG_DATA_HOME/goldman`; no `sqlite3` is needed:

```sh
python3 -c 'import sqlite3, sys; sqlite3.connect(sys.argv[1]).executescript(open(sys.argv[2]).read())' \
  $XDG_DATA_HOME/goldman/goldman-sandbox.db crates/goldman/tests/fixtures/fixture-db/goldman.sql
```

## Run the desktop app in a headless harness

To look at the app (and to check a UI change by eye) without touching the desktop session, use `scripts/ui-harness.sh`. `start [sandbox|production]` starts a headless sway of its own, a throwaway `goldman server` over a copy of the fixture database (its own XDG directories, port 18765), a client profile pinned to it, and the debug build of the app (`cargo build` first; `GOLDMAN_BIN` names another binary); `HARNESS_FRESH=1` leaves out the saved connection so the Connect card shows, `HARNESS_SQL=FILE` runs an SQL file over the fixture (more rows, long names), and `HARNESS_JOBS=FILE` gives the server a job history (a `jobs.json`, the list of runs `GET /jobs` returns; without it the history starts empty), and `HARNESS_WIDTH`, `HARNESS_HEIGHT`, and `HARNESS_RENDERER` (`gles2` for the GPU; `pixman` by default) set the window. Then `shot NAME` (a PNG in the state directory, `$GOLDMAN_HARNESS_DIR`, default `/tmp/goldman-harness-$UID`), `keys` (wtype arguments), `move X Y`, `click`, `drag X1 Y1 X2 Y2`, `scroll N`, `resize W H`, `theme day|dusk|night|auto|system` (`light` and `dark` mean day and night), `cli` and `server-cli` (the CLI as the client or the server), and `stop`. Everything it starts is stopped by PID. Every call targets the headless compositor's Wayland display and IPC socket, never the caller's. The UI is embedded at build time, so rebuild and `stop`/`start` after a frontend change. Pointer input comes from `scripts/vptr.c`, a client of `zwlr_virtual_pointer_v1` (built on first use with `wayland-scanner` and `gcc`; the two interfaces it needs are in `scripts/wlr-virtual-pointer-unstable-v1.xml`). It keeps one virtual pointer for the compositor's lifetime and takes its commands from a FIFO. Keys sent with `wtype` reach the app only once it has seen the virtual keyboard, so the harness pauses before them. The harness's mDNS browse also finds real servers on the LAN: never connect it to one.

To check the Transactions page's speed there, see [Speed checks](testing.md#speed-checks).
