# goldman recipes

How to do each job with goldman. Back to the [user guide](index.md).

## Contents

- [Safe test run](#safe-test-run)
- [Manage device tokens](#manage-device-tokens)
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
- [Querying your data](#querying-your-data)
  - [The database](#the-database)
  - [With goldman db shell](#with-goldman-db-shell)
  - [With sqlite3](#with-sqlite3)
  - [With Datasette](#with-datasette)
  - [With DuckDB](#with-duckdb)
  - [Backups](#backups)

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

**Other commands act at once.** In particular, `sync`, `categorize`, `review`, and `reclassify` can send alert emails, `report` (without `--dry-run`), `alerts check` (without `--dry-run`), `email test`, and `alerts test` send email, `items set-webhook` and `link remove` change things at Plaid, and `db backup` deletes copies beyond `--keep`.

## Manage device tokens

On the server:

```sh
goldman server token list
# laptop   2026-12-16 20:19 UTC
# myserver 2026-12-16 20:21 UTC
goldman server token revoke laptop
# Revoked 'laptop'
```

A revoked token stops working at once; the server needn't restart. A device's next command fails until it gets a new token (`server token add`, then `goldman connect`).

## Linking accounts

goldman reads your accounts through [Plaid](https://plaid.com). Each bank or card login you link becomes an Item. Link from the desktop app's [Institutions view](desktop-app.md#the-institutions-view), or from a small web page that `goldman link` serves on the machine you run it on, at `127.0.0.1`, so nothing is exposed to your network. The page talks to the server, which holds the Plaid secrets and stores the new Item.

### Before you start

You need a Plaid account and its keys from the [Plaid dashboard](https://dashboard.plaid.com/developers/keys): a client ID and a secret for the environment you want.

| Environment | What it links | Logins |
|---|---|---|
| `sandbox` (default) | Plaid's test institutions, with fake data | `user_good` / `pass_good`; one-time code `123456` |
| `production` | Your real accounts (needs production access approved by Plaid) | Your real bank logins |

The server needs both keys (see [Secrets](index.md#secrets)). With them in [`pass`](https://www.passwordstore.org/) as `plaid/client_id`, `plaid/secret_sandbox`, and `plaid/secret`, the server's `config.toml` has:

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
| **Replace it** | Saves the new Item, then removes the old one at Plaid and from the token entry. |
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

The server asks Plaid to delete the Item (its access token stops working and Plaid stops billing for it), then deletes it from the token entry. If Plaid has already deleted the Item, it just deletes the entry. This cannot be undone; to get the account back, link it again.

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

The server keeps the access token for every linked Item in one [`pass`](https://www.passwordstore.org/) entry, `goldman/token.json` (`token_entry` in the config), encrypted to your GnuPG key like your other `pass` entries. An access token is a permanent key to read that Item's accounts. The entry is a JSON document that also records each Item's environment, institution, accounts, and link time. goldman only uses the Items whose environment matches `plaid.environment`, so sandbox and production Items share the entry. Clients never see it.

- The server reads it with `gpg --decrypt`, the same way `pass show` does, so the store must be unlocked: run `encamp secrets unlock` on the server once per boot (see the [encamp secrets guide](https://github.com/1npo/encamp/blob/main/docs/guides/secrets.md)). If it is locked, commands that need it stop with ``Cannot read the pass entry goldman/token.json. If the password store is locked, run `encamp secrets unlock` and try again.``, and scheduled jobs try again later.
- Writes are encrypted to the store's `.gpg-id` recipients (or `PASSWORD_STORE_KEY`) and replace the entry atomically, under a lock in `$XDG_RUNTIME_DIR/goldman/`, so two goldman processes cannot overwrite each other.
- goldman honours `PASSWORD_STORE_DIR` and `PASSWORD_STORE_GPG_OPTS` like `pass` does.
- Don't print it on a shared screen. To look at it without the tokens, use `goldman link list`.

If the token for an Item is lost, the Item can't be used or removed through goldman: remove it in the Plaid dashboard and link the account again.

## Syncing transactions

`goldman sync` asks the server to download what changed since the last sync for every linked Item in its environment: new transactions, changed ones, and ones the bank removed. It also saves a reading of each account's balances (see [Balances](#balances)); if that call fails, the sync still stores the transactions and logs a warning. It keeps one position (a cursor) per Item and saves it in the same database transaction as the changes, so an interrupted sync loses nothing and running it again is always safe.

The server syncs on its own every four hours (see [Schedules](server.md#schedules)), and at once when Plaid announces new transactions if [real-time updates](server.md#real-time-updates) are set up. Run `goldman sync` when you want fresh data now. The server needs the Plaid secrets and its password store unlocked to read the access tokens.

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

With `refresh_enabled = true`, the server's `refresh` job runs at 06:45: it asks Plaid to refresh every Item, waits two minutes, and syncs, so the 07:00 report includes whatever Plaid found. It costs one refresh per Item per day. With `refresh_enabled = false` (the default) the job does nothing. Set `refresh = "off"` in [`[schedule]`](config-keys.md#schedule-keys) to turn it off either way.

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

The bank wants you to log in again (a changed password, expired consent). goldman records this and syncs the other Items. Run `goldman link`, choose Fix login for that Item (see [Fix a login](#fix-a-login)), then run `goldman sync` again. With [real-time updates](server.md#real-time-updates) set up, you also get an email when this happens, and when Plaid warns that a connection will expire soon (see [What the server does with each webhook](server.md#what-the-server-does-with-each-webhook)).

Any other failure prints `<institution>: failed: <reason>` and the rest still sync. `goldman sync` exits 1 if any Item failed.

### Relinked accounts

If you linked an account again and chose Replace (see [Link an account](#link-an-account)), the new Item downloads the same history again. On its sync, goldman retires the old Item and its accounts, and hides the old Item's transactions from the new Item's earliest transaction date on, so nothing is counted twice. Older history from the old Item stays.

### Balances

Every sync saves each account's balances, read from Plaid's `/accounts/get`. Those are the figures the bank last gave Plaid, usually refreshed a few times a day, not live; goldman never asks Plaid for real-time balances, which Plaid bills per request. History starts with the first sync, since Plaid gives only the current balance. Query the newest reading with the `v_account_balances` view, and the history with the `balance_snapshots` table (see [Views](views.md#views)). Each sync adds one row per account to the history.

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

By default goldman imports orders from the day of the oldest transaction it has from anywhere else, so years of older Amazon history don't flood the review queue. `--since YYYY-MM-DD` picks a day; `--all` imports everything; `--dry-run` shows the counts and writes nothing. See [`goldman import amazon`](commands.md#goldman-import-amazon).

New lines are categorized like any other transaction: rules first, then the decision model, then `goldman review`. A rule on the merchant `Amazon` does not match imported order lines (every line has that merchant), so write rules on the product name instead.

### What an imported order looks like

- Each line is a transaction in an account named `Amazon orders` (it shows in `goldman accounts` and has no balance, so it never appears in balances or net worth).
- The amount is the line's total including tax. The date is the ship date; until the order ships the line is pending and dated by the order date.
- A refund is a deposit named `Refund: <product>`. It gets the category of its order's lines when they all share one (shown as `inherited`); otherwise it is classified like any other transaction.
- Digital purchases (Kindle books, Prime Video, the annual Prime fee) come from the export's `Digital Content Orders.csv` and are imported the same way, dated by the order date. Amazon doesn't say which card paid for them, so goldman links one only when exactly one charge of that amount fits. Free digital items are skipped.
- Non-dollar orders keep their own currency and are not converted.

An order line and the card charge that paid for it are the same purchase, so goldman links them and counts it once. See [How Amazon and PayPal purchases are reconciled](#how-amazon-and-paypal-purchases-are-reconciled).

## How Amazon and PayPal purchases are reconciled

A $25 order is an order line in the Amazon export and a $25 charge on your card. Counting both would double your spending, so goldman links the two: the order line carries the description and the category, and the card charge is left out of budgets, reports, spending totals, and the review queue. Nothing is deleted; unlinking brings the charge back.

goldman links automatically after `goldman import amazon` and after every sync, scheduled or webhook-driven. You can also run it any time with [`goldman reconcile`](commands.md#goldman-reconcile).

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
# EFFECTIVE       CAP  PERIOD
# 2026-11-01  $600.00  month
# 2026-12-01  $650.00  month
goldman budget list
# CATEGORY       CAP  PERIOD  EFFECTIVE
# groceries  $600.00  month   2026-11-01
```

`list` shows the version in effect today, so the $650 version appears from 1 December. Amounts take dollars with at most two decimals (`600`, `49.99`, `$1,200`).

### See where you stand

```sh
goldman budget status
# CATEGORY       CAP  SPENT  REMAINING  USED
# groceries  $600.00  $0.00    $600.00    0%
```

`--period week|month|quarter|year` shows budgets of that kind (default `month`); `--date YYYY-MM-DD` shows the period holding that day. Only budgets whose period matches are listed. Spending counts only transactions sorted into the category.

The tables are plain aligned text. `list`, `history`, and `status` take `--json` for scripts, with amounts as integer cents.

### Refunds

A refund linked to its purchase takes back what the purchase added to its budget. Say `shopping` is at $100 and you spend $15 at Amazon: it goes to $115. Return the item, and once the refund is linked `shopping` is at $100 again. The refund counts in the purchase's month, even if the money came back later, and no longer counts as income, whatever its own category is.

goldman links a refund by itself, after each sync and import, when there is no doubt: an Amazon refund to the line of its order, or a refund to the only purchase from the same merchant for the same amount in the 90 days before it. Link the others in the desktop app (`Shift+L` in [Transactions](desktop-app.md#the-transactions-view)), and undo a link with `U`; a link undone is not made again. Both must have posted. A refund that isn't linked counts under its own category.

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
# Classified 48: 40 rule, 5 decision model, 3 queued for review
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

A rule says: when this field matches this text, use this transaction category. Rules are for tweaks and edge cases; the decision model does the bulk of the sorting, and a transaction category with a clear description (`goldman txn-category describe`) is usually all it needs. Make a rule for what a description can't tell the model. A transfer to your savings account, for example, shows up only as a description that names the account:

```sh
goldman rules add name "to Savings account XXXXXX4751" contribution-savings --kind contains
# Added rule 4: name contains 'to Savings account XXXXXX4751' -> contribution-savings
goldman rules apply 4
# Rule 4 moved 5 transactions to contribution-savings:
#   2026-12-17  Internet transfer to Savings account XXXXXX4751  (was transfers)
#   2026-12-03  Internet transfer to Savings account XXXXXX4751  (none before)
#   ...
```

The other half of the transfer, on the savings account, reads `Internet transfer from Spending account ...`, so the rule doesn't touch it. The desktop app does the same from the [Rules](desktop-app.md#the-rules-view) page, or from a transaction (**Make a rule from this**).

```sh
goldman rules init
# Created 14 rules from Plaid categories
goldman rules add merchant "Blue Bottle" dining --kind contains
# Added rule 15: merchant contains 'Blue Bottle' -> dining
goldman rules test "Blue Bottle Coffee"
# Rule 15 matches: merchant contains 'Blue Bottle' -> dining
goldman rules list
# ID  PRIORITY  FIELD      MATCH     PATTERN                            SPEND  CATEGORY              ON
# 15       100  merchant   contains  Blue Bottle                               dining                yes
# ...
```

- **Fields:** `merchant` (Plaid's merchant name, or the transaction name when there is none), `name` (the name as the bank shows it), `plaid_pfc` (Plaid's own category, primary or detailed, such as `FOOD_AND_DRINK`), and `account` (the account's name).
- **Match kinds:** `exact`, `contains`, and `regex`, all ignoring case. A regex matches anywhere in the text; goldman rejects one that doesn't compile.
- **Spend limits:** `--min` and `--max` keep a rule to purchases of at least or at most an amount (inclusive).
- **Priority:** lower is tried first. Rules you add and rules made from corrections get 100. `rules init` makes one rule per Plaid category with priority 900 (detailed, such as groceries) or 1000 (primary, such as food and drink), so yours win and groceries beat dining.
- `goldman rules disable ID` stops using a rule, and `goldman rules delete ID` removes it; classifications it already made stay either way.
- `goldman rules edit ID` changes only what you give it (`--pattern`, `--kind`, `--category`, `--priority`, `--min` or `--no-min`, ...).
- `goldman rules apply ID` runs one rule over the transactions it matches now. Your own choices stay, and so do transactions a rule tried earlier decides. `goldman reclassify` runs every rule and the decision model again instead.

`rules init` only creates rules for transaction categories that exist (the Plaid categories map to the default ones), skips any that already exist, and prints the names it skipped. Plaid categories with no obvious home (bank fees, general services, personal care, loan payments other than credit cards) have no rule; the decision model or you decide.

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
# Added rule 16: merchant 'Acme Hardware' -> shopping
```

The transaction id is in `goldman review --list` and the `v_transactions` view. A corrected transaction category is never replaced by rules or the decision model. `--rule` also adds a rule for that merchant.

### Run the pipeline again

After you add rules, apply them to what is already stored:

```sh
goldman reclassify
# Classified 3: 3 rule, 0 decision model, 0 queued for review
```

`reclassify` redoes transactions classified by a rule or the decision model, and those waiting in the queue. It leaves manual choices and categories inherited from a pending transaction alone. `--source rule|model` limits it (`jev` also means `model`) to one source and `--since YYYY-MM-DD` to recent transactions. If the model fails on a transaction that has a category, the category stays.

To see what it would do first, add `--dry-run`. The decision model isn't asked, so it can't say where it would put a transaction:

```sh
goldman reclassify --dry-run
# Would examine 29: 1 moved by a rule, 4 unchanged by a rule, 0 to ask the decision model, 24 left alone
```

In the desktop app, **Re-categorize…** on the Categories and Transactions pages (or in the command palette) does the same. Choose which categories to redo (all automatic ones, only rules', only the decision model's) and from when (all time, the last 30 or 90 days, or a date). The dialog says what it would examine before you run it, and afterwards lists the first 20 transactions that moved, with the old and new category.

While it runs, the dialog shows the stage (re-categorizing, saving, checking alerts), a progress bar with the count, the time elapsed and roughly what is left, how many a rule or the decision model decided and how many the model failed on, the transactions it is being asked about, and its last error. The model is asked about up to 64 transactions at once, at most 4,000 a minute. If the model's service says to slow down, goldman pauses and says so in the dialog; with Jev, your organization's limits are in the [TypeSafe console](https://console.typesafe.ai/rate-limits). Closing the dialog doesn't stop the run; opening **Re-categorize…** again shows its progress. Only one runs at a time.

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

The server sends reports on its own (see [Schedules](server.md#schedules)). To send one by hand:

```sh
goldman report daily
# Sent daily report for 2026-11-21
goldman report daily
# Daily report for 2026-11-21 already sent; skipping
```

The server records each report it sends, keyed by kind and period, so a second run, scheduled or by hand, sends nothing new. If sending fails (Bridge is down), nothing is recorded as sent, the command exits 1, and the next run tries again. A run that crashed between sending and recording is retried after 30 minutes, so in that rare case you may get the same report twice. `--force` sends again even if the report was sent (it asks first on a terminal).

### Email setup

Reports go out from the server through Proton Bridge's SMTP server. Fill in the `[email]` section of the server's config.toml (see [Config keys](config-keys.md#config-keys)) and give the server the Bridge password as the `smtp-password` secret (see [Secrets](index.md#secrets)). That is Bridge's own password, not your Proton password; Bridge shows it under your account's settings.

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
- **Contributions never alert.** Their budget is a target ([Budgets](desktop-app.md#the-budgets-view)).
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

The server checks alerts after every sync (scheduled, webhook-driven, or `goldman sync`), after every change of category (`goldman categorize`, `goldman review`, `goldman reclassify`, `goldman txn-category assign`; a new category can push a budget over), and whenever you run `goldman alerts check`.

- **Recent data only.** A charge alerts only if it is dated within the last 7 days, and a budget only for periods that overlap the last 7 days: the current month, and also last month during the first week of a month. Linking a new account, which downloads up to two years of history, therefore doesn't flood your inbox.
- **Latency.** An alert can only go out after Plaid has seen the transaction and goldman has synced it. With only the scheduled sync every four hours, that can be hours after Plaid saw it; with [real-time updates](server.md#real-time-updates) it is under a minute (see [Latency](server.md#latency)). Plaid itself polls most banks a few times a day, so even immediate syncing doesn't make alerts instant.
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

Query the [views](views.md#views), not the tables.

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
