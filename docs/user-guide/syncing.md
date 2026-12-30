# Syncing transactions

Part of the [goldman user guide](../USER_GUIDE.md).

- [How often new transactions arrive](#how-often-new-transactions-arrive)
- [Subscriptions and repeating charges](#subscriptions-and-repeating-charges)
- [Pending and posted transactions](#pending-and-posted-transactions)
- [Linking a bank again](#linking-a-bank-again)
- [Balances](#balances)
- [Sandbox and production data](#sandbox-and-production-data)

## How often new transactions arrive

Plaid checks each bank for new transactions about 1 to 4 times a day, so a purchase usually appears within a few hours, not instantly. Running `goldman sync` more often than that only finds nothing new.

`goldman sync --refresh` first asks Plaid to check the bank right away (`/transactions/refresh`). That is a separately billed Plaid add-on, so it is refused unless you set `refresh_enabled = true` under `[plaid]` in the server's `config.toml`. The new data arrives a little later; run `goldman sync` again after a minute or two.

With `refresh_enabled = true`, the server's `refresh` job runs at 06:45. It asks Plaid to refresh every Item, waits two minutes, and syncs, so the 07:00 report includes whatever Plaid found. It costs one refresh per Item per day.

With `refresh_enabled = false` (the default) the job does nothing. Set `refresh = "off"` in [`[schedule]`](configuration.md#schedule-keys) to turn it off either way.

## Subscriptions and repeating charges

Plaid looks for charges that repeat (subscriptions, rent, insurance) and deposits that repeat (pay). `goldman recurring` asks it and lists them, largest monthly cost first:

```sh
goldman recurring
# NAME      ACCOUNT   EVERY    AMOUNT  PER MONTH        LAST        NEXT
# Allstate  Checking  yearly  -$1,200.00   -$100.00  2026-06-01  2027-06-01
# Netflix   Checking  monthly    -$15.49    -$15.49  2026-11-05  2026-12-05
#
# 2 charges, about $115.49 a month
```

`PER MONTH` is the average spread over a month: a yearly charge counts a twelfth, a weekly one 52/12. A stream with an unknown frequency has no monthly amount and is left out of the total.

| Flag | Effect |
|---|---|
| `--inflows` | Lists repeating deposits instead |
| `--all` | Also shows streams Plaid thinks have stopped |
| `--json` | Prints machine-readable output |

Plaid needs about 180 days of history to find a pattern, so a newly linked account shows little at first. goldman asks Plaid each time and stores nothing.

## Pending and posted transactions

A card purchase usually shows up first as pending, then posts a day or two later, sometimes with a different amount (a tip, a hotel deposit released). Plaid reports the posted transaction as a new one that points to the pending one.

goldman keeps them linked:

- the posted transaction replaces the pending one (which is removed, so the purchase counts once);
- any category the pending one had carries over.

## Linking a bank again

When you link a bank you removed, or choose **Replace** (see [Link an account](../USER_GUIDE.md#link-an-account)), the new Item downloads history that goldman already has. So that nothing counts twice, a new account **takes over** an old one with the same institution, type, subtype, mask, and name. On the new Item's syncs:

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

Accounts you add to an Item with [Fix login](linking-accounts.md#fix-a-login) take nothing over.

An Item linked with **Replace** before goldman 0.39.0 still hides all of the old Item's transactions from the new Item's earliest date on, and moves nothing.

## Balances

Every sync saves each account's balances, read from Plaid's `/accounts/get`. Those are the figures the bank last gave Plaid, usually refreshed a few times a day, not live; goldman never asks Plaid for real-time balances, which Plaid bills per request.

History starts with the first sync, since Plaid gives only the current balance. Each sync adds one row per account to the history.

Query the newest reading with the `v_account_balances` view, and the history with the `balance_snapshots` table (see [Views](querying-your-data.md#views)).

## Sandbox and production data

Sandbox and production data never share a database. goldman keeps two files side by side on the server, and the server uses the one for its `plaid.environment` (or `PLAID_ENV` in the server's environment):

| Environment | Database |
|---|---|
| `production` | `~/.local/share/goldman/goldman.db` |
| `sandbox` | `~/.local/share/goldman/goldman-sandbox.db` |

`goldman db migrate` creates both, so you can switch environments at any time by changing the server's configuration and restarting it. Categories, budgets, and transactions are separate in each. See [The database](querying-your-data.md#the-database).
