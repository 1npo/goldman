# goldman user guide

## Contents

- [Overview](#overview)
- [Installation](#installation)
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
  - [Relinked accounts](#relinked-accounts)
  - [Sandbox and production data](#sandbox-and-production-data)
- [Importing Amazon orders](#importing-amazon-orders)
- [How Amazon and PayPal purchases are reconciled](#how-amazon-and-paypal-purchases-are-reconciled)
  - [Request the export](#request-the-export)
  - [Import it](#import-it)
  - [What an imported order looks like](#what-an-imported-order-looks-like)
- [Budgets](#budgets)
  - [Concepts](#concepts)
  - [Set up categories](#set-up-categories)
  - [Set and change a budget](#set-and-change-a-budget)
  - [See where you stand](#see-where-you-stand)
  - [End a budget or archive a category](#end-a-budget-or-archive-a-category)
- [Categorizing transactions](#categorizing-transactions)
  - [Two levels: transaction categories and budget categories](#two-levels-transaction-categories-and-budget-categories)
  - [How a category is chosen](#how-a-category-is-chosen)
  - [Rules](#rules)
  - [Review what is left](#review-what-is-left)
  - [Correct a category](#correct-a-category)
  - [Run the pipeline again](#run-the-pipeline-again)
  - [What is sent to Jev](#what-is-sent-to-jev)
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
- [Using the TUI](#using-the-tui)
  - [Open it](#open-it)
  - [Budgets, Transactions, and Analytics](#budgets-transactions-and-analytics)
  - [Analytics views](#analytics-views)
  - [Balances](#balances)
  - [Re-categorize a transaction](#re-categorize-a-transaction)
  - [Keys](#keys)
- [Real-time updates](#real-time-updates)
  - [How it works](#how-it-works)
  - [Set up webhooks](#set-up-webhooks)
  - [Check that webhooks arrive](#check-that-webhooks-arrive)
  - [Run goldman listen](#run-goldman-listen)
  - [What listen does with each webhook](#what-listen-does-with-each-webhook)
  - [Latency](#latency)
- [Running on a server](#running-on-a-server)
  - [Install on a server](#install-on-a-server)
  - [Schedules](#schedules)
  - [Day to day](#day-to-day)
- [Querying your data](#querying-your-data)
  - [The database](#the-database)
  - [Views](#views)
  - [With sqlite3](#with-sqlite3)
  - [With Datasette](#with-datasette)
  - [With DuckDB](#with-duckdb)
  - [Backups](#backups)
- [Configuration](#configuration)
  - [Where settings come from](#where-settings-come-from)
  - [Example config.toml](#example-configtoml)
  - [Config keys](#config-keys)
  - [Secrets](#secrets)
  - [Checking your configuration](#checking-your-configuration)
- [Reference](#reference)
  - [`goldman`](#goldman)
  - [`goldman tui`](#goldman-tui)
  - [`goldman config show`](#goldman-config-show)
  - [`goldman link`](#goldman-link)
  - [`goldman link list`](#goldman-link-list)
  - [`goldman link import`](#goldman-link-import)
  - [`goldman link remove`](#goldman-link-remove)
  - [`goldman link reset-login`](#goldman-link-reset-login)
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
  - [`goldman budget categories`](#goldman-budget-categories)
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
  - [`goldman listen`](#goldman-listen)
  - [`goldman doctor`](#goldman-doctor)
  - [`goldman db migrate`](#goldman-db-migrate)
  - [`goldman db backup`](#goldman-db-backup)
  - [`goldman db path`](#goldman-db-path)
  - [`goldman db shell`](#goldman-db-shell)
  - [Environment variables](#environment-variables)
- [Troubleshooting](#troubleshooting)

## Overview

goldman tracks your spending from bank and card accounts and tells you when you are near a budget. Key concepts:

| Term | Meaning |
|---|---|
| Item | One login at one institution in Plaid. It covers one or more accounts. |
| Transaction category | What one transaction is, as finely as you like, such as `utility-electric` or `utility-gas`. Rules and Jev choose these. Each belongs to one budget category. |
| Budget category | A budget bucket such as utilities or groceries, made of one or more transaction categories. Transfers and card payments are excluded from spending. |
| Budget | A spending cap for a budget category over a day, week, month, quarter, or year. |
| Report | An emailed summary of spending for a period. |
| Alert | An email sent when spending crosses a share of a budget, or a single charge is large. |

This release can link accounts (`goldman link`), download their transactions (`goldman sync`, `goldman transactions`), list the subscriptions Plaid finds (`goldman recurring`), manage categories and budgets (`goldman budget`), show its configuration (`goldman config show`), and manage the SQLite database that holds your data (`goldman db`). It imports Amazon order history (`goldman import amazon`). It sorts transactions into categories with rules and Jev (`goldman rules`, `goldman review`); reports can be previewed and emailed (`goldman report`, `goldman email test`); and it emails budget and large-charge alerts (`goldman alerts`). With a small Google Cloud setup, `goldman listen` syncs each Item as soon as Plaid announces new transactions (`goldman items`, see [Real-time updates](#real-time-updates)).

## Installation

Prerequisites: Python 3.13+ and [uv](https://docs.astral.sh/uv/).

Install from a checkout:

```sh
git clone https://github.com/1npo/goldman.git
cd goldman
uv tool install .
goldman --version
```

Expected output:

```text
goldman 0.2.0
```

Upgrade by pulling and reinstalling:

```sh
git pull
uv tool install --reinstall .
```

Uninstall:

```sh
uv tool uninstall goldman
```

## Linking accounts

goldman reads your accounts through [Plaid](https://plaid.com). Each bank or card login you link becomes an Item. Linking happens on a small web page that `goldman link` serves on the server itself, at `127.0.0.1`, so nothing is exposed to your network.

### Before you start

You need a Plaid account and its keys from the [Plaid dashboard](https://dashboard.plaid.com/developers/keys): a client ID and a secret for the environment you want.

| Environment | What it links | Logins |
|---|---|---|
| `sandbox` (default) | Plaid's test institutions, with fake data | `user_good` / `pass_good` |
| `production` | Your real accounts (needs production access approved by Plaid) | Your real bank logins |

goldman reads both from the environment variables `PLAID_CLIENT_ID` and `PLAID_SECRET` (see [Secrets](#secrets)). With the keys in [`pass`](https://www.passwordstore.org/) as `plaid/client_id`, `plaid/secret_sandbox`, and `plaid/secret`:

```sh
export PLAID_CLIENT_ID="$(pass show plaid/client_id)"
export PLAID_SECRET="$(pass show plaid/secret_sandbox)"
```

Sandbox and production use different secrets. To switch for one command:

```sh
PLAID_ENV=production PLAID_SECRET="$(pass show plaid/secret)" goldman link
```

Plaid can limit how many Items your account creates, and every Item is billed. Don't link the same bank twice: use [Fix a login](#fix-a-login) instead of relinking.

### Open the Link page

On the server:

```sh
goldman link
```

```text
goldman link (SANDBOX) on http://127.0.0.1:8765/?k=bX3kQ9vR2mT7wL1pZ8yN4a
From another machine: ssh -L 8765:127.0.0.1:8765 myserver, then open the URL above.
Press Ctrl-C to stop.
```

The `k=` part is a key that is new each time `goldman link` starts. The page refuses to load without it.

The page only listens on the server. To use it from your laptop, open an SSH tunnel in another terminal, then open the printed URL in a desktop browser on the laptop:

```sh
ssh -L 8765:127.0.0.1:8765 myserver
```

Keep the same port on both sides of the tunnel: the page refuses requests whose address is not `127.0.0.1:<port>` or `localhost:<port>`. If goldman runs on the machine you are sitting at, `goldman link --open` opens the page in your browser.

The page shows the environment at the top (`SANDBOX` or `PRODUCTION`) and lists your linked Items with their accounts, link date, and whether each login is working. Press Ctrl-C in the terminal when you are done.

### Link an account

1. Click **Link an account**.
2. Pick your institution in the Plaid window and log in. In sandbox, pick First Platypus Bank and log in with `user_good` / `pass_good`.
3. Choose the accounts to share.

goldman saves the link to its [token entry](#where-tokens-are-stored) as soon as Plaid confirms it, then looks up the full account names. The new Item appears in the list.

If the institution is already linked with some of the same accounts, the page asks what to do:

| Choice | Effect |
|---|---|
| **Fix the existing link** (recommended) | Opens the existing Item's login instead. Nothing new is linked. |
| **Replace it** | Saves the new Item, then removes the old one at Plaid and from the token entry. |
| **Cancel** | Nothing is saved. |

If saving the token entry fails right after linking (for example, the password store is locked), the page says so and the terminal running `goldman link` prints the Item's id and access token once. Copy them somewhere private before closing that terminal: the Item exists at Plaid and is billed. After fixing the problem (`encamp secrets unlock`), restore it by writing a file such as `restore.json` (mode `600`) and importing it, then shred the file:

```json
{"items": {"<item_id>": {"access_token": "<access_token>", "environment": "sandbox"}}}
```

```sh
goldman link import restore.json && shred -u restore.json
```

### Fix a login

When a bank needs you to log in again (a changed password, expired consent, or new security questions), the Item's status on the page reads **login needed**. Click **Fix login** on that Item and log in again. The Item keeps its id and its history. Fix login also lets you add or remove accounts at that institution.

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

goldman asks Plaid to delete the Item (its access token stops working and Plaid stops billing for it), then deletes it from the token entry. If Plaid has already deleted the Item, goldman just deletes the entry. This cannot be undone; to get the account back, link it again.

### Import Items from the Plaid Quickstart

If you linked accounts with the Plaid Quickstart app and its saved `tokens.json`, import those Items instead of relinking them:

```sh
goldman link import ~/dev/sandbox/quickstart/python/tokens.json
```

```text
ITEM    ENVIRONMENT  INSTITUTION          LINKED
8RqXyz  sandbox      First Platypus Bank  2026-11-22
Import these 1 Item(s) into the pass entry goldman/token.json? [y/N]: y
Imported 1 Item(s).
```

goldman never prints the tokens. Items already in the token entry are skipped. For imported Items in the configured environment, goldman then looks up their account names (this needs your Plaid keys; without them it says `Skipped looking up account details` and the import still succeeds).

### Banks that use OAuth

Many large US banks (Chase, Capital One, Wells Fargo, and others) log you in on their own site. In a desktop browser this opens in a pop-up and returns to the Link page by itself, so it works over the SSH tunnel with no extra setup. Use a desktop browser, not a phone.

Production OAuth needs production access approved in the Plaid dashboard, and some banks add their own steps there (Chase asks for Plaid's security questionnaire). Plaid's dashboard shows what is outstanding.

If a bank fails in the pop-up, you can give Link an HTTPS address to return to instead. With [Tailscale](https://tailscale.com) on the server:

1. `tailscale serve --https=443 http://127.0.0.1:8765` (the server becomes `https://<host>.<tailnet>.ts.net/`, reachable only from your tailnet).
2. In the Plaid dashboard, add `https://<host>.<tailnet>.ts.net/oauth-return` under **Allowed redirect URIs**.
3. Set `plaid.redirect_uri = "https://<host>.<tailnet>.ts.net/oauth-return"` in `config.toml`.
4. Run `goldman link`, and open the printed URL with `http://127.0.0.1:8765` replaced by `https://<host>.<tailnet>.ts.net`.

After the bank login, the browser returns to `/oauth-return`, which finishes the link.

### Where tokens are stored

goldman keeps the access token for every linked Item in one [`pass`](https://www.passwordstore.org/) entry, `goldman/token.json` (`token_entry` in the config), encrypted to your GnuPG key like your other `pass` entries. An access token is a permanent key to read that Item's accounts. The entry is a JSON document that also records each Item's environment, institution, accounts, and link time. goldman only uses the Items whose environment matches `plaid.environment`, so sandbox and production Items share the entry.

- goldman reads it with `gpg --decrypt`, the same way `pass show` does, so the store must be unlocked: run `encamp secrets unlock` once per boot (see the [encamp secrets guide](https://github.com/1npo/encamp/blob/main/docs/guides/secrets.md)). If it is locked, goldman stops with `Cannot read the pass entry goldman/token.json. If the password store is locked, run encamp secrets unlock and try again.`
- Writes are encrypted to the store's `.gpg-id` recipients (or `PASSWORD_STORE_KEY`) and replace the entry atomically, under a lock in `$XDG_RUNTIME_DIR/goldman/`, so two goldman processes cannot overwrite each other.
- goldman honours `PASSWORD_STORE_DIR` and `PASSWORD_STORE_GPG_OPTS` like `pass` does.
- Don't print it on a shared screen. To look at it without the tokens, use `goldman link list`.

If the token for an Item is lost, the Item can't be used or removed through goldman: remove it in the Plaid dashboard and link the account again.

## Syncing transactions

`goldman sync` downloads what changed since the last sync for every linked Item in the configured environment: new transactions, changed ones, and ones the bank removed. It also saves a reading of each account's balances (see [Balances](#balances)); if that call fails, the sync still stores the transactions and logs a warning. It keeps one position (a cursor) per Item and saves it in the same database transaction as the changes, so an interrupted sync loses nothing and running it again is always safe.

It needs the same secrets as `goldman link` (`PLAID_CLIENT_ID`, `PLAID_SECRET`), and the password store unlocked to read the access tokens.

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

`goldman sync --refresh` first asks Plaid to check the bank right away (`/transactions/refresh`). That is a separately billed Plaid add-on, so it is refused unless you set `refresh_enabled = true` under `[plaid]` in `config.toml`. The new data arrives a little later; run `goldman sync` again after a minute or two.

To have fresh data for the daily report, enable `goldman-refresh.timer` (see [Schedules](#schedules)). At 06:45 it runs `goldman sync --refresh`, waits two minutes, and syncs again, so the 07:00 report includes whatever Plaid found. It costs one refresh per Item per day and needs `refresh_enabled = true`; without it the run fails at once with the refusal above, and the regular sync timer is unaffected.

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

The bank wants you to log in again (a changed password, expired consent). goldman records this and syncs the other Items. Run `goldman link`, choose Fix login for that Item (see [Fix a login](#fix-a-login)), then run `goldman sync` again. With `goldman listen` running, you also get an email when this happens, and when Plaid warns that a connection will expire soon (see [What listen does with each webhook](#what-listen-does-with-each-webhook)).

Any other failure prints `<institution>: failed: <reason>` and the rest still sync. `goldman sync` exits 1 if any Item failed, so a scheduled run shows up as failed.

### Relinked accounts

If you linked an account again and chose Replace (see [Link an account](#link-an-account)), the new Item downloads the same history again. On its sync, goldman retires the old Item and its accounts, and hides the old Item's transactions from the new Item's earliest transaction date on, so nothing is counted twice. Older history from the old Item stays.

### Sandbox and production data

Sandbox and production data never share a database. goldman keeps two files side by side, and uses the one for `plaid.environment` (or `PLAID_ENV`):

| Environment | Database |
|---|---|
| `production` | `~/.local/share/goldman/goldman.db` |
| `sandbox` | `~/.local/share/goldman/goldman-sandbox.db` |

The first goldman command that uses a database creates both, so you can switch environments at any time. Categories, budgets, and transactions are separate in each. See [The database](#the-database).

## Importing Amazon orders

Your bank only shows "AMZN Mktp US" for an Amazon charge. Amazon's own order history says what you bought. goldman imports that history, one transaction per order line, so each line gets its own category and a single card charge can spread across several budget categories.

### Request the export

1. Sign in at amazon.com and find Amazon's page for requesting a copy of your data. Its name and location change from time to time; searching Amazon's help for "request my data" finds it.
2. Ask for "Your Orders" and submit. Amazon emails a link when the export is ready.
3. Download the zip (named `Your Orders.zip` in the export goldman was written against). It is large because it holds delivery photos; goldman reads the two spreadsheets it needs from inside the zip and never unpacks it.

Do not unzip it first; goldman wants the zip.

### Import it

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

New lines are categorized like any other transaction: rules first, then Jev, then `goldman review`. A rule on the merchant `Amazon` does not match imported order lines (every line has that merchant), so write rules on the product name instead.

### What an imported order looks like

- Each line is a transaction in an account named `Amazon orders` (it shows in `goldman accounts` and has no balance, so it never appears in Balances or net worth).
- The amount is the line's total including tax. The date is the ship date; until the order ships the line is pending and dated by the order date.
- A refund is a deposit named `Refund: <product>`. It gets the category of its order's lines when they all share one (shown as `inherited`); otherwise it is classified like any other transaction.
- Digital purchases (Kindle books, Prime Video, the annual Prime fee) come from the export's `Digital Content Orders.csv` and are imported the same way, dated by the order date. Amazon doesn't say which card paid for them, so goldman links one only when exactly one charge of that amount fits. Free digital items are skipped.
- Non-dollar orders keep their own currency and are not converted.

An order line and the card charge that paid for it are the same purchase, so goldman links them and counts it once. See [How Amazon and PayPal purchases are reconciled](#how-amazon-and-paypal-purchases-are-reconciled).

## How Amazon and PayPal purchases are reconciled

A $25 order is an order line in the Amazon export and a $25 charge on your card. Counting both would double your spending, so goldman links the two: the order line carries the description and the category, and the card charge is left out of budgets, reports, spending totals, and the review queue. Nothing is deleted; unlinking brings the charge back.

goldman links automatically after `goldman import amazon`, after `goldman sync`, and when `goldman listen` syncs. You can also run it any time with [`goldman reconcile`](#goldman-reconcile).

**The rule is exact totals only.** Lines of one order that shipped on the same day are added up, and that total must equal a card charge to the cent, on the card the order was paid with (the last four digits in Amazon's export), dated from five days before to three days after the ship date. An order whose shipments were charged as one lump is matched as a lump. A refund links to the credit of the same amount on your card.

If more than one charge fits, goldman prefers the nearest date, then a charge whose merchant looks like Amazon. If it still can't tell, it links nothing and lists the case as *ambiguous*. It never guesses.

What "unmatched" means, as `goldman reconcile --verbose` shows:

- **no charge**: an order shipment with no card charge of that exact total. Gift-card or split payments, a card goldman doesn't know, or a charge that hasn't posted yet. The order line still counts, once.
- **no order**: a charge that looks like Amazon but no order line explains it (a Prime fee that isn't in the digital export, an order newer than your last export). It still counts, once.
- **ambiguous**: several charges fit. Both sides still count until you decide.

To decide by hand, `goldman reconcile link LINE-ID CHARGE-ID` links an order line to a charge, and `goldman reconcile unlink LINE-ID` undoes a link. `goldman reconcile --verbose` prints the ids of the charges it listed; order line ids look like `amazon:<order id>:<asin>:1`. A link you make by hand is never removed by the automatic run; if its totals stop adding up, `--verbose` flags it.

`unlink` on an automatic link sticks: goldman remembers the pair and never links it again, though the claim is still listed as unmatched. Linking the pair by hand forgets that, and a link you make by hand is never undone by the automatic run. In the TUI, `u` on the Transactions tab does the same as `unlink`.

### PayPal

PayPal is linked to your bank through Plaid like any other account, so goldman sees each PayPal payment twice: once on the PayPal account (`Payment to ETSY INC`) and once on the card or bank account that funded it (`ETSY INC`, or `PAYPAL *ETSY`). The same rule applies, with PayPal's side as the *purchase* and the funding charge as the *charge*: the PayPal payment links to the card or bank charge of exactly the same amount, dated from two days before to five days after the PayPal date. PayPal does not say which card paid, so any card or bank account can match; when several charges fit, the nearest date wins, then a charge that says PayPal, and a tie that remains is reported as ambiguous. A PayPal refund (money in) links to the matching credit the same way.

What is **not** de-duplicated, and why:

- **A PayPal payment with no funding charge** (on real data, more than half of them, mostly food delivery and rides) is the only record of that spend, so it keeps counting. `goldman reconcile` reports these as a count and a dollar total, not row by row.
- **A card or bank charge that mentions PayPal but has no PayPal payment** (a purchase paid straight from a card through PayPal's checkout, say) is also the only record, and keeps counting. `--verbose` lists them as `no PayPal`.
- **A transfer that tops up your PayPal balance** moves your own money between accounts. Plaid labels these as transfers, which goldman's `transfers` category (after `goldman rules init`) leaves out of spending.

PayPal purchases stay at the level of a vendor (`Etsy`, `Valve`): goldman has no list of what you bought, because PayPal doesn't give it to goldman. The PayPal REST API would add that for some payments, but goldman deliberately does not use it, so there is nothing to set up and no PayPal credentials to keep.

On the Transactions tab, a purchase that is linked shows `linked`; the charge it replaces stays in the list, dimmed, with `matched (1)`, and no longer counts toward budgets or the review queue. `u` unlinks the selected row (a purchase, or a charge and all its purchases), `l` links a purchase to a charge you pick from the nearby ones, and `g` shows the selected row together with what it is linked to. `x` clears that.

## Budgets

### Concepts

- **Budget category:** a bucket such as groceries that budgets, alerts, and reports add up. Names are unique ignoring case. Transactions reach it through their [transaction category](#two-levels-transaction-categories-and-budget-categories). Categories that aren't spending (income, transfers, credit-card-payments) are marked *no spend* and left out of totals.
- **Budget:** a cap for one budget category over a period: `week`, `month`, `quarter`, or `year`. A category has one budget at a time.
- **Version:** changing a budget never edits the old one. It adds a version with an *effective date*, and `goldman budget history` lists them all.
- **Effective date:** a version applies to a whole period, chosen by the period's first day. A version effective on 15 November applies from December, because November began before it. By default a new version starts with the next period; `--now` starts it with the current one; `--effective YYYY-MM-DD` picks a date. If two versions share a date, the one added last wins.
- **Thresholds:** the shares of a cap (`0.5,0.8,1`) at which alerts are sent. Without `--thresholds` a budget uses `alerts.thresholds` from the config. See [Alerts](#alerts).
- **Week start:** weeks begin on the config's `week_start` (Monday by default).

### Set up categories

These are budget categories. Create the default set, once:

```sh
goldman budget init
# Created 14 categories
```

It makes groceries, dining, transport, shopping, utilities, housing, health, entertainment, travel, subscriptions, income, transfers, credit-card-payments, and uncategorized. Income, transfers, and credit-card-payments don't count toward spending. Each one also gets a transaction category of the same name, so transactions can go straight into it. Running it again adds only what's missing.

Add your own, rename, or list them:

```sh
goldman budget category add Pets
# Added category Pets
goldman budget category rename Pets Animals
# Renamed Pets to Animals
goldman budget categories
# CATEGORY              COUNTS TOWARD SPEND
# Animals               yes
# credit-card-payments  no
# ...
```

### Set and change a budget

```sh
goldman budget set groceries 600 --period month --now
# Groceries: $600.00 per month, from 2026-11-01
goldman budget set groceries 650 --period month --effective 2026-12-01
# Groceries: $650.00 per month, from 2026-12-01
goldman budget history groceries
# EFFECTIVE       CAP  PERIOD
# 2026-11-01  $600.00  month
# 2026-12-01  $650.00  month
goldman budget list
# CATEGORY       CAP  PERIOD  EFFECTIVE
# Groceries  $600.00  month   2026-11-01
```

`list` shows the version in effect today, so the $650 version appears from 1 December. Amounts take dollars with at most two decimals (`600`, `49.99`, `$1,200`).

### See where you stand

```sh
goldman budget status
# CATEGORY       CAP  SPENT  REMAINING  USED
# Groceries  $600.00  $0.00    $600.00    0%
```

`--period week|month|quarter|year` shows budgets of that kind (default `month`); `--date YYYY-MM-DD` shows the period holding that day. Only budgets whose period matches are listed. Spending counts only transactions sorted into the category; that arrives in a later release, so for now spend is always $0.00.

On a terminal the tables are drawn with borders; piped, they are plain aligned text. `list`, `history`, and `status` take `--json` for scripts, with amounts as integer cents.

### End a budget or archive a category

```sh
goldman budget end groceries
# Groceries: budget ends 2026-12-01
goldman budget category archive Pets
# Archived Pets
```

`end` stops the budget from the start of the next period (or `--effective DATE`). Archiving hides a category from `goldman budget categories` and from status; it is refused while the category has a budget, unless you pass `--force`, which ends the budget first. It is also refused while transaction categories still belong to it: move them with `goldman txn-category assign` or archive them first.

## Categorizing transactions

Every new transaction gets a transaction category, and through it a budget category, so budgets and reports have something to add up. `goldman sync` does this right after it downloads, and prints one more line:

```sh
goldman sync
# First Platypus Bank: +48 ~0 -0
# Classified 48: 40 rule, 5 jev, 3 queued for review
```

You need the default categories first (`goldman budget init`, which makes both kinds) and, for rules from Plaid's own categories, `goldman rules init`.

### Two levels: transaction categories and budget categories

Goldman sorts each transaction into a **transaction category**, and each transaction category belongs to one **budget category**. Budgets, alerts, and reports count the budget category; Jev, rules, the review queue, and `goldman categorize` deal in transaction categories. That lets you tell Jev apart things a budget doesn't need to separate. To split `utilities` by kind of bill:

```sh
goldman txn-category add utility-electric utilities --description 'Electric company bills'
goldman txn-category add utility-gas utilities
goldman txn-category add utility-phone utilities
goldman txn-category list
# TRANSACTION CATEGORY  BUDGET CATEGORY  DESCRIPTION
# utility-electric      utilities        Electric company bills
# utility-gas           utilities
# utility-phone         utilities
# utilities             utilities
# ...
```

The `utilities` budget now adds up all three. `goldman budget init` made one transaction category per budget category, named the same, so goldman works before you split anything. A database from an earlier release is upgraded the same way: every category you had becomes a transaction category of the same name, so spend and budgets come out as before. Keep `utilities` for what fits no finer category, or archive it with `goldman txn-category archive` once nothing needs it (it is refused while a rule sends transactions there).

The description is a hint for Jev: it sees the transaction category names and their descriptions, and picks one. Jev is the main way transactions are sorted; rules are for tweaks and edge cases.

Moving a transaction category to another budget category (`goldman txn-category assign utility-phone subscriptions`) moves all of its transactions, past ones too, because a transaction's budget category is looked up when spend is counted. Reports, the TUI's Spending views, and `v_spend_by_category_month` use the budget category; `v_spend_by_transaction_category_month` has the finer split.

### How a category is chosen

For each transaction, in order:

1. **Your choice.** A transaction category you set by hand is never changed.
2. **A rule.** The first enabled rule that matches wins. Rules are tried by priority, lowest number first.
3. **Jev.** If no rule matches and `TYPESAFE_API_KEY` is set, Jev (TypeSafe's classifier) picks a transaction category. goldman keeps the answer when Jev's confidence is at least `classification.min_confidence` (default 0.7).
4. **The review queue.** Anything else, such as a low-confidence answer or a Jev error, waits for you with no category. Jev's best guess is saved as a suggestion.

Without `TYPESAFE_API_KEY`, only rules run. Transactions no rule matches stay uncategorized, show up in the review queue, and are counted as left for lack of a classifier when something else was classified in the same run.

A posted transaction keeps the transaction category of the pending one it replaces, so you categorize a purchase once.

### Rules

A rule says: when this field matches this text, use this transaction category. Rules are for tweaks and edge cases; Jev does the bulk of the sorting.

```sh
goldman rules init
# Created 14 rules from Plaid categories
goldman rules add merchant "Blue Bottle" dining --kind contains
# Added rule 15: merchant contains 'Blue Bottle' -> Dining
goldman rules test "Blue Bottle Coffee"
# Rule 15 matches: merchant contains 'Blue Bottle' -> Dining
goldman rules list
# ID  PRIORITY  FIELD      MATCH     PATTERN                            SPEND  CATEGORY              ON
# 15       100  merchant   contains  Blue Bottle                               Dining                yes
# ...
```

- **Fields:** `merchant` (Plaid's merchant name, or the transaction name when there is none), `name` (the name as the bank shows it), `plaid_pfc` (Plaid's own category, primary or detailed, such as `FOOD_AND_DRINK`), and `account` (the account's name).
- **Match kinds:** `exact`, `contains`, and `regex`, all ignoring case. A regex matches anywhere in the text; goldman rejects one that doesn't compile.
- **Spend limits:** `--min` and `--max` keep a rule to purchases of at least or at most an amount (inclusive).
- **Priority:** lower is tried first. Rules you add and rules made from corrections get 100. `rules init` makes one rule per Plaid category with priority 900 (detailed, such as groceries) or 1000 (primary, such as food and drink), so yours win and groceries beat dining.
- `goldman rules disable ID` stops using a rule; classifications it already made stay.

`rules init` only creates rules for transaction categories that exist (the Plaid categories map to the default ones), skips any that already exist, and prints the names it skipped. Plaid categories with no obvious home (bank fees, general services, personal care, loan payments other than credit cards) have no rule; Jev or you decide.

### Review what is left

```sh
goldman review --list
# DATE        ACCOUNT          AMOUNT  DESCRIPTION    SUGGESTION  ID
# 2026-11-12  Plaid Checking  -$23.10  Acme Hardware              txn-2
```

On a terminal, `goldman review` walks the queue, oldest first. It lists your transaction categories by number, shows each transaction and Jev's suggestion, and asks:

| Answer | Does |
|---|---|
| Enter | Accept the suggestion (when there is one). |
| A number | Use that category, then offer to make a rule. |
| `s` | Skip it for now. |
| `q` | Stop. |

After you pick a number, goldman offers `Create a rule? merchant = "Trader Joe's" -> groceries [y/N/e(dit)]`. `y` saves the rule and applies it to the rest of the queue; `e` lets you change the pattern and match kind first. When input isn't a terminal, `review` prints the list instead; `--interactive` walks the queue anyway (for scripts), and `--list` always prints it.

### Correct a category

```sh
goldman categorize txn-2 shopping --rule
# txn-2 -> Shopping
# Added rule 16: merchant 'Acme Hardware' -> Shopping
```

The transaction id is in `goldman review --list` and the `v_transactions` view. A corrected transaction category is never replaced by rules or Jev. `--rule` also adds a rule for that merchant.

### Run the pipeline again

After you add rules, apply them to what is already stored:

```sh
goldman reclassify
# Classified 3: 3 rule, 0 jev, 0 queued for review
```

`reclassify` redoes transactions classified by a rule or Jev, and those waiting in the queue. It leaves manual choices and categories inherited from a pending transaction alone. `--source rule|jev` limits it to one source and `--since YYYY-MM-DD` to recent transactions. It logs one line per transaction, such as `2026-11-02 Starbucks -$4.50 -> Dining out (rule, rule 12)`, and then the summary. `--log-level WARNING` silences the lines.

### What is sent to Jev

Only for transactions no rule matched, and only when `TYPESAFE_API_KEY` is set. goldman sends the transaction category names (and descriptions, when one has one) and, for the transaction: merchant name, name as the bank shows it, whether it is spending or income, the amount in whole dollars, Plaid's category, and the account type (such as `depository / checking`). It sends no ids, dates, account names, or account numbers.

## Reports

A report is an email summarizing the period that just ended: yesterday, last week, last month, last quarter, or last year. goldman sends each report once, however often you run the command.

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

Without `--out` the HTML goes to standard output. `--period-of DATE` picks the period that contains a date, so `goldman report monthly --dry-run --period-of 2026-10-15` previews October.

### Send a report

```sh
goldman report daily
# Sent daily report for 2026-11-21
goldman report daily
# Daily report for 2026-11-21 already sent; skipping
```

goldman records each report it sends, keyed by kind and period, so a timer that fires twice, or a rerun after a restart, sends nothing new. If sending fails (Bridge is down), nothing is recorded as sent, the command exits 1, and the next run tries again. A run that crashed between sending and recording is retried after 30 minutes, so in that rare case you may get the same report twice. `--force` sends again even if the report was sent (it asks first on a terminal). To send reports on a schedule, see [Running on a server](#running-on-a-server).

### Email setup

Reports go out through Proton Bridge's SMTP server. Fill in the `[email]` section of config.toml (see [Config keys](#config-keys)) and set `SMTP_PASSWORD` to the Bridge password (not your Proton password; Bridge shows it under your account's settings).

Bridge serves STARTTLS with a self-signed certificate. In the Bridge app, open Settings, then Advanced, then Export TLS certificates, copy `cert.pem` to the machine that runs goldman, and set `email.ca_file` to it. Then check the setup:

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

goldman checks alerts after every `goldman sync`, after `goldman categorize`, `goldman review`, and `goldman reclassify` (a new category can push a budget over), and whenever you run `goldman alerts check`.

- **Recent data only.** A charge alerts only if it is dated within the last 7 days, and a budget only for periods that overlap the last 7 days: the current month, and also last month during the first week of a month. Linking a new account, which downloads up to two years of history, therefore doesn't flood your inbox.
- **Latency.** An alert can only go out after Plaid has seen the transaction and goldman has synced it. With only the 4-hourly sync timer that can be hours after Plaid saw it; with `goldman listen` running it is under a minute (see [Latency](#latency)). Plaid itself polls most banks a few times a day, so even immediate syncing doesn't make alerts instant.
- **If email fails**, the command prints `error: N alerts not sent: ...` and exits 1; the alerts are sent on the next check. If email isn't configured, it prints a warning and the alerts wait; `goldman sync` still exits 0 then, so a missing email setup doesn't fail every sync.

### Check and list alerts

With the sandbox data and a $50 dining budget:

```sh
goldman budget set dining 50 --period month --now
goldman alerts check --dry-run
# Would send 5 alerts:
#   Dining at 1033% of $50 (2026-11)
#   Large charge: $500.00 at KFC
#   ...
goldman alerts check
# Sent 5 alerts:
#   Dining at 1033% of $50 (2026-11)
#   Large charge: $500.00 at KFC
#   ...
goldman alerts check
# No new alerts
goldman alerts list
# WHEN              STATUS  KIND              CATEGORY  THRESHOLD  PERIOD      TRANSACTION
# 2026-11-22 16:13  sent    budget_threshold  Dining    100%       2026-11-01
# 2026-11-22 16:13  sent    budget_threshold  Dining    50%        2026-11-01
# 2026-11-22 16:13  sent    budget_threshold  Dining    80%        2026-11-01
# 2026-11-22 16:13  sent    single_charge                                      KFC $500.00
# ...
```

The one dining email covers all three thresholds, so `list` shows each.

`goldman alerts test` sends a sample budget alert so you can see how alerts look in your mail client.

## Using the TUI

![The Transactions tab of the goldman TUI](images/tui.svg)

The terminal UI shows your budgets, transactions, and spending in one place, and lets you filter transactions and fix their categories without leaving the keyboard.

### Open it

Run `goldman` with no command on a terminal, or `goldman tui` anywhere:

```sh
goldman
```

When input or output is not a terminal (a pipe, a script, cron), plain `goldman` prints help instead. The TUI shows the database for the configured `plaid.environment`; the environment name is in the title bar.

### Budgets, Transactions, and Analytics

| Tab | Shows |
|---|---|
| Budgets | Each category's cap, spend, remaining amount, and percent for a month, with a bar that turns yellow at 80% and red at 100%. |
| Transactions | Date, account, merchant, amount, transaction category, source (`rule`, `jev`, `manual`, `inherited`), and pending flag, newest first, up to 500 rows. |
| Analytics | Five views of your spending: Overview, Trends, Spending, Recurring, and Anomalies (see [Analytics views](#analytics-views)). |
| Balances | Every account with its institution, type, balance, available balance, credit limit, and when it was last read, plus your net worth and how it has changed (see [Balances](#balances)). |

`[` and `]` move the Budgets and Analytics tabs to the previous and next period, and `k` cycles the period kind through week, month, quarter, and year (back to the current period each time). The Budgets tab shows the budgets of that kind. The bottom line shows the environment, the last sync time of each Item, any Item that needs attention (see [When an Item needs attention](#when-an-item-needs-attention)), and the number of transactions waiting for a category. `R` reloads the data, which the TUI otherwise reads when it opens and after each change you make.

Both the Budgets and Transactions tables sort on any column. Press `s` to pick a column (picking the column that is already the key flips between ascending and descending), `S` to reverse the current sort, or click a column header. An arrow in the header shows the key and direction; "Default order" in the `s` list restores the original order. Empty values (a transaction with no category, a budget with no cap) sort last in either direction. The Transactions tab sorts the rows it loaded, which are the newest 500 that match the filters.

On the Transactions tab, `/` searches merchant and name as you type (`Enter` or `Esc` returns to the table), `c` filters by budget category, `a` by account, `d` by date range (`2026-11-01..2026-11-30`; either end can be left out, and one date means that day), and `r` shows only transactions with no category. `u` unlinks the selected row from the charge or purchase it was matched with, `l` links an Amazon or PayPal purchase to a charge you pick, and `g` shows a linked row together with what it is linked to (see [PayPal](#paypal)). `x` clears every filter. The line above the table lists the active filters.

### Analytics views

Under a headline strip (spent so far, budget left, savings rate, and the projected total for the period), `v` and `V` move between five views. `[`, `]`, and `k` pick the period, as on the Budgets tab. Press `Enter` on a category, merchant, or transaction row to jump to the Transactions tab filtered to it (for the period, where the row is about one).

| View | Shows |
|---|---|
| Overview | Each budget against the calendar: spent, cap, and a bar with a `│` marking how far through the period today is. A bar that reaches past the marker is spending faster than time passes: yellow when slightly ahead, red when more than 10 points ahead, bold red once the cap is reached. Rows are ordered furthest ahead first. Below it is the projected end-of-period spend: spent so far, plus recurring charges still due, plus the recent daily rate (the last 14 days, leaving out recurring merchants) for the days left, against the total of your budgets. Only the current period has a projection. |
| Trends | The last 12 months: income, spend, net, savings rate, cumulative net, and a spend bar. Below it, one row per category with this month, last month, the average of the three months before, the change against that average (new categories first, then the biggest change), and a 6-month sparkline. At the bottom, the period's spend split into fixed (housing, utilities, subscriptions, health), variable (groceries, transport, and any other category), and discretionary (dining, entertainment, shopping, travel), and a year-over-year comparison of the period and the year to date (shown once you have a year of history). |
| Spending | Spend by category, the top 10 merchants with visits, average ticket, and change from the previous period, and spend by day of week and day of month. |
| Recurring | Merchants that charge on a steady cadence (weekly, biweekly, monthly, quarterly, or annual) at a steady amount, found in your last two years of transactions: the latest amount, last and next expected dates, the annual cost, and a red flag when the latest charge was higher than the one before. A merchant needs three charges (two for an annual one) and a charge recent enough that it looks active. This is detected from your own transactions, so it can differ from `goldman recurring`, which asks Plaid. |
| Anomalies | The period's largest purchases. A purchase is flagged when it is at least 2.5 times the median of earlier purchases in its category (three or more are needed), or when it is $100 or more at a merchant you have not paid before. Flagged smaller purchases are listed too. |

Income is money in under a category named `income`. The views leave out categories that do not count toward spend, as the Budgets tab does. 
### Balances

`goldman sync` saves each account's balances every time it runs, read from Plaid's `/accounts/get`. Those are the figures the bank last gave Plaid, usually refreshed a few times a day, not live; goldman never asks Plaid for real-time balances, which Plaid bills per request. The Balances tab (`4`) shows the newest reading of each account:

| Column | Meaning |
|---|---|
| Institution, Account, Type, Mask | Which account it is. |
| Balance | What the account is worth to you: the current balance for a bank or investment account, and what you owe, as a negative number in red, for a credit card or loan. If the bank reports no current balance for a bank account, its available balance is used. |
| Available | What you can spend: cash for a bank account, remaining credit for a card. |
| Limit | The credit limit, for cards. |
| Updated | When goldman last read it. An account that has never been read shows `never`. |

Above the table are your assets, liabilities (credit cards and loans), and net worth. Below it is a sparkline of net worth over the last 60 days with a stored reading, with the first and last values and the change. A day on which only some accounts were read still counts the others at their latest reading. History starts the day you first sync after upgrading, since Plaid gives only the current balance. Accounts that are retired or on a removed Item, and amounts that are not in US dollars, are left out of the totals.

`s`, `S`, and a click on a header sort the table as on the other tabs, and `Enter` shows the selected account's transactions.

Because every sync adds a reading for each account, the history table grows by one row per account per sync; to query it, see `v_account_balances` and `balance_snapshots` in [Views](#views).

### Re-categorize a transaction

Select a transaction and press `Enter`. Pick a transaction category; the TUI then offers to make a rule, as `goldman review` does: no rule (the first choice, so `Enter` skips it), an exact match on the merchant, a match on merchants containing that text, or an exact match on the transaction name. Other rule shapes (regex, spend range) are added with `goldman rules add`. A manual choice is never overwritten. If you add a rule, it also categorizes other waiting transactions that match. Budget alerts are checked after each change, as for `goldman categorize`.

### Edit budgets

On the Budgets tab, `e` edits the cap of the selected budget and `a` adds a budget for a category that has none of the shown kind. Type the cap (`250.00`) and press `Enter`. The new cap applies from the start of the shown period, as `goldman budget set --now` does. Ending a budget, per-budget thresholds, and per-category single-charge alert limits (`[alerts.category_limits]`) stay in `goldman budget` and `config.toml`.

### Keys

| Key | Where | Action |
|---|---|---|
| `Tab`, `Shift+Tab` | everywhere | Next, previous tab. `1`, `2`, `3`, `4` jump to a tab. |
| `[`, `]` | everywhere | Previous, next period. |
| `k` | everywhere | Cycle the period kind: week, month, quarter, year. |
| `e`, `a` | Budgets | Edit the selected budget's cap; add a budget. |
| `R` | everywhere | Reload the data. |
| `?` | everywhere | Show the key help. |
| `q` | everywhere | Quit. |
| `/` | Transactions | Search merchant and name. |
| `c`, `a`, `d` | Transactions | Filter by budget category, account, date range. |
| `r` | Transactions | Toggle "no category" only. |
| `x` | Transactions | Clear all filters. |
| `s`, `S` | Budgets, Transactions, Balances | Pick a sort column (again to flip it); reverse the sort. Clicking a header also sorts. |
| `v`, `V` | Analytics | Next, previous view. |
| `Enter` | Analytics | Show the selected category's, merchant's, or transaction's transactions. |
| `s`, `S`, `Enter` | Balances | Sort; reverse the sort; show the selected account's transactions. |
| `Enter` | Transactions | Re-categorize the selected transaction, then pick a rule or none. |

## Real-time updates

Instead of waiting for the next scheduled sync, goldman can react when Plaid announces new transactions: `goldman listen` runs all the time and syncs an Item as soon as its webhook arrives. This needs a small Google Cloud setup. Keep the sync timer running too; it catches anything a webhook missed.

### How it works

```text
Plaid ──webhook──▶ relay (Cloud Run) ──▶ Pub/Sub goldman-plaid ──pull──▶ goldman listen
```

Plaid sends a webhook to the relay when an Item has new transactions (`TRANSACTIONS/SYNC_UPDATES_AVAILABLE`) or needs attention (`ITEM/ERROR`, `ITEM/PENDING_EXPIRATION`). The relay checks Plaid's signature on every request and rejects anything not signed by Plaid. It queues each verified webhook in the Pub/Sub subscription `goldman-plaid`, which keeps it for 7 days. A webhook says only that something changed; it has no transaction data or tokens in it. `goldman listen` pulls the queue, syncs the Item (then categorizes and checks alerts, as `goldman sync` does), and only then removes the webhook from the queue. If goldman stops or a sync fails, the webhook stays queued and is handled later.

Webhooks don't make Plaid see a purchase sooner. Plaid still checks each bank 1 to 4 times a day (see [How often new transactions arrive](#how-often-new-transactions-arrive)). They let goldman sync within seconds of Plaid seeing a purchase, instead of at the next timer.

### Set up webhooks

1. Create the Google Cloud resources and deploy the relay, as in the developer guide's [GCP infrastructure](developer-guide.md#gcp-infrastructure). That ends with the relay's URL and a service-account key in `pass` at `gcp/home-key.json`.
2. Set the relay URL in `config.toml`:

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

   Run it again for each environment (`PLAID_ENV=production goldman items set-webhook --all`), and whenever `webhook_url` changes. One relay serves one Plaid environment; see [GCP infrastructure](developer-guide.md#gcp-infrastructure) for switching it to production.

### Check that webhooks arrive

In the sandbox, ask Plaid to send a test webhook, then look at the queue:

```sh
PLAID_ENV=sandbox goldman items fire-webhook nzV9VmlMMEfERonqeKzgSGDNgXvvn7U8ZK6wJ
# Plaid fired TRANSACTIONS/SYNC_UPDATES_AVAILABLE for First Platypus Bank (nzV9VmlMMEfERonqeKzgSGDNgXvvn7U8ZK6wJ)
gcloud pubsub subscriptions pull goldman-plaid --auto-ack --limit 5 --project goldman-1npo \
  --format='table(message.messageId,message.attributes)'
# MESSAGE_ID         ATTRIBUTES
# 23572933700609704  environment=sandbox
#                    item_id=nzV9VmlMMEfERonqeKzgSGDNgXvvn7U8ZK6wJ
#                    webhook_code=SYNC_UPDATES_AVAILABLE
#                    webhook_type=TRANSACTIONS
```

`set-webhook` also makes Plaid send `ITEM/WEBHOOK_UPDATE_ACKNOWLEDGED` to the new URL, so that message shows up in the queue too. `--auto-ack` removes the messages you pulled; leave it off to only look. While `goldman listen` runs, it takes the messages first, so this check is for before you start it. A request that isn't from Plaid gets `401`:

```sh
curl -s -o /dev/null -w '%{http_code}\n' -X POST https://goldman-relay-532034962511.us-east1.run.app -d '{}'
# 401
```

### Run goldman listen

`goldman listen` needs the Plaid secrets and the Google Cloud key from setup in `GCP_HOME_KEY` (the whole JSON). It reads the project from the key, so `config.toml` needs no Google Cloud settings. For the alerts and categorizing it does after each sync, also set `SMTP_PASSWORD` and `TYPESAFE_API_KEY`, as for `goldman sync`.

```sh
export GCP_HOME_KEY="$(pass show gcp/home-key.json)"
PLAID_ENV=sandbox goldman listen
# INFO goldman.app.listen_cli: listening on projects/goldman-1npo/subscriptions/goldman-plaid for sandbox webhooks
```

In another terminal, fire a test webhook (`PLAID_ENV=sandbox goldman items fire-webhook <item_id>`). Within about 20 seconds `listen` logs:

```text
INFO goldman.app.listen: received TRANSACTIONS/SYNC_UPDATES_AVAILABLE item=nzV9VmlMMEfERonqeKzgSGDNgXvvn7U8ZK6wJ
INFO goldman.app.listen_cli: synced First Platypus Bank +0 ~0 -0
INFO goldman.app.listen: acked 1
```

Press Ctrl-C (or send SIGTERM) to stop it: it finishes a sync in progress, leaves any webhooks it hasn't synced in the queue, logs `stopped`, and exits 0. On a server, run it as the `goldman-listen` service instead (see [Running on a server](#running-on-a-server)).

`listen` reads the linked Items from `goldman/token.json` on every sync, so an Item you link while it runs is picked up without a restart. It uses only webhooks of its own Plaid environment and removes others from the queue unused.

### What listen does with each webhook

| Webhook | What happens |
|---|---|
| `TRANSACTIONS/*` (`SYNC_UPDATES_AVAILABLE`, and the older `DEFAULT_UPDATE`, `INITIAL_UPDATE`, `HISTORICAL_UPDATE`) | The Item is synced once it has been quiet for `pubsub.debounce_seconds` (15), or `pubsub.max_wait_seconds` (60) after its first webhook if more keep coming. One sync covers every webhook for the Item. |
| `ITEM/ERROR` with `ITEM_LOGIN_REQUIRED` | The Item is marked as needing a new login, and you get one email: `<bank> needs you to log in again`. |
| `ITEM/PENDING_EXPIRATION`, `ITEM/PENDING_DISCONNECT` | The Item is marked as disconnecting soon, and you get one email: `<bank> will disconnect soon`. Renew it with Fix login. |
| `ITEM/LOGIN_REPAIRED` | The Item is marked OK again. A successful sync does the same. |
| `ITEM/WEBHOOK_UPDATE_ACKNOWLEDGED` | Logged (Plaid confirming `set-webhook`). |
| Other `ITEM` webhooks (other errors, revoked access, new accounts available) | Logged as a warning, with what to do. |
| Anything else, or a webhook for an Item not linked in this environment | Logged and dropped. |

Status emails go out once per Item, status, and day, and only when the status changes. If email isn't configured, the status is still recorded and a warning is logged.

When a sync fails (Plaid is down, the password store is locked), `listen` keeps the Item's webhooks and tries again after 1 minute, then 2, 4, and so on up to every 30 minutes, until a sync succeeds. While the store is locked it logs the `Cannot read the linked Items` error once, not on every try.

With no webhook for 6 hours, `listen` syncs every Item anyway, so it stays useful even without the sync timer.

### Latency

A webhook reaches `goldman listen` within a few seconds of Plaid sending it, and the sync starts 15 seconds later. In the sandbox, a fired webhook was synced and acknowledged 16 seconds after it arrived. The wait that matters is earlier: Plaid only sees a purchase when it next polls the bank, 1 to 4 times a day (see [How often new transactions arrive](#how-often-new-transactions-arrive)).

## Running on a server

goldman runs from systemd user units: `goldman sync` every four hours, a report timer for each report kind, and, once [real-time updates](#real-time-updates) are set up, the `goldman-listen` service. The units live in [`deploy/systemd/`](../deploy/systemd/). They need no root.

### Install on a server

1. Install goldman: `uv tool install --from /path/to/goldman-checkout goldman`. The units expect the program at `~/.local/bin/goldman`.
2. Put `config.toml` in `~/.config/goldman/` with `[plaid]` set to `production` and the `[email]` section filled in. It holds no secrets.
3. Store the secrets in `pass`, one entry each, with the secret on the first line. The units read these entries (change the names in the unit files if yours differ):

   | Entry | Variable | Used by |
   |---|---|---|
   | `plaid/client_id` | `PLAID_CLIENT_ID` | sync, listen |
   | `plaid/secret` | `PLAID_SECRET` | sync, listen |
   | `typesafe-api` | `TYPESAFE_API_KEY` | sync, listen (Jev) |
   | `proton-bridge-smtp` | `SMTP_PASSWORD` | reports, sync and listen (alerts) |
   | `gcp/home-key.json` | `GCP_HOME_KEY` | listen |
   | `goldman/token.json` | none: goldman reads it itself | sync, listen |

4. Unlock the store once after each boot: `encamp secrets unlock`. The units run with `PASSWORD_STORE_GPG_OPTS=--pinentry-mode=error`, so a locked store makes a run fail at once with `No pinentry` instead of waiting for a passphrase.
5. Copy the units and start the timers:

   ```sh
   mkdir -p ~/.config/systemd/user
   cp deploy/systemd/*.service deploy/systemd/*.timer ~/.config/systemd/user/
   systemctl --user daemon-reload
   systemctl --user enable --now goldman-sync.timer goldman-report-daily.timer \
     goldman-report-weekly.timer goldman-report-monthly.timer
   loginctl enable-linger "$USER"
   ```

   `enable-linger` keeps your user services running when you are logged out. Add `goldman-report-quarterly.timer` and `goldman-report-annual.timer` to the `enable` line for those reports.
6. With [real-time updates](#real-time-updates) set up, start the listener too:

   ```sh
   systemctl --user enable --now goldman-listen.service
   systemctl --user status goldman-listen   # active (running)
   ```

   It starts at boot (with linger on) and restarts 30 seconds after a failure, waiting longer after each failure in a row, up to 15 minutes. After a reboot it fails until you unlock the store, then starts on its next restart; webhooks wait in the queue meanwhile.

`goldman link` is interactive, so run it yourself outside systemd. It writes the `goldman/token.json` entry, and the timers and `goldman-listen` see a new Item on their next run; nothing needs restarting.

After upgrading goldman, restart the listener so it runs the new version: `systemctl --user restart goldman-listen`.

### Schedules

| Timer | Runs | Report sent |
|---|---|---|
| `goldman-sync.timer` | 00:15, 04:15, 08:15, 12:15, 16:15, 20:15, up to 5 minutes late | none |
| `goldman-report-daily.timer` | every day, 07:00 | yesterday |
| `goldman-report-weekly.timer` | Monday, 07:05 | last week |
| `goldman-report-monthly.timer` | the 1st, 07:10 | last month |
| `goldman-report-quarterly.timer` | Jan, Apr, Jul, Oct 1st, 07:15 | last quarter |
| `goldman-report-annual.timer` | Jan 1st, 07:20 | last year |
| `goldman-refresh.timer` | every day, 06:45 (optional, billed; see [How often new transactions arrive](#how-often-new-transactions-arrive)) | none |
| `goldman-backup.timer` | every day, 03:30 | none (see [Back up the database](#back-up-the-database)) |

Times are in the server's time zone. Every timer has `Persistent=true`: a run missed while the machine was off happens at the next boot. Reports are sent once per period, so a catch-up run never duplicates one.

### Day to day

```sh
systemctl --user list-timers 'goldman-*'       # next and last run of each timer
journalctl --user -u goldman-sync -n 20        # the last sync: one line per Item
journalctl --user -u 'goldman-report@*' -n 20  # the last reports
journalctl --user -u goldman-listen -f         # webhooks and syncs as they happen
systemctl --user start goldman-sync.service    # run a sync now
```

Logs never contain secrets. A run that fails because the store is locked shows `No pinentry`; run `encamp secrets unlock` and start the service again, or wait for the next timer. To check that no access token reached the journal, this prints nothing:

```sh
journalctl --user -u 'goldman-*' | grep -E 'access-(sandbox|production)'
```

### Check the setup

`goldman doctor` checks everything the units rely on and prints one line per check (`OK`, `WARN`, `FAIL`, or `SKIP`). It exits 1 if any check fails. Secrets come from the environment, so run it the way the units do:

```sh
PLAID_CLIENT_ID="$(pass show plaid/client_id)" PLAID_SECRET="$(pass show plaid/secret)" \
  SMTP_PASSWORD="$(pass show proton-bridge-smtp)" goldman doctor
```

See [`goldman doctor`](#goldman-doctor) for the checks.

### Back up the database

`goldman db backup` copies each database with SQLite's online backup, which is safe while goldman runs, and keeps the newest 14 copies of each in `backups/` beside the database. Enable the nightly timer, which needs no secrets:

```sh
systemctl --user enable --now goldman-backup.timer
```

The access tokens are not in the database; they live in the `pass` entry `goldman/token.json`, which your password-store backup covers.

## Querying your data

goldman keeps everything except secrets in one SQLite file. You can read it with any SQLite tool.

### The database

There are two databases, one per Plaid environment. The production one is `~/.local/share/goldman/goldman.db` by default (`$XDG_DATA_HOME/goldman/goldman.db`); change it with the `database` config key or `GOLDMAN_DATABASE`. The sandbox one is always beside it, with `-sandbox` added to the name: `goldman-sandbox.db` (or `money-sandbox.db` for `database = "~/money.db"`). goldman uses the one for the configured environment. Print its path:

```sh
goldman db path
# /home/you/.local/share/goldman/goldman-sandbox.db
PLAID_ENV=production goldman db path
# /home/you/.local/share/goldman/goldman.db
```

Every goldman command that uses a database creates both (if either is missing) and brings their schemas up to date. To do only that:

```sh
goldman db migrate
# Migrated /home/you/.local/share/goldman/goldman.db to version 2 (production)
# Migrated /home/you/.local/share/goldman/goldman-sandbox.db to version 2 (sandbox)
goldman db migrate
# /home/you/.local/share/goldman/goldman.db is up to date (version 2, production)
# /home/you/.local/share/goldman/goldman-sandbox.db is up to date (version 2, sandbox)
```

The examples below use the production file; put `goldman-sandbox.db` in their place for sandbox data.

The database uses WAL mode: you can read it while goldman is writing, and goldman waits up to 5 seconds for another goldman process that is writing.

Amounts are whole cents: `amount_cents` is positive for money in and negative for purchases; `spend_cents` is the reverse (purchases positive, refunds negative). Dates are `YYYY-MM-DD` text. A transaction counts in the period of its `period_date`: the authorized date if the bank gave one, else the posted date.

### Views

Query the views, not the tables. Their names and columns stay stable across upgrades; the tables may change.

| View | One row per | Columns |
|---|---|---|
| `v_transactions` | Transaction, not removed and not superseded | `transaction_id`, `account_id`, `item_id`, `account_name`, `lineage_id`, `pending_transaction_id`, `amount_cents`, `spend_cents`, `currency`, `date`, `authorized_date`, `period_date`, `name`, `merchant_name`, `plaid_pfc_primary`, `plaid_pfc_detailed`, `pending` (0/1), `category_id`, `category_name` (the budget category; empty until categorized), `counts_toward_spend` (0/1), `classification_source` (`rule`, `jev`, `manual`, `inherited`), `classification_confidence`, `first_seen_at`, `updated_at`, `linked_settlement_id` (set on a transaction linked to the card or bank charge that paid for it), `transaction_category_id`, `transaction_category_name` (the finer category that was chosen). A charge that has been linked to the order lines it paid for is superseded: left out here, so the lines carry the spend. No links exist yet in this release. |
| `v_transaction_links` | Link between a detail and the charge that paid for it | `detail_id`, `detail_name`, `detail_cents`, `detail_date`, `settlement_id`, `settlement_name`, `settlement_cents`, `settlement_date`, `method` (`auto` or `manual`), `confidence`, `created_at` |
| `v_spend_by_category_month` | Month and budget category | `month` (`YYYY-MM`), `category_id`, `category_name` (`unclassified` when not yet categorized), `spend_cents`, `transaction_count`. Leaves out categories that don't count toward spending, such as transfers. |
| `v_spend_by_transaction_category_month` | Month and transaction category | `month`, `transaction_category_id`, `transaction_category_name` (`unclassified` when not yet categorized), `category_id`, `category_name` (its budget category), `spend_cents`, `transaction_count`. The same transactions as the view above, split finer. |
| `v_budget_status` | Monthly budget, this month | `period_start`, `period_end` (exclusive), `category_id`, `category_name`, `budget_id`, `cap_cents`, `spent_cents`, `remaining_cents`, `fraction` (spent / cap, 4 places). "This month" uses the server's local time. A budget change dated mid-month applies from the next month. |
| `v_account_balances` | Account that is not retired and has been read | `account_id`, `institution_name`, `account_name`, `official_name`, `mask`, `type`, `subtype`, `is_liability` (0/1: credit and loan accounts), `taken_at` (UTC), `current_cents`, `available_cents`, `limit_cents` (any may be empty), `currency`. The newest reading only. The history is in the `balance_snapshots` table (one row per account per sync), which, like other tables, may change between versions. `current_cents` is as the bank reports it: on a credit or loan account it is what you owe, as a positive number. |
| `v_review_queue` | Transaction with no category yet | `transaction_id`, `account_name`, `period_date`, `amount_cents`, `spend_cents`, `currency`, `name`, `merchant_name`, `plaid_pfc_primary`, `plaid_pfc_detailed`, `pending`, `classification_source`, `classification_confidence`, `suggested_transaction_category_id`, `suggested_transaction_category_name` (the classifier's guess when it was not confident enough) |

Views have no order; add `ORDER BY`.

### With sqlite3

Open the database read-only, so a mistyped statement can't change it:

```sh
sqlite3 -readonly ~/.local/share/goldman/goldman.db \
  'SELECT month, category_name, spend_cents / 100.0 AS spend
   FROM v_spend_by_category_month ORDER BY month DESC, spend DESC LIMIT 10'
```

`goldman db shell` opens an interactive `sqlite3` session on the database (read-write; type `.quit` to leave). A write to a goldman table from outside goldman can break it, so stick to `SELECT`.

### With Datasette

[Datasette](https://datasette.io/) gives a browsable web UI with filters and JSON:

```sh
uvx datasette serve ~/.local/share/goldman/goldman.db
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

Copy the database safely while goldman may be running with SQLite's backup command (don't `cp` the file: recent changes can still be in `goldman.db-wal`):

```sh
sqlite3 -readonly ~/.local/share/goldman/goldman.db ".backup /path/to/goldman-backup.db"
```

## Configuration

goldman runs with no config file at all: every key has a default. Create `~/.config/goldman/config.toml` only for what you want to change.

### Where settings come from

The config file is the first of these that is given:

1. `--config PATH`
2. `$GOLDMAN_CONFIG`
3. `$XDG_CONFIG_HOME/goldman/config.toml`, which is `~/.config/goldman/config.toml` unless `XDG_CONFIG_HOME` is set

A missing config file is not an error, even one named with `--config`: goldman uses the defaults.

For each setting, the first match wins:

1. An environment variable override, for the few keys that have one (see [Environment variables](#environment-variables)).
2. The config file.
3. The built-in default.

Paths in the config file may start with `~`. Relative paths are relative to the config file's directory. Relative paths in environment variables are relative to the current directory.

goldman checks the whole file when it starts. Unknown keys, wrong types, and out-of-range values are errors, and goldman lists every problem at once (see [Troubleshooting](#troubleshooting)).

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
redirect_uri = ""                    # optional https:// OAuth redirect
refresh_enabled = false              # allow on-demand refresh (a separately billed Plaid add-on)

[link]
port = 8765                          # port of the local account-linking page

[classification]
min_confidence = 0.7                 # below this, a transaction goes to the review queue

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
```

### Config keys

| Key | Type | Default | Meaning |
|---|---|---|---|
| `timezone` | IANA zone name | system zone | Decides what "today" is and where day, week, and month boundaries fall. |
| `week_start` | weekday name | `"monday"` | First day of a budget week. Case does not matter. |
| `database` | path | `~/.local/share/goldman/goldman.db` | The production SQLite database. The sandbox one is the same path with `-sandbox` before the suffix. Override: `GOLDMAN_DATABASE`. |
| `token_entry` | pass entry name | `"goldman/token.json"` | The `pass` entry holding Plaid access tokens. Override: `GOLDMAN_TOKEN_ENTRY`. |
| `plaid.environment` | `"sandbox"` or `"production"` | `"sandbox"` | Which Plaid environment to use. Override: `PLAID_ENV`. |
| `plaid.country_codes` | list of 2-letter codes | `["US"]` | Countries whose institutions Link offers. |
| `plaid.days_requested` | integer 1-730 | `730` | Days of history requested when an account is linked. It cannot change for an Item after linking. |
| `plaid.webhook_url` | `https://` URL or `""` | `""` | Webhook URL registered on new Items. |
| `plaid.redirect_uri` | `https://` URL or `""` | `""` | OAuth redirect URI. `http://localhost` or `http://127.0.0.1` is accepted only in sandbox. |
| `plaid.refresh_enabled` | boolean | `false` | Allows `goldman sync --refresh`, which uses Plaid's separately billed refresh add-on. |
| `link.port` | integer 1-65535 | `8765` | Port of the local linking page. |
| `classification.min_confidence` | number 0-1 | `0.7` | Minimum classifier confidence to accept a category. |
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
| `pubsub.subscription` | string | `"goldman-plaid"` | Pub/Sub subscription `goldman listen` pulls webhooks from, in the project named by the `GCP_HOME_KEY` key. |
| `pubsub.debounce_seconds` | integer >= 0 | `15` | Quiet time to wait after a webhook before syncing. |
| `pubsub.max_wait_seconds` | integer >= `debounce_seconds` | `60` | Longest time to delay a sync while webhooks keep arriving. |

### Secrets

Secrets are the Plaid client ID and secret, the SMTP password, the TypeSafe API key, and the Google Cloud key. goldman reads them only from environment variables. Empty values are ignored and surrounding whitespace is stripped.

| Secret | Environment variable |
|---|---|
| `plaid-client-id` | `PLAID_CLIENT_ID` |
| `plaid-secret` | `PLAID_SECRET` |
| `smtp-password` | `SMTP_PASSWORD` |
| `typesafe-api-key` | `TYPESAFE_API_KEY` |
| `gcp-home-key` | `GCP_HOME_KEY` (the whole service-account JSON) |

To keep them in `pass`, fill the variables from it when you run goldman, for example `export SMTP_PASSWORD="$(pass show email/bridge)"`.

Secret values and IDs never go in `config.toml`. goldman refuses to start if the file has a key that looks like a secret (any key containing `secret`, `password`, `api_key`, `token`, `private_key`, or `credential`, unless it ends in `_file`). The error does not repeat the value.

goldman never prints or logs a secret's value. Any secret goldman has loaded is replaced by `***` in its log output.

Plaid access tokens are not configured here. goldman writes them to its `pass` entry when you link an account (see [Where tokens are stored](#where-tokens-are-stored)).

### Checking your configuration

```sh
PLAID_SECRET=example-secret goldman config show
```

Output with no config file (paths shortened):

```text
# Config file: /home/you/.config/goldman/config.toml (not found; defaults)

timezone = "America/New_York"
week_start = "monday"
database = "/home/you/.local/share/goldman/goldman.db"
# sandbox database (derived): /home/you/.local/share/goldman/goldman-sandbox.db
...
# Secrets (environment variables only)
# plaid-client-id: unset (env PLAID_CLIENT_ID)
# plaid-secret: *** (env PLAID_SECRET)
# smtp-password: unset (env SMTP_PASSWORD)
# typesafe-api-key: unset (env TYPESAFE_API_KEY)
# gcp-home-key: unset (env GCP_HOME_KEY)
```

## Reference

### `goldman`

```sh
goldman [OPTIONS] [COMMAND]
```

With no command on a terminal (input and output both), goldman opens the [TUI](#using-the-tui). Otherwise it prints its help and exits 0.

| Option | Default | Description |
|---|---|---|
| `--version` | | Print `goldman <version>` and exit. |
| `--config PATH` | `$GOLDMAN_CONFIG`, else `~/.config/goldman/config.toml` | Config file to read. A missing file means all defaults. |
| `--log-level LEVEL` | `WARNING`, or `INFO` for `goldman listen` (or `$GOLDMAN_LOG_LEVEL`) | One of `debug`, `info`, `warning`, `error`, any case. Logs go to stderr. Lines start with a timestamp, except under systemd (when `JOURNAL_STREAM` is set), where the journal adds its own. |
| `--help` | | Show usage and the list of commands, then exit. |

Global options go before the command: `goldman --config ./test.toml config show`.

Exit codes: `0` success, `1` a goldman error (printed to stderr as `error: ...`), `2` a usage error such as an unknown option.

### `goldman tui`

```sh
goldman tui
```

Opens the [TUI](#using-the-tui), also when input or output is not a terminal. Exits 0 when you quit.

### `goldman config show`

Prints the effective configuration as TOML: the file found (or not), then every setting after defaults and overrides. Unset values appear as comments (`# host is unset`). Then one comment per secret: `*** (env VAR)` when its variable is set, or `unset (env VAR)`. Secret values are never shown.

The output is valid TOML, so `goldman config show > config.toml` gives a complete starting file.

### `goldman link`

```sh
goldman link [--open]
```

Starts the Link page on `http://127.0.0.1:<link.port>/` and prints its URL, including the per-run key, and an SSH tunnel command. Runs until Ctrl-C. See [Linking accounts](#linking-accounts).

| Option | Description |
|---|---|
| `--open` | Also open the URL in a browser on this machine. |

Needs the `plaid-client-id` and `plaid-secret` secrets (see [Secrets](#secrets)), and exits 1 naming whichever is missing. Exits 1 if the port is in use.

### `goldman link list`

Prints the Items for the configured Plaid environment: Item id, institution, accounts (name and mask), and link date. Never prints tokens.

```text
ITEM    INSTITUTION          ACCOUNTS                LINKED
8RqXyz  First Platypus Bank  Plaid Checking (0000)   2026-11-22
```

With nothing linked it prints `No sandbox Items are linked. Run goldman link.`

### `goldman accounts`

Lists every account goldman has stored for the configured Plaid environment, one per line, with the id that `--account` accepts. Accounts appear after the first `goldman sync`; accounts retired by a replaced Item are left out.

```text
ACCOUNT ID  INSTITUTION          NAME           MASK  TYPE      ITEM
acct-1      First Platypus Bank  Plaid Checking  0000  checking  8RqXyz
acct-2      First Platypus Bank  Plaid Saving    1111  savings   8RqXyz
```

With none stored it prints `No accounts. Run goldman sync.`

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

Imports an Amazon "Your Orders" export. See [Importing Amazon orders](#importing-amazon-orders). Prints the rows read, the order lines and refunds added, updated, and unchanged, what was skipped and why, and how many Amazon transactions still wait for a category, then runs [`goldman reconcile`](#goldman-reconcile) and prints its summary line.

While it works, it logs a line to stderr as each step starts (reading the zip, comparing it with the database, linking, classifying) and one line per transaction it classifies, such as `2026-11-11 Amazon -$10.00 -> shopping-books (jev, 0.91)`. Classifying asks Jev about each new or changed order line, so a large export takes a while. `--log-level WARNING` silences the lines.

| Option | Description |
|---|---|
| `--since YYYY-MM-DD` | Skip orders before this day. Default: the oldest transaction from any other account. |
| `--all` | Import every order. Not allowed with `--since`. |
| `--dry-run` | Report what would change; write nothing. |

Errors (a file that isn't a zip, a zip without `Order History.csv` or `Refund Details.csv`, or a spreadsheet missing a column) say what is missing and exit 1.

### `goldman link import`

```sh
goldman link import PATH [--yes]
```

Imports Items from a Plaid Quickstart `tokens.json` into the token entry, after showing them and asking to confirm. Skips Items already present. See [Import Items from the Plaid Quickstart](#import-items-from-the-plaid-quickstart).

| Option | Description |
|---|---|
| `--yes`, `-y` | Don't ask to confirm. |

Exits 1 if `PATH` can't be read or isn't a valid tokens file, or if you answer no.

### `goldman link remove`

```sh
goldman link remove ITEM_ID [--yes]
```

Removes the Item at Plaid and deletes it from the token entry, after asking to confirm. Exits 1 if the Item isn't in the token entry for the configured environment, if Plaid refuses (the entry is kept), or if you answer no.

| Option | Description |
|---|---|
| `--yes`, `-y` | Don't ask to confirm. |

### `goldman link reset-login`

```sh
goldman link reset-login ITEM_ID
```

Sandbox only: makes a sandbox Item need a new login, so you can try **Fix login**. Exits 1 with `reset-login works only with plaid.environment = "sandbox"` in production.

### `goldman sync`

```sh
goldman sync [--item ITEM_ID] [--refresh]
```

Downloads new, changed, and removed transactions for every Item of the configured Plaid environment and prints `<institution>: +added ~changed -removed` per Item, then categorizes the new and changed transactions and prints `Classified N: ...` when it did (see [Categorizing transactions](#categorizing-transactions)), then sends any due alerts and prints `Sent N alerts:` with their subjects (see [Alerts](#alerts)). See [Syncing transactions](#syncing-transactions).

| Option | Description |
|---|---|
| `--item ITEM_ID` | Sync only this Item. Exits 1 if it isn't linked in this environment. |
| `--refresh` | Ask Plaid to check the banks first. Exits 1 unless `plaid.refresh_enabled` is true. |

With nothing linked it prints `No linked Items for the sandbox environment; run goldman link to add one.` and exits 0. Exits 1 if any Item failed (after trying every Item), if the Plaid secrets are unset or the password store is locked, or if sending an alert failed. Alerts that can't be sent because email isn't configured print a warning but don't change the exit status.

### `goldman transactions`

```sh
goldman transactions [--since YYYY-MM-DD] [--account NAME] [--limit N]
```

Lists stored transactions, newest first: date, account, amount (purchases negative), merchant or description, category, and whether it is still pending. `--limit` defaults to 20. `--account` takes an account name (any case) or account id, and exits 1 if none matches. Prints `No transactions` when there are none.

### `goldman recurring`

```sh
goldman recurring [--inflows] [--all] [--json]
```

Asks Plaid for the repeating charges (or, with `--inflows`, deposits) on every linked account of the configured environment and prints one row per stream: name, account, how often, average amount, average per month, last date, and predicted next date, then a count and a monthly total. See [Subscriptions and repeating charges](#subscriptions-and-repeating-charges). `--all` includes inactive streams. `--json` prints a list of objects with the same fields (amounts as decimal strings). Prints `No repeating charges` (or `deposits`) when there are none. An Item that Plaid rejects is reported on stderr and the rest still print; the exit code is then 1.

### `goldman rules`

```sh
goldman rules init
goldman rules list [--all]
goldman rules add FIELD PATTERN CATEGORY [--kind exact|contains|regex] [--priority N] [--min AMOUNT] [--max AMOUNT]
goldman rules disable ID
goldman rules enable ID
goldman rules test TEXT
```

Manage classification rules; see [Rules](#rules). CATEGORY is a transaction category. `init` creates a rule per Plaid category that maps to an existing default transaction category (idempotent). `list` shows rules in the order they are tried, without disabled ones unless `--all`. `add` takes FIELD `merchant`, `name`, `plaid_pfc`, or `account`; `--kind` defaults to `exact` and `--priority` to 100. `test` shows the first rule that would match TEXT tried as a merchant, name, Plaid category, and account, ignoring spend limits. Exits 1 for an unknown category, rule, or an invalid rule (such as a regex that doesn't compile), and 2 for a bad amount or option value.

### `goldman categorize`

```sh
goldman categorize TRANSACTION_ID CATEGORY [--rule]
```

Sets a transaction's category (a transaction category) by hand; rules and Jev never replace it. `--rule` also adds a rule for the transaction's merchant (or name). Then sends any alert the new category made due (`categorize`, `review`, and `reclassify` all do; a failure to send is printed but doesn't fail the command). Exits 1 for an unknown transaction, or a transaction category that is unknown or archived.

### `goldman txn-category`

```sh
goldman txn-category list [--all]
goldman txn-category add NAME BUDGET_CATEGORY [--description TEXT]
goldman txn-category rename OLD NEW
goldman txn-category assign NAME BUDGET_CATEGORY
goldman txn-category describe NAME [TEXT]
goldman txn-category archive NAME
```

Manage transaction categories; see [Two levels](#two-levels-transaction-categories-and-budget-categories). `list` shows each with its budget category and description (`--all` adds archived ones). `add` puts a new one under an existing budget category. `assign` moves one to another budget category, with its past transactions, and sends any alert that made due. `describe` sets the hint Jev reads (empty clears it). `archive` stops new transactions going to it and is refused while a rule uses it. Names are unique ignoring case. Exits 1 for an unknown or duplicate name, or an unknown or archived budget category.

### `goldman review`

```sh
goldman review [--interactive | --list]
```

Walks the transactions that have no category, oldest first; see [Review what is left](#review-what-is-left). Prints `Nothing to review` when the queue is empty. On a terminal it is interactive; otherwise it prints the queue. Ending the input (Ctrl-D) quits.

### `goldman reclassify`

```sh
goldman reclassify [--since YYYY-MM-DD] [--source rule|jev]
```

Runs rules and Jev again; see [Run the pipeline again](#run-the-pipeline-again). Prints the same `Classified N: ...` line as `sync`. Exits 2 for a bad date.

### `goldman budget init`

Creates the default budget categories that don't exist yet, and a transaction category of the same name under each one that has none. Prints `Created N categories` or `Categories already exist`.

### `goldman budget categories`

```sh
goldman budget categories [--all]
```

Lists categories by name with whether they count toward spending. `--all` adds archived ones and an `ARCHIVED` column.

### `goldman budget category`

| Command | Effect |
|---|---|
| `category add NAME [--no-spend]` | Adds a budget category, and a transaction category of the same name under it. `--no-spend` leaves it out of spending (like income). Exits 1 if the name exists. |
| `category rename OLD NEW` | Renames a category. Its budgets and transactions follow it. |
| `category archive NAME [--force]` | Archives a category. Exits 1 if it has a budget, unless `--force` ends the budget first, or if transaction categories still belong to it. |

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

Every version, oldest first. An ended budget shows `ended` as its cap.

### `goldman budget status`

```sh
goldman budget status [--period week|month|quarter|year] [--date YYYY-MM-DD] [--json]
```

Cap, spent, remaining, and share used for each budget of that period kind. With `--json`: `category`, `cap_cents`, `spent_cents`, `remaining_cents`, and `fraction`.

### `goldman report`

```sh
goldman report KIND [--period-of DATE] [--dry-run [--out FILE]] [--force]
```

Emails the `daily`, `weekly`, `monthly`, `quarterly`, or `annual` report for the period that just ended (a week starts on `week_start`), once per period. Prints `Sent daily report for 2026-11-21`, or `Daily report for 2026-11-21 already sent; skipping`. See [Reports](#reports).

| Option | Description |
|---|---|
| `--period-of DATE` | Report the period that contains `DATE` (`YYYY-MM-DD`) instead. |
| `--dry-run` | Write the HTML to standard output instead of sending. Sends nothing and records nothing. |
| `--out FILE` | With `--dry-run`, write the HTML to `FILE`. |
| `--force` | Send even if already sent, and record it. Asks first on a terminal. Can't be combined with `--dry-run`. |

Exits 1 for an unknown kind, a bad date, an unset `SMTP_PASSWORD`, an incomplete `[email]` section, or a send failure.

### `goldman email test`

```sh
goldman email test
```

Sends a one-line message to the `email.to` addresses and prints `Sent a test email to ...`. Exits 1 if email isn't configured or sending fails.

### `goldman alerts check`

```sh
goldman alerts check [--dry-run]
```

Sends every alert that is due and not sent yet, and prints `Sent N alerts:` with their subjects, or `No new alerts`. `--dry-run` prints `Would send N alerts:` and sends and records nothing. Exits 1 if alerts are due but email isn't configured, or sending fails; unsent alerts go out on the next check. See [Alerts](#alerts).

### `goldman alerts list`

```sh
goldman alerts list [--since YYYY-MM-DD]
```

Lists the alerts goldman has recorded, oldest first: when, status (`sent`, or `claimed` while being sent), kind, category, threshold, period start, and the charge. A budget email that covered several thresholds shows one row per threshold. `--since` keeps alerts from that day on (in the configured time zone). Prints `No alerts` when there are none; exits 2 for a bad date.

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

Sends the webhooks of every Item in the configured Plaid environment (`--all`), or of the given Items, to `plaid.webhook_url` (Plaid's `/item/webhook/update`). Give exactly one of `--all` and `--item`. Exits 1 if `plaid.webhook_url` is unset, an Item isn't linked in this environment (before calling Plaid), or Plaid refuses any Item; the others are still updated. Needs `PLAID_CLIENT_ID` and `PLAID_SECRET`.

### `goldman items fire-webhook`

```sh
goldman items fire-webhook ITEM_ID [--code SYNC_UPDATES_AVAILABLE|DEFAULT_UPDATE]
```

Sandbox only: asks Plaid to send the Item a `TRANSACTIONS` webhook (default code `SYNC_UPDATES_AVAILABLE`), to test the relay. Exits 1 with `fire-webhook works only with plaid.environment = "sandbox"` in production.

### `goldman listen`

```sh
goldman listen
```

Pulls Plaid webhooks from the Pub/Sub subscription `pubsub.subscription` and syncs, categorizes, and checks alerts for each Item they name, until stopped with SIGTERM or Ctrl-C (then exits 0). Logs every webhook, sync, and acknowledgement at `INFO` to stderr. See [Real-time updates](#real-time-updates).

Needs `PLAID_CLIENT_ID`, `PLAID_SECRET`, and Google Cloud credentials: `GCP_HOME_KEY` (a service-account key JSON, whose `project_id` names the project), else [Application Default Credentials](https://cloud.google.com/docs/authentication/application-default-credentials). `SMTP_PASSWORD` and `TYPESAFE_API_KEY` are optional, as for `goldman sync`. Exits 1 at start if any of that is missing, and later if the subscription is missing or the credentials may not pull it. Network errors and Plaid failures don't stop it: it logs them and tries again.

### `goldman db migrate`

```sh
goldman db migrate
```

Creates the production and sandbox databases (and their directory, mode `700`) if they don't exist and applies any schema updates. Prints one line per database: `Migrated <path> to version N (<environment>)`, or `<path> is up to date (version N, <environment>)`. Safe to run any time, including while other goldman commands run. Exits 1 if the database is from a newer goldman (see [Troubleshooting](#troubleshooting)).

### `goldman db backup`

```sh
goldman db backup [--to DIR] [--keep N]
```

Copies each existing database (production and sandbox) to `<name>-YYYYMMDD-HHMMSS.db` in `DIR` (default `backups/` beside the database, mode `700`; the copies are mode `600`), then deletes all but the newest `N` copies of each (default 14). Only files with that exact name pattern are ever deleted. Safe while goldman is running. Exits 1 if there is no database to back up.

### `goldman db path`

Prints the database path for the configured Plaid environment (see [The database](#the-database)). Doesn't create the file.

### `goldman db shell`

Migrates both databases, then replaces itself with `sqlite3 <path>` on the configured environment's database. Exits 1 with `sqlite3 is not installed` if `sqlite3` isn't on `PATH` (on Debian: `sudo apt install sqlite3`).

### `goldman doctor`

```sh
goldman doctor
```

Prints `OK`, `WARN`, `FAIL`, or `SKIP`, a name, and a detail for each check, and exits 1 if any fails:

| Check | Fails when | Warns when |
|---|---|---|
| `config` | never (an invalid file stops goldman before any check) | the file doesn't exist and defaults are used |
| `plaid-client-id`, `plaid-secret` | the environment variable is unset | never |
| `smtp-password`, `typesafe-api-key`, `gcp-home-key` | never | the variable is unset (the feature that needs it won't work) |
| `token store` | the `pass` entry can't be read (locked store, damaged entry) | it holds no Items for the configured environment |
| `database` | the file is missing, not at the newest schema, or not in WAL mode | never |
| `items` | never | there are no Items, or one needs attention |
| `smtp` | the server can't be reached, or refuses the login (nothing is sent) | never |
| `pubsub` | the subscription doesn't exist or can't be pulled (nothing is pulled) | never |

`smtp` is skipped when `[email] host` is unset, and `pubsub` when `GCP_HOME_KEY` is unset. Secret values never print.

### Environment variables

| Variable | Effect |
|---|---|
| `GOLDMAN_CONFIG` | Config file path, when `--config` is not given. |
| `GOLDMAN_LOG_LEVEL` | Default for `--log-level`. |
| `GOLDMAN_DATABASE` | Overrides `database` (the production path; the sandbox path follows it). |
| `GOLDMAN_TOKEN_ENTRY` | Overrides `token_entry`. |
| `PLAID_ENV` | Overrides `plaid.environment` (`sandbox` or `production`, any case). |
| `PLAID_CLIENT_ID`, `PLAID_SECRET`, `SMTP_PASSWORD`, `TYPESAFE_API_KEY`, `GCP_HOME_KEY` | Secret values (see [Secrets](#secrets)). |
| `PASSWORD_STORE_DIR`, `PASSWORD_STORE_KEY`, `PASSWORD_STORE_GPG_OPTS` | Used as `pass` uses them, for the token entry. |
| `XDG_RUNTIME_DIR` | Where the token lock lives (`goldman/token.lock`); else `~/.local/state/goldman/`. |
| `XDG_CONFIG_HOME`, `XDG_DATA_HOME` | Move the default config and data directories. Ignored unless absolute. |
| `TZ` | Default `timezone`, when it names a zone. |

Empty environment variables are ignored.

## Troubleshooting

**`error: Invalid configuration:` followed by a list.** Each line names the file and the key, for example `/home/you/.config/goldman/config.toml: link.port must be between 1 and 65535 (got 0)`. Fix every listed key; goldman reports them all at once.

**`unknown key plaid.clientid`.** The key is misspelled or in the wrong table. Compare it with [Config keys](#config-keys).

**`alerts.single_charge_over must be a string such as "250.00"`.** Quote the amount. goldman never reads money from TOML numbers, so it cannot pick up a rounding error.

**`plaid.secret looks like a secret`.** Move the value out of `config.toml` into its environment variable (see [Secrets](#secrets)). If the key is not a secret, it is still not a valid key: check the spelling.

**`Cannot read the pass entry goldman/token.json`** or **`Cannot write the pass entry ...`.** The password store is locked, or gpg can't use your key. Run `encamp secrets unlock`, then check `pass show goldman/token.json > /dev/null`.

**`error: plaid-client-id is not set.`** or **`plaid-secret is not set.`** from `goldman link`. Set `PLAID_CLIENT_ID` and `PLAID_SECRET`. See [Before you start](#before-you-start).

**The page says `Open the URL that goldman link printed`.** The address is missing the `?k=...` key, or `goldman link` was restarted and the key changed. Open the URL from the latest run.

**The page says `Wrong host`.** The browser's address must be `127.0.0.1:<port>` or `localhost:<port>` with the same port goldman listens on. Use `ssh -L 8765:127.0.0.1:8765`, not a different local port.

**`Cannot listen on 127.0.0.1:8765`.** Another program (or another `goldman link`) has the port. Stop it, or set a different `link.port`.

**`Plaid link/token/create failed (INVALID_API_KEYS)`.** The client ID and secret don't match each other or the environment. Sandbox and production have different secrets.


**`<institution>: needs a new login; run goldman link and choose Fix login`** from `goldman sync`. See [When an Item needs attention](#when-an-item-needs-attention).

**`--refresh calls Plaid /transactions/refresh, a separately billed add-on`.** Set `refresh_enabled = true` under `[plaid]` in `config.toml` if you want to pay for it, or run `goldman sync` without `--refresh`.

**`goldman listen` logs `Cannot read the linked Items: Cannot read the pass entry goldman/token.json`.** The password store got locked while `listen` was running. Run `encamp secrets unlock`. Webhooks wait in the queue, and `listen` syncs them on its next try (within 30 minutes) and logs `The linked Items are readable again`.

**`goldman-listen` keeps restarting with `No pinentry` in the journal.** The store was locked when the service started (after a reboot). Run `encamp secrets unlock`; the next restart succeeds.

**`Pub/Sub pull on projects/.../subscriptions/goldman-plaid failed: PermissionDenied`.** The key in `GCP_HOME_KEY` isn't the `goldman-home` key, or `goldman-home` lost `roles/pubsub.subscriber` on the subscription. Check with `gcloud pubsub subscriptions get-iam-policy goldman-plaid --project goldman-1npo`. `NotFound` means the subscription name or project is wrong.

**`No Google Cloud credentials`.** Set `GCP_HOME_KEY` to the key JSON (`export GCP_HOME_KEY="$(pass show gcp/home-key.json)"`).

**Webhooks in the dead-letter queue.** Pub/Sub moves a webhook to `goldman-plaid-dlq` after 5 deliveries that weren't acknowledged, which only happens if `listen` crashes or is restarted repeatedly while holding it. Look at them with `gcloud pubsub subscriptions pull goldman-plaid-dlq --limit 5 --project goldman-1npo`. They're safe to discard (add `--auto-ack`): a webhook carries no data, and the next sync of the Item fetches everything it announced.

**`goldman sync` prints `+0 ~0 -0` right after linking.** Plaid may still be loading the Item's history. Try again in a few minutes.

**`the database is busy; try again`.** Another program held a write lock on the database for more than 5 seconds. A long-running `sqlite3` session with an open transaction (`BEGIN` without `COMMIT`) is the usual cause; end it.

**`The database is at schema version N, newer than this goldman supports`.** A newer goldman upgraded the database. Install that version again (see [Installation](#installation)); goldman never downgrades a database.

**A bank's login window closes without linking.** For OAuth banks, use a desktop browser and allow pop-ups for the page. If it still fails, set up the [redirect fallback](#banks-that-use-oauth).
