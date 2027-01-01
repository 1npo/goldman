# goldman

A personal finance tool for a home server: it pulls your bank and card transactions through Plaid, sorts them into budget categories, and emails you reports and budget alerts. It runs on Linux and Windows, with a command-line client and a desktop app, for one household.

| Day | Dusk | Night |
| --- | --- | --- |
| ![The desktop app's Budgets page in the day theme](docs/images/budgets-day.png) | ![The desktop app's Budgets page in the dusk theme](docs/images/budgets-dusk.png) | ![The desktop app's Budgets page in the night theme](docs/images/budgets-night.png) |

[More screenshots](docs/user-guide/screenshots.md)

## Usage

[Install goldman](#install) first. To link accounts, the server needs your [Plaid](https://plaid.com/docs/) credentials, as `PLAID_CLIENT_ID` and `PLAID_SECRET` or through [`[secrets]`](docs/user-guide/configuration.md#secrets).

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
# Connected to https://myserver:24443 as 'laptop' (server goldman X.Y.Z, API v2).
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

Set budgets and see where you stand:

```sh
goldman budget set groceries 600 --period month --now
goldman budget status
# CATEGORY    BUDGET  SPENT  REMAINING  USED
# groceries  $600.00  $0.00    $600.00    0%
```

Get an email when a budget passes 50%, 80%, or 100%, or a single charge is over $250. `goldman sync` sends them; to check by hand:

```sh
goldman alerts check
# Sent 1 alert:
#   dining at 1033% of $50 (2026-11)
```

goldman also:

- [imports your Amazon order history](docs/user-guide/amazon-and-paypal.md#importing-amazon-orders), so each item gets its own category;
- [counts a PayPal or Amazon purchase once](docs/user-guide/amazon-and-paypal.md#how-amazon-and-paypal-purchases-are-reconciled), by linking it to the charge that paid for it;
- [sorts transactions](docs/USER_GUIDE.md#categorizing-transactions) with rules and a decision model;
- [emails reports](docs/user-guide/reports.md#reports) and [alerts](docs/user-guide/alerts.md#alerts) from your server, which keeps the data in SQLite.

## Install

Download the `.deb`, `.tar.gz`, or Windows `.zip` from the [latest release](https://github.com/1npo/goldman/releases/latest), or build it with [Rust](https://rustup.rs):

```sh
sudo apt install ./goldman_X.Y.Z_amd64.deb            # Debian, Ubuntu, with the app
sudo apt install ./goldman-headless_X.Y.Z_amd64.deb   # a server: no app, no webview
cargo install --locked --git https://github.com/1npo/goldman goldman   # Linux needs build packages first
```

Building on Linux needs a C compiler, `make`, `perl`, and, for the desktop app, WebKitGTK and xdo. The [user guide](docs/USER_GUIDE.md#installation) covers each way to install, those packages, and setting up the server.

## Documentation

For users, in the [user guide](docs/USER_GUIDE.md):

- [Getting started](docs/USER_GUIDE.md#getting-started)
- [Installation](docs/USER_GUIDE.md#installation)
- [Linking accounts](docs/USER_GUIDE.md#linking-accounts)
- [Budgets](docs/USER_GUIDE.md#budgets)
- [The desktop app](docs/USER_GUIDE.md#the-desktop-app)
- [Screenshots of the desktop app](docs/user-guide/screenshots.md)
- [Accessibility of the desktop app](docs/user-guide/accessibility.md)
- [Running on a server](docs/user-guide/running-on-a-server.md#running-on-a-server)
- [Command reference](docs/user-guide/reference.md#reference)
- [Troubleshooting](docs/USER_GUIDE.md#troubleshooting)

For contributors, in the [developer guide](docs/DEVELOPER_GUIDE.md):

- [Getting started](docs/DEVELOPER_GUIDE.md#getting-started)
- [Architecture](docs/DEVELOPER_GUIDE.md#architecture)
- [How to make changes](docs/developer-guide/making-changes.md#how-to-make-changes)
- [Testing](docs/DEVELOPER_GUIDE.md#testing)
- [Build, release and deploy](docs/DEVELOPER_GUIDE.md#build-release-and-deploy)

What changed in each version is in the [changelog](CHANGELOG.md).

## License

Apache 2.0. See [LICENSE](LICENSE).
