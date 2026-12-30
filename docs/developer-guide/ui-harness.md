# Desktop app harness

Part of the [goldman developer guide](../DEVELOPER_GUIDE.md).

`scripts/ui-harness.sh` runs the desktop app where you can't see it and drives it from the terminal, so you can check a UI change by eye without touching your desktop session.

- [What it starts](#what-it-starts)
- [Commands](#commands)
- [Settings](#settings)
- [What the throwaway server can't do](#what-the-throwaway-server-cant-do)
- [Keep it off your network](#keep-it-off-your-network)
- [How input works](#how-input-works)

## What it starts

`scripts/ui-harness.sh start [sandbox|production]` starts:

- a headless sway of its own;
- a throwaway `goldman server` over a copy of the fixture database, with its own XDG directories;
- a client profile pinned to that server;
- the debug build of the app, so run `cargo build` first.

Two worktrees can each run a harness at the same time: each has its own state directory and Wayland display, and takes a free port.

The UI is embedded in the program at build time. After a frontend change, rebuild, then `stop` and `start`.

## Commands

Run each as `scripts/ui-harness.sh COMMAND`. `$DIR` is the [state directory](#settings).

| Command | Does |
|---|---|
| `start [sandbox\|production]` | Starts everything above |
| `shot NAME` | Saves a screenshot to `$DIR/shots/NAME.png` |
| `keys ARGS...` | Types keys; the arguments are `wtype`'s |
| `move X Y` | Moves the pointer |
| `click [right]` | Clicks |
| `drag X1 Y1 X2 Y2` | Drags |
| `scroll N`, `hscroll N` | Scrolls down, or sideways |
| `resize W H` | Resizes the window |
| `theme day\|dusk\|night\|auto\|system` | Sets the theme and restarts the app; `light` and `dark` mean day and night |
| `restart-app` | Restarts the app with the same profile |
| `swaymsg ARGS...` | Sends sway IPC to the headless sway |
| `cli ARGS...` | Runs the goldman CLI as the throwaway client |
| `server-cli ARGS...` | Runs the goldman CLI as the server |
| `status` | Says what is running |
| `stop` | Stops everything the harness started, by PID |

Every command targets the headless compositor's Wayland display and IPC socket, never yours.

## Settings

Set these environment variables before `start`.

| Variable | Default | Effect |
|---|---|---|
| `GOLDMAN_HARNESS_DIR` | `/tmp/goldman-harness-$UID-NAME` | The state directory; `NAME` is the checkout's directory |
| `GOLDMAN_BIN` | `target/debug/goldman` | The program to run |
| `HARNESS_PORT` | first free port from 18765 | The server's port |
| `HARNESS_FRESH` | unset | `1` leaves out the saved connection, so the app shows the Connect card |
| `HARNESS_SQL` | unset | An SQL file to run over the fixture database, for more rows or long names |
| `HARNESS_JOBS` | unset | A `jobs.json` (the list `GET /jobs` returns) to use as the server's job history, which is otherwise empty |
| `HARNESS_WIDTH`, `HARNESS_HEIGHT` | `1400`, `900` | The window's size |
| `HARNESS_RENDERER` | `pixman` | `gles2` draws with the GPU |
| `HARNESS_MODEL_PROXY` | unset | A stand-in for the decision model (below) |

[`scripts/sample-data.sql`](../../scripts/sample-data.sql) is a ready-made file for `HARNESS_SQL`. It adds a made-up current month with:

- Plaid categories, and every way a category is chosen;
- a PayPal purchase with its card charge, and a charge for three Amazon items;
- a refund, pending rows and struck-through rows;
- long category names and 45 days of balances.

**To see the app when the decision model fails or is slow**, run a proxy of your own on this machine that answers each request with an error, after any delay you like. Then set `HARNESS_MODEL_PROXY=http://127.0.0.1:PORT`. The server gets a made-up model key and sends its model requests to that proxy.

## What the throwaway server can't do

The server gets none of your Plaid, decision model, SMTP or Google Cloud secrets, so every institution's status reads **Unknown**.

Its token store is a throwaway GPG key and `pass` store in the state directory. It holds a made-up token for each linked institution in the database, so that Institutions lists them.

## Keep it off your network

> [!IMPORTANT]
> The app in the harness also finds real goldman servers on your LAN. Never connect it to one.

To keep it off the network, run it in a network namespace of its own, as `scripts/screenshots.sh` does: `unshare --map-current-user --keep-caps --net`, then `ip link set lo up` inside it.

## How input works

- **Pointer:** `scripts/vptr.c` is a client of `zwlr_virtual_pointer_v1`. It keeps one virtual pointer while the compositor runs and takes its commands from a FIFO.
- **Building it:** the harness builds it on first use with `wayland-scanner` and `gcc`. The two interfaces it needs are in `scripts/wlr-virtual-pointer-unstable-v1.xml`.
- **Keys:** `wtype` keys reach the app only once it has seen the virtual keyboard, so the harness pauses before sending them.
