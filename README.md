# goldman

A personal finance tool for a home Linux server: it pulls your bank and card transactions through Plaid, sorts them into budget categories, and emails you reports and budget alerts.

> Experimental: under active development. Linking accounts, downloading transactions, budgets, categorizing transactions, emailed reports, and budget and large-charge alerts work, and `goldman listen` syncs as Plaid webhooks arrive (through a Cloud Run relay and Pub/Sub). `goldman` with no command opens a terminal UI for budgets, transactions, analytics, and account balances.

![The goldman terminal UI, showing the Transactions tab](docs/images/tui.svg)

## Usage

Link your bank and card accounts through Plaid on a local page:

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

Sort them into transaction categories with Jev and rules, and review what is left. Each transaction category counts toward one budget category, so you can classify finely (`utility-electric`, `utility-gas`) and still budget broadly (`utilities`):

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

Sync as soon as Plaid announces new transactions, instead of on a timer (needs the Google Cloud setup in the user guide):

```sh
goldman listen
# INFO goldman.app.listen: received TRANSACTIONS/SYNC_UPDATES_AVAILABLE item=nzV9VmlMMEfERonqeKzgSGDNgXvvn7U8ZK6wJ
# INFO goldman.app.listen_cli: synced First Platypus Bank +0 ~0 -0
# INFO goldman.app.listen: acked 1
```

See what repeats, and check that the setup is healthy:

```sh
goldman recurring    # subscriptions and bills Plaid found, with a monthly total
goldman doctor       # config, secrets, token store, database, Items, SMTP, Pub/Sub
```

See the [user guide](docs/user-guide.md) for setup and everything that works today.

## Install

Prerequisites: Python 3.13+ and [uv](https://docs.astral.sh/uv/).

```sh
git clone https://github.com/1npo/goldman.git
cd goldman
uv tool install .
```

## Goals and status

goldman is built for one household on one home server. It stores data locally in SQLite and does not try to be a hosted or multi-user service.
Status: experimental. Maintained by Nick OMalley as a solo hobby project.

## Documentation

For users, in the [user guide](docs/user-guide.md):

- [Overview](docs/user-guide.md#overview)
- [Installation](docs/user-guide.md#installation)
- [Linking accounts](docs/user-guide.md#linking-accounts)
- [Syncing transactions](docs/user-guide.md#syncing-transactions)
- [Importing Amazon orders](docs/user-guide.md#importing-amazon-orders)
- [How Amazon and PayPal purchases are reconciled](docs/user-guide.md#how-amazon-and-paypal-purchases-are-reconciled)
- [Budgets](docs/user-guide.md#budgets)
- [Categorizing transactions](docs/user-guide.md#categorizing-transactions)
- [Real-time updates](docs/user-guide.md#real-time-updates)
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
