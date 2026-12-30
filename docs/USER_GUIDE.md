# goldman user guide

This guide covers installing, setting up, and using goldman. To change goldman itself, see the [developer guide](DEVELOPER_GUIDE.md).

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
  - [Switch servers or replace the token](#switch-servers-or-replace-the-token)
  - [Check the connection](#check-the-connection)
  - [Manage device tokens](#manage-device-tokens)
  - [Disconnect a device](#disconnect-a-device)
- [Getting started](#getting-started)
- [Running it](#running-it)
  - [Commands that work differently from a client](#commands-that-work-differently-from-a-client)
- [Safe test run](#safe-test-run)
- [The desktop app](#the-desktop-app)
  - [Open it](#open-it)
  - [Connect it](#connect-it)
  - [Find your way around](#find-your-way-around)
  - [The Budgets view](#the-budgets-view)
  - [The Transactions view](#the-transactions-view)
  - [The Analytics view](#the-analytics-view)
  - [The Balances view](#the-balances-view)
  - [The Categories view](#the-categories-view)
  - [The Rules view](#the-rules-view)
  - [The Alerts view](#the-alerts-view)
  - [The Institutions view](#the-institutions-view)
  - [System](#system)
  - [About](#about)
  - [Keyboard shortcuts](#keyboard-shortcuts)
  - [Change a shortcut](#change-a-shortcut)
  - [Theme](#theme)
- [Linking accounts](#linking-accounts)
  - [Before you start](#before-you-start)
  - [Open the Link page](#open-the-link-page)
  - [Link an account](#link-an-account)
  - [Fix a login](#fix-a-login)
  - [Remove an account](#remove-an-account)
  - [Import Items from the Plaid Quickstart](#import-items-from-the-plaid-quickstart)
  - [Banks that use OAuth](#banks-that-use-oauth)
  - [Where tokens are stored](#where-tokens-are-stored)
- [Syncing transactions](#syncing-transactions)
  - [Run a sync](#run-a-sync)
  - [See your transactions](#see-your-transactions)
  - [How often new transactions arrive](#how-often-new-transactions-arrive)
  - [Subscriptions and repeating charges](#subscriptions-and-repeating-charges)
  - [Pending and posted transactions](#pending-and-posted-transactions)
  - [When an Item needs attention](#when-an-item-needs-attention)
  - [Linking a bank again](#linking-a-bank-again)
  - [Balances](#balances)
  - [Sandbox and production data](#sandbox-and-production-data)
- [Importing Amazon orders](#importing-amazon-orders)
  - [Request the export](#request-the-export)
  - [Import it](#import-it)
  - [What an imported order looks like](#what-an-imported-order-looks-like)
- [How Amazon and PayPal purchases are reconciled](#how-amazon-and-paypal-purchases-are-reconciled)
  - [PayPal](#paypal)
- [Budgets](#budgets)
  - [Concepts](#concepts)
  - [Set up categories](#set-up-categories)
  - [Set and change a budget](#set-and-change-a-budget)
  - [See where you stand](#see-where-you-stand)
  - [Refunds](#refunds)
  - [End a budget or archive a category](#end-a-budget-or-archive-a-category)
- [Categorizing transactions](#categorizing-transactions)
  - [Two levels: transaction categories and budget categories](#two-levels-transaction-categories-and-budget-categories)
  - [How a category is chosen](#how-a-category-is-chosen)
  - [Rules](#rules)
  - [Review what is left](#review-what-is-left)
  - [Correct a category](#correct-a-category)
  - [Run the pipeline again](#run-the-pipeline-again)
  - [What is sent to the decision model](#what-is-sent-to-the-decision-model)
- [Reports](#reports)
  - [What a report contains](#what-a-report-contains)
  - [Preview a report](#preview-a-report)
  - [Send a report](#send-a-report)
  - [Email setup](#email-setup)
- [Alerts](#alerts)
  - [Budget alerts](#budget-alerts)
  - [Large-charge alerts](#large-charge-alerts)
  - [When alerts are checked](#when-alerts-are-checked)
  - [Check and list alerts](#check-and-list-alerts)
- [Real-time updates](#real-time-updates)
  - [How it works](#how-it-works)
  - [Set up webhooks](#set-up-webhooks)
  - [Check that webhooks arrive](#check-that-webhooks-arrive)
  - [Turn on the webhook loop](#turn-on-the-webhook-loop)
  - [What the server does with each webhook](#what-the-server-does-with-each-webhook)
  - [Latency](#latency)
- [Running on a server](#running-on-a-server)
  - [Run it with systemd](#run-it-with-systemd)
  - [A binary outside /usr/bin](#a-binary-outside-usrbin)
  - [Schedules](#schedules)
  - [See and change the schedule](#see-and-change-the-schedule)
  - [See what ran](#see-what-ran)
  - [Day to day](#day-to-day)
  - [Check the setup](#check-the-setup)
  - [Back up the database](#back-up-the-database)
  - [On Windows](#on-windows)
- [Querying your data](#querying-your-data)
  - [The database](#the-database)
  - [With goldman db shell](#with-goldman-db-shell)
  - [With sqlite3](#with-sqlite3)
  - [With Datasette](#with-datasette)
  - [With DuckDB](#with-duckdb)
  - [Backups](#backups)
  - [Views](#views)
- [Configuration](#configuration)
  - [Where settings come from](#where-settings-come-from)
  - [Files](#files)
  - [Example config.toml](#example-configtoml)
  - [Checking your configuration](#checking-your-configuration)
  - [Config keys](#config-keys)
  - [Schedule keys](#schedule-keys)
- [Secrets](#secrets)
- [Reference](#reference)
  - [`goldman`](#goldman)
  - [`goldman server`](#goldman-server)
  - [`goldman server fingerprint`](#goldman-server-fingerprint)
  - [`goldman server token add`](#goldman-server-token-add)
  - [`goldman server token list`](#goldman-server-token-list)
  - [`goldman server token revoke`](#goldman-server-token-revoke)
  - [`goldman connect`](#goldman-connect)
  - [`goldman ui`](#goldman-ui)
  - [`goldman config show`](#goldman-config-show)
  - [`goldman link`](#goldman-link)
  - [`goldman link list`](#goldman-link-list)
  - [`goldman link import`](#goldman-link-import)
  - [`goldman link remove`](#goldman-link-remove)
  - [`goldman link reset-login`](#goldman-link-reset-login)
  - [`goldman accounts`](#goldman-accounts)
  - [`goldman sync`](#goldman-sync)
  - [`goldman transactions`](#goldman-transactions)
  - [`goldman recurring`](#goldman-recurring)
  - [`goldman reconcile`](#goldman-reconcile)
  - [`goldman import amazon`](#goldman-import-amazon)
  - [`goldman rules`](#goldman-rules)
  - [`goldman categorize`](#goldman-categorize)
  - [`goldman txn-category`](#goldman-txn-category)
  - [`goldman review`](#goldman-review)
  - [`goldman reclassify`](#goldman-reclassify)
  - [`goldman budget init`](#goldman-budget-init)
  - [`goldman budget category`](#goldman-budget-category)
  - [`goldman budget set`](#goldman-budget-set)
  - [`goldman budget end`](#goldman-budget-end)
  - [`goldman budget list`](#goldman-budget-list)
  - [`goldman budget history`](#goldman-budget-history)
  - [`goldman budget status`](#goldman-budget-status)
  - [`goldman report`](#goldman-report)
  - [`goldman email test`](#goldman-email-test)
  - [`goldman alerts check`](#goldman-alerts-check)
  - [`goldman alerts list`](#goldman-alerts-list)
  - [`goldman alerts test`](#goldman-alerts-test)
  - [`goldman items set-webhook`](#goldman-items-set-webhook)
  - [`goldman items fire-webhook`](#goldman-items-fire-webhook)
  - [`goldman doctor`](#goldman-doctor)
  - [`goldman jobs`](#goldman-jobs)
  - [`goldman logs`](#goldman-logs)
  - [`goldman schedule`](#goldman-schedule)
  - [`goldman db migrate`](#goldman-db-migrate)
  - [`goldman db backup`](#goldman-db-backup)
  - [`goldman db path`](#goldman-db-path)
  - [`goldman db shell`](#goldman-db-shell)
  - [Environment variables](#environment-variables)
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

goldman links accounts (`goldman link`), downloads their transactions (`goldman sync`, `goldman transactions`), lists the subscriptions Plaid finds (`goldman recurring`), manages categories and budgets (`goldman budget`), and imports Amazon order history (`goldman import amazon`). It sorts transactions into categories with rules and a decision model (`goldman rules`, `goldman review`), emails reports (`goldman report`) and budget and large-charge alerts (`goldman alerts`), and, with a small Google Cloud setup, syncs each Item as soon as Plaid announces new transactions (see [Real-time updates](#real-time-updates)).

The desktop app (`goldman ui`) shows your budgets, transactions, analytics, balances, alerts, and linked institutions, edits caps, changes categories, links purchases to charges, and links bank accounts through Plaid (see [The desktop app](#the-desktop-app)).

## Installation

Releases are at <https://github.com/1npo/goldman/releases>. Each comes in two builds:

| Build | Has | Install it on |
|---|---|---|
| `goldman` | the server, the CLI, and the [desktop app](#the-desktop-app) | desktops and laptops |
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
goldman X.Y.Z (api v2)
```

`api v2` is the version of the API the server and its clients speak. On a server, install `goldman-headless_X.Y.Z_amd64.deb` the same way.

Both packages install `/usr/bin/goldman` and the systemd user unit `/usr/lib/systemd/user/goldman-server.service`, which is not enabled (see [Running on a server](#running-on-a-server)). The `goldman` package also installs WebKitGTK (through its dependencies), a menu entry, **goldman**, which opens the app, and its icon. The two packages replace each other: installing one removes the other.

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

It installs `~/.cargo/bin/goldman`, with the [desktop app](#the-desktop-app). Building it needs Rust 1.96 or newer, and on Linux a C compiler, `make`, `perl`, and the WebKitGTK and xdo development packages, which the app's window needs:

```sh
sudo apt install build-essential libwebkit2gtk-4.1-dev libxdo-dev
```

For a machine with no desktop, such as a server, build without the app; this needs none of those packages beyond the compiler, `make`, and `perl` (SQLite and OpenSSL are built from source):

```sh
cargo install --locked --git https://github.com/1npo/goldman goldman --no-default-features
```

On Windows, the app uses the WebView2 runtime that comes with Windows 10 and 11. The first build takes several minutes.

### Upgrade and uninstall

Install the new version the same way, then restart the server so it runs it: `systemctl --user restart goldman-server`. A client and a server of different versions work together as long as the API version (`api v2`) matches; commands print a one-line note when the versions differ. If the API versions differ, the client refuses and says which side to upgrade.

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
- the scheduled jobs: sync, reports, backup (see [Schedules](#schedules));
- the webhook loop that syncs an Item as soon as Plaid announces new transactions (see [Real-time updates](#real-time-updates)).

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

   Press Ctrl-C to stop it. To keep it running, use the systemd unit instead (see [Run it with systemd](#run-it-with-systemd)).

On first start the server makes a self-signed certificate for its name, `localhost`, and its addresses, and keeps it in its data directory. It never replaces it, because clients pin its fingerprint: if it can't use what it finds, it doesn't start (see [Troubleshooting](#troubleshooting)). Note the fingerprint: you confirm it when a client connects. The server also announces itself on the local network (multicast DNS) so clients can find it, unless `[server] bind` is a loopback address.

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
Connected to https://192.168.1.10:24443 as 'laptop' (server goldman X.Y.Z, API v2).
```

The token shows as `*` while you type or paste it: press Tab to see it, Tab again to hide it, Enter when done, or Ctrl-C to give up. When stdin isn't a terminal (`printf 'y\n%s\n' "$TOKEN" | goldman connect myserver`), connect reads the token as a plain line.

If it finds several servers, it lists them and asks which. If it finds none, or your network doesn't pass multicast DNS, give the address: `goldman connect myserver`, `goldman connect 192.168.1.10:24443`, or `goldman connect https://myserver:24443`. The port defaults to 24443.

`connect` writes the server's URL and fingerprint to `[client]` in `config.toml` (keeping the rest of the file and its comments) and the token to `client-token` beside it, readable only by you. Run it again to switch servers or replace the token.

### Switch servers or replace the token

Once the new connection works, `connect` also deletes the token this machine had before, on the server that issued it, so that no token is left behind. Entering the same token again keeps it. When that server only moved to a new address (its certificate is the same), the old token is deleted through the new one. If the old token can't be deleted (that server is off, say), you are still connected to the new one, and `connect` says why and how to revoke it. The desktop app shows the same in a **Change servers** dialog, with a button that copies the command.

```text
Error: Unable to delete the token on the goldman vX.Y.Z server at https://192.168.1.10:24443.
Reason: cannot connect
Warning: This device will remain paired on https://192.168.1.10:24443 until you revoke its token.
To revoke the old token
  goldman server token revoke laptop
```

Run the command on the old server. A connection saved by version 0.38 or earlier that hasn't reached its server since has no record of the device's name: the command then ends in `NAME`, and `goldman server token list` is shown before it, to find the name.

On a machine that is both server and client, connect to it by `localhost`:

```sh
goldman server token add myserver
goldman connect https://localhost:24443
```

Every command except `server`, `connect`, `config show`, and `db shell` on the server machine needs the connection. Without one, `goldman ui` opens on [Connect](#connect-it), `goldman doctor` reports `FAIL  connection: this machine is not connected to a goldman server (run goldman connect)`, and the others stop with:

```text
error: This machine is not connected to a goldman server. Run goldman connect.
```

The connection trusts only the pinned fingerprint. If the server's certificate changes (you deleted it, or moved the server to a new machine), run `goldman connect` again on every client.

### Check the connection

```sh
goldman doctor
```

`doctor` prints the server's checks, then the client's: `connection` (the URL answers, and with which versions), `device token` (accepted, and as which device), and `versions`. See [`goldman doctor`](#goldman-doctor).

To list or revoke tokens, see [Manage device tokens](#manage-device-tokens).

### Manage device tokens

On the server:

```sh
goldman server token list
# laptop   2026-12-16 20:19 UTC
# myserver 2026-12-16 20:21 UTC
goldman server token revoke laptop
# Revoked 'laptop'
```

A revoked token stops working at once; the server needn't restart, and a log or event stream the device already has open ends without receiving anything more. A device's next command fails until it gets a new token (`server token add`, then `goldman connect`).

### Disconnect a device

To stop using a server from a machine, open the desktop app's **System** page and choose **Disconnect** on the **Client** card, or run **Disconnect from the server…** from the command palette. You confirm twice, the second time by typing `disconnect`. goldman then deletes this machine's token on the server, and only that one, and after that the copy here. The app stays on System, shows **Disconnected**, and offers **Connect to a server** with the old address filled in. The command line on the same machine shares the connection, so it is disconnected too. To connect again, make a new token (`goldman server token add DEVICE` on the server).

If the server can't delete the token (it can't be reached, or it fails), nothing changes and a dialog says why. A token the server no longer accepts counts as deleted. **Disconnect anyway…**, confirmed the same way, forgets the token on this machine only. The server still holds it, so the dialog shows the commands to run there, each with a button that copies it:

```sh
goldman server token revoke laptop   # ends the old token
goldman server token add laptop      # makes a new one, to connect again
```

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
   Connected to https://127.0.0.1:24999 as 'tutorial' (server goldman X.Y.Z, API v2).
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
   CATEGORY    BUDGET  SPENT  REMAINING  USED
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

Next, [set up your real server](#set-up-the-server) and follow the [recipes](#safe-test-run), starting with [linking accounts](#linking-accounts) in Plaid's sandbox.

## Running it

```sh
goldman [OPTIONS] [COMMAND]
```

`--config PATH` and `--log-level LEVEL` go before or after the command. With no command, goldman opens the desktop app where there is a desktop, and otherwise prints its help. See the [command reference](#reference) for every command and option.

| Where | Example | What differs |
|---|---|---|
| Terminal (client) | `goldman budget status` | Needs a [connection to a server](#connect-a-client). |
| Desktop app | `goldman ui` | Uses the same connection as the command line. See [The desktop app](#the-desktop-app). |
| Server | `goldman server` | Holds the data and secrets. To keep it running, see [Running on a server](#running-on-a-server). |
| Script or pipe (stdin isn't a terminal) | `goldman review --list` | `review` prints the queue instead of asking. `connect` reads the token as a plain line. `link import` and `link remove` still ask to confirm, so pass `--yes`. `budget list`, `budget history`, `budget status`, and `recurring` take `--json`. |
| Windows | `goldman.exe server` | No service support; see [On Windows](#on-windows). |

### Commands that work differently from a client

Most commands behave the same wherever you run them. These differ because the data lives on the server:

| Command | From a client |
|---|---|
| `goldman link` | Opens the Link page on the client machine; the page calls the server. See [Open the Link page](#open-the-link-page). |
| `goldman import amazon FILE` | Reads `FILE` on the client and uploads it; the server imports it. |
| `goldman db path` | Prints the database's path on the server. |
| `goldman db shell` | On the server machine, the `sqlite3` shell on the database. Elsewhere, a read-only SQL prompt whose statements the server runs. See [With goldman db shell](#with-goldman-db-shell). |
| `goldman db backup` | The server makes the copies, in a folder on the server. `--download FILE` also copies the database to `FILE` on the client. |
| `goldman config show` | The server's configuration, then the client's. |
| `goldman doctor` | The server's checks, then the client's. |
| `goldman alerts list` | Times are shown in the client's `timezone`. |

The server's configuration decides the rest: its Plaid environment, database, time zone for budget periods, and email setup. Setting `PLAID_ENV` or `GOLDMAN_DATABASE` on a client doesn't change what the server uses.

## Safe test run

Try things in Plaid's `sandbox` environment (the default), which has fake data and its own database (see [Sandbox and production data](#sandbox-and-production-data)). Email still goes to your real `email.to` addresses there.

These options show what would happen and change nothing:

| Command | What it shows |
|---|---|
| `goldman report monthly --dry-run --out FILE` | Writes the report's HTML to `FILE`; sends and records nothing. Works for every report kind. |
| `goldman alerts check --dry-run` | The alerts it would send; sends and records nothing. |
| `goldman reclassify --dry-run` | How many transactions it would examine and move; the decision model isn't asked. |
| `goldman reconcile --dry-run` | The links it would make; add `--verbose` for the unmatched rows. |
| `goldman import amazon "Your Orders.zip" --dry-run` | The order lines and refunds it would add or update. |

`goldman rules test TEXT` and `goldman review --list` only read. `goldman link import` and `goldman link remove` ask to confirm first; answer `n` to change nothing.

**Other commands act at once.** In particular, `sync`, `categorize`, `review`, `reclassify`, `rules apply`, and `txn-category assign` can send alert emails, `report` (without `--dry-run`), `alerts check` (without `--dry-run`), `email test`, and `alerts test` send email, `items set-webhook` and `link remove` change things at Plaid, and `db backup` deletes copies beyond `--keep`.

## The desktop app

How to use `goldman ui`. [Screenshots](user-guide/screenshots.md) show each page.

### Open it

```sh
goldman ui
```

Plain `goldman` opens it too when there is a desktop to show it on (on Linux, when `DISPLAY` or `WAYLAND_DISPLAY` is set; always on Windows), and prints the help otherwise. `--config PATH` works as for every command. A build without the app (the `goldman-headless` package, or `--no-default-features`) answers `goldman ui` with `error: This build of goldman has no UI; install the goldman build with the UI (the goldman package, not goldman-headless).`

### Connect it

On a machine that isn't connected yet, the app opens on **Connect**, which takes the same three steps as [`goldman connect`](#connect-a-client):

1. **Find the server.** It lists the servers that answer on the LAN; pick one, or type its address (`myserver`, `myserver:24443`, or `https://192.168.1.5:24443`).
2. **Check its certificate.** Compare the fingerprint with the one `goldman server fingerprint` prints on the server, and choose **Continue**.
3. **Give a device token** made on the server with `goldman server token add DEVICE`. **Show** reveals what you typed.

The app saves the connection where `goldman connect` does, so a machine connected either way is connected for both. To switch servers, open **System** (under **Configuration** in the sidebar) and choose **Change servers**; see [Switch servers or replace the token](#switch-servers-or-replace-the-token) for what happens to the old token. To stop using a server, see [Disconnect a device](#disconnect-a-device).

### Find your way around

| Part | What it shows |
|---|---|
| Sidebar | The app's name with the version under it (the window's title shows them too), then the connection (**Live** when the server's updates arrive, **Reconnecting…** when the connection dropped and the app is retrying, **Not connected**) with the server's address and the Plaid environment it runs in (`production` is blue), then the views in four groups: **Money** (Budgets, Transactions, Balances), **Insights** (Analytics, Alerts), **Setup** (Institutions, Categories, Rules), and **Configuration** (System, Settings). Collapse it to a narrow bar of icons with the button beside the name (which shows its keys) or **Ctrl+B**, and expand it the same way; the app remembers which. Point at an icon for its name. Collapsed, only the connection's dot shows, and the theme buttons become one, for the theme in use; click it for the next. Each listed page's keys are shown at the end of its row; **Ctrl+PageDown** and **Ctrl+PageUp** go to the next and previous page in the sidebar's order, wrapping around at the ends and skipping pages that need a server while none is connected. Transactions shows how many transactions wait for a category. At the bottom, each with its keys: **Sync** (sync every Item now, as `goldman sync` does; a notice then shows a table of what each bank added, changed, and removed), **Commands**, and **About** (see [About](#about)). The theme buttons are last. |
| Title bar | The app draws its own: drag the window by the top of the sidebar or by the page title's row, and double-click either to maximize. The minimize, maximize, and close buttons are in the top right corner. |
| Page title | The name of the view. It stays in view as you scroll, and so does the title of the card you are in, until you have scrolled past the whole card. To reload the view, press **Ctrl+R** or **F5** (or use the command palette). |
| Banners | A server problem (such as webhooks that can't be pulled), an institution that needs you to log in again (**Fix login** opens Institutions), a dropped connection (**Disconnected from the server**, with why, and **Retrying**), or a server that runs another goldman version. A server problem or a version difference has an **×** that closes it, until the problem clears and returns; the others stay while their cause lasts. |
| System | The app and the server in detail; see [System](#system). |

The app reloads what it shows when the server says something changed (a sync, a budget, a category), so you don't need to refresh by hand.

Most views are tables. One row is selected: click it, or move with the arrow keys, Home, and End. **Page Up** and **Page Down** scroll the whole page, on every view. The commands of the view (see [Keyboard shortcuts](#keyboard-shortcuts)) act on the selected row, and Enter or a double click runs its main one. Click a column's heading to sort on it, again to reverse the sort, and a third time to go back to the default order. From the keyboard, Tab to the headings, move along them with ← and →, and press Enter to sort. `Shift+S` reverses the current order, the default one included. Empty values sort last. Where a view has several tables, Tab moves between them, and the commands act on the one last used.

### The Budgets view

Where a month's income goes. The idea is that every dollar of it is allocated to a budget: spending less than a budget is fine, spending more is not, and what is left over goes to contributions (savings, donations), whose budget is a target to reach rather than a limit.

**Overview** sums up the month, first as two bars and then as the sums behind them.

The **Income** bar fills up as income arrives, to what is [expected](#expected-income) (point at **Expected** to see what is still to come). The **Spend** bar is what you allocated to budgets, filled as far as it was used, with a black mark where each plan ends:

| Part | Meaning |
|---|---|
| **Categories** | Everything spent outside contributions, against the budgets for it. |
| **Budget**, **Excess** | What was spent within the budgets, and past them (dark red). |
| **Contributions** | What went to contributions, against their target. Red under the target, green at it or past it. |
| **Target** | What fills the target. The part still missing is pale red. |
| **Surplus** | Expected income and interest that no budget claims, which is free to contribute. It is not part of the plan, so its **Plan** is always $0.00 and leaving it alone is fine. |
| **Excess** (contributions) | What was contributed past the target and the surplus (dark green). |

A group shows its parts only when it has more than one. Under the bars:

| Sum | Adds up |
|---|---|
| **Income** | Paychecks and other income: expected, received, and the difference. |
| **Spend** | Categories and contributions: planned, actual, and the difference. |
| **Remaining** | Income, plus interest, less spending. Under **Plan** it is what the budgets leave over: the surplus, or a negative amount when they add up to more than should come in. |

**Interest** put in a contributions category (a transaction category such as `contribution-interest` that belongs to it) counts as a contribution, not as income: it pays for part of the target. Money taken back out of savings reduces contributions.

The **Categories** table follows. Each budget has a row with how many payments it took (**Transactions**), what was spent, what is left, and a bar. **Transactions** counts money paid out once, however many transactions record it: a PayPal purchase and its card charge are one, and so is a charge for three Amazon items (one in each category those items are in). Refunds, and interest or dividends earned, are not counted; interest you are charged is. The bar is red, with a warning sign, only past the budget; exactly at it is fine. It is amber from 80% while the month is running. A contribution's bar is red under its target and green, with a check mark, from the target on, and **Left** shows how far past it is (`+$700.00`). In the current month a line on each bar marks how much of the month is gone. Spending in a category without a budget, or with no category yet (`unclassified`), is listed last, so no spending is missing.

- **Month**: the arrows (or `[` and `]`) step to the previous and next month, and **This month** (or `.`) comes back. Budgets are shown by the month; weekly, quarterly, and yearly ones are in Analytics and `goldman budget status`.
- **Edit** (the pencil on each row, or `E` for the selected one): a new amount for that budget, from the start of the month shown or of the next one. The server keeps the earlier amount for the months before. On a row without a budget, the plus sets one.
- **Add a budget** (at the top of the page, or `A`): an allocation for a category that has no monthly budget.
- **Transactions** (the receipt on each row, or `T` or Enter for the selected one): the category's transactions in the month shown.

To make a category's budget a target, choose **Make its budget a target (contributions)** in its **…** list in [Categories](#the-categories-view), or run `goldman budget category contribution NAME`. A category named `contributions` already is one.

#### Expected income

goldman expects income to keep arriving as it has: anything under the `income` category that came every week, every two weeks, or every month. It counts the paydays in the month, so a month with three brings three paychecks. A paycheck is expected to be what the last one was, and other monthly income, the average of the last three. What came only now and then (an ATM fee paid back) counts once it arrives, and income more than five days late is no longer expected.

#### Paydays

A paycheck counts on its payday, not on the day the bank posts it: one deposited on Wednesday, December 30 for Friday, January 1 is January's income, in Budgets and in Analytics. Set your paydays under **Settings**, **Paydays**: **Frequency** (every week, every two weeks, or every month) and **Payday**, any one payday to count from. The default is every two weeks on Friday, counted from January 1, 2027. The table shows your next three paydays, the days the paycheck for each may be deposited (**Deposit window**), and the month it counts in (**Budget month**). A monthly payday on a day some months don't have is the last day of those months.

Some banks pay a paycheck out before the payday. **Early deposits** says so, and how many days before (1 to 5; at first it is on, with 2). Weekends don't count as days: with 2, a paycheck for a Friday can come from Wednesday on, and one for a Monday from Thursday on. Turn it off if your bank never pays early.

Income is taken for paychecks when it arrives as often as the setting says, from the first early day (or the payday, with early deposits off; for a payday on a weekend, the Friday before) to two days after the payday. Other income keeps the day it was posted. The setting is saved on the server, so every device shares it. The emailed reports still count a paycheck on the day it was posted.

Ending a budget, thresholds, and per-category alert limits stay in `goldman budget` and `config.toml`.

### The Transactions view

Every transaction, newest first (the newest 100 show at once, and the older ones follow by themselves within a moment; how many there are is under the last one). The columns, from the left:

| Column | Shows |
|---|---|
| Date | The year, with the month and day under it. |
| Account | The account's name. |
| Link | What the row is linked with (below). |
| Description | The merchant, with the bank's description under it. Pending transactions are marked. |
| Amount | Money that left the account is red and money that came in green; a zero is uncolored. A pending amount is grey. |
| Plaid Category (hidden at first) | Plaid's detailed code for the transaction, else its primary one. |
| Transaction Category | The category, or **Needs a category**. |
| Transaction Category From (hidden at first) | Who chose the category: **Rule**, **Decision model**, **By hand**, or **Inherited** (from the pending transaction). |
| Budget Category | The budget category the transaction category belongs to. |

A charge whose purchases were linked to it is struck through and grey: the purchases carry its spending, and the category columns list theirs, one line for each purchase, in the same order in every column (a long name that wraps can push the lines apart). The search and the column headings stay in view as you scroll. Category names show in full, wrapping in a narrow window, and the description and account are cut short with an ellipsis (point at it to read all of it). When the columns don't fit, the table scrolls sideways. The small arrow at the end of a description shows its whole row, wrapped, and any number of rows can be open.

- **Link column**: **Linked** (blue) marks a purchase linked to the charge that paid for it, and **Covers 3** (violet) a charge that paid for three purchases. Point at one, or Tab to it from the selected row, to see the charge or the purchases; click it to show them together. **Refund** marks a refund linked to its purchase, and **Refunded** that purchase.
- **Search** (`/`): merchant, description, or either category, as you type. Enter, Escape, or the down arrow goes back to the table; Escape also empties the search.
- **Filter** (`F`): a panel with the budget category (`C`), the transaction category (`T`), the account (`A`), the dates (`D`), linked or not, and only those that need a category (`R` switches this without the panel). Each change applies at once; Escape, **Done**, or a click outside closes the panel. The button counts the filters in use, and each is a chip under the search: **×** removes it, **Clear all** (`X`) removes every one and the search. Dates take `YYYY-MM-DD` at either end, or a quick range (this month, last month, the last 30 days, this year).
- **Columns** (`O`, or the **Columns** button above the table): one list of every column, with a check mark on those shown. Enter or a click shows or hides the active one and the list stays open; **Shift+↑** and **Shift+↓** move it; at least one column stays shown; **Reset to the default columns** puts back the order and what is hidden. You can also drag a heading, or press Alt+Left and Alt+Right on one. The app remembers the arrangement.
- **Change the category** (`E`, or Enter, or a double click): pick a category (type to filter), then whether to add a rule for transactions like it, as `goldman review` offers: no rule (the first choice), the exact merchant, merchants containing it, or the exact name. A new rule also sorts the transactions still waiting for a category. A choice made by hand is never overwritten. The server sends the budget alerts the change causes.
- **Select several**: each row starts with a checkbox. Click it, or press Space on the selected row; Ctrl+click checks one more row, Shift+click or Shift with the arrow keys, Home, End, Page Up, or Page Down checks every row from the last one you started at, `Ctrl+A` (or the checkbox in the headings) checks all the rows loaded, and Escape clears. The checks stay through a refresh and a sort; changing the filters or leaving the view clears them.
- **Actions**: the button beside **Columns** shows how many rows are checked, and opens a menu of what can be done with them. Checking a row moves nothing on the page. With no row checked, the menu holds **Re-categorize…**, for transactions by date. With rows checked it holds the items below, and **Re-categorize…** then covers just those rows.

  In the menu, Enter or Space on the button opens it, ↑, ↓, Home, and End move, and Enter runs. Escape, Tab, or a click outside closes it, keeping the rows checked; after Escape the table has the keys again, so a second Escape clears the checks.

  The keys below work with the menu closed or open. They act on the checked row when one is checked, and on the highlighted row when none is; a double click always means the row clicked.

  | In the menu | Key | Shown with rows checked |
  |---|---|---|
  | **Set category…** | `Shift+E`, `E` | Always. |
  | **Create rule…** | `M` | One row, or several that share a merchant or a description. |
  | **Link to charge…** | `L` | One Amazon or PayPal purchase. |
  | **Link to refunded purchase…** | `Shift+L` | One row of money that came back. |
  | **Unlink** (**Unlink its purchases** for a charge) | `U` | One linked row. |
  | **Show linked** | `V` | One linked row. |
  | **Re-categorize…** | `Shift+C` | Always. |
  | **Clear selection** | `Escape` | Always. |

  With several rows checked, `E` changes all of them, and `L`, `Shift+L`, `U`, and `V` say to check one transaction.
- **Set the category of the selected rows** (`Shift+E` or `E`, or **Set category…**): pick a category, then confirm. The confirm names the count and the category, warns that rules and the decision model won't change these transactions afterwards, and counts the rows by the category they have now. Each becomes your choice; a row already in that category by your choice is left as it is. At most 500 at a time, and all or none: if one fails, none changes. The toast after it has **Undo** (for 12 seconds), which puts back each row's category and how it was chosen, except a row you changed again since. With one row checked, this is **Change the category**, with its offer of a rule.
- **Re-categorize the selected rows** (`Shift+C`, or **Actions** → **Re-categorize…** with rows checked): runs your rules and the decision model again on just those, in the [re-categorize dialog](#run-the-pipeline-again). Rows you chose a category for by hand, and inherited ones, stay; the dialog says how many.
- **Make a rule from this** (`M`, or **Create rule…**): opens the [rule dialog](#the-rules-view) filled in with the exact merchant (or the exact description when there is none) and, when the rows share one, their category. After you save, it offers to apply the rule to the transactions it matches now.
- **Link to a charge** (`L`): for an Amazon or PayPal purchase, the card charge that paid for it, from the charges within 10 days (those with the same amount first).
- **Link a refund to its purchase** (`Shift+L`): for money that came back, the purchase it is for, from the year before it (the same order, merchant, or amount first). See [Refunds](#refunds).
- **Unlink** (`U`): undoes the links of a purchase, or of every purchase of a charge. A link goldman made itself is remembered as undone, so reconciling doesn't make it again.
- **Show what it is linked with** (`V`): the purchase, its charge, and the charge's other purchases.
- **Actions** → **Re-categorize…** with no row checked: the [re-categorize dialog](#run-the-pipeline-again), for transactions by date.

### The Analytics view

Six views of the period's spending, under a strip of four figures: what is spent (so far, in the current period), the budget left across budgeted categories, the savings rate (income less spending, over income), and the projected total for the period (the current period only: what is spent, plus recurring charges still due, plus the last two weeks' daily rate, without recurring merchants, for the days left). You step through periods as in [Budgets](#the-budgets-view) (`[`, `]`, `.`), and `K` switches between week, month, quarter, and year. **Overview**, **Trends**, **Spending**, **Recurring**, **Largest purchases**, and **First-time merchants** are tabs: click one, or press `V` and `Shift+V` for the next and previous (the left and right arrows move along the tabs when one has the focus).

| View | Shows |
|---|---|
| Overview | Each budget of the period's kind against the calendar: spent, budget, and a bar with a line for how much of the period is gone, and its pace: **On pace**, **A little ahead** (spending faster than time passes), **Ahead of pace** (more than 10 points faster), **Over budget**. Furthest ahead first. |
| Trends | The period's spending split into fixed (housing, utilities, subscriptions, health), variable (groceries, transport, and any other category), and discretionary (dining, entertainment, shopping, travel). Year over year: the period and the year to date against a year earlier, once there is a year of history. Then income and spending for the twelve months to the period's month, as a chart (click a month for its transactions); each category's spending that month against the month before and the average of the three before that, with the change and a six-month line, new categories first, then the biggest change; and the twelve months one by one with the net, the share saved, and the running net. |
| Spending | Spending by day of the week and day of the month; spending by category with each one's share; the top 10 merchants with visits, average, and change from the period before (**new** when there was nothing then). |
| Recurring | Merchants that charge on a steady cadence (weekly, every 2 weeks, monthly, quarterly, yearly) at a steady amount, found in the last two years of transactions: the latest amount, the last and next dates, and the cost a year, with how many there are and their yearly total. A charge higher than the one before is marked with the rise. A merchant needs three charges (two for a yearly one), and the latest recent enough to look active. This is worked out from your own transactions, so it can differ from `goldman recurring`, which asks Plaid. |
| Largest purchases | The period's 15 largest purchases. |
| First-time merchants | Purchases of $100 or more at a merchant you have not paid before the period. |

**Transactions** (`T`, or Enter) opens Transactions filtered to the selected row: a category for the period (or the month shown, in Trends; a category called `unclassified` shows the transactions without a category), a month, a merchant for the period, a recurring merchant at any date, or the purchase's merchant on its day.

Income is money in under a category named `income`, a paycheck on its [payday](#paydays). Interest in a contributions category is a contribution that also came in, so it adds to both sides of the net. Categories that don't count toward spending are left out, as in Budgets. The savings rate counts contributions as saved, not spent.

### The Balances view

Every linked account with its newest balance, and your net worth. Each sync saves the balances the bank last gave Plaid (usually refreshed a few times a day, not live; goldman never asks Plaid for real-time balances, which Plaid bills per request).

- **Assets**, **Liabilities** (credit cards and loans), and **Net worth** at the top, with how net worth has changed since the first reading.
- **Net worth over time**: one point for each day a sync read balances, placed by date; an account not read that day counts at its latest reading. The chart is shown once there are readings from two days. The **Net worth** tile says how net worth moved over the readings in view ("since Sep 17", "from Aug 21 to Nov 16").
- **Range and zoom**: the buttons **1M** to **All** choose how far back the chart goes, ending at the last reading (a range that reaches past the first reading is disabled; **R** opens the same choice, and the app remembers it). Zoom in time and in dollars:
  - The mouse wheel zooms time around the pointer; **Shift** and the wheel zooms the dollar axis. When the chart is zoomed all the way out the wheel scrolls the page again.
  - Drag to move the chart. Drag along the time axis, or along the dollar axis, to select a span to zoom to; **Escape** cancels a drag.
  - **Time** (earlier, out, in, later) and **Dollars** (out, in, **Fit**) buttons do the same without a mouse. With the chart focused, the arrow keys move it; **+** and **-** zoom in and out, and **0** (or **Reset**) shows the whole chart again.
  - The chart doesn't zoom past three days or five dollars, or beyond the readings. A zoom you made by hand lasts while you change theme or visit another view, but not a restart; the range does.
- The accounts: institution, name and mask, type, **Balance** (what it is worth to you: what you owe on a card or loan is negative, in red), **Available**, **Limit** (cards), and **Updated** (`never` for an account not read yet). Accounts on removed Items are left out, and amounts not in US dollars are left out of the totals.
- **Transactions** (`T`, or Enter): the selected account's transactions.
- With no accounts yet, the page has a **Link an account** button, which does what the one on [Institutions](#the-institutions-view) does.

### The Categories view

Your budget categories, each followed by its transaction categories (see [Two levels](#two-levels-transaction-categories-and-budget-categories)), with the same changes `goldman budget category` and `goldman txn-category` make. A line under each name gives its description. A budget category shows its current cap (change it in [Budgets](#the-budgets-view)) and whether it counts toward spending; each row shows how many transactions it has (a budget category's count includes its archived transaction categories). Click the count, or press **T**, to see those transactions in Transactions. Transactions' category picker ends with **Manage categories…**, which opens this view. The heading row and the buttons above the table stay in view as you scroll.

- **Add** (`A`): a budget category, or a transaction category under one. Whether a budget category counts toward spending is chosen here and can't be changed afterwards, as in the command line.
- **Rename** (`R`) and **Edit description** (`D`).
- **Make its budget a target (contributions)**, or a limit again, in a budget category's **…** list: see [Budgets](#the-budgets-view).
- **Move to another budget category** (`M`): for a transaction category. Budget alerts the move causes are sent by the server.
- **Archive** or **Restore** (`Delete`). Archiving never deletes: it hides a category and is how you undo a category you added. An archived category is listed after you choose **Show archived** (`V`). A budget category can't be archived while it has transaction categories that aren't archived (the dialog names them: move them first), and archiving one that has a budget ends that budget, which the dialog says first. A transaction category can't be archived while an enabled rule uses it; disable the rule on the [Rules](#the-rules-view) page or with `goldman rules disable`. Restoring a budget category does not bring back the budget its archive ended, and a transaction category can't be restored while its budget category is archived.
- **Re-categorize…**: runs your rules and the decision model again over the categories they chose (see [Run the pipeline again](#run-the-pipeline-again)). After you add, rename, describe, move, archive, or restore a transaction category, a message offers it too; dismiss it or let it go away. An archived category's transactions stay in it until you re-categorize.
- When the server has no categories yet, **Add the starter set** makes the budget categories and transaction categories that `goldman budget init --with-txn-categories` does; the page shows that command too.

Changes made from the command line show up in the open page.

### The Rules view

Your [rules](#rules), in the order they are tried: **Priority**, **When** (each condition on its own line, joined by "and" and "or"), **Category** and **Budget Category**, **Added by** (**You**, **Correction**, or **Plaid categories** for a rule on one of Plaid's own categories at a priority `goldman rules init` uses, 900 or 1000), **Matches** (how many transactions it matches now), and **On**, a switch. The narrowest window leaves out **Added by**; the search still finds it.

- **Search** (`/`) the text, the category, or who added a rule. **Hide disabled** (`V`) is on at first. **Hide Plaid categories** (`P`) hides the rules whose only conditions are one Plaid category and, if any, an amount, such as those `goldman rules init` makes.
- **New rule** (`A`) and **Edit** (`E`; Enter lists the row's actions) open the same dialog:
  - **When** and **and** rows: a field, how it matches, and the text, or **from** and **to** for an amount (leave one as `any`). **+ and** adds a condition that must hold too. **+ or** adds another card, and the rule matches when all the conditions of any one card hold. **×** removes a condition; a card goes with its last one.
  - **Set transaction category to** (type to find one by name or description) and **Priority** (lower is tried first).
  - **Matches**, once every condition is filled in: how many transactions, the newest four of them, and, once a category is chosen, how many **Will change**, are **Already there**, are decided by an **Earlier rule**, or were **Set by hand**. A row that won't change is grey; point at it to see why.
  - **Test here**: type a description, which stands for the merchant too. Amount, account and Plaid category are asked when your conditions use them. It shows the category such a transaction would get with this rule added, which rule decides, and whether this one matches. When the answer depends on something not filled in, **Depends on** names it and lists what could happen.

  What's wrong with a field (nothing typed, a regex that doesn't compile, **from** above **to**) is shown beside it, and the rule isn't saved until it is right.
- **Disable** or **Enable** (`D`, or the switch). A disabled rule stops sorting new transactions; those it sorted keep their category.
- **Apply to existing transactions** (`R`): after a confirm with the new category and the counts, moves the transactions the rule matches now to its category. Transactions you categorized by hand stay, and so do those a rule tried earlier decides. Saving a rule that would change any offers the same.
- **Delete** (`Delete`): after a confirm. Transactions it sorted keep their category.

The decision model and categories with clear descriptions stay the main way transactions are sorted. A rule is for what a description can't tell the model, such as which of your accounts a transfer went to.

### The Alerts view

The budget and large-charge alerts the server has emailed (see [Alerts](#alerts)), newest first, as `goldman alerts list` shows them: when, the kind (**Budget** or **Charge**), what it was about, and whether it was sent or is still being sent. With no `[email]` in the server's `config.toml`, no alerts are sent and the list stays empty.

### The Institutions view

The institutions the server syncs (its Items, see [Linking accounts](#linking-accounts)), with the server's Plaid environment (`sandbox` or `production`): each institution's accounts (name, last four digits, kind), the day it was linked, and its status, which the app asks Plaid for each time the view opens:

| Status | Means |
|---|---|
| **Checking…** | The app is still asking Plaid. |
| **Unknown** | Plaid couldn't be asked; the message says why. |
| **Connected** | Plaid can read the institution. |
| **Needs your login** | The institution wants you to sign in again: **Fix login**. |
| **Institution unavailable** | The institution isn't answering Plaid; try again later. |
| **Not at Plaid** | Plaid no longer knows this link: remove it and link the institution again. |
| **Problem** | Another error; hovering over the badge names it. |

- **Link an account** (`A`): opens Plaid Link in a window of its own. Pick the institution, sign in, and choose the accounts, as in [Link an account](#link-an-account); when it is done the window closes and the app says what happened. An institution that has you sign in on its own site (OAuth) opens that in another window; finish there and Plaid carries on. If the institution is already linked with some of the same accounts, the app asks whether to **Fix the existing link**, **Replace it**, or **Cancel**.
- Each row ends with **Fix login** and **Remove** buttons, which act on that row's institution; the keys act on the selected row.
- A name too long for its column is cut short; the arrow beside it shows it all.
- **Fix login** (`F`): Plaid Link for the selected institution, to sign in again or change which accounts it shares.
- **Remove** (`Delete`): after you confirm, deletes the link at Plaid and on the server (see [Remove an account](#remove-an-account)). Its transactions stay.

Closing the Link window cancels: nothing is linked or changed. Importing Items stays in [`goldman link import`](#import-items-from-the-plaid-quickstart).

### System

Opened with **System** under **Configuration** in the sidebar, or with G then S. It works without a server too, with only the cards about the app. The cards are in three sections: **Client and server**, **Syncing and jobs**, and **Diagnostics**.

| Card | What it shows |
|---|---|
| goldman | The client's version and the server's, each with its API version. The older of the two is marked **Outdated**. |
| Client | The connection, with the server's response time and the last error if there is one, the app's web engine, and where its configuration and shortcuts are saved. **[Disconnect](#disconnect-a-device)** is here; it reads **Disconnected**, greyed, when there is no connection. |
| Server | Its address and certificate, its data folder, database, and log file, the Plaid environment, the webhook loop's state (with its last error), and how many transactions are uncategorized. **Change servers** is here, or **Connect to a server** when there is no connection. |
| Connected clients | The clients connected now, this device first (**You**): the program (**App**, or **CLI** for the command line) and its version (in yellow when outdated), its platform, its address, its status and since when (when it connected or, offline, its last call), and how many requests it has made since the server started. A client that lost the server for less than five minutes (while it restarted for an upgrade, say) keeps the time it first connected. Versions up to 0.36 don't report that, so theirs reads **Before** the time they came back when the server has restarted since; versions before 0.36 don't report a platform. After them, as **Offline**, come the others that have called since the server started, with their last call, and the devices that have a token but haven't called. Only an open desktop app stays connected; the command line calls and leaves. |
| Institutions | When each last synced, and whether it is connected or needs a new login. |
| Latest jobs | The last five jobs, or all the server remembers with **Show all**. A sync says which institutions changed and which failed. A job's arrow opens what each institution did, the exact times, and everything the server logged while it ran. A sync where an institution failed starts open. |
| Schedule | What the server runs by itself, and when each runs next. **Custom** marks what isn't the default. **Change the schedule** sets how often it syncs and when the other jobs run, or turns one off, as `goldman schedule set` does; it takes effect at once. |
| Health checks | **Run the checks** runs `goldman doctor` on the server. |
| Logs | The server's log, or this app's (**Client**) since it started, from the level you pick. New lines show as they are written, and **Follow** keeps the newest in sight. Scroll up to read, and Follow turns off: the lines stay where they are, and the foot of the card counts the new ones. Click that count, scroll back to the end, or turn Follow on to go on from the newest. Type in **Filter** to narrow the lines, new ones too; **Copy** copies the lines shown. **Sync** writes a line when it starts, one for each institution, and one when it finishes. If the server goes away, the lines stay until it is back. The server keeps debug lines only when it runs with `--log-level DEBUG`. |
| Server configuration | The server's effective configuration, without its secrets, as `goldman config show` prints it. |

In the first three cards, the button at the end of a row (versions, web engine, paths, address, and certificate) copies the value alone, and a notice says it was copied.

### About

**About** at the bottom of the sidebar (or G then A, or the command palette) shows the version, the commit the app was built from (`unknown` for a build from a source archive), the author, the license, and a link to the project's page, which opens in your browser. **ESC** or a click outside closes it.

### Keyboard shortcuts

Every action is a command with a name, and most have keys. **Ctrl+K** opens the command palette: type part of a command's name, then **Enter** runs it; the palette shows each command's keys. The commands of the page you are on come first, under **On this page**; those that work anywhere follow, under **Everywhere**. **PageUp** and **PageDown** move through the list a screenful at a time. The bar at the bottom lists the palette's own keys (**ESC** closes it). **?** lists every shortcut in Settings.

| Keys | Command | Name |
|---|---|---|
| Ctrl+K | Open the command palette | `palette.open` |
| 1, or G then B | Go to Budgets | `view.budgets` |
| 2, or G then T | Go to Transactions | `view.transactions` |
| 3, or G then W | Go to Balances | `view.balances` |
| 4, or G then N | Go to Analytics | `view.analytics` |
| 5, or G then L | Go to Alerts | `view.alerts` |
| 6, or G then I | Go to Institutions | `view.institutions` |
| G then Y | Go to Categories | `view.categories` |
| G then R | Go to Rules | `view.rules` |
| Ctrl+, | Open settings | `view.settings` |
| ? | Show keyboard shortcuts | `view.keybindings` |
| G then S | Go to System | `view.system` |
| G then C | Connect to a server | `view.connect` |
| G then A | About goldman | `view.about` |
| Ctrl+PageDown | Go to the next page | `view.next` |
| Ctrl+PageUp | Go to the previous page | `view.previous` |
| Ctrl+R, F5 | Refresh | `app.refresh` |
| Ctrl+Shift+R | Sync with the institutions now | `server.sync` |
| Ctrl+Shift+L | Switch theme (day, dusk, night, auto, system) | `theme.cycle` |
| Ctrl+B | Collapse or expand the sidebar | `sidebar.toggle` |
| Ctrl+Q | Quit | `app.quit` |
| none | Re-categorize transactions… | `classify.reclassify` |
| none | Disconnect from the server… | `server.disconnect` |

These work only in their view:

| Keys | Command | Name |
|---|---|---|
| [, ] | Budgets: previous, next month | `budgets.period.previous`, `budgets.period.next` |
| . | Budgets: this month | `budgets.period.current` |
| E | Budgets: edit the budget | `budgets.edit-cap` |
| A | Budgets: add a budget | `budgets.add` |
| T | Budgets: show the category's transactions | `budgets.show-transactions` |
| / | Transactions: search | `transactions.search` |
| F | Transactions: open the filter panel | `transactions.filter.open` |
| C, T, A, D | Transactions: filter by budget category, transaction category, account, dates | `transactions.filter.category`, `.transaction-category`, `.account`, `.dates` |
| R | Transactions: only those without a category | `transactions.filter.review` |
| X | Transactions: clear the filters | `transactions.filter.clear` |
| E | Transactions: change the category | `transactions.categorize` |
| Shift+E | Transactions: change the category of the selected rows | `transactions.bulk-category` |
| Shift+C | Transactions: re-categorize the selected rows | `transactions.bulk-recategorize` |
| M | Transactions: make a rule from this | `transactions.make-rule` |
| L | Transactions: link to a charge | `transactions.link` |
| Shift+L | Transactions: link a refund to its purchase | `transactions.link-refund` |
| U | Transactions: unlink | `transactions.unlink` |
| V | Transactions: show what it is linked with | `transactions.show-linked` |
| O | Transactions: move, show, or hide columns | `transactions.columns` |
| [, ], ., K | Analytics: previous, next, this period; switch period | `analytics.period.previous`, `.next`, `.current`, `.kind` |
| V, Shift+V | Analytics: next, previous view | `analytics.tab.next`, `analytics.tab.previous` |
| T | Analytics: show the selected row's transactions | `analytics.show-transactions` |
| T | Balances: show the account's transactions | `balances.show-transactions` |
| R | Balances: choose the chart's range | `balances.range` |
| + or =, - | Balances: zoom the chart in, out | `balances.zoom-in`, `balances.zoom-out` |
| 0 | Balances: show the whole chart | `balances.zoom-reset` |
| A | Categories: add a category | `categories.add` |
| R, D | Categories: rename, edit the description | `categories.rename`, `categories.describe` |
| M | Categories: move to another budget category | `categories.assign` |
| Delete | Categories: archive or restore | `categories.archive` |
| V | Categories: show or hide archived | `categories.show-archived` |
| T | Categories: show the category's transactions | `categories.show-transactions` |
| / | Rules: search | `rules.search` |
| A, E | Rules: add a rule, edit | `rules.add`, `rules.edit` |
| D | Rules: disable or enable | `rules.toggle` |
| R | Rules: apply to existing transactions | `rules.apply` |
| Delete | Rules: delete | `rules.delete` |
| V, P | Rules: show or hide disabled ones, those from Plaid's categories | `rules.show-disabled`, `rules.show-seeds` |
| A | Institutions: link an account | `institutions.link` |
| F | Institutions: fix the login | `institutions.fix` |
| Delete | Institutions: remove | `institutions.remove` |
| Shift+S | Budgets, Transactions, Analytics, Balances, Alerts, Institutions: reverse the sort | `budgets.sort.reverse`, `transactions.sort.reverse`, `analytics.sort.reverse`, `balances.sort.reverse`, `alerts.sort.reverse`, `institutions.sort.reverse` |

The palette lists a view's commands while you're in it, and only those that apply to the selected row. Two views may give the same keys to different commands.

The other lists that open in the middle of the window (categories, accounts, charges, rules, columns) work like the palette: type to filter, **↑** and **↓**, **PageUp** and **PageDown**, **Home** and **End**, **Enter**, and **ESC** or a click outside to close. The bar at the bottom lists the keys.

"G then B" is a chord: press G, let go, then B within 1.5 seconds; the top bar shows `G …` while it waits. In a text field, keys type text; only shortcuts with Ctrl, Alt, or Meta, and the function keys, work there. Escape closes a dialog, or the notices at the corner of the window when no dialog is open.

### Change a shortcut

In **Settings**, under **Keyboard shortcuts**, choose **+** (in the **Actions** column) beside a command and press the keys: one stroke, or two in a row for a chord (Escape cancels). **×** removes a shortcut, **Default** (also in **Actions**, shown once a command is changed) puts back a command's own, and **Reset all** puts back every one. Two commands with the same keys, or where one's keys start the other's chord, are flagged in red and listed above the table.

Your changes are saved in `keybindings.toml`, beside `config.toml`, which you can also edit by hand; the app reads it when it starts. Each line names a command and gives a key, a list of keys, or `[]` for none:

```toml
"palette.open" = "Ctrl+P"
"view.budgets" = ["1", "G B"]
"app.quit" = []
```

Keys are written as modifiers (`Ctrl`, `Alt`, `Shift`, `Meta`) and a key, joined by `+`: a letter (`Ctrl+Shift+R`), a character (`?`, `Ctrl+,`), or a named key (`Enter`, `Escape`, `Space`, `ArrowUp`, `PageDown`, `F5`). Write the character Shift types rather than Shift and the key: `?`, not `Shift+/`. A chord is two strokes separated by a space. Escape, Tab, and Shift+Tab can't start a shortcut. A line the app can't use (an unknown command, a key it doesn't know) is ignored and named in Settings; the rest still applies. Saving from Settings rewrites the file, without your comments.

### Theme

The app has three themes: **day** (light), **dusk** (dimmed and warm), and **night** (dark). There are five choices:

- **Day**, **Dusk**, and **Night** fix the theme.
- **Auto** goes by the time of day: day from 07:00, dusk from 18:00, and night from 21:00 until 07:00 the next morning.
- **System** follows your desktop: night when it is dark, day when it is light. It changes when the desktop does.

Pick one with the five buttons at the bottom of the sidebar (hover over **Auto** or **System** to see the theme they give now, and for Auto until what time, on a 12-hour clock), under **Settings**, **Appearance**, or press Ctrl+Shift+L to cycle through them. The default is **System**. The choice is saved as `theme` in `[client]` of `config.toml`.

To change when Auto switches, set **Day from**, **Dusk from**, and **Night from** under **Settings**, **Appearance** (or **Reset to defaults**); they are shown while **Auto** is chosen. The times are local time and must come in that order within one day: a dusk that runs past midnight isn't possible. A change that breaks the order is refused under the fields and the saved times stay as they were. They are saved as `auto_day_from`, `auto_dusk_from`, and `auto_night_from` in `[client]`. Your system may show the time fields in 12-hour form; they are saved as 24-hour `HH:MM`.

Old files with `theme = "light"` or `"dark"` still work: they read as day and night, and are rewritten as such the next time you choose a theme.

## Linking accounts

goldman reads your accounts through [Plaid](https://plaid.com). Each bank or card login you link becomes an Item. Link from the desktop app's [Institutions view](#the-institutions-view), or from a small web page that `goldman link` serves on the machine you run it on, at `127.0.0.1`, so nothing is exposed to your network. The page talks to the server, which holds the Plaid secrets and stores the new Item.

### Before you start

You need a Plaid account and its keys from the [Plaid dashboard](https://dashboard.plaid.com/developers/keys): a client ID and a secret for the environment you want.

| Environment | What it links | Logins |
|---|---|---|
| `sandbox` (default) | Plaid's test institutions, with fake data | `user_good` / `pass_good`; one-time code `123456` |
| `production` | Your real accounts (needs production access approved by Plaid) | Your real bank logins |

The server needs both keys (see [Secrets](#secrets)). With them in [`pass`](https://www.passwordstore.org/) as `plaid/client_id`, `plaid/secret_sandbox`, and `plaid/secret`, the server's `config.toml` has:

```toml
[plaid]
environment = "sandbox"

[secrets]
plaid-client-id = "pass:plaid/client_id"
plaid-secret = "pass:plaid/secret_sandbox"
```

Sandbox and production use different secrets. To switch to production, set `environment = "production"` and `plaid-secret = "pass:plaid/secret"`, then restart the server.

Plaid can limit how many Items your account creates, and every Item is billed. Don't link the same bank twice: use [Fix a login](#fix-a-login) instead of relinking.

### Open the Link page

On a client with a browser, such as your laptop:

```sh
goldman link --open
```

`--open` opens the page in your browser. Without it, goldman prints the URL:

```text
goldman link (SANDBOX) on http://127.0.0.1:8765/?k=bX3kQ9vR2mT7wL1pZ8yN4a
From another machine: ssh -L 8765:127.0.0.1:8765 laptop, then open the URL above.
Press Ctrl-C to stop.
```

The `k=` part is a key that is new each time `goldman link` starts. The page refuses to load without it.

The page only listens on the machine running `goldman link`. If you run it on a machine without a browser (the server, over SSH), open an SSH tunnel from the machine with the browser in another terminal, then open the printed URL there:

```sh
ssh -L 8765:127.0.0.1:8765 myserver
```

Keep the same port on both sides of the tunnel: the page refuses requests whose address is not `127.0.0.1:<port>` or `localhost:<port>`. The port is `[link] port` in the config of the machine running `goldman link`.

The page shows the server's environment at the top (`SANDBOX` or `PRODUCTION`) and lists your linked Items with their accounts, link date, and whether each login is working. Press Ctrl-C in the terminal when you are done.

### Link an account

1. Click **Link an account**.
2. Pick your institution in the Plaid window and log in. In sandbox, pick First Platypus Bank and log in with `user_good` / `pass_good` (one-time code `123456`).
3. Choose the accounts to share.

The server saves the link to its [token entry](#where-tokens-are-stored) as soon as Plaid confirms it, then looks up the full account names. The new Item appears in the list.

If the institution is already linked with some of the same accounts, the page asks what to do:

| Choice | Effect |
|---|---|
| **Fix the existing link** (recommended) | Opens the existing Item's login instead. Nothing new is linked. |
| **Replace it** | Saves the new Item, then removes the old one at Plaid and from the token entry. The new Item takes over its accounts (see [Linking a bank again](#linking-a-bank-again)). |
| **Cancel** | Nothing is saved. |

If the server can't write the token entry right after linking (for example, its password store is locked), the page says so and names the Item: `The account was linked at Plaid (Item <item_id>) but the token store could not be written: ... Remove the Item at Plaid and link again.` The Item exists at Plaid and is billed, but goldman never shows or logs its access token, so remove it in the Plaid dashboard, unlock the store (`encamp secrets unlock` on the server), and link the account again.

### Fix a login

When a bank needs you to log in again (a changed password, expired consent, or new security questions), the Item's status on the page reads **Needs your login**. Click **Fix login** on that Item and log in again. The Item keeps its id and its history. Fix login also lets you add or remove accounts at that institution.

To try this in sandbox, force a sandbox Item into the "login needed" state first:

```sh
goldman link list                      # find the Item id
goldman link reset-login <ITEM_ID>
```

### Remove an account

Click **Remove** on the Item and confirm, or from the command line:

```sh
goldman link remove <ITEM_ID>
```

The server asks Plaid to delete the Item (its access token stops working and Plaid stops billing for it), then deletes it from the token entry. If Plaid has already deleted the Item, it just deletes the entry. This cannot be undone; to get the account back, link it again (see [Linking a bank again](#linking-a-bank-again)). The Item's transactions stay.

### Import Items from the Plaid Quickstart

If you linked accounts with the Plaid Quickstart app and its saved `tokens.json`, import those Items instead of relinking them. Run this where the file is; goldman reads it there and sends it to the server:

```sh
goldman link import ~/quickstart/tokens.json
```

```text
ITEM    ENVIRONMENT  INSTITUTION          LINKED
8RqXyz  sandbox      First Platypus Bank  2026-11-22
Import these 1 Item(s) into the pass entry goldman/token.json? [y/N]: y
Imported 1 Item(s).
```

goldman never prints the tokens. Items already in the token entry are skipped. For imported Items in the server's environment, the server then looks up their account names (this needs the Plaid keys; without them it says `Skipped looking up account details` and the import still succeeds).

### Banks that use OAuth

Some banks have you log in on their own site (OAuth). In a desktop browser, Plaid opens that login in a pop-up window and needs no redirect, so these banks link from the `goldman link` page like any other. The desktop app opens it in a window of its own. What goldman lacks is an OAuth redirect page, which Plaid needs when the bank's login can't open in a pop-up (a phone's browser, or a browser that blocks the pop-up). Allow pop-ups for `127.0.0.1` if the bank's login doesn't appear. `plaid.redirect_uri` in `config.toml` is ignored (goldman warns when it is set).

### Where tokens are stored

The server keeps the access token for every linked Item in one [`pass`](https://www.passwordstore.org/) entry, `goldman/token.json` (`token_entry` in the config), encrypted to your GnuPG key like your other `pass` entries. An access token is a permanent key to read that Item's accounts. The entry is a JSON document that also records each Item's environment, institution, accounts, link time, and which older accounts it takes over. goldman only uses the Items whose environment matches `plaid.environment`, so sandbox and production Items share the entry. Clients never see it.

- The server reads it with `gpg --decrypt`, the same way `pass show` does, so the store must be unlocked: run `encamp secrets unlock` on the server once per boot (see the [encamp secrets guide](https://github.com/1npo/encamp/blob/main/docs/guides/secrets.md)). If it is locked, commands that need it stop with ``Cannot read the pass entry goldman/token.json. If the password store is locked, run `encamp secrets unlock` and try again.``, and scheduled jobs try again later.
- Writes are encrypted to the store's `.gpg-id` recipients (or `PASSWORD_STORE_KEY`) and replace the entry atomically, under a lock in `$XDG_RUNTIME_DIR/goldman/`, so two goldman processes cannot overwrite each other.
- goldman honours `PASSWORD_STORE_DIR` and `PASSWORD_STORE_GPG_OPTS` like `pass` does.
- Don't print it on a shared screen. To look at it without the tokens, use `goldman link list`.

If the token for an Item is lost, the Item can't be used or removed through goldman: remove it in the Plaid dashboard and link the account again.

## Syncing transactions

`goldman sync` asks the server to download what changed since the last sync for every linked Item in its environment: new transactions, changed ones, and ones the bank removed. It also saves a reading of each account's balances (see [Balances](#balances)); if that call fails, the sync still stores the transactions and logs a warning. It keeps one position (a cursor) per Item and saves it in the same database transaction as the changes, so an interrupted sync loses nothing and running it again is always safe.

The server syncs on its own every four hours (see [Schedules](#schedules)), and at once when Plaid announces new transactions if [real-time updates](#real-time-updates) are set up. Run `goldman sync` when you want fresh data now. The server needs the Plaid secrets and its password store unlocked to read the access tokens.

### Run a sync

```sh
goldman sync
# First Platypus Bank: +48 ~0 -0
goldman sync
# First Platypus Bank: +0 ~0 -0
```

Each Item line: `+` new transactions, `~` changed ones, `-` removed ones. The first sync of an Item downloads all the history the bank provides (up to `plaid.days_requested` days; many banks give about 90 days at first). Use `--item ITEM_ID` (from `goldman link list`) to sync one Item.

### See your transactions

```sh
goldman transactions --limit 3
# DATE        ACCOUNT                AMOUNT  DESCRIPTION                CATEGORY  PENDING
# 2026-11-20  Plaid Credit Card    -$500.00  Tectra Inc
# 2026-11-19  Plaid Credit Card  -$2,078.50  AUTOMATIC PAYMENT - THANK
# 2026-11-19  Plaid Credit Card    -$500.00  Madison Bicycle Center
```

Amounts are as your bank statement shows them: purchases negative, deposits and refunds positive. `DATE` is the day the purchase was made when the bank reports it, else the day it posted; it is also the day that decides which budget period a transaction counts in. `--since YYYY-MM-DD` and `--account NAME` narrow the list. Removed transactions are not shown. For anything more, query the database (see [Querying your data](#querying-your-data)).

### How often new transactions arrive

Plaid checks each bank for new transactions about 1 to 4 times a day, so a purchase usually appears within a few hours, not instantly. Running `goldman sync` more often than that only finds nothing new.

`goldman sync --refresh` first asks Plaid to check the bank right away (`/transactions/refresh`). That is a separately billed Plaid add-on, so it is refused unless you set `refresh_enabled = true` under `[plaid]` in the server's `config.toml`. The new data arrives a little later; run `goldman sync` again after a minute or two.

With `refresh_enabled = true`, the server's `refresh` job runs at 06:45: it asks Plaid to refresh every Item, waits two minutes, and syncs, so the 07:00 report includes whatever Plaid found. It costs one refresh per Item per day. With `refresh_enabled = false` (the default) the job does nothing. Set `refresh = "off"` in [`[schedule]`](#schedule-keys) to turn it off either way.

### Subscriptions and repeating charges

Plaid looks for charges that repeat (subscriptions, rent, insurance) and deposits that repeat (pay). `goldman recurring` asks it and lists them, largest monthly cost first:

```sh
goldman recurring
# NAME      ACCOUNT   EVERY    AMOUNT  PER MONTH        LAST        NEXT
# Allstate  Checking  yearly  -$1,200.00   -$100.00  2026-06-01  2027-06-01
# Netflix   Checking  monthly    -$15.49    -$15.49  2026-11-05  2026-12-05
#
# 2 charges, about $115.49 a month
```

`PER MONTH` is the average spread over a month: a yearly charge counts a twelfth, a weekly one 52/12. A stream with an unknown frequency has no monthly amount and is left out of the total. `--inflows` lists repeating deposits instead, `--all` also shows streams Plaid thinks have stopped, and `--json` prints machine-readable output. Plaid needs about 180 days of history to find a pattern, so a newly linked account shows little at first. goldman asks Plaid each time and stores nothing.

### Pending and posted transactions

A card purchase usually shows up first as pending, then posts a day or two later, sometimes with a different amount (a tip, a hotel deposit released). Plaid reports the posted transaction as a new one that points to the pending one. goldman keeps them linked: the posted transaction replaces the pending one (which is removed, so the purchase counts once), and any category the pending one had carries over.

### When an Item needs attention

```text
First Platypus Bank: needs a new login; run goldman link and choose Fix login
```

The bank wants you to log in again (a changed password, expired consent). goldman records this and syncs the other Items. Run `goldman link`, choose Fix login for that Item (see [Fix a login](#fix-a-login)), then run `goldman sync` again. With [real-time updates](#real-time-updates) set up, you also get an email when this happens, and when Plaid warns that a connection will expire soon (see [What the server does with each webhook](#what-the-server-does-with-each-webhook)).

Any other failure prints `<institution>: failed: <reason>` and the rest still sync. `goldman sync` exits 1 if any Item failed.

### Linking a bank again

When you link a bank you removed, or choose **Replace** (see [Link an account](#link-an-account)), the new Item downloads history that goldman already has. So that nothing counts twice, a new account **takes over** an old one with the same institution, type, subtype, mask, and name. On the new Item's syncs:

- The old account is retired, and its transactions dated on or after the new account's earliest one are hidden. Older history stays.
- What you set on a hidden transaction moves to its new copy:
  - a category you chose by hand, also one a posted transaction inherited from its pending one;
  - a charge link or refund link you made;
  - a pair you unlinked.
- The copy is the new transaction with the same date, amount, and description, when exactly one hidden and one new transaction on the account share them. What you already set on the copy wins.
- Other links on hidden transactions are deleted. Automatic links are found again.

Where several transactions share a date, amount, and description, or the bank now reports one differently, nothing moves: categorize or link the new ones again.

With **Replace**, the old Item and all its accounts are retired, matched or not.

When goldman has accounts of removed or replaced links at that institution, a new account that matches none of them, or more than one, is left alone, and the link says so:

```text
Not matched to a removed account, so nothing was hidden: Plaid Checking ··0000
```

If it is in fact an account you had before (renamed by the bank, or one of two that look alike), the history both downloaded counts twice.

Accounts you add to an Item with [Fix login](#fix-a-login) take nothing over.

An Item linked with **Replace** before goldman 0.39.0 still hides all of the old Item's transactions from the new Item's earliest date on, and moves nothing.

### Balances

Every sync saves each account's balances, read from Plaid's `/accounts/get`. Those are the figures the bank last gave Plaid, usually refreshed a few times a day, not live; goldman never asks Plaid for real-time balances, which Plaid bills per request. History starts with the first sync, since Plaid gives only the current balance. Query the newest reading with the `v_account_balances` view, and the history with the `balance_snapshots` table (see [Views](#views)). Each sync adds one row per account to the history.

### Sandbox and production data

Sandbox and production data never share a database. goldman keeps two files side by side on the server, and the server uses the one for its `plaid.environment` (or `PLAID_ENV` in the server's environment):

| Environment | Database |
|---|---|
| `production` | `~/.local/share/goldman/goldman.db` |
| `sandbox` | `~/.local/share/goldman/goldman-sandbox.db` |

`goldman db migrate` creates both, so you can switch environments at any time by changing the server's configuration and restarting it. Categories, budgets, and transactions are separate in each. See [The database](#the-database).

## Importing Amazon orders

Your bank only shows "AMZN Mktp US" for an Amazon charge. Amazon's own order history says what you bought. goldman imports that history, one transaction per order line, so each line gets its own category and a single card charge can spread across several budget categories.

### Request the export

1. Sign in at amazon.com and find Amazon's page for requesting a copy of your data. Its name and location change from time to time; searching Amazon's help for "request my data" finds it.
2. Ask for "Your Orders" and submit. Amazon emails a link when the export is ready.
3. Download the zip (named `Your Orders.zip` in the export goldman was written against). It is large because it holds delivery photos; goldman reads the two spreadsheets it needs from inside the zip and never unpacks it.

Do not unzip it first; goldman wants the zip.

### Import it

Run this on any client; goldman uploads the zip to the server, which imports it:

```sh
goldman import amazon "Your Orders.zip"
# Read 12 rows (importing orders from 2026-01-01 on)
# Order lines: 7 added, 0 updated, 0 unchanged
# Refunds: 1 added, 0 updated, 0 unchanged
# Skipped 4: 3 before the start date, 1 cancelled order
# 8 transactions waiting for classification
# Reconciled: 5 purchases linked ($84.17), 0 ambiguous, 1 order shipment without a charge, 0 Amazon-looking charges without an order
```

Importing is safe to repeat on every new export. Lines already imported and unchanged are left alone, and an order that has shipped since the last import is updated. Nothing is ever removed, so a smaller export doesn't undo earlier ones.

By default goldman imports orders from the day of the oldest transaction it has from anywhere else, so years of older Amazon history don't flood the review queue. `--since YYYY-MM-DD` picks a day; `--all` imports everything; `--dry-run` shows the counts and writes nothing. See [`goldman import amazon`](#goldman-import-amazon).

New lines are categorized like any other transaction: rules first, then the decision model, then `goldman review`. On imported order lines, a `merchant` condition reads the product name, because every line has the merchant `Amazon`. So a rule on the merchant `Amazon` does not match them; write rules on the product name instead.

### What an imported order looks like

- Each line is a transaction in an account named `Amazon orders` (it shows in `goldman accounts` and has no balance, so it never appears in balances or net worth).
- The amount is the line's total including tax. The date is the ship date; until the order ships the line is pending and dated by the order date.
- A refund is a deposit named `Refund: <product>`. It gets the category of its order's lines when they all share one (shown as `inherited`); otherwise it is classified like any other transaction.
- Digital purchases (Kindle books, Prime Video, the annual Prime fee) come from the export's `Digital Content Orders.csv` and are imported the same way, dated by the order date. Amazon doesn't say which card paid for them, so goldman links one only when exactly one charge of that amount fits. Free digital items are skipped.
- Non-dollar orders keep their own currency and are not converted.

An order line and the card charge that paid for it are the same purchase, so goldman links them and counts it once. See [How Amazon and PayPal purchases are reconciled](#how-amazon-and-paypal-purchases-are-reconciled).

## How Amazon and PayPal purchases are reconciled

A $25 order is an order line in the Amazon export and a $25 charge on your card. Counting both would double your spending, so goldman links the two: the order line carries the description and the category, and the card charge is left out of budgets, reports, spending totals, and the review queue. Nothing is deleted; unlinking brings the charge back.

goldman links automatically after `goldman import amazon` and after every sync, scheduled or webhook-driven. You can also run it any time with [`goldman reconcile`](#goldman-reconcile).

**The rule is exact totals only.** Lines of one order that shipped on the same day are added up, and that total must equal a card charge to the cent, on the card the order was paid with (the last four digits in Amazon's export), dated from five days before to three days after the ship date. An order whose shipments were charged as one lump is matched as a lump. A refund links to the credit of the same amount on your card.

If more than one charge fits, goldman prefers the nearest date, then a charge whose merchant looks like Amazon. If it still can't tell, it links nothing and lists the case as *ambiguous*. It never guesses.

What "unmatched" means, as `goldman reconcile --verbose` shows:

- **no charge**: an order shipment with no card charge of that exact total. Gift-card or split payments, a card goldman doesn't know, or a charge that hasn't posted yet. The order line still counts, once.
- **no order**: a charge that looks like Amazon but no order line explains it (a Prime fee that isn't in the digital export, an order newer than your last export). It still counts, once.
- **ambiguous**: several charges fit. Both sides still count until you decide.

To decide by hand, `goldman reconcile link LINE-ID CHARGE-ID` links an order line to a charge, and `goldman reconcile unlink LINE-ID` undoes a link. `goldman reconcile --verbose` prints the ids of the charges it listed; order line ids look like `amazon:<order id>:<asin>:1`. A link you make by hand is never removed by the automatic run; if its totals stop adding up, `--verbose` flags it.

`unlink` on an automatic link sticks: goldman remembers the pair and never links it again, though the claim is still listed as unmatched. Linking the pair by hand forgets that, and a link you make by hand is never undone by the automatic run.

### PayPal

PayPal is linked to your bank through Plaid like any other account, so goldman sees each PayPal payment twice: once on the PayPal account (`Payment to ETSY INC`) and once on the card or bank account that funded it (`ETSY INC`, or `PAYPAL *ETSY`). The same rule applies, with PayPal's side as the *purchase* and the funding charge as the *charge*: the PayPal payment links to the card or bank charge of exactly the same amount, dated from two days before to five days after the PayPal date. PayPal does not say which card paid, so any card or bank account can match; when several charges fit, the nearest date wins, then a charge that says PayPal, and a tie that remains is reported as ambiguous. A PayPal refund (money in) links to the matching credit the same way.

What is **not** de-duplicated, and why:

- **A PayPal payment with no funding charge** (on real data, more than half of them, mostly food delivery and rides) is the only record of that spend, so it keeps counting. `goldman reconcile` reports these as a count and a dollar total, not row by row.
- **A card or bank charge that mentions PayPal but has no PayPal payment** (a purchase paid straight from a card through PayPal's checkout, say) is also the only record, and keeps counting. `--verbose` lists them as `no PayPal`.
- **A transfer that tops up your PayPal balance** moves your own money between accounts. Plaid labels these as transfers, which a `transfers` transaction category under the `transfers` budget category (see `goldman rules init`) leaves out of spending.

PayPal purchases stay at the level of a vendor (`Etsy`, `Valve`): goldman has no list of what you bought, because PayPal doesn't give it to goldman. The PayPal REST API would add that for some payments, but goldman deliberately does not use it, so there is nothing to set up and no PayPal credentials to keep.

## Budgets

### Concepts

- **Budget category:** a bucket such as groceries that budgets, alerts, and reports add up. Names are unique ignoring case. Transactions reach it through their [transaction category](#two-levels-transaction-categories-and-budget-categories). Categories that aren't spending (income, transfers, credit-card-payments) are marked *no spend* and left out of totals.
- **Budget:** a cap for one budget category over a period: `week`, `month`, `quarter`, or `year`. A category has one budget at a time.
- **Version:** changing a budget never edits the old one. It adds a version with an *effective date*, and `goldman budget history` lists them all.
- **Effective date:** a version applies to a whole period, chosen by the period's first day. A version effective on 15 November applies from December, because November began before it. By default a new version starts with the next period; `--now` starts it with the current one; `--effective YYYY-MM-DD` picks a date. If two versions share a date, the one added last wins.
- **Thresholds:** the shares of a cap (`0.5,0.8,1`) at which alerts are sent. Without `--thresholds` a budget uses `alerts.thresholds` from the config. See [Alerts](#alerts).
- **Week start:** weeks begin on the server config's `week_start` (Monday by default).

### Set up categories

These are budget categories. Create the default set, once:

```sh
goldman budget init
# Created 14 categories
```

It makes groceries, dining, transport, shopping, utilities, housing, health, entertainment, travel, subscriptions, income, transfers, credit-card-payments, and uncategorized. Income, transfers, and credit-card-payments don't count toward spending. It makes no transaction categories: add your own under these with `goldman txn-category add`. `--with-txn-categories` also gives each budget category a transaction category of the same name. Running it again adds only what's missing.

Add your own, rename, or list them:

```sh
goldman budget category add Pets
# Added category Pets
goldman budget category rename Pets Animals
# Renamed Pets to Animals
goldman budget category list
# CATEGORY              COUNTS TOWARD SPEND
# Animals               yes
# credit-card-payments  no
# ...
```

### Set and change a budget

```sh
goldman budget set groceries 600 --period month --now
# groceries: $600.00 per month, from 2026-11-01
goldman budget set groceries 650 --period month --effective 2026-12-01
# groceries: $650.00 per month, from 2026-12-01
goldman budget history groceries
# EFFECTIVE    BUDGET  PERIOD
# 2026-11-01  $600.00  month
# 2026-12-01  $650.00  month
goldman budget list
# CATEGORY    BUDGET  PERIOD  EFFECTIVE
# groceries  $600.00  month   2026-11-01
```

`list` shows the version in effect today, so the $650 version appears from 1 December. Amounts take dollars with at most two decimals (`600`, `49.99`, `$1,200`).

### See where you stand

```sh
goldman budget status
# CATEGORY    BUDGET  SPENT  REMAINING  USED
# groceries  $600.00  $0.00    $600.00    0%
```

`--period week|month|quarter|year` shows budgets of that kind (default `month`); `--date YYYY-MM-DD` shows the period holding that day. Only budgets whose period matches are listed. Spending counts only transactions sorted into the category.

The tables are plain aligned text. `list`, `history`, and `status` take `--json` for scripts, with amounts as integer cents.

### Refunds

A refund linked to its purchase takes back what the purchase added to its budget. Say `shopping` is at $100 and you spend $15 at Amazon: it goes to $115. Return the item, and once the refund is linked `shopping` is at $100 again. The refund counts in the purchase's month, even if the money came back later, and no longer counts as income, whatever its own category is.

goldman links a refund by itself, after each sync and import, when there is no doubt: an Amazon refund to the line of its order, or a refund to the only purchase from the same merchant for the same amount in the 90 days before it. Link the others in the desktop app (`Shift+L` in [Transactions](#the-transactions-view)), and undo a link with `U`; a link undone is not made again. Both must have posted. A refund that isn't linked counts under its own category.

### End a budget or archive a category

```sh
goldman budget end groceries
# groceries: budget ends 2026-12-01
goldman budget category archive Pets
# Archived Pets
```

`end` stops the budget from the start of the next period (or `--effective DATE`). Archiving hides a category from `goldman budget category list` and from status; it is refused while the category has a budget, unless you pass `--force`, which ends the budget first. It is also refused while transaction categories still belong to it: move them with `goldman txn-category assign` or archive them first.

`goldman budget category restore Pets` brings an archived category back, without the budget it had. Restore its transaction categories after it, with `goldman txn-category restore NAME`.

## Categorizing transactions

Every new transaction gets a transaction category, and through it a budget category, so budgets and reports have something to add up. Every sync does this right after it downloads, and `goldman sync` prints one more line:

```sh
goldman sync
# First Platypus Bank: +48 ~0 -0
# Categorized 48: 40 rule, 5 decision model, 3 need a category
```

You need budget categories (`goldman budget init`) and transaction categories under them (`goldman txn-category add`) first. For rules from Plaid's own categories, `goldman rules init` needs transaction categories named like the default budget categories, which `goldman budget init --with-txn-categories` makes.

### Two levels: transaction categories and budget categories

Goldman sorts each transaction into a **transaction category**, and each transaction category belongs to one **budget category**. Budgets, alerts, and reports count the budget category; the decision model, rules, the review queue, and `goldman categorize` deal in transaction categories. That lets you tell the decision model apart things a budget doesn't need to separate. To split `utilities` by kind of bill:

```sh
goldman txn-category add utility-electric utilities --description 'Electric company bills'
goldman txn-category add utility-gas utilities
goldman txn-category add utility-phone utilities
goldman txn-category list
# TRANSACTION CATEGORY  BUDGET CATEGORY  DESCRIPTION
# utility-electric      utilities        Electric company bills
# utility-gas           utilities
# utility-phone         utilities
# ...
```

The `utilities` budget now adds up all three. A database from an earlier release was upgraded by giving every category it had a transaction category of the same name, so spend and budgets came out as before. Archive any of those you don't want the decision model to pick with `goldman txn-category archive` (it is refused while a rule sends transactions there).

The description is a hint for the decision model: it sees the transaction category names and their descriptions, and picks one. The model is the main way transactions are sorted; rules are for tweaks and edge cases.

Moving a transaction category to another budget category (`goldman txn-category assign utility-phone subscriptions`) moves all of its transactions, past ones too, because a transaction's budget category is looked up when spend is counted. Reports and `v_spend_by_category_month` use the budget category; `v_spend_by_transaction_category_month` has the finer split.

### How a category is chosen

For each transaction, in order:

1. **Your choice.** A transaction category you set by hand is never changed.
2. **A rule.** The first enabled rule that matches wins. Rules are tried by priority, lowest number first.
3. **The decision model.** If no rule matches and the server has the `typesafe-api-key` secret, the decision model (by default Jev, TypeSafe's classifier) is offered every transaction category and picks the most probable one, which goldman keeps. Its confidence is saved alongside (`classification_confidence` in `v_transactions`).
4. **The review queue.** If the call to the model fails, the transaction waits for you with no category.

Without `typesafe-api-key`, only rules run. Transactions no rule matches stay uncategorized, show up in the review queue, and are counted as left for lack of a classifier when something else was classified in the same run.

A posted transaction keeps the transaction category of the pending one it replaces, so you categorize a purchase once.

### Rules

A rule says: when these conditions hold, use this transaction category. Rules are for tweaks and edge cases; the decision model does the bulk of the sorting, and a transaction category with a clear description (`goldman txn-category describe`) is usually all it needs. Make a rule for what a description can't tell the model. A transfer to your savings account, for example, shows up only as a description that names the account:

```sh
goldman rules add name "to Savings account XXXXXX4751" contribution-savings --kind contains
# Added rule 4: name contains 'to Savings account XXXXXX4751' -> contribution-savings
goldman rules apply 4
# Rule 4 moved 5 transactions to contribution-savings:
#   2026-12-17  Internet transfer to Savings account XXXXXX4751  (was transfers)
#   2026-12-03  Internet transfer to Savings account XXXXXX4751  (none before)
#   ...
```

The other half of the transfer, on the savings account, reads `Internet transfer from Spending account ...`, so the rule doesn't touch it. The desktop app does the same from the [Rules](#the-rules-view) page, or from a transaction (check it, then **Create rule…**, or press `M`).

```sh
goldman rules init
# Created 14 rules from Plaid categories
goldman rules add merchant "Blue Bottle" dining --kind contains
# Added rule 15: merchant contains 'Blue Bottle' -> dining
goldman rules test "Blue Bottle Coffee"
# Rule 15 matches: merchant contains 'Blue Bottle' -> dining
goldman rules list
# ID  PRIORITY  WHEN                                              CATEGORY  ON
# 15       100  merchant contains 'Blue Bottle'                   dining    yes
# ...
```

A rule can have several conditions, each written `"FIELD KIND VALUE"`. `--and` adds one that must hold too, and `--or` starts another set; the rule matches when every condition of any one set holds. In other words, "and" binds before "or": `A or B and C` is `A or (B and C)`.

```sh
goldman rules add name "CREDIT CRD" credit-card-payments --kind contains --and "amount between 50.." --or "name exact CARD AUTOPAY"
# Added rule 16: name contains 'CREDIT CRD' and amount between $50.00.. or name exact 'CARD AUTOPAY' -> credit-card-payments
```

- **Fields:** `merchant` (Plaid's merchant name, or the transaction name when there is none), `name` (the name as the bank shows it), `plaid_pfc` (Plaid's own category, primary or detailed, such as `FOOD_AND_DRINK`), `account` (the account's name), and `amount` (what the transaction spends: a purchase is positive, a refund or income negative).
- **Kinds, for text:** `contains`, `not-contains`, `exact`, `not-exact`, and `regex`, all ignoring case. A regex matches anywhere in the text; goldman rejects one that doesn't compile. The two `not-` kinds are the exact opposite of their pair, so `plaid_pfc not-exact TRAVEL` also matches a transaction that has no Plaid category.
- **Kind, for `amount`:** `between MIN..MAX`, both inclusive. Leave either out for any: `50..`, `..20`. `--min` and `--max` are a shorter way to add such a range to the first condition.
- **Priority:** lower is tried first. Rules you add and rules made from corrections get 100. `rules init` makes one rule per Plaid category with priority 900 (detailed, such as groceries) or 1000 (primary, such as food and drink), so yours win and groceries beat dining.
- `goldman rules disable ID` stops using a rule, and `goldman rules delete ID` removes it; classifications it already made stay either way.
- `goldman rules edit ID` changes only what you give it. `--when`, with any `--and` and `--or` after it, replaces all the conditions. `--field`, `--pattern`, `--kind`, `--min` and `--max` change part of a rule that has one text condition, with or without an amount range; goldman refuses them on any other rule.
- `goldman rules test TEXT` shows which rule would decide a transaction with that merchant and description. When that depends on something else, it says which options to add and lists what could happen (see [`goldman rules`](#goldman-rules)).
- `goldman rules apply ID` runs one rule over the transactions it matches now. Your own choices stay, and so do transactions a rule tried earlier decides. `goldman reclassify` runs every rule and the decision model again instead. When `apply` changes a category, the server sends any alert that became due.

`rules init` only creates rules for transaction categories that exist (the Plaid categories map to the default ones), skips any that already exist, and prints the names of the categories it skipped. A Plaid category rule that you gave other conditions (an amount range aside) no longer counts as existing, so `rules init` makes the plain one again. Plaid categories with no obvious home (bank fees, general services, personal care, loan payments other than credit cards) have no rule; the decision model or you decide.

### Review what is left

```sh
goldman review --list
# DATE        ACCOUNT          AMOUNT  DESCRIPTION    ID
# 2026-11-12  Plaid Checking  -$23.10  Acme Hardware  txn-2
```

On a terminal, `goldman review` walks the queue, oldest first. It lists your transaction categories by number, shows each transaction, and asks:

| Answer | Does |
|---|---|
| A number | Use that category, then offer to make a rule. |
| `s` | Skip it for now. |
| `q` | Stop. |

After you pick a number, goldman offers `Create a rule? merchant = "Trader Joe's" -> groceries [y/N/e(dit)]`. `y` saves the rule and applies it to the rest of the queue; `e` lets you change the pattern and match kind first. If the server refuses the rule, goldman says `Rule not added: ...` and keeps the category you picked. When input isn't a terminal, `review` prints the list instead; `--interactive` walks the queue anyway (for scripts), and `--list` always prints it.

### Correct a category

```sh
goldman categorize txn-2 shopping --rule
# txn-2 -> shopping
# Added rule 17: merchant 'Acme Hardware' -> shopping
```

The transaction id is in `goldman review --list` and the `v_transactions` view. A corrected transaction category is never replaced by rules or the decision model. `--rule` also adds a rule for that merchant.

### Run the pipeline again

After you add rules, apply them to what is already stored:

```sh
goldman reclassify
# Categorized 3: 3 rule, 0 decision model, 0 need a category
```

`reclassify` redoes transactions classified by a rule or the decision model, and those waiting in the queue. It leaves alone manual choices, and categories inherited from a pending transaction or from a refund's purchase. If the model fails on a transaction that has a category, the category stays. These flags narrow what it does:

| Flag | What it does |
|---|---|
| `--since YYYY-MM-DD`, `--until YYYY-MM-DD` | Only transactions from and up to these days, both included; either can be left out. A transaction's day is its authorized date, else its posted date. An end before the start is refused. |
| `--method both\|model\|rules` | `both` (the default) tries your rules and asks the decision model about the rest. `model` asks the decision model about every one and tries no rule. `rules` tries your rules only and leaves alone what none matches. |
| `--source rule\|model` | Only the categories one of them chose (`jev` also means `model`). |

To see what it would do first, add `--dry-run`. The decision model isn't asked, so it can't say where it would put a transaction. A second line counts what stays because you chose its category or it was inherited, when there is any:

```sh
goldman reclassify --dry-run
# Would examine 46: 0 moved by a rule, 10 unchanged by a rule, 36 to ask the decision model, 0 left alone
# Would not change: 14 chosen by hand, 2 inherited
```

In the desktop app, **Re-categorize…** on the Categories page, in the Transactions page's **Actions** menu, or in the command palette does the same, with these choices:

| Field | Choices |
|---|---|
| **How to re-categorize** | **Decision model and rules** (the default), **Decision model only**, **Rules only** |
| **Which categories to redo** | Everything chosen by a rule or the decision model, only what rules chose, or only what the decision model chose |
| **Transactions to include** | **All time**, **The last 30 days**, **The last 90 days**, or **Custom**: a **Start date** and an **End date**, both included, where one left empty (**Any**) leaves that side open. Not asked for checked rows. |

Before you run it, **What will change** counts the transactions included, those a rule would move, and those the decision model would be asked about. **What will not change** counts those a rule would leave as they are, those left alone for lack of a matching rule or a decision model, and those you chose by hand or that were inherited. A count of zero is left out, except the transactions included. **Re-categorize** stays off until those counts are in, and while a date is half typed or the end date is before the start date.

While it runs, the dialog shows a progress bar with the count, the time elapsed and roughly what is left, how many a rule or the decision model decided and how many the model failed on, how many the model is being asked about and which has waited longest, and its last error. The model is asked about up to 64 transactions at once, at most 4,000 a minute. If the model's service says to slow down, goldman pauses and says so in the dialog; with Jev, your organization's limits are in the [TypeSafe console](https://console.typesafe.ai/rate-limits).

When it finishes, the dialog stays open with the final counts. After you close it, in the window that started the run, the first 20 transactions that moved are listed with the old and new category. Closing the dialog doesn't stop the run; opening **Re-categorize…** again while it runs shows its progress, then its final counts. Only one runs at a time.

### What is sent to the decision model

Only for transactions no rule matched, and only when the server has `typesafe-api-key`. The server sends the transaction category names (and descriptions, when one has one) and, for the transaction: merchant name, name as the bank shows it, whether it is spending or income, the amount in whole dollars, Plaid's category, and the account type (such as `depository / checking`). It sends no ids, dates, account names, or account numbers.

## Reports

A report is an email summarizing the period that just ended: yesterday, last week, last month, last quarter, or last year. The server sends each report once, however often it is asked to.

### What a report contains

| Section | What it shows |
|---|---|
| Totals | Money in, spent, and the change in spending from the period before. |
| Spending by category | Each category's spend, and for categories with a monthly budget the cap, what is left, and the share used. |
| Top merchants | The five merchants you spent most at. |
| Largest transactions | The five biggest purchases. |
| Review queue | How many transactions still wait for a category (`goldman review`). |
| Needs attention | Linked Items that need a new login. |

Transfers, card payments, and other categories that don't count toward spend are left out of every total. Money in counts deposits and refunds, plus anything categorized as income.

Budgets are monthly. A monthly report shows that month's budgets. A quarterly or annual report adds up the monthly caps and spend over its months. A daily or weekly report shows the budget status for the month so far and says so. Categories with a budget show even when nothing was spent.

Each report arrives as HTML with a plain-text alternative. This is the text part of a monthly report:

```text
Monthly report
2026-10: 2026-10-01 to 2026-10-31

Money in:    $5,000.00
Spent:       $1,200.00
Vs previous: +$200.00

Spending by category
groceries                    $600.00  of $800.00 (75%), $200.00 left
Dining & drinks              $250.00

Top merchants
Trader Joe's                 $400.00  (8)
```

### Preview a report

`--dry-run` builds the report and writes the HTML without sending anything or touching the record of what was sent:

```sh
goldman report monthly --dry-run --out /tmp/m.html
xdg-open /tmp/m.html
```

The file is written on the client, readable only by you. Without `--out` the HTML goes to standard output. `--period-of DATE` picks the period that contains a date, so `goldman report monthly --dry-run --period-of 2026-10-15` previews October.

### Send a report

The server sends reports on its own (see [Schedules](#schedules)). To send one by hand:

```sh
goldman report daily
# Sent daily report for 2026-11-21
goldman report daily
# Daily report for 2026-11-21 already sent; skipping
```

The server records each report it sends, keyed by kind and period, so a second run, scheduled or by hand, sends nothing new. If sending fails (Bridge is down), nothing is recorded as sent, the command exits 1, and the next run tries again. A run that crashed between sending and recording is retried after 30 minutes, so in that rare case you may get the same report twice. `--force` sends again even if the report was sent (it asks first on a terminal).

### Email setup

Reports go out from the server through Proton Bridge's SMTP server. Fill in the `[email]` section of the server's config.toml (see [Config keys](#config-keys)) and give the server the Bridge password as the `smtp-password` secret (see [Secrets](#secrets)). That is Bridge's own password, not your Proton password; Bridge shows it under your account's settings.

Bridge serves STARTTLS with a self-signed certificate. In the Bridge app, open Settings, then Advanced, then Export TLS certificates, copy `cert.pem` to the server, and set `email.ca_file` to it. Restart the server, then check the setup:

```sh
goldman email test
# Sent a test email to you@proton.me
```

## Alerts

An alert is a short email sent as soon as goldman sees a transaction that pushes a budget past a threshold, or a single large charge. Each alert is sent once, however often goldman checks. Alerts use the same [email setup](#email-setup) as reports.

### Budget alerts

A budget alert fires when a category's spend in the current period reaches a threshold of its cap. Thresholds come from `alerts.thresholds` in the config (`[0.5, 0.8, 1.0]` by default), or from the budget's own `--thresholds` ([Set and change a budget](#set-and-change-a-budget)). Reaching 80% of $600 means $480.00 or more.

```text
Subject: groceries at 82% of $600 (2026-11)

groceries has used 82% of its monthly budget of $600.00 for 2026-11.

Spent:          $492.00
Budget:         $600.00 monthly (2026-11)
Remaining:      $108.00
Thresholds:     50%, 80% reached
Latest charge:  2026-11-20  Trader Joe's  $84.10 (pending)

Pending charges are included and can still change.
```

- **Pending charges count.** You hear about a purchase when the bank first reports it, not days later when it posts. When it posts at a different amount, goldman alerts only if the new amount reaches a threshold not yet alerted.
- **Contributions never alert.** Their budget is a target ([Budgets](#the-budgets-view)).
- **One email per jump.** If one purchase takes a budget from 40% to 85%, you get one alert naming 80%, and goldman also records 50% as sent.
- **Once per threshold per period.** A refund that drops spend below a threshold and a later purchase that crosses it again send nothing new. The next period starts fresh.
- **Refunds never alert.** They only lower spend.
- **Only categorized spend counts**, as in `goldman budget status`. A transaction still in the review queue counts once you give it a category, and the alert goes out then.
- **The budget in effect at the period's start applies**, as for `budget status`. A cap changed with `--now` replaces it for the current period; thresholds already alerted this period stay sent.

### Large-charge alerts

A large-charge alert fires for any single charge over `alerts.single_charge_over` (`"250.00"` by default; a charge of exactly the limit doesn't alert):

```text
Subject: Large charge: $312.40 at Best Buy

A charge of $312.40 at Best Buy is over your $250.00 single-charge limit.
```

The body also shows the date, account, and category. Charges in categories that don't count toward spend (transfers, credit-card-payments, income) never alert. A charge with no category yet does, since an unusual charge is exactly what you want to hear about early. A pending charge alerts once; its posted version doesn't alert again, whatever its amount.

To use a different limit for one category, add it to `[alerts.category_limits]`. The name is the category's name, ignoring case; the amount replaces `single_charge_over` for charges in that category, higher or lower:

```toml
[alerts.category_limits]
groceries = "400.00"
dining = "60.00"
```

Charges with no category yet, and categories not listed, use `single_charge_over`. Changing a limit never re-alerts a charge that was already announced, and reclassifying a charge doesn't either.

### When alerts are checked

The server checks alerts after every sync (scheduled, webhook-driven, or `goldman sync`), after every change of category (`goldman categorize`, `goldman review`, `goldman reclassify`, `goldman rules apply`, `goldman txn-category assign`; a new category can push a budget over), and whenever you run `goldman alerts check`.

- **Recent data only.** A charge alerts only if it is dated within the last 7 days, and a budget only for periods that overlap the last 7 days: the current month, and also last month during the first week of a month. Linking a new account, which downloads up to two years of history, therefore doesn't flood your inbox.
- **Latency.** An alert can only go out after Plaid has seen the transaction and goldman has synced it. With only the scheduled sync every four hours, that can be hours after Plaid saw it; with [real-time updates](#real-time-updates) it is under a minute (see [Latency](#latency)). Plaid itself polls most banks a few times a day, so even immediate syncing doesn't make alerts instant.
- **If email fails**, the command prints `error: N alerts not sent: ...` and exits 1; the alerts are sent on the next check. If email isn't configured, it prints a warning and the alerts wait; `goldman sync` still exits 0 then, so a missing email setup doesn't fail every sync.

### Check and list alerts

With the sandbox data and a $50 dining budget:

```sh
goldman budget set dining 50 --period month --now
goldman alerts check --dry-run
# Would send 5 alerts:
#   dining at 1033% of $50 (2026-11)
#   Large charge: $500.00 at KFC
#   ...
goldman alerts check
# Sent 5 alerts:
#   dining at 1033% of $50 (2026-11)
#   Large charge: $500.00 at KFC
#   ...
goldman alerts check
# No new alerts
goldman alerts list
# WHEN              STATUS  KIND              CATEGORY  THRESHOLD  PERIOD      TRANSACTION
# 2026-11-22 16:13  sent    budget_threshold  dining    100%       2026-11-01
# 2026-11-22 16:13  sent    budget_threshold  dining    50%        2026-11-01
# 2026-11-22 16:13  sent    budget_threshold  dining    80%        2026-11-01
# 2026-11-22 16:13  sent    single_charge                                      KFC $500.00
# ...
```

The one dining email covers all three thresholds, so `list` shows each.

`goldman alerts test` sends a sample budget alert so you can see how alerts look in your mail client.

## Real-time updates

Instead of waiting for the next scheduled sync, the server can react when Plaid announces new transactions: its webhook loop syncs an Item as soon as its webhook arrives. This needs a small Google Cloud setup. The scheduled sync keeps running too; it catches anything a webhook missed.

### How it works

```text
Plaid ──webhook──▶ relay (Cloud Run) ──▶ Pub/Sub goldman-plaid ──pull──▶ goldman server
```

Plaid sends a webhook to the relay when an Item has new transactions (`TRANSACTIONS/SYNC_UPDATES_AVAILABLE`) or needs attention (`ITEM/ERROR`, `ITEM/PENDING_EXPIRATION`). The relay checks Plaid's signature on every request and rejects anything not signed by Plaid. It queues each verified webhook in the Pub/Sub subscription `goldman-plaid`, which keeps it for 7 days. A webhook says only that something changed; it has no transaction data or tokens in it. The server pulls the queue, syncs the Item (then categorizes and checks alerts, as `goldman sync` does), and only then removes the webhook from the queue. If the server stops or a sync fails, the webhook stays queued and is handled later.

Webhooks don't make Plaid see a purchase sooner. Plaid still checks each bank 1 to 4 times a day (see [How often new transactions arrive](#how-often-new-transactions-arrive)). They let goldman sync within seconds of Plaid seeing a purchase, instead of at the next scheduled sync.

### Set up webhooks

1. Create the Google Cloud resources and deploy the relay, as in the developer guide's [GCP infrastructure](DEVELOPER_GUIDE.md#gcp-infrastructure). That ends with the relay's URL and a service-account key in `pass` at `gcp/home-key.json`.
2. Set the relay URL in the server's `config.toml`, and restart the server:

   ```toml
   [plaid]
   webhook_url = "https://goldman-relay-532034962511.us-east1.run.app"
   ```

   Items you link from now on get this webhook automatically.
3. Point the Items you already linked at it:

   ```sh
   goldman items set-webhook --all
   # First Platypus Bank (nzV9VmlMMEfERonqeKzgSGDNgXvvn7U8ZK6wJ): webhook set
   # Updated webhook for 1 Item to https://goldman-relay-532034962511.us-east1.run.app
   ```

   Run it again after switching the server to the other Plaid environment, and whenever `webhook_url` changes. One relay serves one Plaid environment; see [GCP infrastructure](DEVELOPER_GUIDE.md#gcp-infrastructure) for switching it to production.

### Check that webhooks arrive

In the sandbox, ask Plaid to send a test webhook, then look at the queue:

```sh
goldman items fire-webhook nzV9VmlMMEfERonqeKzgSGDNgXvvn7U8ZK6wJ
# Plaid fired TRANSACTIONS/SYNC_UPDATES_AVAILABLE for First Platypus Bank (nzV9VmlMMEfERonqeKzgSGDNgXvvn7U8ZK6wJ)
gcloud pubsub subscriptions pull goldman-plaid --auto-ack --limit 5 --project goldman-1npo \
  --format='table(message.messageId,message.attributes)'
# MESSAGE_ID         ATTRIBUTES
# 23572933700609704  environment=sandbox
#                    item_id=nzV9VmlMMEfERonqeKzgSGDNgXvvn7U8ZK6wJ
#                    webhook_code=SYNC_UPDATES_AVAILABLE
#                    webhook_type=TRANSACTIONS
```

`set-webhook` also makes Plaid send `ITEM/WEBHOOK_UPDATE_ACKNOWLEDGED` to the new URL, so that message shows up in the queue too. `--auto-ack` removes the messages you pulled; leave it off to only look. While the server's webhook loop runs, it takes the messages first, so this check is for before you turn it on. A request without a Plaid signature, such as this one, gets `401`:

```sh
curl -s -o /dev/null -w '%{http_code}\n' -X POST https://goldman-relay-532034962511.us-east1.run.app -d '{}'
# 401
```

A `503` from the relay means it couldn't get a key from Plaid; its logs say why.

### Turn on the webhook loop

The webhook loop is part of `goldman server` and always runs. It needs Google Cloud credentials: the `gcp-home-key` secret (the whole service-account JSON, whose `project_id` names the project), else [Application Default Credentials](https://cloud.google.com/docs/authentication/application-default-credentials). Give the server the key and restart it:

```toml
[secrets]
gcp-home-key = "pass:gcp/home-key.json"
```

`config.toml` needs no other Google Cloud settings. `goldman doctor` shows a `pubsub` check that passes once the subscription can be pulled.

Until the server has credentials (or while its password store is locked), the loop logs a warning, such as `No Google Cloud credentials. ...; pulling again in 60 s`, and tries again every minute; the API and the scheduled jobs carry on. If the machine has Application Default Credentials from `gcloud` for another purpose, the server uses them, so make sure they can't pull a subscription you don't mean it to.

Clients are told too. After 3 failed pulls in a row, or if the loop stops for good, every command on every client prints the reason on stderr after its output, until a pull works again (or, for a stopped loop, until the server restarts):

```text
warning: the server cannot pull webhooks from Pub/Sub (3 failures since 2026-12-16T07:00:00Z): No Google Cloud credentials. ...
```

`goldman doctor` shows the same in its `webhook loop` check, and `goldman logs` shows each failure.

The webhooks, syncs, and acknowledgements are logged at `INFO`, which `goldman server` logs by default. See them from any client with [`goldman logs`](#goldman-logs).

The server reads the linked Items from the token entry on every sync, so an Item you link while it runs is picked up without a restart. It uses only webhooks of its own Plaid environment and removes others from the queue unused. When it stops, it finishes a sync in progress and leaves any webhooks it hasn't synced in the queue.

### What the server does with each webhook

| Webhook | What happens |
|---|---|
| `TRANSACTIONS/*` (`SYNC_UPDATES_AVAILABLE`, and the older `DEFAULT_UPDATE`, `INITIAL_UPDATE`, `HISTORICAL_UPDATE`) | The Item is synced once it has been quiet for `pubsub.debounce_seconds` (15), or `pubsub.max_wait_seconds` (60) after its first webhook if more keep coming. One sync covers every webhook for the Item. |
| `ITEM/ERROR` with `ITEM_LOGIN_REQUIRED` | The Item is marked as needing a new login, and you get one email: `<bank> needs you to log in again`. |
| `ITEM/PENDING_EXPIRATION`, `ITEM/PENDING_DISCONNECT` | The Item is marked as disconnecting soon, and you get one email: `<bank> will disconnect soon`. Renew it with Fix login. |
| `ITEM/LOGIN_REPAIRED` | The Item is marked OK again. A successful sync does the same. |
| `ITEM/WEBHOOK_UPDATE_ACKNOWLEDGED` | Logged (Plaid confirming `set-webhook`). |
| Other `ITEM` webhooks (other errors, revoked access, new accounts available) | Logged as a warning, with what to do. |
| Anything else, or a webhook for an Item not linked in this environment | Logged and dropped. |

Status emails go out once per Item, status, and day, and only when the status changes. If email isn't configured, the status is still recorded and a warning is logged. If sending fails (the mail server is down), the status is still recorded and the email is tried again after 1 minute, then 2, 4, 8, 16, and 32 minutes: 7 tries over about an hour. After the last it is dropped, with an error in the log. The retries are kept in memory, so a restart drops them.

When a sync fails (Plaid is down, the password store is locked), the server keeps the Item's webhooks and tries again after 1 minute, then 2, 4, and so on up to every 30 minutes, until a sync succeeds.

With no webhook for 6 hours, the loop syncs every Item anyway.

### Latency

A webhook reaches the server within a few seconds of Plaid sending it, and the sync starts 15 seconds later (`pubsub.debounce_seconds`). The wait that matters is earlier: Plaid only sees a purchase when it next polls the bank, 1 to 4 times a day (see [How often new transactions arrive](#how-often-new-transactions-arrive)).

## Running on a server

`goldman server` runs the API, the scheduled jobs, and the webhook loop in one process. On Linux, run it as a systemd user service, which needs no root once goldman is installed.

### Run it with systemd

1. [Set up the server](#set-up-the-server): `config.toml` with `[secrets]`, and the secrets in `pass`, one entry each, with the secret on the first line:

   | Entry | `[secrets]` key | Used for |
   |---|---|---|
   | `plaid/client_id` | `plaid-client-id` | syncing and linking |
   | `plaid/secret` (or `plaid/secret_sandbox`) | `plaid-secret` | syncing and linking |
   | `typesafe-api` | `typesafe-api-key` | decision model classification (Jev) |
   | `proton-bridge-smtp` | `smtp-password` | reports and alerts |
   | `gcp/home-key.json` | `gcp-home-key` | the webhook loop |
   | `goldman/token.json` | none: `token_entry`, which goldman writes itself | syncing and linking |

2. Unlock the store once after each boot: `encamp secrets unlock`. The unit runs with `PASSWORD_STORE_GPG_OPTS=--pinentry-mode=error`, so a locked store makes a job fail at once instead of waiting for a passphrase; the job tries again later (see [Schedules](#schedules)).
3. Enable and start the unit, and let your user services run while you are logged out:

   ```sh
   systemctl --user daemon-reload
   systemctl --user enable --now goldman-server
   loginctl enable-linger "$USER"
   systemctl --user status goldman-server   # active (running)
   ```

   The `.deb` installs the unit as `/usr/lib/systemd/user/goldman-server.service`. For a cargo or archive install, get [`deploy/goldman-server.service`](../deploy/goldman-server.service) from the repository, copy it to `~/.config/systemd/user/`, and point it at your binary (see [A binary outside /usr/bin](#a-binary-outside-usrbin)).

The unit starts at boot (with linger on) and restarts 30 seconds after a failure, waiting longer after each failure in a row, up to 15 minutes. On stop it finishes the sync in progress and hands held webhooks back, which can take up to a minute.

The unit lets goldman write only to `~/.local/share/goldman` (the database, certificate, device tokens, job history, and log), `~/.config/goldman` (`config.toml`, which `goldman schedule set` edits), `~/.password-store/goldman` (the token entry), and the runtime directory (the token lock). If your database, `token_entry`, or password store live elsewhere, add them with `ReadWritePaths=` in a drop-in.

`goldman link` is interactive, so run it yourself, on a client. The server sees a new Item at its next sync; nothing needs restarting.

After upgrading goldman, or changing `config.toml`, restart the server: `systemctl --user restart goldman-server`.

### A binary outside /usr/bin

The unit runs `/usr/bin/goldman server`, where the `.deb` puts it. For a cargo or archive install, override that with a drop-in:

```sh
systemctl --user edit goldman-server
```

In the editor, add:

```ini
[Service]
ExecStart=
ExecStart=%h/.cargo/bin/goldman server
```

The empty `ExecStart=` clears the unit's own; `%h` is your home directory. Use the path of your binary, such as `%h/.local/bin/goldman`. The same drop-in can set `Environment=GOLDMAN_LOG_LEVEL=INFO` to log every webhook and sync. Save, then `systemctl --user restart goldman-server`.

### Schedules

The server runs these jobs itself. Set the times with [`goldman schedule`](#see-and-change-the-schedule) from any client, or in `[schedule]` in the server's `config.toml` (see [Schedule keys](#schedule-keys)):

| Job | Runs by default | What it does |
|---|---|---|
| `sync` | every 4 hours at :15 (00:15, 04:15, ... 20:15) | Syncs every Item, categorizes, checks alerts. |
| `refresh` | every day, 06:45 | With `plaid.refresh_enabled = true`, asks Plaid to refresh, waits two minutes, and syncs (billed; see [How often new transactions arrive](#how-often-new-transactions-arrive)). Otherwise does nothing. |
| `report-daily` | every day, 07:00 | Sends yesterday's report. |
| `report-weekly` | Monday, 07:05 (any day you choose) | Sends last week's report. |
| `report-monthly` | the 1st, 07:10 | Sends last month's report. |
| `report-quarterly` | 1 Jan, Apr, Jul, Oct, 07:15 | Sends last quarter's report. |
| `report-annual` | 1 Jan, 07:20 | Sends last year's report. |
| `backup` | every day, 03:30 | Backs up the server's active database (see [Back up the database](#back-up-the-database)). |

Times are in the server's `timezone`. The server runs one job at a time. A run missed while the server was down is **not** made up: the job next runs at its next scheduled time. To send a report the server missed, run it by hand, for example `goldman report daily --period-of 2026-11-21`. Reports are sent once per period, so a report sent by hand is never sent again by the schedule.

A job that fails in a way that may pass (a locked password store, a token store that can't be read, Plaid briefly down) is tried again after 1 minute, then 2, 4, and so on up to every 30 minutes, until its next scheduled time.

### See and change the schedule

```sh
goldman schedule
```

```text
KEY               VALUE                NEXT RUN
sync-every-hours  4 (default)          2026-12-16 16:15
sync-minute       15 (default)         2026-12-16 16:15
refresh           06:45 (default)      2026-12-17 06:45
report-daily      07:00 (default)      2026-12-17 07:00
report-weekly     mon 07:05 (default)  2026-12-21 07:05
...
```

```sh
goldman schedule set report-weekly "sun 18:00"   # the weekly report on Sunday evenings
goldman schedule set backup off                  # no backups
goldman schedule reset backup                    # back to the default, 03:30
```

```text
schedule.report-weekly = sun 18:00 (next 2026-12-20 18:00)
```

The server checks the value, writes it to `[schedule]` in its `config.toml` (keeping the rest of the file and its comments), and uses it at once, with no restart. A bad value is refused and changes nothing. A job whose time changed next runs at its new time.

### See what ran

```sh
goldman jobs                 # the 20 newest runs, newest first
goldman jobs --limit 100
```

```text
STARTED           JOB           STATUS  TOOK  MESSAGE
2026-12-16 12:15  sync          ok       4 s  First Platypus Bank: +3 ~0 -0
2026-12-16 07:00  report-daily  failed   1 s  SMTP: connection refused
2026-12-16 03:30  backup        ok       0 s  Backed up goldman.db
```

`STATUS` is `ok`, `failed`, or `retrying` (failed, and will be tried again). The server keeps the newest 500 runs in `jobs.json` in its data directory, so they survive a restart.

### Day to day

```sh
systemctl --user status goldman-server         # running, and since when
goldman jobs                                   # what the scheduled jobs did
goldman logs                                   # the server's log, from any client
goldman logs --level warning --limit 200       # only what went wrong
goldman sync                                   # sync now, from any client
goldman doctor                                 # check the setup
```

The server logs at `INFO` by default: each job as it starts and ends, each webhook, sync, and email, and what goes wrong. It writes the log to stderr, which systemd sends to the journal (`journalctl --user -u goldman-server -f` follows it), and keeps it in `logs/server.jsonl` in its data directory for [`goldman logs`](#goldman-logs):

```text
2026-12-16 07:00:00  INFO     Job report-daily started
2026-12-16 07:00:01  ERROR    Job report-daily failed: SMTP: connection refused
```

The kept log moves to `server.1.jsonl` at 4 MiB, replacing the older one, so it holds the newest 4 to 8 MiB. To log less or more, start the server with `--log-level` (see [`goldman`](#goldman)) or set `GOLDMAN_LOG_LEVEL` for the service (see [A binary outside /usr/bin](#a-binary-outside-usrbin) for how to edit the unit). `goldman logs` shows only what the server logged.

Logs never contain secrets: any secret goldman has loaded is replaced by `***`. To check that no access token reached the journal, this prints nothing:

```sh
journalctl --user -u goldman-server | grep -E 'access-(sandbox|production)'
```

### Check the setup

`goldman doctor` asks the server to check everything it relies on, then checks the client's connection, and prints one line per check (`OK`, `WARN`, `FAIL`, or `SKIP`). It exits 1 if any check fails. The server resolves its secrets as its jobs do, so the check shows what the running server can use:

```sh
goldman doctor
```

See [`goldman doctor`](#goldman-doctor) for the checks.

### Back up the database

The server's `backup` job runs every day at 03:30. It copies the database of the server's Plaid environment with SQLite's online backup, which is safe while goldman runs, and keeps the newest 14 copies in `backups/` beside the database. It needs no secrets. `goldman db backup` does the same for both databases at once.

Before a new version of goldman changes how the database is laid out, it first copies the database to `backups/pre-vN-goldman.db`, where N is the new schema version (`pre-v12-goldman.db`). The nightly job never deletes these copies. If the copy can't be written, or any step of the upgrade fails, the database is left as it was and the server doesn't start, so you can fix the cause and start it again. To go back to the version you had, stop the server, put that copy in place of `goldman.db` (delete `goldman.db-wal` and `goldman.db-shm` if they are there), and install the old version: anything newer than the copy is lost.

To keep a copy off the server, download one from a client:

```sh
goldman db backup --download ~/goldman-copy.db
```

The access tokens are not in the database; they live in the `pass` entry `goldman/token.json`, which your password-store backup covers. The device tokens (`devices.json`) and the server's certificate are in the data directory; if you lose them, add new device tokens and run `goldman connect` on every client again. The server doesn't start with only one of `server-cert.pem` and `server-key.pem`: delete the other, and it makes a new pair.

`backups/` and the copies in it are readable by you only. A `backups/` folder that an earlier version made keeps its permissions; on Linux, run `chmod 700` on the `backups/` folder beside your database. With the database in its default place:

```sh
chmod 700 ~/.local/share/goldman/backups
```

### On Windows

goldman has no Windows service support. Some ways to run the server on Windows:

- Run `goldman server` in a terminal window and leave it open.
- Start it at logon with Task Scheduler, for example: `schtasks /Create /TN goldman-server /SC ONLOGON /TR "\"C:\Tools\goldman\goldman.exe\" server"` (use your path to `goldman.exe`).

Allow `goldman.exe` through Windows Defender Firewall on port 24443 so clients can reach it.

On Windows, `config.toml`, `client-token`, the databases, the certificate, the device tokens, and the lock files all live in `%APPDATA%\goldman`. The token store and `[secrets]` entries need [Gpg4win](https://www.gpg4win.org/) (`gpg` on the `PATH`) and a `pass`-style store, by default `%USERPROFILE%\.password-store` (or `PASSWORD_STORE_DIR`).

## Querying your data

goldman keeps everything except secrets in one SQLite file per Plaid environment, on the server. You can read it with any SQLite tool there, or with `goldman db shell` from any client.

### The database

There are two databases, one per Plaid environment. The production one is `~/.local/share/goldman/goldman.db` by default (`$XDG_DATA_HOME/goldman/goldman.db`); change it with the `database` config key or `GOLDMAN_DATABASE` on the server. The sandbox one is always beside it, with `-sandbox` added to the name: `goldman-sandbox.db` (or `money-sandbox.db` for `database = "~/money.db"`). The server uses the one for its environment. Print its path on the server:

```sh
goldman db path
# /home/you/.local/share/goldman/goldman-sandbox.db
```

`goldman db migrate` creates both databases (if either is missing) and brings their schemas up to date. The server does this as it needs to; to do it yourself:

```sh
goldman db migrate
# Migrated /home/you/.local/share/goldman/goldman.db to version N (production)
# Migrated /home/you/.local/share/goldman/goldman-sandbox.db to version N (sandbox)
goldman db migrate
# /home/you/.local/share/goldman/goldman.db is up to date (version N, production)
# /home/you/.local/share/goldman/goldman-sandbox.db is up to date (version N, sandbox)
```

Query the [views](#views), not the tables.

The examples below use the production file; put `goldman-sandbox.db` in their place for sandbox data.

The database uses WAL mode: you can read it while goldman is writing, and goldman waits up to 5 seconds for another process that is writing.

Amounts are whole cents: `amount_cents` is positive for money in and negative for purchases; `spend_cents` is the reverse (purchases positive, refunds negative). Dates are `YYYY-MM-DD` text. A transaction counts in the period of its `period_date`: the authorized date if the bank gave one, else the posted date.

### With goldman db shell

`goldman db shell` works two ways.

**On the server machine**, where the database file is, it migrates both databases, then opens an interactive `sqlite3` session on the configured environment's database (read-write; type `.quit` to leave). It needs `sqlite3` installed (on Debian: `sudo apt install sqlite3`) and no connection. A write to a goldman table from outside goldman can break it, so stick to `SELECT`.

**From any other client**, it opens a read-only SQL prompt; the server runs each statement:

```text
$ goldman db shell
Read-only SQL, run by the server at https://myserver:24443. End each statement with ;
Type .help for commands.
goldman> SELECT month, spend_cents FROM v_spend_by_category_month
    ...> ORDER BY month DESC LIMIT 2;
```

End each statement with `;`; a statement can span lines. These commands are understood:

| Command | Does |
|---|---|
| `.tables` | Lists the tables and views. |
| `.schema [TABLE]` | Prints the `CREATE` statements, or one table's. |
| `.help` | Lists these commands. |
| `.quit` | Leaves (also `.exit`, or the end of input). |

The server opens the database read-only and refuses any statement that would change something, `ATTACH`, and more than one statement at a time, with SQLite's own message. It stops a statement after 30 seconds and sends at most 10,000 rows (`(only the first 10000 rows are shown)`). Fed from a pipe, a refused statement makes the exit status 1.

### With sqlite3

On the server, open the database read-only, so a mistyped statement can't change it:

```sh
sqlite3 -readonly ~/.local/share/goldman/goldman.db \
  'SELECT month, category_name, spend_cents / 100.0 AS spend
   FROM v_spend_by_category_month ORDER BY month DESC, spend DESC LIMIT 10'
```

### With Datasette

[Datasette](https://datasette.io/) gives a browsable web UI with filters and JSON. With it installed on the server:

```sh
datasette serve ~/.local/share/goldman/goldman.db
# open http://127.0.0.1:8001/goldman/v_budget_status
curl -s 'http://127.0.0.1:8001/goldman/v_budget_status.json?_shape=array'
```

It listens on 127.0.0.1 only. Reach it from another machine with an SSH tunnel (`ssh -L 8001:127.0.0.1:8001 <server>`); don't pass `--host 0.0.0.0`, because the data is your bank history.

### With DuckDB

DuckDB reads the file through its `sqlite` extension:

```sql
INSTALL sqlite;
LOAD sqlite;
ATTACH '/home/you/.local/share/goldman/goldman.db' AS goldman (TYPE sqlite, READ_ONLY);
SELECT category_name, sum(spend_cents) / 100.0 AS spend
FROM goldman.v_transactions
WHERE period_date >= '2026-11-01'
GROUP BY ALL ORDER BY spend DESC;
```

### Backups

To work on a copy away from the server, download a consistent one from any client (it refuses a `FILE` that exists):

```sh
goldman db backup --download ~/goldman-copy.db
```

On the server, SQLite's backup command copies the database safely while goldman runs (don't `cp` the file: recent changes can still be in `goldman.db-wal`):

```sh
sqlite3 -readonly ~/.local/share/goldman/goldman.db ".backup /path/to/goldman-backup.db"
```

### Views

The database views you can query.

Query the views, not the tables. Their names and columns stay stable across upgrades; the tables may change.

| View | One row per | Columns |
|---|---|---|
| `v_transactions` | Transaction, not removed and not superseded | `transaction_id`, `account_id`, `item_id`, `account_name`, `lineage_id`, `pending_transaction_id`, `amount_cents`, `spend_cents`, `currency`, `date`, `authorized_date`, `period_date`, `name`, `merchant_name`, `plaid_pfc_primary`, `plaid_pfc_detailed`, `pending` (0/1), `category_id`, `category_name` (the budget category; empty until categorized), `counts_toward_spend` (0/1), `classification_source` (`rule`, `jev`, `manual`, `inherited`), `classification_confidence`, `first_seen_at`, `updated_at`, `linked_settlement_id` (set on a transaction linked to the card or bank charge that paid for it), `transaction_category_id`, `transaction_category_name` (the finer category that was chosen). A charge that has been linked to the order lines it paid for is superseded: left out here, so the lines carry the spend. |
| `v_transaction_links` | Link between a detail and the charge that paid for it | `detail_id`, `detail_name`, `detail_cents`, `detail_date`, `settlement_id`, `settlement_name`, `settlement_cents`, `settlement_date`, `method` (`auto` or `manual`), `confidence`, `created_at` |
| `v_spend` | Transaction, as spending counts it: as in `v_transactions`, but a refund linked to a purchase has the purchase's day and categories, and interest in a contributions category is positive (contributed) | `transaction_id`, `spend_cents`, `currency`, `period_date`, `category_id`, `category_name`, `counts_toward_spend`, `transaction_category_id`, `transaction_category_name`, `refunded_purchase_id` |
| `v_spend_by_category_month` | Month and budget category | `month` (`YYYY-MM`), `category_id`, `category_name` (`unclassified` when not yet categorized), `spend_cents`, `transaction_count`. Leaves out categories that don't count toward spending, such as transfers. |
| `v_spend_by_transaction_category_month` | Month and transaction category | `month`, `transaction_category_id`, `transaction_category_name` (`unclassified` when not yet categorized), `category_id`, `category_name` (its budget category), `spend_cents`, `transaction_count`. The same transactions as the view above, split finer. |
| `v_budget_status` | Monthly budget, this month | `period_start`, `period_end` (exclusive), `category_id`, `category_name`, `budget_id`, `cap_cents`, `spent_cents`, `remaining_cents`, `fraction` (spent / cap, 4 places). "This month" uses SQLite's local time on the machine running the query. A budget change dated mid-month applies from the next month. |
| `v_account_balances` | Account that is not retired and has been read | `account_id`, `institution_name`, `account_name`, `official_name`, `mask`, `type`, `subtype`, `is_liability` (0/1: credit and loan accounts), `taken_at` (UTC), `current_cents`, `available_cents`, `limit_cents` (any may be empty), `currency`. The newest reading only. The history is in the `balance_snapshots` table (one row per account per sync), which, like other tables, may change between versions. `current_cents` is as the bank reports it: on a credit or loan account it is what you owe, as a positive number. |
| `v_review_queue` | Transaction with no category yet | `transaction_id`, `account_name`, `period_date`, `amount_cents`, `spend_cents`, `currency`, `name`, `merchant_name`, `plaid_pfc_primary`, `plaid_pfc_detailed`, `pending`, `classification_source`, `classification_confidence` |

Views have no order; add `ORDER BY`.

## Configuration

goldman runs with no config file at all: every key has a default. Create `config.toml` only for what you want to change. The server reads the whole file; a client uses `[client]`, `[link]`, and `timezone` (for the times `goldman alerts list` prints). A machine that is both has one file with both.

The keys are listed in [Config keys](#config-keys) and [Schedule keys](#schedule-keys).

### Where settings come from

The config file is the first of these that is given:

1. `--config PATH`
2. `$GOLDMAN_CONFIG`
3. `$XDG_CONFIG_HOME/goldman/config.toml`, which is `~/.config/goldman/config.toml` unless `XDG_CONFIG_HOME` is set (on Windows, `%APPDATA%\goldman\config.toml`)

A missing config file is not an error, even one named with `--config`: goldman uses the defaults.

For each setting, the first match wins:

1. An environment variable override, for the few keys that have one (see [Environment variables](#environment-variables)).
2. The config file.
3. The built-in default.

Paths in the config file may start with `~`. Relative paths are relative to the config file's directory. Relative paths in environment variables are relative to the current directory.

goldman checks the whole file when it starts. Unknown keys, wrong types, and out-of-range values are errors, and goldman lists every problem at once (see [Troubleshooting](#troubleshooting)). `[schedule]` is checked when the server starts. A key that is no longer used (`plaid.redirect_uri`) is accepted with a warning. The server reads the file only when it starts: restart it after a change.

### Files

| File | Where (Linux) | Holds |
|---|---|---|
| `config.toml` | `~/.config/goldman/` | Settings, on server and clients. |
| `client-token` | beside `config.toml` | This machine's device token, readable only by you. Written by `goldman connect` and the app's Connect screen; deleted by Disconnect. |
| `client-about.json` | beside `config.toml` | What the server said about that token: the device's name and the server's version, with a hash of the token. Used to word the commands that revoke it. Safe to delete. |
| `keybindings.toml` | beside `config.toml` | The [desktop app's shortcuts](#change-a-shortcut) that differ from the defaults. |
| `goldman.db`, `goldman-sandbox.db` | `~/.local/share/goldman/` (or `database`) | The databases, on the server. |
| `backups/` | beside the database | The server's database backups, and the copies made before an upgrade (`pre-vN-...`). |
| `server-cert.pem`, `server-key.pem` | `~/.local/share/goldman/` | The server's certificate and key, made on first start. Delete both to make a new certificate; then run `goldman connect` on every client. With only one of them, or a damaged one, the server doesn't start. |
| `devices.json` | `~/.local/share/goldman/` | The device names and token hashes, on the server. |
| `jobs.json` | `~/.local/share/goldman/` | The newest 500 scheduled job runs, on the server (see [See what ran](#see-what-ran)). |
| `logs/server.jsonl`, `logs/server.1.jsonl` | `~/.local/share/goldman/` | The server's log, one JSON object per line (see [Day to day](#day-to-day)). |
| `goldman/token.json.gpg` | `~/.password-store/` | The Plaid access tokens (see [Where tokens are stored](#where-tokens-are-stored)). |

`~/.local/share` is `$XDG_DATA_HOME` when that is set. On Windows, everything goldman writes itself is in `%APPDATA%\goldman` (see [On Windows](#on-windows)).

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

### Config keys

Every key in `config.toml`, by table. For where the file lives and an example, see [Configuration](#configuration).

| Key | Type | Default | Meaning |
|---|---|---|---|
| `timezone` | IANA zone name | system zone | Decides what "today" is and where day, week, and month boundaries fall, and when scheduled jobs run. |
| `week_start` | weekday name | `"monday"` | First day of a budget week. Case does not matter. |
| `database` | path | `~/.local/share/goldman/goldman.db` | The production SQLite database. The sandbox one is the same path with `-sandbox` before the suffix. Override: `GOLDMAN_DATABASE`. |
| `token_entry` | pass entry name | `"goldman/token.json"` | The `pass` entry holding Plaid access tokens. Override: `GOLDMAN_TOKEN_ENTRY`. |
| `plaid.environment` | `"sandbox"` or `"production"` | `"sandbox"` | Which Plaid environment to use. Override: `PLAID_ENV`. |
| `plaid.country_codes` | list of 2-letter codes | `["US"]` | Countries whose institutions Link offers. |
| `plaid.days_requested` | integer 1-730 | `730` | Days of history requested when an account is linked. It cannot change for an Item after linking. |
| `plaid.webhook_url` | `https://` URL or `""` | `""` | Webhook URL registered on new Items. |
| `plaid.redirect_uri` | `https://` URL or `""` | `""` | No longer used: OAuth redirects are not supported. Accepted with a warning; an `http://localhost` value is still refused outside sandbox. Remove it. |
| `plaid.refresh_enabled` | boolean | `false` | Allows `goldman sync --refresh` and the `refresh` job, which use Plaid's separately billed refresh add-on. |
| `link.port` | integer 1-65535 | `8765` | Port of the local linking page, on the machine running `goldman link`. |
| `alerts.thresholds` | list of numbers > 0 | `[0.5, 0.8, 1.0]` | Budget fractions that trigger an alert. Order does not matter; duplicates are dropped. |
| `alerts.single_charge_over` | quoted amount > 0 | `"250.00"` | Single-charge alert limit. Must be a string such as `"250.00"` or `"1,000"`, not a TOML number, and have at most two decimal places. |
| `alerts.category_limits` | table of name = quoted amount > 0 | empty | Per-category single-charge limits, matched by category name ignoring case. Each replaces `alerts.single_charge_over` for that category. |
| `email.host` | string | unset | SMTP server host. |
| `email.port` | integer 1-65535 | `1025` | SMTP server port. |
| `email.starttls` | boolean | `true` | Upgrade the SMTP connection with STARTTLS. |
| `email.ca_file` | path | unset | CA certificate to trust for the SMTP server (for example the Proton Bridge certificate). |
| `email.username` | string | unset | SMTP login. |
| `email.from` | string | unset | Sender address. |
| `email.to` | list of addresses | `[]` | Recipients. |
| `pubsub.subscription` | string | `"goldman-plaid"` | Pub/Sub subscription the webhook loop pulls, in the project named by the `gcp-home-key` key. |
| `pubsub.debounce_seconds` | integer >= 0 | `15` | Quiet time to wait after a webhook before syncing. |
| `pubsub.max_wait_seconds` | integer >= `debounce_seconds` | `60` | Longest time to delay a sync while webhooks keep arriving. |
| `secrets.<name>` | `"pass:<entry>"` | none | The `pass` entry holding a secret. See [Secrets](#secrets). |
| `server.bind` | IP address | `"0.0.0.0"` | Address `goldman server` listens on. A loopback address (`127.0.0.1`) keeps it to this machine and turns off the LAN announcement. |
| `server.port` | integer 1-65535 | `24443` | Port `goldman server` listens on. |
| `client.url` | `https://` URL | unset | The server this machine connects to. Written by `goldman connect`. |
| `client.fingerprint` | string | unset | The server certificate's SHA-256 fingerprint, pinned. Written by `goldman connect`. |
| `client.theme` | `"system"`, `"day"`, `"dusk"`, `"night"`, or `"auto"` | `"system"` | The [desktop app's theme](#theme); `"system"` follows the desktop, `"auto"` the time of day. `"light"` and `"dark"` are still read, as `"day"` and `"night"`. |
| `client.auto_day_from` | `"HH:MM"` | `"07:00"` | When `"auto"` switches to day. Local time, 24-hour. |
| `client.auto_dusk_from` | `"HH:MM"` | `"18:00"` | When `"auto"` switches to dusk. Must be later than `auto_day_from`. |
| `client.auto_night_from` | `"HH:MM"` | `"21:00"` | When `"auto"` switches to night, which lasts until `auto_day_from` the next day. Must be later than `auto_dusk_from`. A file that breaks the order is refused at load. |

### Schedule keys

`[schedule]` in the server's `config.toml` sets when the [scheduled jobs](#schedules) run. Change it with `goldman schedule set` (see [See and change the schedule](#see-and-change-the-schedule)), or edit the file and restart the server. Times are `"HH:MM"` in the server's `timezone`, or `"off"` to not run that job. Unknown keys and bad values stop the server from starting, with every problem listed.

| Key | Type | Default | Runs |
|---|---|---|---|
| `sync-every-hours` | integer 1-24 | `4` | `sync` at hours 0, N, 2N, ... of each day. |
| `sync-minute` | integer 0-59 | `15` | The minute of those hours. |
| `refresh` | `"HH:MM"` or `"off"` | `"06:45"` | `refresh`, every day. Does nothing unless `plaid.refresh_enabled = true`. |
| `report-daily` | `"HH:MM"` or `"off"` | `"07:00"` | The daily report, every day. |
| `report-weekly` | `"DAY HH:MM"`, `"HH:MM"`, or `"off"` | `"mon 07:05"` | The weekly report, every week on DAY: `mon` to `sun` or the full name, any case. `"HH:MM"` alone means Monday. |
| `report-monthly` | `"HH:MM"` or `"off"` | `"07:10"` | The monthly report, on the 1st. |
| `report-quarterly` | `"HH:MM"` or `"off"` | `"07:15"` | The quarterly report, on 1 January, April, July, and October. |
| `report-annual` | `"HH:MM"` or `"off"` | `"07:20"` | The annual report, on 1 January. |
| `backup` | `"HH:MM"` or `"off"` | `"03:30"` | The backup, every day. |

For example, to sync every 2 hours on the hour, never send quarterly or annual reports, and send the weekly report on Friday afternoons:

```toml
[schedule]
sync-every-hours = 2
sync-minute = 0
report-quarterly = "off"
report-annual = "off"
report-weekly = "fri 17:30"
```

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

Plaid access tokens are not configured here. The server writes them to its `pass` entry when you link an account (see [Where tokens are stored](#where-tokens-are-stored)). The device token is in `client-token` (see [Files](#files)).

## Reference

### `goldman`

```sh
goldman [OPTIONS] [COMMAND]
```

With no command, goldman opens the [desktop app](#open-it) where there is a desktop (and the build has the app), and otherwise prints its help and exits 0.

| Option | Default | Description |
|---|---|---|
| `-V`, `--version` | | Print `goldman <version> (api v<N>)`, such as `goldman X.Y.Z (api v2)`, and exit. |
| `--config PATH` | `$GOLDMAN_CONFIG`, else `~/.config/goldman/config.toml` | Config file to read. A missing file means all defaults. |
| `--log-level LEVEL` | `INFO` for `goldman server`, `WARNING` for every other command (or `$GOLDMAN_LOG_LEVEL`) | One of `debug`, `info`, `warning`, `error`, any case. Logs go to stderr; the server also keeps its own for [`goldman logs`](#goldman-logs). Lines start with a timestamp, except under systemd (when `JOURNAL_STREAM` is set), where the journal adds its own. |
| `-h`, `--help` | | Show usage and the list of commands, then exit. |

`--config` and `--log-level` go before or after the command: `goldman --config ./test.toml config show`.

Every command except `server`, `connect`, and `config show` (and `db shell` on the server machine) needs a [connection to a server](#connect-a-client); without one it exits 1 with `error: This machine is not connected to a goldman server. Run goldman connect.`

Exit codes: `0` success, `1` a goldman error (printed to stderr as `error: ...`), `2` a usage error such as an unknown option.

### `goldman server`

```sh
goldman server
```

Runs the server until stopped with Ctrl-C or SIGTERM (then exits 0): the HTTPS API on `[server] bind` and `port` (default `0.0.0.0:24443`), the [scheduled jobs](#schedules), and the [webhook loop](#real-time-updates). Prints the address and the certificate's SHA-256 fingerprint when it starts. Makes the certificate on first start. Announces itself on the LAN with multicast DNS unless bound to a loopback address; if that fails, it logs a warning and carries on. See [Set up the server](#set-up-the-server). `goldman listen` is the same command.

On stop it lets requests in flight finish, finishes a sync in progress, and hands held webhooks back to the queue.

Exits 1 at start if the configuration or `[schedule]` is invalid, the database is from a newer goldman, or the port can't be used.

### `goldman server fingerprint`

```sh
goldman server fingerprint
```

Prints the SHA-256 fingerprint of the server's certificate, in the line the server prints at start-up (`Certificate fingerprint (SHA-256): 3f9c0a…`). It is the value a client confirms when it connects. It never makes a certificate: when the server has not run yet it exits 1 and says to start the server once. See [Connect a client](#connect-a-client).

### `goldman server token add`

```sh
goldman server token add DEVICE
```

Run on the server. Makes a token (64 hex digits) for `DEVICE`, such as `laptop`, prints `Token for 'DEVICE' (shown only once):` on stderr and the token on stdout. Only a hash is stored. Exits 1 if `DEVICE` already has a token (`Device 'DEVICE' already has a token`; revoke it first) or is empty.

### `goldman server token list`

```sh
goldman server token list
```

Run on the server. Lists each device with a token and when it was made (`laptop 2026-12-16 20:19 UTC`), or `No devices have a token`.

### `goldman server token revoke`

```sh
goldman server token revoke DEVICE
```

Run on the server. Ends `DEVICE`'s token at once, even while the server runs, and prints `Revoked 'DEVICE'`. Exits 1 with `No device named 'DEVICE'` if there is none.

### `goldman connect`

```sh
goldman connect [URL]
```

Connects this machine to a server. `URL` is `https://HOST:PORT`, `HOST:PORT`, or `HOST`; the port defaults to 24443. Without `URL`, it looks for servers on the LAN for about 3 seconds, and asks which when it finds several. It shows the server certificate's SHA-256 fingerprint and asks `Trust this server? [y/N]`, then asks for the device token (masked on a terminal; Tab shows it) and checks it with the server. On success it writes `[client] url` and `fingerprint` to `config.toml`, the token to `client-token` (owner-only), and prints `Connected to URL as 'DEVICE' (server goldman X.Y.Z, API v2).` Then it deletes the token this machine had before on the server that issued it, if it differs; if it can't, it says so on stderr, with the command that revokes it, and still exits 0. See [Connect a client](#connect-a-client) and [Switch servers or replace the token](#switch-servers-or-replace-the-token).

Exits 1 when no server answers (`No goldman server answered on the LAN. Give its URL: goldman connect https://HOST:24443`), you don't trust it (`Not connected.`), no token is given, the server refuses the token (`The server refused the token. Make one with goldman server token add DEVICE on the server.`), or `[client]` in `config.toml` is written in a way goldman can't edit (dotted keys or an inline table; set `url` and `fingerprint` by hand then).

### `goldman ui`

```sh
goldman ui
```

Opens the [desktop app](#the-desktop-app) and returns when its window closes. Plain `goldman` does the same where there is a desktop. In a build without the app it exits 1 with `error: This build of goldman has no UI; install the goldman build with the UI (the goldman package, not goldman-headless).`

### `goldman config show`

Prints the effective configuration as TOML. Without `[client] url`, that is this machine's file: the file found (or not), then every setting after defaults and overrides, with unset values as comments (`# host is unset`), then `[secrets]` if set, and one comment per secret saying where it comes from (`*** (env VAR)`, `pass entry ENTRY (env VAR unset)`, or `unset (env VAR)`). Secret values are never shown. `[server]`, `[client]`, and `[schedule]` are not printed.

When connected, it prints `# Server: URL`, the server's configuration as above (as the server read it when it started), then `# Client: PATH`, this machine's `[client]` table, and `# device token: *** (PATH)` or `missing`. See [Checking your configuration](#checking-your-configuration).

### `goldman link`

```sh
goldman link [--open]
```

Starts the Link page on `http://127.0.0.1:<link.port>/` on this machine and prints its URL, including the per-run key, and an SSH tunnel command. Runs until Ctrl-C, then prints `Stopped.` See [Linking accounts](#linking-accounts).

| Option | Description |
|---|---|
| `--open` | Also open the URL in a browser on this machine. |

The server needs the `plaid-client-id` and `plaid-secret` secrets (see [Secrets](#secrets)). Exits 1 if the port is in use (`Cannot listen on 127.0.0.1:8765: ...`).

### `goldman link list`

Prints the Items for the server's Plaid environment: Item id, institution, accounts (name and mask), and link date (in the server's time zone). Never prints tokens.

```text
ITEM    INSTITUTION          ACCOUNTS                LINKED
8RqXyz  First Platypus Bank  Plaid Checking (0000)   2026-11-22
```

With nothing linked it prints `No sandbox Items are linked. Run goldman link.`

### `goldman link import`

```sh
goldman link import PATH [--yes]
```

Reads a Plaid Quickstart `tokens.json` (or a goldman token document) on this machine, shows the Items the server's token entry doesn't hold yet, asks to confirm, and imports them. Skips Items already present. See [Import Items from the Plaid Quickstart](#import-items-from-the-plaid-quickstart).

| Option | Description |
|---|---|
| `--yes`, `-y` | Don't ask to confirm. |

Prints `Nothing to import.` when every Item is already there. Exits 1 if `PATH` can't be read or isn't a valid tokens file, or if you answer no.

### `goldman link remove`

```sh
goldman link remove ITEM_ID [--yes]
```

Removes the Item at Plaid and deletes it from the token entry, after asking to confirm, and prints `Removed NAME (ITEM_ID).` Exits 1 if the Item isn't in the token entry for the server's environment, if Plaid refuses (the entry is kept), or if you answer no.

| Option | Description |
|---|---|
| `--yes`, `-y` | Don't ask to confirm. |

### `goldman link reset-login`

```sh
goldman link reset-login ITEM_ID
```

Sandbox only: makes a sandbox Item need a new login, so you can try **Fix login**. Exits 1 when the server's environment is production.

### `goldman accounts`

Lists every account goldman has stored for the server's Plaid environment, one per line, with the id that `--account` accepts. Accounts appear after the first sync; accounts retired when a bank is [linked again](#linking-a-bank-again) or by a replaced Item are left out.

```text
ACCOUNT ID  INSTITUTION          NAME           MASK  TYPE      ITEM
acct-1      First Platypus Bank  Plaid Checking  0000  checking  8RqXyz
acct-2      First Platypus Bank  Plaid Saving    1111  savings   8RqXyz
```

With none stored it prints `No accounts. Run goldman sync.`

### `goldman sync`

```sh
goldman sync [--item ITEM_ID] [--refresh]
```

Asks the server to download new, changed, and removed transactions for every Item of its Plaid environment and prints `<institution>: +added ~changed -removed` per Item, then categorizes the new and changed transactions and prints `Categorized N: ...` when it did (see [Categorizing transactions](#categorizing-transactions)), then sends any due alerts and prints `Sent N alerts:` with their subjects (see [Alerts](#alerts)). See [Syncing transactions](#syncing-transactions).

| Option | Description |
|---|---|
| `--item ITEM_ID` | Sync only this Item. Exits 1 if it isn't linked in this environment. |
| `--refresh` | Ask Plaid to check the banks first. Exits 1 unless `plaid.refresh_enabled` is true. |

With nothing linked it prints `No linked Items for the sandbox environment; run goldman link to add one.` and exits 0. Exits 1 if any Item failed (after trying every Item), if the server's Plaid secrets are unset or its password store is locked, or if sending an alert failed. Alerts that can't be sent because email isn't configured print a warning but don't change the exit status.

### `goldman transactions`

```sh
goldman transactions [--since YYYY-MM-DD] [--account NAME] [--limit N]
```

Lists stored transactions, newest first: date, account, amount (purchases negative), merchant or description, category, and whether it is still pending. `--limit` defaults to 20. `--account` takes an account name (any case) or account id, and exits 1 if none matches. Prints `No transactions` when there are none.

### `goldman recurring`

```sh
goldman recurring [--inflows] [--all] [--json]
```

Asks Plaid, through the server, for the repeating charges (or, with `--inflows`, deposits) on every linked account and prints one row per stream: name, account, how often, average amount, average per month, last date, and predicted next date, then a count and a monthly total. See [Subscriptions and repeating charges](#subscriptions-and-repeating-charges). `--all` includes inactive streams. `--json` prints a list of objects with the same fields (amounts as decimal strings). Prints `No repeating charges` (or `deposits`) when there are none. An Item that Plaid rejects is reported on stderr and the rest still print; the exit code is then 1.

### `goldman reconcile`

```sh
goldman reconcile [--dry-run] [--since YYYY-MM-DD] [--verbose]
goldman reconcile link LINE-ID CHARGE-ID
goldman reconcile unlink LINE-ID
```

Links order lines and PayPal payments to the card or bank charges that paid for them so each purchase counts once. See [How Amazon and PayPal purchases are reconciled](#how-amazon-and-paypal-purchases-are-reconciled). Prints one summary line, for example `Reconciled: 388 purchases linked ($14,057.83), 5 ambiguous, 16 order shipments without a charge, 5 Amazon-looking charges without an order`. `--dry-run` writes nothing, `--since` ignores order shipments before that day, and `--verbose` lists the ambiguous and unmatched rows with their ids. `link` and `unlink` work by hand (`unlink` of an automatic link is remembered, so it stays unlinked); `goldman link` is already Plaid linking, hence the `reconcile` prefix.

### `goldman import amazon`

```sh
goldman import amazon ZIP [--since YYYY-MM-DD | --all] [--dry-run]
```

Uploads an Amazon "Your Orders" export to the server, which imports it. See [Importing Amazon orders](#importing-amazon-orders). Prints the rows read, the order lines and refunds added, updated, and unchanged, what was skipped and why, and how many Amazon transactions still wait for a category, then runs [`goldman reconcile`](#goldman-reconcile) and prints its summary line.

Classifying asks the decision model about each new or changed order line, so a large export takes a while. The server logs each step; the command prints only the summary.

| Option | Description |
|---|---|
| `--since YYYY-MM-DD` | Skip orders before this day. Default: the oldest transaction from any other account. |
| `--all` | Import every order. Not allowed with `--since`. |
| `--dry-run` | Report what would change; write nothing. |

Errors (a file that isn't a zip, a zip without `Order History.csv` or `Refund Details.csv`, or a spreadsheet missing a column) say what is missing and exit 1.

### `goldman rules`

```sh
goldman rules init
goldman rules list [--all]
goldman rules add FIELD PATTERN CATEGORY [--kind KIND] [--min AMOUNT] [--max AMOUNT] [--and "FIELD KIND VALUE"]... [--or "FIELD KIND VALUE"]... [--priority N]
goldman rules edit ID [--when "FIELD KIND VALUE" [--and "FIELD KIND VALUE"]... [--or "FIELD KIND VALUE"]...] [--category CATEGORY] [--priority N]
goldman rules edit ID [--field FIELD] [--pattern TEXT] [--kind KIND] [--min AMOUNT | --no-min] [--max AMOUNT | --no-max] [--category CATEGORY] [--priority N]
goldman rules apply ID
goldman rules disable ID
goldman rules enable ID
goldman rules delete ID
goldman rules test TEXT [--amount AMOUNT] [--account NAME] [--pfc PLAID_CATEGORY]
```

Manage classification rules; see [Rules](#rules). CATEGORY is a transaction category. `init` creates a rule per Plaid category that maps to an existing default transaction category (idempotent). `list` shows rules in the order they are tried, without disabled ones unless `--all`. `add` takes FIELD `merchant`, `name`, `plaid_pfc`, `account`, or `amount`, and KIND `contains`, `not-contains`, `exact`, `not-exact`, or `regex`; `amount` takes only `between`, with PATTERN `MIN..MAX`. `--kind` defaults to `exact` (`between` for `amount`) and `--priority` to 100. `--and` and `--or` apply in the order given. `edit` changes only the settings given (at least one); `--when` replaces every condition and doesn't go with the flags that change one, and `--no-min` and `--no-max` drop a limit. `apply` gives the transactions the rule matches now its category, except those you categorized by hand and those a rule tried earlier decides, lists what moved, and refuses a disabled rule. `delete` removes a rule; transactions it categorized keep their category. Exits 1 for an unknown category, rule, or an invalid rule (such as a regex that doesn't compile), and 2 for a bad amount, condition, or option value.

`test` shows the rule that would decide a transaction whose merchant and description are TEXT. When the answer depends on something you didn't give, it names the options to add and lists every rule that could decide, in the order they are tried:

```sh
goldman rules test "CHASE CREDIT CRD AUTOPAY"
# Depends on --amount, --pfc:
#   Rule 16: name contains 'CREDIT CRD' and amount between $50.00.. or name exact 'CARD AUTOPAY' -> credit-card-payments
#   Rule 1: plaid_pfc exact 'FOOD_AND_DRINK_GROCERIES' -> groceries
#   ...
#   No rule
goldman rules test "CHASE CREDIT CRD AUTOPAY" --amount 75
# Rule 16 matches: name contains 'CREDIT CRD' and amount between $50.00.. or name exact 'CARD AUTOPAY' -> credit-card-payments
```

### `goldman categorize`

```sh
goldman categorize TRANSACTION_ID... CATEGORY [--rule]
```

Sets the category (a transaction category) of one or more transactions by hand; rules and the decision model never replace it. `--rule` also adds a rule for the transaction's merchant (or name), and takes one transaction only. Several ids (at most 500) change together, all or none:

```sh
goldman categorize xfer-1 xfer-2 xfer-3 contribution-savings
# 2 transactions -> contribution-savings
# Already contribution-savings: xfer-3
```

The server then sends any alert the new category made due (`categorize`, `review`, and `reclassify` all do; a failure to send is printed but doesn't fail the command). Exits 1 for an unknown transaction, or a transaction category that is unknown or archived.

### `goldman txn-category`

```sh
goldman txn-category list [--all]
goldman txn-category add NAME BUDGET_CATEGORY [--description TEXT]
goldman txn-category rename OLD NEW
goldman txn-category assign NAME BUDGET_CATEGORY
goldman txn-category describe NAME [TEXT]
goldman txn-category archive NAME
goldman txn-category restore NAME
```

Manage transaction categories; see [Two levels](#two-levels-transaction-categories-and-budget-categories). `list` shows each with its budget category and description (`--all` adds archived ones). `add` puts a new one under an existing budget category. `assign` moves one to another budget category, with its past transactions, and sends any alert that made due. `describe` sets the hint the decision model reads (empty clears it). `archive` stops new transactions going to it and is refused while a rule uses it. `restore` undoes that, and is refused while its budget category is archived. Names are unique ignoring case. Exits 1 for an unknown or duplicate name, or an unknown or archived budget category.

### `goldman review`

```sh
goldman review [--interactive | --list]
```

Walks the transactions that have no category, oldest first; see [Review what is left](#review-what-is-left). Prints `Nothing to review` when the queue is empty. On a terminal it is interactive; otherwise it prints the queue. Ending the input (Ctrl-D) quits. The alerts your picks caused are printed after the summary.

### `goldman reclassify`

```sh
goldman reclassify [--since YYYY-MM-DD] [--until YYYY-MM-DD] [--method both|model|rules]
                   [--source rule|model] [--dry-run]
```

Runs rules and the decision model again; see [Run the pipeline again](#run-the-pipeline-again). Prints the same `Categorized N: ...` line as `sync`, or with `--dry-run` what it would examine and what it would not change. Exits 2 for a bad date or method, and 1 for an end date before the start date.

### `goldman budget init`

```sh
goldman budget init [--with-txn-categories]
```

Creates the default budget categories that don't exist yet. `--with-txn-categories` also adds a transaction category of the same name under each budget category that has none. Prints `Created N categories` or `Categories already exist`.

### `goldman budget category`

| Command | Effect |
|---|---|
| `category list [--all]` | Lists budget categories by name with whether they count toward spending. `--all` adds archived ones and an `ARCHIVED` column. |
| `category add NAME [--no-spend] [--with-txn-category]` | Adds a budget category. `--no-spend` leaves it out of spending (like income). `--with-txn-category` also adds a transaction category of the same name under it. Exits 1 if the name exists. |
| `category rename OLD NEW` | Renames a category. Its budgets and transactions follow it. |
| `category archive NAME [--force]` | Archives a category. Exits 1 if it has a budget, unless `--force` ends the budget first, or if transaction categories still belong to it. |
| `category contribution NAME [--off]` | Makes the category's budget a target to reach (savings, donations) instead of a limit: past it is good, and it sends no budget alerts. `--off` makes it a limit again. Exits 1 if the category doesn't count toward spending. |
| `category restore NAME` | Restores an archived category. A budget that archiving ended stays ended; set a new one. Its archived transaction categories stay archived. |

### `goldman budget set`

```sh
goldman budget set CATEGORY AMOUNT [--period week|month|quarter|year] [--effective YYYY-MM-DD | --now] [--thresholds 0.5,0.8,1]
```

Adds a budget version. `--period` defaults to `month`. Without `--effective` or `--now`, the version starts with the next period. `--thresholds` lists positive fractions of the cap. Exits 2 for a bad amount, date, period, or threshold list, or for `--effective` with `--now`; exits 1 for an unknown or archived category or a cap of zero.

### `goldman budget end`

```sh
goldman budget end CATEGORY [--effective YYYY-MM-DD]
```

Ends the category's budget, by default at the start of the next period. Exits 1 if it has no budget.

### `goldman budget list`

```sh
goldman budget list [--json]
```

The budget version in effect today for each category.

### `goldman budget history`

```sh
goldman budget history CATEGORY [--json]
```

Every version, oldest first. An ended budget shows `ended` as its amount.

### `goldman budget status`

```sh
goldman budget status [--period week|month|quarter|year] [--date YYYY-MM-DD] [--json]
```

Budget, spent, remaining, and share used for each budget of that period kind. With `--json`: `category`, `cap_cents`, `spent_cents`, `remaining_cents`, and `fraction`.

### `goldman report`

```sh
goldman report KIND [--period-of DATE] [--dry-run [--out FILE]] [--force]
```

Has the server email the `daily`, `weekly`, `monthly`, `quarterly`, or `annual` report for the period that just ended (a week starts on `week_start`), once per period. Prints `Sent daily report for 2026-11-21`, or `Daily report for 2026-11-21 already sent; skipping`. See [Reports](#reports).

| Option | Description |
|---|---|
| `--period-of DATE` | Report the period that contains `DATE` (`YYYY-MM-DD`) instead. |
| `--dry-run` | Write the HTML to standard output instead of sending. Sends nothing and records nothing. |
| `--out FILE` | With `--dry-run`, write the HTML to `FILE` on this machine (owner-only). |
| `--force` | Send even if already sent, and record it. Asks first on a terminal. Can't be combined with `--dry-run`. |

Exits 1 for an unknown kind, a bad date, a missing `smtp-password` on the server, an incomplete `[email]` section, or a send failure.

### `goldman email test`

```sh
goldman email test
```

Has the server send a one-line message to the `email.to` addresses and prints `Sent a test email to ...`. Exits 1 if email isn't configured or sending fails.

### `goldman alerts check`

```sh
goldman alerts check [--dry-run]
```

Sends every alert that is due and not sent yet, and prints `Sent N alerts:` with their subjects, or `No new alerts`. `--dry-run` prints `Would send N alerts:` and sends and records nothing. Exits 1 if alerts are due but email isn't configured, or sending fails; unsent alerts go out on the next check. See [Alerts](#alerts).

### `goldman alerts list`

```sh
goldman alerts list [--since YYYY-MM-DD]
```

Lists the alerts goldman has recorded, oldest first: when, status (`sent`, or `claimed` while being sent), kind, category, threshold, period start, and the charge. A budget email that covered several thresholds shows one row per threshold. `--since` keeps alerts from that day on. Times are in this machine's configured time zone. Prints `No alerts` when there are none; exits 2 for a bad date.

### `goldman alerts test`

```sh
goldman alerts test
```

Sends a sample budget alert (subject ending in `[test]`) to the `email.to` addresses and prints `Sent a sample alert to ...`. It isn't recorded. Exits 1 if email isn't configured or sending fails.

### `goldman items set-webhook`

```sh
goldman items set-webhook --all
goldman items set-webhook --item ITEM_ID [--item ITEM_ID ...]
```

Sends the webhooks of every Item in the server's Plaid environment (`--all`), or of the given Items, to `plaid.webhook_url` (Plaid's `/item/webhook/update`). Give exactly one of `--all` and `--item`. Exits 1 if `plaid.webhook_url` is unset, an Item isn't linked in this environment (before calling Plaid), or Plaid refuses any Item; the others are still updated.

### `goldman items fire-webhook`

```sh
goldman items fire-webhook ITEM_ID [--code SYNC_UPDATES_AVAILABLE|DEFAULT_UPDATE]
```

Sandbox only: asks Plaid to send the Item a `TRANSACTIONS` webhook (default code `SYNC_UPDATES_AVAILABLE`), to test the relay. Exits 1 when the server's environment is production.

### `goldman doctor`

```sh
goldman doctor
```

Prints `OK`, `WARN`, `FAIL`, or `SKIP`, a name, and a detail for each check, and exits 1 if any fails. First the server's checks:

| Check | Fails when | Warns when |
|---|---|---|
| `config` | never (an invalid file stops the server before any check) | the file doesn't exist and defaults are used |
| `plaid-client-id`, `plaid-secret` | the server can't find the secret (environment or `[secrets]`) | never |
| `smtp-password`, `typesafe-api-key`, `gcp-home-key` | never | the server can't find the secret (the feature that needs it won't work) |
| `token store` | the `pass` entry can't be read (locked store, damaged entry) | it holds no Items for the server's environment |
| `database` | the database can't be read | never |
| `items` | never | there are no Items, or one needs attention |
| `smtp` | the server can't be reached, or refuses the login (nothing is sent) | never |
| `pubsub` | the subscription doesn't exist or can't be pulled (nothing is pulled) | never |
| `webhook loop` | the loop stopped, or 3 or more pulls in a row failed | 1 or 2 pulls in a row failed |

`smtp` is skipped when `[email] host` is unset, and `pubsub` when the server has no `gcp-home-key`. Then the client's:

| Check | Fails when | Warns when |
|---|---|---|
| `connection` | this machine isn't connected, or the server doesn't answer | never |
| `device token` | there is no `client-token`, or the server refuses it | never |
| `versions` | never | the client and server run different versions of goldman |

Without a connection, or with a refused token, only the client's checks print. Secret values never print.

### `goldman jobs`

```sh
goldman jobs [--limit N]
```

Prints the server's newest scheduled job runs, newest first: when each started, the job, `ok`, `failed`, or `retrying`, how long it took, and its message. `--limit` defaults to 20. Prints `No scheduled job has run yet` when there are none. See [See what ran](#see-what-ran).

### `goldman logs`

```sh
goldman logs [--limit N] [--level LEVEL] [--since INSTANT]
```

Prints the server's kept log, oldest first, one entry per line: the time in your `timezone`, the level, and the message.

| Option | Default | Description |
|---|---|---|
| `--limit N` | `50` | The newest N entries (the server caps it at 5000). |
| `--level LEVEL` | `info` | This level and worse: `debug`, `info`, `warning`, `error`, any case. |
| `--since INSTANT` | | Only entries from this instant on, in RFC 3339: `2026-12-16T07:00:00Z`. |

See [Day to day](#day-to-day).

### `goldman schedule`

```sh
goldman schedule
goldman schedule set KEY VALUE
goldman schedule reset KEY
```

With no subcommand, prints each [schedule key](#schedule-keys), its value (marked `(default)` when not set), and when its job next runs (`off` for none). `set` changes a key on the server, which saves it in its `config.toml` and uses it at once; `reset` removes the key so the default applies. Both print the key's new value and next run. Exits 1 for an unknown key or a bad value, changing nothing. See [See and change the schedule](#see-and-change-the-schedule).

### `goldman db migrate`

```sh
goldman db migrate
```

Has the server create the production and sandbox databases (and their directory, mode `700`) if they don't exist and apply any schema updates, after copying an existing database to `backups/pre-vN-<name>.db` beside it (see [Back up the database](#back-up-the-database)). Prints one line per database: `Migrated <path> to version N (<environment>)`, or `<path> is up to date (version N, <environment>)`. Safe to run any time. Exits 1 if the database is from a newer goldman (see [Troubleshooting](#troubleshooting)).

### `goldman db backup`

```sh
goldman db backup [--to DIR] [--keep N] [--download FILE]
```

Has the server copy each existing database (production and sandbox) to `<name>-YYYYMMDD-HHMMSS.db` in `DIR` (default `backups/` beside the database, mode `700`; the copies are mode `600`), then delete all but the newest `N` copies of each (default 14). Prints `Backed up <database> to <copy>` per database and `Deleted old backup <copy>` for each one removed. Only files with that exact name pattern are ever deleted. Safe while goldman is running. Exits 1 if there is no database to back up.

| Option | Description |
|---|---|
| `--to DIR` | Folder for the copies, on the server. `~` is not expanded. |
| `--keep N` | Copies to keep per database (default 14). |
| `--download FILE` | After the backup, also download a fresh copy of the server's active database to `FILE` on this machine (owner-only) and print `Downloaded a copy of <database> to FILE`. Refused before anything is backed up if `FILE` exists. |

### `goldman db path`

Prints the path, on the server, of the database for the server's Plaid environment (see [The database](#the-database)). Doesn't create the file.

### `goldman db shell`

When the configured environment's database file is on this machine (the server), migrates both databases, then runs `sqlite3 <path>` on it, and exits with its status. Exits 1 with `sqlite3 is not installed (on Debian: sudo apt install sqlite3)` if `sqlite3` isn't on `PATH`.

Elsewhere, opens a read-only SQL prompt on the server's database: statements end with `;`, and `.tables`, `.schema [TABLE]`, `.help`, and `.quit` are understood. See [With goldman db shell](#with-goldman-db-shell).

### Environment variables

| Variable | Effect |
|---|---|
| `GOLDMAN_CONFIG` | Config file path, when `--config` is not given. |
| `GOLDMAN_LOG_LEVEL` | Default for `--log-level`. |
| `GOLDMAN_DATABASE` | Overrides `database` (the production path; the sandbox path follows it). Read by the server. |
| `GOLDMAN_TOKEN_ENTRY` | Overrides `token_entry`. Read by the server. |
| `PLAID_ENV` | Overrides `plaid.environment` (`sandbox` or `production`, any case). Read by the server. |
| `PLAID_CLIENT_ID`, `PLAID_SECRET`, `SMTP_PASSWORD`, `TYPESAFE_API_KEY`, `GCP_HOME_KEY` | Secret values, which beat `[secrets]` (see [Secrets](#secrets)). Read by the server. |
| `GOOGLE_CLOUD_PROJECT`, `GCLOUD_PROJECT` | The project for Application Default Credentials, when `gcp-home-key` isn't set; the first one set wins. |
| `GOOGLE_APPLICATION_CREDENTIALS`, `CLOUDSDK_CONFIG` | Where Application Default Credentials are looked for, as gcloud uses them. |
| `PASSWORD_STORE_DIR`, `PASSWORD_STORE_KEY`, `PASSWORD_STORE_GPG_OPTS` | Used as `pass` uses them, for the token entry and `[secrets]`. |
| `XDG_RUNTIME_DIR` | Where the token lock lives (`goldman/token.lock`); else `~/.local/state/goldman/`. |
| `XDG_CONFIG_HOME`, `XDG_DATA_HOME` | Move the default config and data directories. Ignored unless absolute. Not used on Windows, which uses `APPDATA`. |
| `TZ` | Default `timezone`, when it names a zone. |

Empty environment variables are ignored.

## Troubleshooting

| Message or symptom | Cause and fix |
|---|---|
| `error: This machine is not connected to a goldman server. Run goldman connect.` | This machine has no `[client]` table or no `client-token`. See [Connect a client](#connect-a-client). |
| `No goldman server answered on the LAN` from `goldman connect` | The server isn't running, is bound to a loopback address, or multicast DNS doesn't cross your network. Give the address: `goldman connect myserver:24443`. |
| `The server refused the token`, or `device token` fails in `goldman doctor` | The token was revoked or mistyped. On the server, run `goldman server token revoke DEVICE` and `goldman server token add DEVICE`, then `goldman connect` again on the device. |
| `error: A valid device token is required` | This device's token was revoked. Add a new one on the server and run `goldman connect` again. |
| `Unable to delete the token on the goldman vX.Y.Z server at ...`, on connecting elsewhere or disconnecting (without the version when this device never reached that server) | The server that issued the old token couldn't be reached or failed. Run the shown `goldman server token revoke` command on that server. See [Disconnect a device](#disconnect-a-device). |
| A command says `Cannot reach the server at ...`, or `... presented a certificate that does not match the one this machine trusts` | Check that `goldman server` is running and that port 24443 is open on the server's firewall. If the server's certificate was replaced (deleted, or the server moved to a new machine), run `goldman connect` again on every client. A server bound to `127.0.0.1` can refuse `localhost`: connect to `127.0.0.1`. |
| `error: Cannot use the server certificate: ...` when the server starts | `server-cert.pem` or `server-key.pem` is missing, unreadable, or damaged, or the two don't belong together; the message names the file at fault, or both when they don't work together. The server changed neither file. Restore the file from a backup if you have one. Otherwise delete both, start the server, and run `goldman connect` again on every client. |
| `The server speaks API vN and this client speaks API vM` | The client and server are too far apart in version. Upgrade the side the message names. |
| `note: the server runs goldman X.Y.Z and this client X.Y.Z` | Not an error: the command still ran. Upgrade the older one when convenient. |
| `error: Invalid configuration:` followed by a list | Each line names the file and the key, for example `/home/you/.config/goldman/config.toml: link.port must be between 1 and 65535 (got 0)`. Fix every listed key; goldman reports them all at once. |
| `unknown key plaid.clientid` | The key is misspelled or in the wrong table. Compare it with [Config keys](#config-keys). |
| `schedule.report-daily must be "HH:MM" or "off"` when the server starts | Fix the value in `[schedule]` (see [Schedule keys](#schedule-keys)). |
| `alerts.single_charge_over must be a string such as "250.00"` | Quote the amount. goldman never reads money from TOML numbers, so it cannot pick up a rounding error. |
| `plaid.secret looks like a secret` | Move the value out of `config.toml`: into its environment variable, or into `pass` with a `[secrets]` entry naming it (see [Secrets](#secrets)). If the key is not a secret, it is still not a valid key: check the spelling. |
| `plaid.redirect_uri is no longer used: OAuth redirects are not supported. Remove it.` | A warning only. Delete the key from `config.toml`. |
| `Cannot read the pass entry goldman/token.json` or `Cannot write the pass entry ...` | The server's password store is locked, or gpg can't use your key. On the server, run `encamp secrets unlock`, then check `pass show goldman/token.json > /dev/null`. |
| `plaid-client-id is not set. Set the environment variable PLAID_CLIENT_ID, or name a pass entry for it in [secrets].` | The server has neither. Add a `[secrets]` entry (see [Before you start](#before-you-start)) and restart the server. |
| The page says `Open the URL that goldman link printed (it has ?k=...).` | The address is missing the `?k=...` key, or `goldman link` was restarted and the key changed. Open the URL from the latest run. |
| The page says `Wrong host` | The browser's address must be `127.0.0.1:<port>` or `localhost:<port>` with the same port goldman listens on. Use `ssh -L 8765:127.0.0.1:8765`, not a different local port. |
| `Cannot listen on 127.0.0.1:8765` | Another program (or another `goldman link`) has the port. Stop it, or set a different `link.port` on this machine. |
| `Plaid link/token/create failed (INVALID_API_KEYS)` | The client ID and secret don't match each other or the server's environment. Sandbox and production have different secrets. |
| `<institution>: needs a new login; run goldman link and choose Fix login` from `goldman sync` | See [When an Item needs attention](#when-an-item-needs-attention). |
| `--refresh calls Plaid /transactions/refresh, a separately billed add-on` | Set `refresh_enabled = true` under `[plaid]` in the server's `config.toml` if you want to pay for it (and restart the server), or run `goldman sync` without `--refresh`. |
| The journal shows `Cannot read the linked Items: Cannot read the pass entry goldman/token.json` | The password store was locked when a sync ran. Run `encamp secrets unlock`. Webhooks wait in the queue, and the server syncs them on its next try (within 30 minutes); scheduled jobs retry too. |
| The journal shows `No Google Cloud credentials. ...; pulling again in 60 s` every minute | The webhook loop has no credentials. Set up [real-time updates](#turn-on-the-webhook-loop), or ignore the warning: everything else works. |
| Every command ends with `warning: the server cannot pull webhooks from Pub/Sub (...)` | The command still ran. The webhook loop has failed 3 or more pulls in a row, or stopped; the message gives the reason. See [Turn on the webhook loop](#turn-on-the-webhook-loop). A server with no Google Cloud credentials shows this too. |
| `Pub/Sub pull on projects/.../subscriptions/goldman-plaid failed: PERMISSION_DENIED: ...` | The `gcp-home-key` isn't the `goldman-home` key, or `goldman-home` lost `roles/pubsub.subscriber` on the subscription. Check with `gcloud pubsub subscriptions get-iam-policy goldman-plaid --project goldman-1npo`. `NOT_FOUND` means the subscription name or project is wrong. |
| Webhooks in the dead-letter queue | Pub/Sub moves a webhook to `goldman-plaid-dlq` after 5 deliveries that weren't acknowledged, which only happens if the server crashes or is restarted repeatedly while holding it. Look at them with `gcloud pubsub subscriptions pull goldman-plaid-dlq --limit 5 --project goldman-1npo`. They're safe to discard (add `--auto-ack`): a webhook carries no data, and the next sync of the Item fetches everything it announced. |
| `goldman sync` prints `+0 ~0 -0` right after linking | Plaid may still be loading the Item's history. Try again in a few minutes. |
| A scheduled report didn't arrive after the server was down | Missed runs are not made up. Send it by hand: `goldman report daily --period-of YYYY-MM-DD`. |
| `the database is busy; try again` | Another program held a write lock on the database for more than 5 seconds. A long-running `sqlite3` session with an open transaction (`BEGIN` without `COMMIT`) is the usual cause; end it. |
| `The database is at schema version N, newer than this goldman supports` | A newer goldman upgraded the database. Install that version again (see [Installation](#installation)); goldman never downgrades a database. |
| A bank's login window closes without linking | Use a desktop browser and allow pop-ups for the page. Banks that need an OAuth redirect aren't supported (see [Banks that use OAuth](#banks-that-use-oauth)). |

### Get detailed logs

```sh
goldman jobs                               # what the scheduled jobs did
goldman logs --level warning --limit 200   # the server's warnings and errors, from any client
goldman --log-level debug doctor           # debug messages from this command, on stderr
journalctl --user -u goldman-server -f     # on the server, under systemd
```

The server logs at `INFO` by default and keeps debug lines only when it runs with `--log-level debug` (or `GOLDMAN_LOG_LEVEL=debug`); then `goldman logs --level debug` shows them. To set that for the systemd service, add `Environment=GOLDMAN_LOG_LEVEL=debug` in a drop-in, as in [A binary outside /usr/bin](#a-binary-outside-usrbin). Logs never contain secrets: any secret goldman has loaded is replaced by `***`.

## Limitations

- **Banks that need an OAuth redirect can't be linked** where the bank's login can't open in a pop-up (see [Banks that use OAuth](#banks-that-use-oauth)).
- **No Windows service.** Run the server in a terminal or from Task Scheduler (see [On Windows](#on-windows)).
- **Releases are built for x86_64 (amd64) only**, and goldman is not on crates.io (see [Installation](#installation)).
- **Missed scheduled jobs are not made up** (see [Schedules](#schedules)).
- **New transactions aren't instant.** Plaid checks each bank about 1 to 4 times a day, and balances are as fresh as the bank's last report to Plaid (see [How often new transactions arrive](#how-often-new-transactions-arrive)).
- **History is limited.** Balance history starts with the first sync, and `plaid.days_requested` can't change for an Item after linking.
- **Emailed reports have monthly budgets only**, and count a paycheck on the day it was posted, not on its payday (see [Reports](#reports) and [Paydays](#paydays)).
- **PayPal purchases show only the vendor**, not what you bought (see [PayPal](#paypal)).
- **Currencies aren't converted.** Balances not in US dollars are left out of the totals.
- **The desktop app can't import Items** from the Plaid Quickstart; use `goldman link import`.
- **Real-time updates need Google Cloud.** Without credentials, the server's webhook loop keeps retrying and, after 3 failed pulls, clients print a warning after each command (see [Turn on the webhook loop](#turn-on-the-webhook-loop)).
