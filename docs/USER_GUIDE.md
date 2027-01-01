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
- [Getting started](#getting-started)
- [Running it](#running-it)
  - [Commands that work differently from a client](#commands-that-work-differently-from-a-client)
- [Safe test run](#safe-test-run)
- [The desktop app](#the-desktop-app)
  - [Open it](#open-it)
  - [Connect it](#connect-it)
- [Linking accounts](#linking-accounts)
  - [Before you start](#before-you-start)
  - [Open the Link page](#open-the-link-page)
  - [Link an account](#link-an-account)
- [Syncing transactions](#syncing-transactions)
  - [Run a sync](#run-a-sync)
  - [See your transactions](#see-your-transactions)
  - [When an Item needs attention](#when-an-item-needs-attention)
- [Importing Amazon orders](#importing-amazon-orders)
- [How Amazon and PayPal purchases are reconciled](#how-amazon-and-paypal-purchases-are-reconciled)
- [Budgets](#budgets)
  - [Concepts](#concepts)
  - [Set up categories](#set-up-categories)
  - [Set and change a budget](#set-and-change-a-budget)
  - [See where you stand](#see-where-you-stand)
  - [Refunds](#refunds)
  - [End a budget or archive a category](#end-a-budget-or-archive-a-category)
- [Categorizing transactions](#categorizing-transactions)
  - [Review what is left](#review-what-is-left)
  - [Correct a category](#correct-a-category)
- [Reports](#reports)
- [Alerts](#alerts)
- [Real-time updates](#real-time-updates)
- [Running on a server](#running-on-a-server)
- [Querying your data](#querying-your-data)
- [Configuration](#configuration)
- [Secrets](#secrets)
- [Reference](#reference)
- [Troubleshooting](#troubleshooting)
  - [Cannot connect to the server](#cannot-connect-to-the-server)
  - [Server certificate errors](#server-certificate-errors)
  - [Pub/Sub pull errors](#pubsub-pull-errors)
  - [Dead-letter webhooks](#dead-letter-webhooks)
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

| What goldman does | Commands |
|---|---|
| Links accounts | `goldman link` |
| Downloads their transactions | `goldman sync`, `goldman transactions` |
| Lists the subscriptions Plaid finds | `goldman recurring` |
| Manages categories and budgets | `goldman budget` |
| Imports Amazon order history | `goldman import amazon` |
| Sorts transactions into categories with rules and a decision model | `goldman rules`, `goldman review` |
| Emails reports | `goldman report` |
| Emails budget and large-charge alerts | `goldman alerts` |

With a small Google Cloud setup, goldman also syncs each Item as soon as Plaid announces new transactions (see [Real-time updates](user-guide/real-time-updates.md#real-time-updates)).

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

Both packages install:

- `/usr/bin/goldman`;
- the systemd user unit `/usr/lib/systemd/user/goldman-server.service`, which is not enabled (see [Running on a server](user-guide/running-on-a-server.md#running-on-a-server)).

The `goldman` package also installs WebKitGTK (through its dependencies), a menu entry, **goldman**, which opens the app, and its icon.

The two packages replace each other: installing one removes the other.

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

Install the new version the same way, then restart the server so it runs it: `systemctl --user restart goldman-server`.

A client and a server of different versions work together as long as the API version (`api v2`) matches:

- If only the versions differ, commands print a one-line note.
- If the API versions differ, the client refuses and says which side to upgrade.

| Installed with | Uninstall |
|---|---|
| `.deb` | `sudo apt remove goldman` (or `goldman-headless`) |
| archive | delete the `goldman` program |
| cargo | `cargo uninstall goldman` |

Uninstalling leaves your configuration, database, and token store in place (see [Files](user-guide/configuration.md#files)).

## Server and clients

To set up a server and connect devices to it, see [Server and clients](user-guide/server-and-clients.md):

- [Set up the server](user-guide/server-and-clients.md#set-up-the-server)
- [Give each device a token](user-guide/server-and-clients.md#give-each-device-a-token)
- [Connect a client](user-guide/server-and-clients.md#connect-a-client)
- [Switch servers or replace the token](user-guide/server-and-clients.md#switch-servers-or-replace-the-token)
- [Check the connection](user-guide/server-and-clients.md#check-the-connection)
- [Manage device tokens](user-guide/server-and-clients.md#manage-device-tokens)
- [Disconnect a device](user-guide/server-and-clients.md#disconnect-a-device)

### How it fits together

```text
client (laptop) ──┐
client (desktop) ─┼── HTTPS, device token ──▶ goldman server ──▶ database, token store, Plaid, email
client (server) ──┘
```

`goldman server` (also `goldman listen`) runs everything that needs your secrets or your data, in one process:

- the HTTPS API that every other command uses, on port 24443;
- the scheduled jobs: sync, reports, backup (see [Schedules](user-guide/running-on-a-server.md#schedules));
- the webhook loop that syncs an Item as soon as Plaid announces new transactions (see [Real-time updates](user-guide/real-time-updates.md#real-time-updates)).

Every other command is a client, even on the server's own machine. A client holds no secrets and no data: only the server's address, the server certificate's fingerprint, and a device token. Plaid secrets never leave the server.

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

Next, [set up your real server](user-guide/server-and-clients.md#set-up-the-server) and follow the [recipes](#safe-test-run), starting with [linking accounts](#linking-accounts) in Plaid's sandbox.

## Running it

```sh
goldman [OPTIONS] [COMMAND]
```

`--config PATH` and `--log-level LEVEL` go before or after the command. With no command, goldman opens the desktop app where there is a desktop, and otherwise prints its help. See the [command reference](user-guide/reference.md#reference) for every command and option.

| Where | Example | What differs |
|---|---|---|
| Terminal (client) | `goldman budget status` | Needs a [connection to a server](user-guide/server-and-clients.md#connect-a-client). |
| Desktop app | `goldman ui` | Uses the same connection as the command line. See [The desktop app](#the-desktop-app). |
| Server | `goldman server` | Holds the data and secrets. To keep it running, see [Running on a server](user-guide/running-on-a-server.md#running-on-a-server). |
| Script or pipe (stdin isn't a terminal) | `goldman review --list` | See the list below the table. |
| Windows | `goldman.exe server` | No service support; see [On Windows](user-guide/running-on-a-server.md#on-windows). |

In a script or pipe:

- `review` prints the queue instead of asking.
- `connect` reads the token as a plain line.
- `link import` and `link remove` still ask to confirm, so pass `--yes`.
- `budget list`, `budget history`, `budget status`, and `recurring` take `--json`.

### Commands that work differently from a client

Most commands behave the same wherever you run them. These differ because the data lives on the server:

| Command | From a client |
|---|---|
| `goldman link` | Opens the Link page on the client machine; the page calls the server. See [Open the Link page](#open-the-link-page). |
| `goldman import amazon FILE` | Reads `FILE` on the client and sends the orders in it; the server imports them. |
| `goldman db path` | Prints the database's path on the server. |
| `goldman db shell` | On the server machine, the `sqlite3` shell on the database. Elsewhere, a read-only SQL prompt whose statements the server runs. See [With goldman db shell](user-guide/querying-your-data.md#with-goldman-db-shell). |
| `goldman db backup` | The server makes the copies, in a folder on the server. `--download FILE` also copies the database to `FILE` on the client. |
| `goldman config show` | The server's configuration, then the client's. |
| `goldman doctor` | The server's checks, then the client's. |
| `goldman alerts list` | Times are shown in the client's `timezone`. |

The server's configuration decides the rest: its Plaid environment, database, time zone for budget periods, and email setup. Setting `PLAID_ENV` or `GOLDMAN_DATABASE` on a client doesn't change what the server uses.

## Safe test run

Try things in Plaid's `sandbox` environment (the default), which has fake data and its own database (see [Sandbox and production data](user-guide/syncing.md#sandbox-and-production-data)). Email still goes to your real `email.to` addresses there.

These options show what would happen and change nothing:

| Command | What it shows |
|---|---|
| `goldman report monthly --dry-run --out FILE` | Writes the report's HTML to `FILE`; sends and records nothing. Works for every report kind. |
| `goldman alerts check --dry-run` | The alerts it would send; sends and records nothing. |
| `goldman reclassify --dry-run` | How many transactions it would examine and move; the decision model isn't asked. |
| `goldman reconcile --dry-run` | The links it would make; add `--verbose` for the unmatched rows. |
| `goldman import amazon "Your Orders.zip" --dry-run` | The order lines and refunds it would add or update. |

`goldman rules test TEXT` and `goldman review --list` only read. `goldman link import` and `goldman link remove` ask to confirm first; answer `n` to change nothing.

**Other commands act at once.** In particular:

- `sync`, `categorize`, `review`, `reclassify`, `rules apply`, and `txn-category assign` can send alert emails.
- `report` (without `--dry-run`), `alerts check` (without `--dry-run`), `email test`, and `alerts test` send email.
- `items set-webhook` and `link remove` change things at Plaid.
- `db backup` deletes copies beyond `--keep`.

## The desktop app

How to use `goldman ui`. [Screenshots](user-guide/screenshots.md) show each page.

Each view, the keyboard shortcuts and the theme are in [The desktop app](user-guide/desktop-app.md): 

- [Find your way around](user-guide/desktop-app.md#find-your-way-around)
- [The Budgets view](user-guide/desktop-app.md#the-budgets-view)
- [The Transactions view](user-guide/desktop-app.md#the-transactions-view)
- [The Analytics view](user-guide/desktop-app.md#the-analytics-view)
- [The Balances view](user-guide/desktop-app.md#the-balances-view)
- [The Categories view](user-guide/desktop-app.md#the-categories-view)
- [The Rules view](user-guide/desktop-app.md#the-rules-view)
- [The Alerts view](user-guide/desktop-app.md#the-alerts-view)
- [The Institutions view](user-guide/desktop-app.md#the-institutions-view)
- [System](user-guide/desktop-app.md#system)
- [About](user-guide/desktop-app.md#about)
- [Keyboard shortcuts](user-guide/desktop-app.md#keyboard-shortcuts)
- [Change a shortcut](user-guide/desktop-app.md#change-a-shortcut)
- [Theme](user-guide/desktop-app.md#theme)

For keyboard, large text, and screen reader support, see [Accessibility](user-guide/accessibility.md).

### Open it

```sh
goldman ui
```

Plain `goldman` opens it too when there is a desktop to show it on, and prints the help otherwise. There is a desktop:

- on Linux, when `DISPLAY` or `WAYLAND_DISPLAY` is set;
- on Windows, always.

`--config PATH` works as for every command. A build without the app (the `goldman-headless` package, or `--no-default-features`) answers `goldman ui` with `error: This build of goldman has no UI; install the goldman build with the UI (the goldman package, not goldman-headless).`

### Connect it

On a machine that isn't connected yet, the app opens on **Connect**, which takes the same three steps as [`goldman connect`](user-guide/server-and-clients.md#connect-a-client):

1. **Find the server.** It lists the servers that answer on the LAN; pick one, or type its address (`myserver`, `myserver:24443`, or `https://192.168.1.5:24443`).
2. **Check its certificate.** Compare the fingerprint with the one `goldman server fingerprint` prints on the server, and choose **Continue**.
3. **Give a device token** made on the server with `goldman server token add DEVICE`. **Show** reveals what you typed.

The app saves the connection where `goldman connect` does, so a machine connected either way is connected for both. To switch servers, open **System** (under **Configuration** in the sidebar) and choose **Change servers**; see [Switch servers or replace the token](user-guide/server-and-clients.md#switch-servers-or-replace-the-token) for what happens to the old token. To stop using a server, see [Disconnect a device](user-guide/server-and-clients.md#disconnect-a-device).

## Linking accounts

goldman reads your accounts through [Plaid](https://plaid.com). Each bank or card login you link becomes an Item. Link from either of these:

- the desktop app's [Institutions view](user-guide/desktop-app.md#the-institutions-view);
- a small web page that `goldman link` serves on the machine you run it on, at `127.0.0.1`, so nothing is exposed to your network.

The page talks to the server, which holds the Plaid secrets and stores the new Item.

More in [Linking accounts](user-guide/linking-accounts.md):

- [Fix a login](user-guide/linking-accounts.md#fix-a-login)
- [Remove an account](user-guide/linking-accounts.md#remove-an-account)
- [Import Items from the Plaid Quickstart](user-guide/linking-accounts.md#import-items-from-the-plaid-quickstart)
- [Banks that use OAuth](user-guide/linking-accounts.md#banks-that-use-oauth)
- [Where tokens are stored](user-guide/linking-accounts.md#where-tokens-are-stored)

### Before you start

You need a Plaid account and its keys from the [Plaid dashboard](https://dashboard.plaid.com/developers/keys): a client ID and a secret for the environment you want.

| Environment | What it links | Logins |
|---|---|---|
| `sandbox` (default) | Plaid's test institutions, with fake data | `user_good` / `pass_good`; one-time code `123456` |
| `production` | Your real accounts (needs production access approved by Plaid) | Your real bank logins |

The server needs both keys (see [Secrets](user-guide/configuration.md#secrets)). With them in [`pass`](https://www.passwordstore.org/) as `plaid/client_id`, `plaid/secret_sandbox`, and `plaid/secret`, the server's `config.toml` has:

```toml
[plaid]
environment = "sandbox"

[secrets]
plaid-client-id = "pass:plaid/client_id"
plaid-secret = "pass:plaid/secret_sandbox"
```

Sandbox and production use different secrets. To switch to production, set `environment = "production"` and `plaid-secret = "pass:plaid/secret"`, then restart the server.

Plaid can limit how many Items your account creates, and every Item is billed. Don't link the same bank twice: use [Fix a login](user-guide/linking-accounts.md#fix-a-login) instead of relinking.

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

The server saves the link to its [token entry](user-guide/linking-accounts.md#where-tokens-are-stored) as soon as Plaid confirms it, then looks up the full account names. The new Item appears in the list.

If the institution is already linked with some of the same accounts, the page asks what to do:

| Choice | Effect |
|---|---|
| **Fix the existing link** (recommended) | Opens the existing Item's login instead. Nothing new is linked. |
| **Replace it** | Saves the new Item, then removes the old one at Plaid and from the token entry. The new Item takes over its accounts (see [Linking a bank again](user-guide/syncing.md#linking-a-bank-again)). |
| **Cancel** | Nothing is saved. |

If the server can't write the token entry right after linking (for example, its password store is locked), the page says so and names the Item: `The account was linked at Plaid (Item <item_id>) but the token store could not be written: ... Remove the Item at Plaid and link again.`

The Item exists at Plaid and is billed, but goldman never shows or logs its access token. To recover:

1. Remove the Item in the Plaid dashboard.
2. Unlock the store (`encamp secrets unlock` on the server).
3. Link the account again.

## Syncing transactions

`goldman sync` asks the server to download what changed since the last sync for every linked Item in its environment:

- new transactions;
- changed ones;
- ones the bank removed.

It also saves a reading of each account's balances (see [Balances](user-guide/syncing.md#balances)). If that call fails, the sync still stores the transactions and logs a warning.

goldman keeps one position (a cursor) per Item and saves it in the same database transaction as the changes, so an interrupted sync loses nothing and running it again is always safe.

The server syncs on its own every four hours (see [Schedules](user-guide/running-on-a-server.md#schedules)), and at once when Plaid announces new transactions if [real-time updates](user-guide/real-time-updates.md#real-time-updates) are set up. Run `goldman sync` when you want fresh data now. The server needs the Plaid secrets and its password store unlocked to read the access tokens.

More in [Syncing transactions](user-guide/syncing.md):

- [How often new transactions arrive](user-guide/syncing.md#how-often-new-transactions-arrive)
- [Subscriptions and repeating charges](user-guide/syncing.md#subscriptions-and-repeating-charges)
- [Pending and posted transactions](user-guide/syncing.md#pending-and-posted-transactions)
- [Linking a bank again](user-guide/syncing.md#linking-a-bank-again)
- [Balances](user-guide/syncing.md#balances)
- [Sandbox and production data](user-guide/syncing.md#sandbox-and-production-data)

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

- Amounts are as your bank statement shows them: purchases negative, deposits and refunds positive.
- `DATE` is the day the purchase was made when the bank reports it, else the day it posted. It is also the day that decides which budget period a transaction counts in.
- `--since YYYY-MM-DD` and `--account NAME` narrow the list.
- Removed transactions are not shown.

For anything more, query the database (see [Querying your data](user-guide/querying-your-data.md#querying-your-data)).

### When an Item needs attention

```text
First Platypus Bank: needs a new login; run goldman link and choose Fix login
```

The bank wants you to log in again (a changed password, expired consent). goldman records this and syncs the other Items. To fix it:

1. Run `goldman link`.
2. Choose Fix login for that Item (see [Fix a login](user-guide/linking-accounts.md#fix-a-login)).
3. Run `goldman sync` again.

With [real-time updates](user-guide/real-time-updates.md#real-time-updates) set up, you also get an email when this happens, and when Plaid warns that a connection will expire soon (see [What the server does with each webhook](user-guide/real-time-updates.md#what-the-server-does-with-each-webhook)).

Any other failure prints `<institution>: failed: <reason>` and the rest still sync. `goldman sync` exits 1 if any Item failed.

## Importing Amazon orders

Import your order history, in the desktop app or with `goldman import amazon`, so that each item gets its own category: [Importing Amazon orders](user-guide/amazon-and-paypal.md#importing-amazon-orders).

## How Amazon and PayPal purchases are reconciled

A purchase counts once, though the store and the card both report it: [How Amazon and PayPal purchases are reconciled](user-guide/amazon-and-paypal.md#how-amazon-and-paypal-purchases-are-reconciled).

## Budgets

### Concepts

- **Budget category:** a bucket such as groceries that budgets, alerts, and reports add up. Names are unique ignoring case. Transactions reach it through their [transaction category](user-guide/categorizing.md#two-levels-transaction-categories-and-budget-categories). Categories that aren't spending (income, transfers, credit-card-payments) are marked *no spend* and left out of totals.
- **Budget:** a cap for one budget category over a period: `week`, `month`, `quarter`, or `year`. A category has one budget at a time.
- **Version:** changing a budget never edits the old one. It adds a version with an *effective date*, and `goldman budget history` lists them all.
- **Effective date:** a version applies to a whole period, chosen by the period's first day. A version effective on 15 November applies from December, because November began before it.
  - By default a new version starts with the next period.
  - `--now` starts it with the current one.
  - `--effective YYYY-MM-DD` picks a date.
  - If two versions share a date, the one added last wins.
- **Thresholds:** the shares of a cap (`0.5,0.8,1`) at which alerts are sent. Without `--thresholds` a budget uses `alerts.thresholds` from the config. See [Alerts](user-guide/alerts.md#alerts).
- **Week start:** weeks begin on the server config's `week_start` (Monday by default).

### Set up categories

These are budget categories. Create the default set, once:

```sh
goldman budget init
# Created 14 categories
```

It makes these budget categories: groceries, dining, transport, shopping, utilities, housing, health, entertainment, travel, subscriptions, income, transfers, credit-card-payments, and uncategorized.

- Income, transfers, and credit-card-payments don't count toward spending.
- It makes no transaction categories: add your own under these with `goldman txn-category add`.
- `--with-txn-categories` also gives each budget category a transaction category of the same name.
- Running it again adds only what's missing.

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

A refund linked to its purchase takes back what the purchase added to its budget. Say `shopping` is at $100 and you spend $15 at Amazon: it goes to $115. Return the item, and once the refund is linked `shopping` is at $100 again.

- The refund counts in the purchase's month, even if the money came back later.
- It no longer counts as income, whatever its own category is.

goldman links a refund by itself, after each sync and import, when there is no doubt:

- an Amazon refund to the line of its order;
- a refund to the only purchase from the same merchant for the same amount in the 90 days before it.

Link the others in the desktop app (`Shift+L` in [Transactions](user-guide/desktop-app.md#the-transactions-view)), and undo a link with `U`; a link undone is not made again. Both must have posted. A refund that isn't linked counts under its own category.

### End a budget or archive a category

```sh
goldman budget end groceries
# groceries: budget ends 2026-12-01
goldman budget category archive Pets
# Archived Pets
```

- `end` stops the budget from the start of the next period (or `--effective DATE`).
- Archiving hides a category from `goldman budget category list` and from status. It is refused:
  - while the category has a budget, unless you pass `--force`, which ends the budget first;
  - while transaction categories still belong to it: move them with `goldman txn-category assign` or archive them first.

`goldman budget category restore Pets` brings an archived category back, without the budget it had. Restore its transaction categories after it, with `goldman txn-category restore NAME`.

## Categorizing transactions

Every new transaction gets a transaction category, and through it a budget category, so budgets and reports have something to add up. Every sync does this right after it downloads, and `goldman sync` prints one more line:

```sh
goldman sync
# First Platypus Bank: +48 ~0 -0
# Categorized 48: 40 rule, 5 decision model, 3 need a category
```

You need budget categories (`goldman budget init`) and transaction categories under them (`goldman txn-category add`) first. For rules from Plaid's own categories, `goldman rules init` needs transaction categories named like the default budget categories, which `goldman budget init --with-txn-categories` makes.

More in [Categorizing transactions](user-guide/categorizing.md):

- [Two levels: transaction categories and budget categories](user-guide/categorizing.md#two-levels-transaction-categories-and-budget-categories)
- [How a category is chosen](user-guide/categorizing.md#how-a-category-is-chosen)
- [Rules](user-guide/categorizing.md#rules)
- [Run the pipeline again](user-guide/categorizing.md#run-the-pipeline-again)
- [What is sent to the decision model](user-guide/categorizing.md#what-is-sent-to-the-decision-model)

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

After you pick a number, goldman offers `Create a rule? merchant = "Trader Joe's" -> groceries [y/N/e(dit)]`.

- `y` saves the rule and applies it to the rest of the queue.
- `e` lets you change the pattern and match kind first.
- If the server refuses the rule, goldman says `Rule not added: ...` and keeps the category you picked.

When input isn't a terminal, `review` prints the list instead; `--interactive` walks the queue anyway (for scripts), and `--list` always prints it.

### Correct a category

```sh
goldman categorize txn-2 shopping --rule
# txn-2 -> shopping
# Added rule 17: merchant 'Acme Hardware' -> shopping
```

The transaction id is in `goldman review --list` and the `v_transactions` view. A corrected transaction category is never replaced by rules or the decision model. `--rule` also adds a rule for that merchant.

## Reports

Emailed summaries of spending are in [Reports](user-guide/reports.md):

- [What a report contains](user-guide/reports.md#what-a-report-contains)
- [Preview a report](user-guide/reports.md#preview-a-report)
- [Send a report](user-guide/reports.md#send-a-report)
- [Email setup](user-guide/reports.md#email-setup)

## Alerts

Emails about budgets and large charges are in [Alerts](user-guide/alerts.md):

- [Budget alerts](user-guide/alerts.md#budget-alerts)
- [Large-charge alerts](user-guide/alerts.md#large-charge-alerts)
- [When alerts are checked](user-guide/alerts.md#when-alerts-are-checked)
- [Check and list alerts](user-guide/alerts.md#check-and-list-alerts)

## Real-time updates

To sync as soon as Plaid announces new transactions, see [Real-time updates](user-guide/real-time-updates.md):

- [How it works](user-guide/real-time-updates.md#how-it-works)
- [Set up webhooks](user-guide/real-time-updates.md#set-up-webhooks)
- [Check that webhooks arrive](user-guide/real-time-updates.md#check-that-webhooks-arrive)
- [Turn on the webhook loop](user-guide/real-time-updates.md#turn-on-the-webhook-loop)
- [What the server does with each webhook](user-guide/real-time-updates.md#what-the-server-does-with-each-webhook)
- [Latency](user-guide/real-time-updates.md#latency)

## Running on a server

To keep the server running, schedule its jobs and back it up, see [Running on a server](user-guide/running-on-a-server.md):

- [Run it with systemd](user-guide/running-on-a-server.md#run-it-with-systemd)
- [A binary outside /usr/bin](user-guide/running-on-a-server.md#a-binary-outside-usrbin)
- [Schedules](user-guide/running-on-a-server.md#schedules)
- [See and change the schedule](user-guide/running-on-a-server.md#see-and-change-the-schedule)
- [See what ran](user-guide/running-on-a-server.md#see-what-ran)
- [Day to day](user-guide/running-on-a-server.md#day-to-day)
- [Check the setup](user-guide/running-on-a-server.md#check-the-setup)
- [Back up the database](user-guide/running-on-a-server.md#back-up-the-database)
- [On Windows](user-guide/running-on-a-server.md#on-windows)

## Querying your data

To query the database yourself, see [Querying your data](user-guide/querying-your-data.md):

- [The database](user-guide/querying-your-data.md#the-database)
- [With goldman db shell](user-guide/querying-your-data.md#with-goldman-db-shell)
- [With sqlite3](user-guide/querying-your-data.md#with-sqlite3)
- [With Datasette](user-guide/querying-your-data.md#with-datasette)
- [With DuckDB](user-guide/querying-your-data.md#with-duckdb)
- [Backups](user-guide/querying-your-data.md#backups)
- [Views](user-guide/querying-your-data.md#views)

## Configuration

Files, precedence, an example `config.toml` and every key are in [Configuration](user-guide/configuration.md#configuration).

## Secrets

Every secret and where to set it: [Secrets](user-guide/configuration.md#secrets).

## Reference

Every command and environment variable is in the [command reference](user-guide/reference.md).

## Troubleshooting

| Message or symptom | Cause and fix |
|---|---|
| `error: This machine is not connected to a goldman server. Run goldman connect.` | This machine has no `[client]` table or no `client-token`. See [Connect a client](user-guide/server-and-clients.md#connect-a-client). |
| `No goldman server answered on the LAN` from `goldman connect` | The server isn't running, is bound to a loopback address, or multicast DNS doesn't cross your network. Give the address: `goldman connect myserver:24443`. |
| `The server refused the token`, or `device token` fails in `goldman doctor` | The token was revoked or mistyped. On the server, run `goldman server token revoke DEVICE` and `goldman server token add DEVICE`, then `goldman connect` again on the device. |
| `error: A valid device token is required` | This device's token was revoked. Add a new one on the server and run `goldman connect` again. |
| `Unable to delete the token on the goldman vX.Y.Z server at ...`, on connecting elsewhere or disconnecting (without the version when this device never reached that server) | The server that issued the old token couldn't be reached or failed. Run the shown `goldman server token revoke` command on that server. See [Disconnect a device](user-guide/server-and-clients.md#disconnect-a-device). |
| A command says `Cannot reach the server at ...`, or `... presented a certificate that does not match the one this machine trusts` | See [Cannot connect to the server](#cannot-connect-to-the-server). |
| `error: Cannot use the server certificate: ...` when the server starts | A certificate or key file is missing or bad. See [Server certificate errors](#server-certificate-errors). |
| `The server speaks API vN and this client speaks API vM` | The client and server are too far apart in version. Upgrade the side the message names. |
| `note: the server runs goldman X.Y.Z and this client X.Y.Z` | Not an error: the command still ran. Upgrade the older one when convenient. |
| `error: Invalid configuration:` followed by a list | Each line names the file and the key, for example `/home/you/.config/goldman/config.toml: link.port must be between 1 and 65535 (got 0)`. Fix every listed key; goldman reports them all at once. |
| `unknown key plaid.clientid` | The key is misspelled or in the wrong table. Compare it with [Config keys](user-guide/configuration.md#config-keys). |
| `schedule.report-daily must be "HH:MM" or "off"` when the server starts | Fix the value in `[schedule]` (see [Schedule keys](user-guide/configuration.md#schedule-keys)). |
| `alerts.single_charge_over must be a string such as "250.00"` | Quote the amount. goldman never reads money from TOML numbers, so it cannot pick up a rounding error. |
| `plaid.secret looks like a secret` | Move the value out of `config.toml`: into its environment variable, or into `pass` with a `[secrets]` entry naming it (see [Secrets](user-guide/configuration.md#secrets)). If the key is not a secret, it is still not a valid key: check the spelling. |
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
| The journal shows `No Google Cloud credentials. ...; pulling again in 60 s` every minute | The webhook loop has no credentials. Set up [real-time updates](user-guide/real-time-updates.md#turn-on-the-webhook-loop), or ignore the warning: everything else works. |
| Every command ends with `warning: the server cannot pull webhooks from Pub/Sub (...)` | The command still ran. The webhook loop has failed 3 or more pulls in a row, or stopped; the message gives the reason. See [Turn on the webhook loop](user-guide/real-time-updates.md#turn-on-the-webhook-loop). A server with no Google Cloud credentials shows this too. |
| `Pub/Sub pull on projects/.../subscriptions/goldman-plaid failed: PERMISSION_DENIED: ...` or `NOT_FOUND` | The key, its role, or the subscription name is wrong. See [Pub/Sub pull errors](#pubsub-pull-errors). |
| Webhooks in the dead-letter queue | The server didn't acknowledge them. They're safe to discard. See [Dead-letter webhooks](#dead-letter-webhooks). |
| `goldman sync` prints `+0 ~0 -0` right after linking | Plaid may still be loading the Item's history. Try again in a few minutes. |
| A scheduled report didn't arrive after the server was down | Missed runs are not made up. Send it by hand: `goldman report daily --period-of YYYY-MM-DD`. |
| `the database is busy; try again` | Another program held a write lock on the database for more than 5 seconds. A long-running `sqlite3` session with an open transaction (`BEGIN` without `COMMIT`) is the usual cause; end it. |
| `The database is at schema version N, newer than this goldman supports` | A newer goldman upgraded the database. Install that version again (see [Installation](#installation)); goldman never downgrades a database. |
| A bank's login window closes without linking | Use a desktop browser and allow pop-ups for the page. Banks that need an OAuth redirect aren't supported (see [Banks that use OAuth](user-guide/linking-accounts.md#banks-that-use-oauth)). |

### Cannot connect to the server

For `Cannot reach the server at ...` and `... presented a certificate that does not match the one this machine trusts`:

- Check that `goldman server` is running and that port 24443 is open on the server's firewall.
- If the server's certificate was replaced (deleted, or the server moved to a new machine), run `goldman connect` again on every client.
- A server bound to `127.0.0.1` can refuse `localhost`: connect to `127.0.0.1`.

### Server certificate errors

`error: Cannot use the server certificate: ...` means `server-cert.pem` or `server-key.pem` is missing, unreadable, or damaged, or the two don't belong together. The message names the file at fault, or both when they don't work together. The server changed neither file.

- **With a backup:** restore the file.
- **Without one:** delete both, start the server, and run `goldman connect` again on every client.

### Pub/Sub pull errors

The message starts `Pub/Sub pull on projects/.../subscriptions/goldman-plaid failed:`.

- **`PERMISSION_DENIED`:** the `gcp-home-key` isn't the `goldman-home` key, or `goldman-home` lost `roles/pubsub.subscriber` on the subscription. Check with `gcloud pubsub subscriptions get-iam-policy goldman-plaid --project goldman-1npo`.
- **`NOT_FOUND`:** the subscription name or project is wrong.

### Dead-letter webhooks

Pub/Sub moves a webhook to `goldman-plaid-dlq` after 5 deliveries that weren't acknowledged, which only happens if the server crashes or is restarted repeatedly while holding it.

- Look at them with `gcloud pubsub subscriptions pull goldman-plaid-dlq --limit 5 --project goldman-1npo`.
- They're safe to discard (add `--auto-ack`): a webhook carries no data, and the next sync of the Item fetches everything it announced.

### Get detailed logs

```sh
goldman jobs                               # what the scheduled jobs did
goldman logs --level warning --limit 200   # the server's warnings and errors, from any client
goldman --log-level debug doctor           # debug messages from this command, on stderr
journalctl --user -u goldman-server -f     # on the server, under systemd
```

The server logs at `INFO` by default and keeps debug lines only when it runs with `--log-level debug` (or `GOLDMAN_LOG_LEVEL=debug`); then `goldman logs --level debug` shows them.

To set that for the systemd service, add `Environment=GOLDMAN_LOG_LEVEL=debug` in a drop-in, as in [A binary outside /usr/bin](user-guide/running-on-a-server.md#a-binary-outside-usrbin).

Logs never contain secrets: any secret goldman has loaded is replaced by `***`.

## Limitations

- **Banks that need an OAuth redirect can't be linked** where the bank's login can't open in a pop-up (see [Banks that use OAuth](user-guide/linking-accounts.md#banks-that-use-oauth)).
- **No Windows service.** Run the server in a terminal or from Task Scheduler (see [On Windows](user-guide/running-on-a-server.md#on-windows)).
- **Releases are built for x86_64 (amd64) only**, and goldman is not on crates.io (see [Installation](#installation)).
- **Missed scheduled jobs are not made up** (see [Schedules](user-guide/running-on-a-server.md#schedules)).
- **New transactions aren't instant.** Plaid checks each bank about 1 to 4 times a day, and balances are as fresh as the bank's last report to Plaid (see [How often new transactions arrive](user-guide/syncing.md#how-often-new-transactions-arrive)).
- **History is limited.** Balance history starts with the first sync, and `plaid.days_requested` can't change for an Item after linking.
- **Emailed reports have monthly budgets only**, and count a paycheck on the day it was posted, not on its payday (see [Reports](user-guide/reports.md#reports) and [Paydays](user-guide/desktop-app.md#paydays)).
- **PayPal purchases show only the vendor**, not what you bought (see [PayPal](user-guide/amazon-and-paypal.md#paypal)).
- **Currencies aren't converted.** Balances not in US dollars are left out of the totals.
- **The desktop app can't import Items** from the Plaid Quickstart; use `goldman link import`.
- **Real-time updates need Google Cloud.** Without credentials, the server's webhook loop keeps retrying and, after 3 failed pulls, clients print a warning after each command (see [Turn on the webhook loop](user-guide/real-time-updates.md#turn-on-the-webhook-loop)).
