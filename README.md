# goldman

A personal finance tool for a home server: it pulls your bank and card transactions through Plaid, sorts them into budget categories, and emails you reports and budget alerts.

> Experimental: under active development. One `goldman` binary is both the server, which holds the database, runs scheduled syncs and reports, and syncs as Plaid webhooks arrive, and the command-line client, which reaches the server over HTTPS from any machine on your network. Linux and Windows. A desktop app (`goldman ui`) shows budgets, transactions, analytics, balances, and alerts, and links banks through Plaid. The terminal UI of earlier releases is gone.

## Usage

Run the server on your home server, give each device a token, and connect:

```sh
goldman server
# goldman server listening on https://0.0.0.0:24443
# Certificate fingerprint (SHA-256): 3f9c…

goldman server token add laptop
# Token for 'laptop' (shown only once):
# …

goldman connect myserver      # on the laptop, or on the server itself
# The server at https://myserver:24443 presents a certificate with this SHA-256 fingerprint:
# …
# Trust this server? [y/N]: y
# Connected to https://myserver:24443 as 'laptop' (server goldman X.Y.Z, API v1).
```

Every other command runs on a client and goes through the server. Link your bank and card accounts through Plaid on a local page:

```sh
goldman link
# goldman link (SANDBOX) on http://127.0.0.1:8765/?k=...
# From another machine: ssh -L 8765:127.0.0.1:8765 myserver, then open the URL above.

goldman link list
# ITEM    INSTITUTION          ACCOUNTS               LINKED
# 8RqXyz  First Platypus Bank  Plaid Checking (0000)  2026-11-22
```

Download their transactions:

```sh
goldman sync
# First Platypus Bank: +48 ~0 -0
goldman transactions --limit 1
# DATE        ACCOUNT              AMOUNT  DESCRIPTION  CATEGORY  PENDING
# 2026-11-20  Plaid Credit Card  -$500.00  Tectra Inc
```

Import your Amazon order history (orders, refunds, and digital purchases), so each line item gets its own category. goldman also links each order to the card charge that paid for it, so the purchase counts once:

```sh
goldman import amazon "Your Orders.zip"
# Read 12 rows (importing orders from 2026-01-01 on)
# Order lines: 7 added, 0 updated, 0 unchanged
# Refunds: 1 added, 0 updated, 0 unchanged
# Skipped 4: 3 before the start date, 1 cancelled order
# 8 transactions waiting for classification
# Reconciled: 5 purchases linked ($84.17), 0 ambiguous, 1 order shipment without a charge, 0 Amazon-looking charges without an order
```

PayPal needs no import: it is linked through Plaid like a bank. goldman links each PayPal payment to the card or bank charge that funded it, and counts the purchase once (`goldman reconcile`). It does not see what you bought, only the vendor.

Sort them into transaction categories with a decision model and rules, and review what is left. Each transaction category counts toward one budget category, so you can classify finely (`utility-electric`, `utility-gas`) and still budget broadly (`utilities`):

```sh
goldman budget init
# Created 14 categories
goldman txn-category add hardware shopping
# Added transaction category hardware under shopping
goldman sync
# First Platypus Bank: +0 ~0 -0
goldman review --list
# DATE        ACCOUNT          AMOUNT  DESCRIPTION    ID
# 2026-11-12  Plaid Checking  -$23.10  Acme Hardware  txn-2
goldman categorize txn-2 hardware --rule
# txn-2 -> hardware
```

Set budgets and see where you stand:

```sh
goldman budget set groceries 600 --period month --now
goldman budget status
# CATEGORY       CAP  SPENT  REMAINING  USED
# groceries  $600.00  $0.00    $600.00    0%
```

Get an email when a budget passes 50%, 80%, or 100%, or a single charge is over $250. `goldman sync` sends them; to check by hand:

```sh
goldman alerts check
# Sent 1 alert:
#   dining at 1033% of $50 (2026-11)
```

The server syncs every few hours, sends the daily to annual reports, and backs up the database on the schedule in `config.toml`. With the Google Cloud setup in the user guide, it also syncs as soon as Plaid announces new transactions.

See what repeats, and check that the setup is healthy:

```sh
goldman recurring    # subscriptions and bills Plaid found, with a monthly total
goldman doctor       # the server's config, secrets, database, Items, SMTP, and Pub/Sub; then this client
```

See the [user guide](docs/user-guide.md) for setup and everything that works today.

## Install

Download the `.deb`, `.tar.gz`, or Windows `.zip` from the [latest release](https://github.com/1npo/goldman/releases/latest), or build it with [Rust](https://rustup.rs):

```sh
sudo apt install ./goldman_X.Y.Z_amd64.deb            # Debian, Ubuntu, with the app
sudo apt install ./goldman-headless_X.Y.Z_amd64.deb   # a server: no app, no webview
cargo install --locked --git https://github.com/1npo/goldman goldman   # Linux needs build packages first
```

Building on Linux needs a C compiler, `make`, `perl`, and, for the desktop app, WebKitGTK and xdo. The [user guide](docs/user-guide.md#installation) covers each way to install, those packages, and setting up the server.

## Goals and status

goldman is built for one household on one home server. It stores data locally in SQLite and does not try to be a hosted or multi-user service.
Status: experimental. Maintained by Nick OMalley as a solo hobby project.

## Documentation

For users, in the [user guide](docs/user-guide.md):

- [Overview](docs/user-guide.md#overview)
- [Installation](docs/user-guide.md#installation)
- [Server and clients](docs/user-guide.md#server-and-clients)
- [Linking accounts](docs/user-guide.md#linking-accounts)
- [Syncing transactions](docs/user-guide.md#syncing-transactions)
- [Importing Amazon orders](docs/user-guide.md#importing-amazon-orders)
- [How Amazon and PayPal purchases are reconciled](docs/user-guide.md#how-amazon-and-paypal-purchases-are-reconciled)
- [Budgets](docs/user-guide.md#budgets)
- [Categorizing transactions](docs/user-guide.md#categorizing-transactions)
- [Real-time updates](docs/user-guide.md#real-time-updates)
- [Running on a server](docs/user-guide.md#running-on-a-server)
- [Querying your data](docs/user-guide.md#querying-your-data)
- [Configuration](docs/user-guide.md#configuration)
- [Reference](docs/user-guide.md#reference)

For contributors, in the [developer guide](docs/developer-guide.md):

- [Getting started](docs/developer-guide.md#getting-started)
- [How to make changes](docs/developer-guide.md#how-to-make-changes)
- [Testing](docs/developer-guide.md#testing)
- [Code conventions](docs/developer-guide.md#code-conventions)

## License

MIT. See [LICENSE](LICENSE).
