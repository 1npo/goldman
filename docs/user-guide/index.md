# goldman user guide

This guide covers installing, setting up, and using goldman. To change goldman itself, see the [developer guide](../developer-guide/index.md).

## Pages

| Page | What it is for |
|---|---|
| [Recipes](recipes.md) | Usage by task: a safe test run, linking, syncing, imports, budgets, categories, reports, alerts, querying |
| [Desktop app](desktop-app.md) | The desktop app: its views, keyboard shortcuts, and themes |
| [Server](server.md) | Running the server with systemd or on Windows, schedules, backups, and real-time updates |
| [Commands](commands.md) | Every command and environment variable |
| [Config keys](config-keys.md) | Every `config.toml` and `[schedule]` key |
| [Database views](views.md) | The database views and their columns |

## Contents

- [Overview](#overview)
- [Installation](#installation)
  - [From the .deb package](#from-the-deb-package)
  - [From a release archive](#from-a-release-archive)
  - [With cargo](#with-cargo)
  - [Upgrade and uninstall](#upgrade-and-uninstall)
- [Server and clients](#server-and-clients)
  - [How it fits together](#how-it-fits-together)
  - [Set up the server](#set-up-the-server)
  - [Give each device a token](#give-each-device-a-token)
  - [Connect a client](#connect-a-client)
  - [Check the connection](#check-the-connection)
- [Getting started](#getting-started)
- [Running it](#running-it)
  - [Commands that work differently from a client](#commands-that-work-differently-from-a-client)
- [Configuration](#configuration)
  - [Where settings come from](#where-settings-come-from)
  - [Files](#files)
  - [Example config.toml](#example-configtoml)
  - [Checking your configuration](#checking-your-configuration)
- [Secrets](#secrets)
- [Troubleshooting](#troubleshooting)
  - [Get detailed logs](#get-detailed-logs)
- [Limitations](#limitations)

## Overview

goldman tracks your spending from bank and card accounts and tells you when you are near a budget. One `goldman` program is both the **server**, which holds your data on a home server, and the **client**, the command line you use on any machine, the server included. Key concepts:

| Term | Meaning |
|---|---|
| Server | The machine running `goldman server`. It holds the database and the Plaid access tokens, runs scheduled syncs, reports, and backups, and syncs when Plaid announces new transactions. |
| Client | Any machine where you run the other `goldman` commands. It reaches the server over HTTPS with a device token. |
| Item | One login at one institution in Plaid. It covers one or more accounts. |
| Transaction category | What one transaction is, as finely as you like, such as `utility-electric` or `utility-gas`. Rules and the decision model choose these. Each belongs to one budget category. |
| Budget category | A budget bucket such as utilities or groceries, made of one or more transaction categories. Transfers and card payments are excluded from spending. |
| Budget | A spending cap for a budget category over a week, month, quarter, or year. |
| Report | An emailed summary of spending for a period. |
| Alert | An email sent when spending crosses a share of a budget, or a single charge is large. |

goldman links accounts (`goldman link`), downloads their transactions (`goldman sync`, `goldman transactions`), lists the subscriptions Plaid finds (`goldman recurring`), manages categories and budgets (`goldman budget`), and imports Amazon order history (`goldman import amazon`). It sorts transactions into categories with rules and a decision model (`goldman rules`, `goldman review`), emails reports (`goldman report`) and budget and large-charge alerts (`goldman alerts`), and, with a small Google Cloud setup, syncs each Item as soon as Plaid announces new transactions (see [Real-time updates](server.md#real-time-updates)).

The desktop app (`goldman ui`) shows your budgets, transactions, analytics, balances, alerts, and linked institutions, edits caps, changes categories, links purchases to charges, and links bank accounts through Plaid (see [The desktop app](desktop-app.md#the-desktop-app)).

## Installation

Releases are at <https://github.com/1npo/goldman/releases>. Each comes in two builds:

| Build | Has | Install it on |
|---|---|---|
| `goldman` | the server, the CLI, and the [desktop app](desktop-app.md#the-desktop-app) | desktops and laptops |
| `goldman-headless` | the server and the CLI | a server, or any machine with no desktop; it needs no webview libraries |

Both are the same `goldman` command, and either can run the server. The desktop app is in releases from 0.22.0; 0.21.x releases are headless only.

| System | With the app | Headless |
|---|---|---|
| Debian, Ubuntu (amd64) | `goldman_X.Y.Z_amd64.deb` | `goldman-headless_X.Y.Z_amd64.deb` |
| Linux (x86_64) | `goldman-X.Y.Z-linux-x86_64.tar.gz` | `goldman-headless-X.Y.Z-linux-x86_64.tar.gz` |
| Windows (x86_64) | `goldman-X.Y.Z-windows-x86_64.zip` | `goldman-headless-X.Y.Z-windows-x86_64.zip` |

### From the .deb package

On Debian, Ubuntu, and other amd64 systems with `apt`, download the `.deb` from the release and install it. With the app:

```sh
sudo apt install ./goldman_X.Y.Z_amd64.deb
goldman --version
```

```text
goldman X.Y.Z (api v1)
```

`api v1` is the version of the API the server and its clients speak. On a server, install `goldman-headless_X.Y.Z_amd64.deb` the same way.

Both packages install `/usr/bin/goldman` and the systemd user unit `/usr/lib/systemd/user/goldman-server.service`, which is not enabled (see [Running on a server](server.md#running-on-a-server)). The `goldman` package also installs WebKitGTK (through its dependencies), a menu entry, **goldman**, which opens the app, and its icon. The two packages replace each other: installing one removes the other.

### From a release archive

Download the `.tar.gz` (Linux) or `.zip` (Windows) from the release. Each holds one program (`goldman` or `goldman.exe`) with `LICENSE` and `README.md`. Unpack it and put the program on your `PATH`:

```sh
tar -xzf goldman-X.Y.Z-linux-x86_64.tar.gz
install -m 755 goldman-X.Y.Z/goldman ~/.local/bin/goldman
```

The Linux archive with the app also holds `goldman.desktop` and `goldman.png`, for a menu entry:

```sh
install -m 644 goldman-X.Y.Z/goldman.desktop ~/.local/share/applications/
install -D -m 644 goldman-X.Y.Z/goldman.png ~/.local/share/icons/hicolor/512x512/apps/goldman.png
```

The app needs WebKitGTK 4.1 (`sudo apt install libwebkit2gtk-4.1-0` on Debian and Ubuntu); the headless archive needs nothing.

On Windows, unzip it and put the folder holding `goldman.exe` on your `PATH`. The app uses the WebView2 runtime that comes with Windows 10 and 11. Double-clicking `goldman.exe`, or a shortcut to it, opens the app; its console window closes once the app starts. In a terminal, `goldman` with a command runs the CLI, and `goldman ui` the app.

### With cargo

goldman is not on crates.io yet; build it from the repository:

```sh
cargo install --locked --git https://github.com/1npo/goldman goldman
```

It installs `~/.cargo/bin/goldman`, with the [desktop app](desktop-app.md#the-desktop-app). Building it needs Rust 1.96 or newer, and on Linux a C compiler, `make`, `perl`, and the WebKitGTK and xdo development packages, which the app's window needs:

```sh
sudo apt install build-essential libwebkit2gtk-4.1-dev libxdo-dev
```

For a machine with no desktop, such as a server, build without the app; this needs none of those packages beyond the compiler, `make`, and `perl` (SQLite and OpenSSL are built from source):

```sh
cargo install --locked --git https://github.com/1npo/goldman goldman --no-default-features
```

On Windows, the app uses the WebView2 runtime that comes with Windows 10 and 11. The first build takes several minutes.

### Upgrade and uninstall

Install the new version the same way, then restart the server so it runs it: `systemctl --user restart goldman-server`. A client and a server of different versions work together as long as the API version (`api v1`) matches; commands print a one-line note when the versions differ. If the API versions differ, the client refuses and says which side to upgrade.

| Installed with | Uninstall |
|---|---|
| `.deb` | `sudo apt remove goldman` (or `goldman-headless`) |
| archive | delete the `goldman` program |
| cargo | `cargo uninstall goldman` |

Uninstalling leaves your configuration, database, and token store in place (see [Files](#files)).

## Server and clients

### How it fits together

```text
client (laptop) ──┐
client (desktop) ─┼── HTTPS, device token ──▶ goldman server ──▶ database, token store, Plaid, email
client (server) ──┘
```

`goldman server` (also `goldman listen`) runs everything that needs your secrets or your data, in one process:

- the HTTPS API that every other command uses, on port 24443;
- the scheduled jobs: sync, reports, backup (see [Schedules](server.md#schedules));
- the webhook loop that syncs an Item as soon as Plaid announces new transactions (see [Real-time updates](server.md#real-time-updates)).

Every other command is a client, even on the server's own machine. A client holds no secrets and no data: only the server's address, the server certificate's fingerprint, and a device token. Plaid secrets never leave the server.

### Set up the server

On the machine that will hold your data:

1. [Install goldman](#installation).
2. Write `~/.config/goldman/config.toml` with what you need, such as the Plaid environment and the `[email]` section (see [Example config.toml](#example-configtoml)). It holds no secret values.
3. Name the `pass` entries that hold your secrets in `[secrets]` (see [Secrets](#secrets)):

   ```toml
   [secrets]
   plaid-client-id = "pass:plaid/client_id"
   plaid-secret = "pass:plaid/secret_sandbox"
   smtp-password = "pass:proton-bridge-smtp"
   typesafe-api-key = "pass:typesafe-api"
   ```

4. Start the server. To try it, run it in a terminal:

   ```sh
   goldman server
   ```

   ```text
   goldman server listening on https://0.0.0.0:24443
   Certificate fingerprint (SHA-256): 3f9c0a…
   (goldman server fingerprint prints it again.)
   ```

   Press Ctrl-C to stop it. To keep it running, use the systemd unit instead (see [Run it with systemd](server.md#run-it-with-systemd)).

On first start the server makes a self-signed certificate for its name, `localhost`, and its addresses, and keeps it in its data directory. It never replaces it, because clients pin its fingerprint (but see [Limitations](#limitations)). Note the fingerprint: you confirm it when a client connects. The server also announces itself on the local network (multicast DNS) so clients can find it, unless `[server] bind` is a loopback address.

The server reads `config.toml` when it starts. Restart it after you change the file.

### Give each device a token

On the server, make a token for each machine that will use goldman, the server itself included:

```sh
goldman server token add laptop
```

```text
Token for 'laptop' (shown only once):
9b1e…(64 hex digits)
```

The token is printed once and can't be shown again; the server keeps only a hash of it. Copy it to the device. If you lose it, revoke it and add a new one.

### Connect a client

On each client, run `goldman connect`. Without a URL it looks for servers on the local network for a few seconds:

```sh
goldman connect
```

```text
Looking for goldman servers on the LAN...
Found myserver at https://192.168.1.10:24443
The server at https://192.168.1.10:24443 presents a certificate with this SHA-256 fingerprint:
  3f9c0a…
Check that it matches the one `goldman server fingerprint` prints on the server.
Trust this server? [y/N]: y
Device token (from goldman server token add DEVICE on the server):
(Tab shows or hides what you type)
> ****************************************************************
Connected to https://192.168.1.10:24443 as 'laptop' (server goldman X.Y.Z, API v1).
```

The token shows as `*` while you type or paste it: press Tab to see it, Tab again to hide it, Enter when done, or Ctrl-C to give up. When stdin isn't a terminal (`printf 'y\n%s\n' "$TOKEN" | goldman connect myserver`), connect reads the token as a plain line.

If it finds several servers, it lists them and asks which. If it finds none, or your network doesn't pass multicast DNS, give the address: `goldman connect myserver`, `goldman connect 192.168.1.10:24443`, or `goldman connect https://myserver:24443`. The port defaults to 24443.

`connect` writes the server's URL and fingerprint to `[client]` in `config.toml` (keeping the rest of the file and its comments) and the token to `client-token` beside it, readable only by you. Run it again to switch servers or replace the token.

On a machine that is both server and client, connect to it by `localhost`:

```sh
goldman server token add myserver
goldman connect https://localhost:24443
```

Every command except `server`, `connect`, `config show`, and `db shell` on the server machine needs the connection. Without one, `goldman ui` opens on [Connect](desktop-app.md#connect-it), `goldman doctor` reports `FAIL  connection: this machine is not connected to a goldman server (run goldman connect)`, and the others stop with:

```text
error: This machine is not connected to a goldman server. Run goldman connect.
```

The connection trusts only the pinned fingerprint. If the server's certificate changes (you deleted it, or moved the server to a new machine), run `goldman connect` again on every client.

### Check the connection

```sh
goldman doctor
```

`doctor` prints the server's checks, then the client's: `connection` (the URL answers, and with which versions), `device token` (accepted, and as which device), and `versions`. See [`goldman doctor`](commands.md#goldman-doctor).

To list or revoke tokens, see [Manage device tokens](recipes.md#manage-device-tokens).

## Getting started

This tutorial sets a budget and previews a report on a throwaway server in one folder. It needs no Plaid account, links no bank, sends no email, and leaves your own goldman configuration and data alone. The commands are for a Linux shell (`bash` or `zsh`) after [installing](#installation) goldman.

1. **Make a folder and a config file for the tutorial.**

   ```sh
   mkdir -p ~/goldman-tutorial
   cat > ~/goldman-tutorial/config.toml <<'EOF'
   database = "goldman.db"
   token_entry = "goldman-tutorial/token.json"

   [plaid]
   environment = "sandbox"

   [pubsub]
   subscription = "goldman-tutorial-none"

   [server]
   bind = "127.0.0.1"
   port = 24999
   EOF
   ```

   The server listens only on this machine and doesn't announce itself on the network. The made-up subscription name keeps it from pulling real webhooks if this machine has Google Cloud credentials.

2. **Start the server.** In the same terminal:

   ```sh
   export XDG_DATA_HOME="$HOME/goldman-tutorial/data"
   goldman --config ~/goldman-tutorial/config.toml server
   ```

   It prints the address and the certificate's fingerprint, then log lines:

   ```text
   goldman server listening on https://127.0.0.1:24999
   Certificate fingerprint (SHA-256): 10b43f…
   (goldman server fingerprint prints it again.)
   ```

   `XDG_DATA_HOME` puts the server's certificate, device tokens, and log in the tutorial folder. Without Google Cloud credentials, it also logs a warning that it will pull again; that is expected. Leave it running.

3. **Make a device token.** In a second terminal:

   ```sh
   export XDG_DATA_HOME="$HOME/goldman-tutorial/data"
   alias tg='goldman --config ~/goldman-tutorial/config.toml'
   tg server token add tutorial
   ```

   ```text
   Token for 'tutorial' (shown only once):
   7bfa4a…
   ```

4. **Connect to the server.** Answer `y`, then paste the token.

   ```sh
   tg connect 127.0.0.1:24999
   ```

   ```text
   The server at https://127.0.0.1:24999 presents a certificate with this SHA-256 fingerprint:
     10b43f…
   Check that it matches the one `goldman server fingerprint` prints on the server.
   Trust this server? [y/N]: y
   Device token (from goldman server token add DEVICE on the server):
   Connected to https://127.0.0.1:24999 as 'tutorial' (server goldman X.Y.Z, API v1).
   ```

   The connection is saved in the tutorial folder, so later commands don't ask again.

   After about half a minute without Google Cloud credentials, commands also print `warning: the server cannot pull webhooks from Pub/Sub (...)`. Ignore it here.

5. **Create the default budget categories.**

   ```sh
   tg budget init
   ```

   ```text
   Created 14 categories
   ```

6. **Set a budget for groceries.**

   ```sh
   tg budget set groceries 600 --period month --now
   ```

   The date is the first day of the current month:

   ```text
   groceries: $600.00 per month, from 2026-12-01
   ```

7. **See where you stand.**

   ```sh
   tg budget status
   ```

   ```text
   CATEGORY       CAP  SPENT  REMAINING  USED
   groceries  $600.00  $0.00    $600.00    0%
   ```

8. **Preview this month's report.** Nothing is sent.

   ```sh
   tg report monthly --dry-run --period-of "$(date +%F)" --out ~/goldman-tutorial/report.html
   ```

   ```text
   Wrote /home/you/goldman-tutorial/report.html
   ```

   Open the file in a browser. It shows $0.00 spent and the $600.00 groceries budget.

9. **Open the desktop app** (skip this with `goldman-headless`).

   ```sh
   tg ui
   ```

   The app opens already connected to the tutorial server. Budgets shows the groceries budget. Close the window to go on.

10. **Clean up.** Press Ctrl-C in the server's terminal, then:

    ```sh
    unalias tg
    unset XDG_DATA_HOME     # in both terminals
    rm -rf ~/goldman-tutorial
    ```

Next, [set up your real server](#set-up-the-server) and follow the [recipes](recipes.md), starting with [linking accounts](recipes.md#linking-accounts) in Plaid's sandbox.

## Running it

```sh
goldman [OPTIONS] [COMMAND]
```

`--config PATH` and `--log-level LEVEL` go before or after the command. With no command, goldman opens the desktop app where there is a desktop, and otherwise prints its help. See the [command reference](commands.md) for every command and option.

| Where | Example | What differs |
|---|---|---|
| Terminal (client) | `goldman budget status` | Needs a [connection to a server](#connect-a-client). |
| Desktop app | `goldman ui` | Uses the same connection as the command line. See [The desktop app](desktop-app.md#the-desktop-app). |
| Server | `goldman server` | Holds the data and secrets. To keep it running, see [Running on a server](server.md#running-on-a-server). |
| Script or pipe (stdin isn't a terminal) | `goldman review --list` | `review` prints the queue instead of asking. `connect` reads the token as a plain line. `link import` and `link remove` still ask to confirm, so pass `--yes`. `budget list`, `budget history`, `budget status`, and `recurring` take `--json`. |
| Windows | `goldman.exe server` | No service support; see [On Windows](server.md#on-windows). |

### Commands that work differently from a client

Most commands behave the same wherever you run them. These differ because the data lives on the server:

| Command | From a client |
|---|---|
| `goldman link` | Opens the Link page on the client machine; the page calls the server. See [Open the Link page](recipes.md#open-the-link-page). |
| `goldman import amazon FILE` | Reads `FILE` on the client and uploads it; the server imports it. |
| `goldman db path` | Prints the database's path on the server. |
| `goldman db shell` | On the server machine, the `sqlite3` shell on the database. Elsewhere, a read-only SQL prompt whose statements the server runs. See [With goldman db shell](recipes.md#with-goldman-db-shell). |
| `goldman db backup` | The server makes the copies, in a folder on the server. `--download FILE` also copies the database to `FILE` on the client. |
| `goldman config show` | The server's configuration, then the client's. |
| `goldman doctor` | The server's checks, then the client's. |
| `goldman alerts list` | Times are shown in the client's `timezone`. |

The server's configuration decides the rest: its Plaid environment, database, time zone for budget periods, and email setup. Setting `PLAID_ENV` or `GOLDMAN_DATABASE` on a client doesn't change what the server uses.

## Configuration

goldman runs with no config file at all: every key has a default. Create `config.toml` only for what you want to change. The server reads the whole file; a client uses `[client]`, `[link]`, and `timezone` (for the times `goldman alerts list` prints). A machine that is both has one file with both.

The keys are listed in [Config keys](config-keys.md#config-keys) and [Schedule keys](config-keys.md#schedule-keys).

### Where settings come from

The config file is the first of these that is given:

1. `--config PATH`
2. `$GOLDMAN_CONFIG`
3. `$XDG_CONFIG_HOME/goldman/config.toml`, which is `~/.config/goldman/config.toml` unless `XDG_CONFIG_HOME` is set (on Windows, `%APPDATA%\goldman\config.toml`)

A missing config file is not an error, even one named with `--config`: goldman uses the defaults.

For each setting, the first match wins:

1. An environment variable override, for the few keys that have one (see [Environment variables](commands.md#environment-variables)).
2. The config file.
3. The built-in default.

Paths in the config file may start with `~`. Relative paths are relative to the config file's directory. Relative paths in environment variables are relative to the current directory.

goldman checks the whole file when it starts. Unknown keys, wrong types, and out-of-range values are errors, and goldman lists every problem at once (see [Troubleshooting](#troubleshooting)). `[schedule]` is checked when the server starts. A key that is no longer used (`plaid.redirect_uri`) is accepted with a warning. The server reads the file only when it starts: restart it after a change.

### Files

| File | Where (Linux) | Holds |
|---|---|---|
| `config.toml` | `~/.config/goldman/` | Settings, on server and clients. |
| `client-token` | beside `config.toml` | This machine's device token, readable only by you. Written by `goldman connect` and the app's Connect screen. |
| `keybindings.toml` | beside `config.toml` | The [desktop app's shortcuts](desktop-app.md#change-a-shortcut) that differ from the defaults. |
| `goldman.db`, `goldman-sandbox.db` | `~/.local/share/goldman/` (or `database`) | The databases, on the server. |
| `backups/` | beside the database | The server's database backups. |
| `server-cert.pem`, `server-key.pem` | `~/.local/share/goldman/` | The server's certificate and key, made on first start. Delete both to make a new certificate; then run `goldman connect` on every client. |
| `devices.json` | `~/.local/share/goldman/` | The device names and token hashes, on the server. |
| `jobs.json` | `~/.local/share/goldman/` | The newest 500 scheduled job runs, on the server (see [See what ran](server.md#see-what-ran)). |
| `logs/server.jsonl`, `logs/server.1.jsonl` | `~/.local/share/goldman/` | The server's log, one JSON object per line (see [Day to day](server.md#day-to-day)). |
| `goldman/token.json.gpg` | `~/.password-store/` | The Plaid access tokens (see [Where tokens are stored](recipes.md#where-tokens-are-stored)). |

`~/.local/share` is `$XDG_DATA_HOME` when that is set. On Windows, everything goldman writes itself is in `%APPDATA%\goldman` (see [On Windows](server.md#on-windows)).

### Example config.toml

Every key is optional. The values shown are the defaults unless the comment says otherwise.

```toml
timezone = "America/New_York"   # default: the system time zone ($TZ, else /etc/localtime, else UTC)
week_start = "monday"           # first day of a budget week: monday ... sunday
database = "~/.local/share/goldman/goldman.db"
token_entry = "goldman/token.json"   # pass entry holding access tokens

[plaid]
environment = "sandbox"              # or "production"
country_codes = ["US"]
days_requested = 730                 # history to request when linking (1-730); fixed per Item at link time
webhook_url = ""                     # https:// URL Plaid posts webhooks to
refresh_enabled = false              # allow on-demand refresh (a separately billed Plaid add-on)

[link]
port = 8765                          # port of the local account-linking page

[alerts]
thresholds = [0.5, 0.8, 1.0]         # alert at 50%, 80%, and 100% of a budget
single_charge_over = "250.00"        # alert on any single charge above this; a quoted string

[alerts.category_limits]             # optional per-category limits, by category name
groceries = "400.00"

[email]
host = "192.168.1.10"                # default: unset
port = 1025
starttls = true
ca_file = "~/.config/goldman/bridge-cert.pem"   # default: unset (system CAs)
username = "you@example.com"         # default: unset
from = "you@example.com"             # default: unset
to = ["you@example.com"]             # default: []

[pubsub]
subscription = "goldman-plaid"
debounce_seconds = 15
max_wait_seconds = 60

[secrets]                            # default: none; pass entries, never values
plaid-client-id = "pass:plaid/client_id"
plaid-secret = "pass:plaid/secret_sandbox"

[server]
bind = "0.0.0.0"                     # address goldman server listens on
port = 24443

[schedule]                           # see Schedule keys
sync-every-hours = 4
sync-minute = 15
refresh = "06:45"
report-daily = "07:00"
report-weekly = "07:05"
report-monthly = "07:10"
report-quarterly = "07:15"
report-annual = "07:20"
backup = "03:30"

[client]                             # written by goldman connect
url = "https://myserver:24443"       # default: unset
fingerprint = "3f9c0a..."            # default: unset
theme = "system"                     # the desktop app: "system", "day", "dusk", "night", or "auto"
auto_day_from = "07:00"              # with theme = "auto": day from here (local time, HH:MM)
auto_dusk_from = "18:00"             # dusk from here
auto_night_from = "21:00"            # night from here, until auto_day_from
```

### Checking your configuration

```sh
goldman config show
```

On a machine that isn't connected, it prints this machine's configuration. Output with no config file (paths shortened):

```text
# Config file: /home/you/.config/goldman/config.toml (not found; defaults)

timezone = "America/New_York"
week_start = "monday"
database = "/home/you/.local/share/goldman/goldman.db"
# sandbox database (derived): /home/you/.local/share/goldman/goldman-sandbox.db
...
# Secrets (environment variables only)
# plaid-client-id: unset (env PLAID_CLIENT_ID)
# plaid-secret: unset (env PLAID_SECRET)
# smtp-password: unset (env SMTP_PASSWORD)
# typesafe-api-key: unset (env TYPESAFE_API_KEY)
# gcp-home-key: unset (env GCP_HOME_KEY)
```

With `[secrets]`, it lists the entries and says where each secret would come from, without reading them:

```text
[secrets]
plaid-client-id = "pass:plaid/client_id"

# Secrets (environment variables, then [secrets])
# plaid-client-id: pass entry plaid/client_id (env PLAID_CLIENT_ID unset)
# plaid-secret: unset (env PLAID_SECRET)
...
```

On a connected machine, it prints `# Server: <url>`, the server's configuration as the server read it when it started (secrets shown only as `***`, a pass entry, or `unset`), then the client's `[client]` table and whether `client-token` exists. `[server]` and `[schedule]` are not shown.

## Secrets

Secrets are the Plaid client ID and secret, the SMTP password, the decision model's API key (from TypeSafe, for Jev, the default), and the Google Cloud key. Only the server needs them. For each one, goldman uses the first of:

1. Its environment variable. Empty values are ignored and surrounding whitespace is stripped.
2. The `pass` entry `[secrets]` names for it, as `"pass:<entry>"`. goldman decrypts it with `gpg` itself, as `pass show` would, and uses the first line (the whole entry for `gcp-home-key`).

| Secret (`[secrets]` key) | Environment variable | Needed for |
|---|---|---|
| `plaid-client-id` | `PLAID_CLIENT_ID` | syncing and linking |
| `plaid-secret` | `PLAID_SECRET` | syncing and linking |
| `smtp-password` | `SMTP_PASSWORD` | email reports and alerts |
| `typesafe-api-key` | `TYPESAFE_API_KEY` | decision model classification (Jev) |
| `gcp-home-key` | `GCP_HOME_KEY` (the whole service-account JSON) | the webhook loop |

```toml
[secrets]
plaid-client-id = "pass:plaid/client_id"
plaid-secret = "pass:plaid/secret"
smtp-password = "pass:proton-bridge-smtp"
typesafe-api-key = "pass:typesafe-api"
gcp-home-key = "pass:gcp/home-key.json"
```

The server resolves a secret each time a job or request needs it, so it starts with the password store locked. While the store is locked, scheduled jobs and the webhook loop try again later, and commands that need a secret fail with ``Cannot read the pass entry <entry>. If the password store is locked, run `encamp secrets unlock` and try again.``

Secret values never go in `config.toml`. goldman refuses to start if the file has a key that looks like a secret outside `[secrets]` (any key containing `secret`, `password`, `passwd`, `apikey`, `api_key`, `token`, `private_key`, or `credential`, unless it ends in `_file` or `_entry`), or a `[secrets]` value that doesn't start with `pass:`. The error does not repeat the value.

goldman never prints or logs a secret's value. Any secret goldman has loaded is replaced by `***` in its log output.

Plaid access tokens are not configured here. The server writes them to its `pass` entry when you link an account (see [Where tokens are stored](recipes.md#where-tokens-are-stored)). The device token is in `client-token` (see [Files](#files)).

## Troubleshooting

| Message or symptom | Cause and fix |
|---|---|
| `error: This machine is not connected to a goldman server. Run goldman connect.` | This machine has no `[client]` table or no `client-token`. See [Connect a client](#connect-a-client). |
| `No goldman server answered on the LAN` from `goldman connect` | The server isn't running, is bound to a loopback address, or multicast DNS doesn't cross your network. Give the address: `goldman connect myserver:24443`. |
| `The server refused the token`, or `device token` fails in `goldman doctor` | The token was revoked or mistyped. On the server, run `goldman server token revoke DEVICE` and `goldman server token add DEVICE`, then `goldman connect` again on the device. |
| `error: A valid device token is required` | This device's token was revoked. Add a new one on the server and run `goldman connect` again. |
| A command says `Cannot reach the server at ...`, or `certificate does not match the pinned fingerprint` | Check that `goldman server` is running and that port 24443 is open on the server's firewall. If the server's certificate was replaced (deleted, or the server moved to a new machine), run `goldman connect` again on every client. A server bound to `127.0.0.1` can refuse `localhost`: connect to `127.0.0.1`. |
| `The server speaks API vN and this client speaks API vM` | The client and server are too far apart in version. Upgrade the side the message names. |
| `note: the server runs goldman X.Y.Z and this client X.Y.Z` | Not an error: the command still ran. Upgrade the older one when convenient. |
| `error: Invalid configuration:` followed by a list | Each line names the file and the key, for example `/home/you/.config/goldman/config.toml: link.port must be between 1 and 65535 (got 0)`. Fix every listed key; goldman reports them all at once. |
| `unknown key plaid.clientid` | The key is misspelled or in the wrong table. Compare it with [Config keys](config-keys.md#config-keys). |
| `schedule.report-daily must be "HH:MM" or "off"` when the server starts | Fix the value in `[schedule]` (see [Schedule keys](config-keys.md#schedule-keys)). |
| `alerts.single_charge_over must be a string such as "250.00"` | Quote the amount. goldman never reads money from TOML numbers, so it cannot pick up a rounding error. |
| `plaid.secret looks like a secret` | Move the value out of `config.toml`: into its environment variable, or into `pass` with a `[secrets]` entry naming it (see [Secrets](#secrets)). If the key is not a secret, it is still not a valid key: check the spelling. |
| `plaid.redirect_uri is no longer used: OAuth redirects are not supported. Remove it.` | A warning only. Delete the key from `config.toml`. |
| `Cannot read the pass entry goldman/token.json` or `Cannot write the pass entry ...` | The server's password store is locked, or gpg can't use your key. On the server, run `encamp secrets unlock`, then check `pass show goldman/token.json > /dev/null`. |
| `plaid-client-id is not set. Set the environment variable PLAID_CLIENT_ID, or name a pass entry for it in [secrets].` | The server has neither. Add a `[secrets]` entry (see [Before you start](recipes.md#before-you-start)) and restart the server. |
| The page says `Open the URL that goldman link printed (it has ?k=...).` | The address is missing the `?k=...` key, or `goldman link` was restarted and the key changed. Open the URL from the latest run. |
| The page says `Wrong host` | The browser's address must be `127.0.0.1:<port>` or `localhost:<port>` with the same port goldman listens on. Use `ssh -L 8765:127.0.0.1:8765`, not a different local port. |
| `Cannot listen on 127.0.0.1:8765` | Another program (or another `goldman link`) has the port. Stop it, or set a different `link.port` on this machine. |
| `Plaid link/token/create failed (INVALID_API_KEYS)` | The client ID and secret don't match each other or the server's environment. Sandbox and production have different secrets. |
| `<institution>: needs a new login; run goldman link and choose Fix login` from `goldman sync` | See [When an Item needs attention](recipes.md#when-an-item-needs-attention). |
| `--refresh calls Plaid /transactions/refresh, a separately billed add-on` | Set `refresh_enabled = true` under `[plaid]` in the server's `config.toml` if you want to pay for it (and restart the server), or run `goldman sync` without `--refresh`. |
| The journal shows `Cannot read the linked Items: Cannot read the pass entry goldman/token.json` | The password store was locked when a sync ran. Run `encamp secrets unlock`. Webhooks wait in the queue, and the server syncs them on its next try (within 30 minutes); scheduled jobs retry too. |
| The journal shows `No Google Cloud credentials. ...; pulling again in 60 s` every minute | The webhook loop has no credentials. Set up [real-time updates](server.md#turn-on-the-webhook-loop), or ignore the warning: everything else works. |
| Every command ends with `warning: the server cannot pull webhooks from Pub/Sub (...)` | The command still ran. The webhook loop has failed 3 or more pulls in a row, or stopped; the message gives the reason. See [Turn on the webhook loop](server.md#turn-on-the-webhook-loop). A server with no Google Cloud credentials shows this too. |
| `Pub/Sub pull on projects/.../subscriptions/goldman-plaid failed: PERMISSION_DENIED: ...` | The `gcp-home-key` isn't the `goldman-home` key, or `goldman-home` lost `roles/pubsub.subscriber` on the subscription. Check with `gcloud pubsub subscriptions get-iam-policy goldman-plaid --project goldman-1npo`. `NOT_FOUND` means the subscription name or project is wrong. |
| Webhooks in the dead-letter queue | Pub/Sub moves a webhook to `goldman-plaid-dlq` after 5 deliveries that weren't acknowledged, which only happens if the server crashes or is restarted repeatedly while holding it. Look at them with `gcloud pubsub subscriptions pull goldman-plaid-dlq --limit 5 --project goldman-1npo`. They're safe to discard (add `--auto-ack`): a webhook carries no data, and the next sync of the Item fetches everything it announced. |
| `goldman sync` prints `+0 ~0 -0` right after linking | Plaid may still be loading the Item's history. Try again in a few minutes. |
| A scheduled report didn't arrive after the server was down | Missed runs are not made up. Send it by hand: `goldman report daily --period-of YYYY-MM-DD`. |
| `the database is busy; try again` | Another program held a write lock on the database for more than 5 seconds. A long-running `sqlite3` session with an open transaction (`BEGIN` without `COMMIT`) is the usual cause; end it. |
| `The database is at schema version N, newer than this goldman supports` | A newer goldman upgraded the database. Install that version again (see [Installation](#installation)); goldman never downgrades a database. |
| A bank's login window closes without linking | Use a desktop browser and allow pop-ups for the page. Banks that need an OAuth redirect aren't supported (see [Banks that use OAuth](recipes.md#banks-that-use-oauth)). |

### Get detailed logs

```sh
goldman jobs                               # what the scheduled jobs did
goldman logs --level warning --limit 200   # the server's warnings and errors, from any client
goldman --log-level debug doctor           # debug messages from this command, on stderr
journalctl --user -u goldman-server -f     # on the server, under systemd
```

The server logs at `INFO` by default and keeps debug lines only when it runs with `--log-level debug` (or `GOLDMAN_LOG_LEVEL=debug`); then `goldman logs --level debug` shows them. To set that for the systemd service, add `Environment=GOLDMAN_LOG_LEVEL=debug` in a drop-in, as in [A binary outside /usr/bin](server.md#a-binary-outside-usrbin). Logs never contain secrets: any secret goldman has loaded is replaced by `***`.

## Limitations

- **Banks that need an OAuth redirect can't be linked** where the bank's login can't open in a pop-up (see [Banks that use OAuth](recipes.md#banks-that-use-oauth)).
- **No Windows service.** Run the server in a terminal or from Task Scheduler (see [On Windows](server.md#on-windows)).
- **Releases are built for x86_64 (amd64) only**, and goldman is not on crates.io (see [Installation](#installation)).
- **Missed scheduled jobs are not made up** (see [Schedules](server.md#schedules)).
- **New transactions aren't instant.** Plaid checks each bank about 1 to 4 times a day, and balances are as fresh as the bank's last report to Plaid (see [How often new transactions arrive](recipes.md#how-often-new-transactions-arrive)).
- **History is limited.** Balance history starts with the first sync, and `plaid.days_requested` can't change for an Item after linking.
- **Emailed reports have monthly budgets only**, and count a paycheck on the day it was posted, not on its payday (see [Reports](recipes.md#reports) and [Paydays](desktop-app.md#paydays)).
- **PayPal purchases show only the vendor**, not what you bought (see [PayPal](recipes.md#paypal)).
- **Currencies aren't converted.** Balances not in US dollars are left out of the totals.
- **The desktop app can't import Items** from the Plaid Quickstart; use `goldman link import`.
- **Real-time updates need Google Cloud.** Without credentials, the server's webhook loop keeps retrying and, after 3 failed pulls, clients print a warning after each command (see [Turn on the webhook loop](server.md#turn-on-the-webhook-loop)).
- **Known issue (2026-12-28): the server can replace its certificate.** If it can't read either `server-cert.pem` or `server-key.pem` when it starts, it makes a new pair over the old one, and every client must run `goldman connect` again. Keep both files readable and together.
