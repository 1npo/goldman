# Querying your data

Part of the [goldman user guide](../USER_GUIDE.md).

- [The database](#the-database)
- [With goldman db shell](#with-goldman-db-shell)
- [With sqlite3](#with-sqlite3)
- [With Datasette](#with-datasette)
- [With DuckDB](#with-duckdb)
- [Backups](#backups)
- [Views](#views)
  - [v_transactions columns](#v_transactions-columns)

goldman keeps everything except secrets in one SQLite file per Plaid environment, on the server. You can read it with any SQLite tool there, or with `goldman db shell` from any client.

## The database

There are two databases, one per Plaid environment:

- **Production:** `~/.local/share/goldman/goldman.db` by default (`$XDG_DATA_HOME/goldman/goldman.db`). Change it with the `database` config key or `GOLDMAN_DATABASE` on the server.
- **Sandbox:** always beside the production one, with `-sandbox` added to the name: `goldman-sandbox.db` (or `money-sandbox.db` for `database = "~/money.db"`).

The server uses the one for its environment. Print its path on the server:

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

## With goldman db shell

`goldman db shell` works two ways.

**On the server machine**, where the database file is, it migrates both databases, then opens an interactive `sqlite3` session on the configured environment's database (read-write; type `.quit` to leave).

- It needs `sqlite3` installed (on Debian: `sudo apt install sqlite3`) and no connection.
- A write to a goldman table from outside goldman can break it, so stick to `SELECT`.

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

## With sqlite3

On the server, open the database read-only, so a mistyped statement can't change it:

```sh
sqlite3 -readonly ~/.local/share/goldman/goldman.db \
  'SELECT month, category_name, spend_cents / 100.0 AS spend
   FROM v_spend_by_category_month ORDER BY month DESC, spend DESC LIMIT 10'
```

## With Datasette

[Datasette](https://datasette.io/) gives a browsable web UI with filters and JSON. With it installed on the server:

```sh
datasette serve ~/.local/share/goldman/goldman.db
# open http://127.0.0.1:8001/goldman/v_budget_status
curl -s 'http://127.0.0.1:8001/goldman/v_budget_status.json?_shape=array'
```

It listens on 127.0.0.1 only. Reach it from another machine with an SSH tunnel (`ssh -L 8001:127.0.0.1:8001 <server>`); don't pass `--host 0.0.0.0`, because the data is your bank history.

## With DuckDB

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

## Backups

To work on a copy away from the server, download a consistent one from any client (it refuses a `FILE` that exists):

```sh
goldman db backup --download ~/goldman-copy.db
```

On the server, SQLite's backup command copies the database safely while goldman runs (don't `cp` the file: recent changes can still be in `goldman.db-wal`):

```sh
sqlite3 -readonly ~/.local/share/goldman/goldman.db ".backup /path/to/goldman-backup.db"
```

## Views

Query the views, not the tables. Their names and columns stay stable across upgrades; the tables may change. Views have no order; add `ORDER BY`.

| View | One row per | Columns |
|---|---|---|
| `v_transactions` | Transaction, not removed and not superseded | See [v_transactions columns](#v_transactions-columns) |
| `v_transaction_links` | Link between a detail and the charge that paid for it | `detail_id`, `detail_name`, `detail_cents`, `detail_date`, `settlement_id`, `settlement_name`, `settlement_cents`, `settlement_date`, `method` (`auto` or `manual`), `confidence`, `created_at` |
| `v_spend` | Transaction, as spending counts it | `transaction_id`, `spend_cents`, `currency`, `period_date`, `category_id`, `category_name`, `counts_toward_spend`, `transaction_category_id`, `transaction_category_name`, `refunded_purchase_id` |
| `v_spend_by_category_month` | Month and budget category | `month`, `category_id`, `category_name`, `spend_cents`, `transaction_count` |
| `v_spend_by_transaction_category_month` | Month and transaction category | `month`, `transaction_category_id`, `transaction_category_name`, `category_id`, `category_name`, `spend_cents`, `transaction_count` |
| `v_budget_status` | Monthly budget, this month | `period_start`, `period_end`, `category_id`, `category_name`, `budget_id`, `cap_cents`, `spent_cents`, `remaining_cents`, `fraction` |
| `v_account_balances` | Account that is not retired and has been read | `account_id`, `institution_name`, `account_name`, `official_name`, `mask`, `type`, `subtype`, `is_liability`, `taken_at`, `current_cents`, `available_cents`, `limit_cents`, `currency` |
| `v_review_queue` | Transaction with no category yet | `transaction_id`, `account_name`, `period_date`, `amount_cents`, `spend_cents`, `currency`, `name`, `merchant_name`, `plaid_pfc_primary`, `plaid_pfc_detailed`, `pending`, `classification_source`, `classification_confidence` |

Notes on the views:

- **`v_spend`**
  - It is as `v_transactions`, but a refund linked to a purchase has the purchase's day and categories.
  - Interest in a contributions category is positive (contributed).
- **`v_spend_by_category_month`**
  - `month` is `YYYY-MM`.
  - `category_name` is `unclassified` when not yet categorized.
  - It leaves out categories that don't count toward spending, such as transfers.
- **`v_spend_by_transaction_category_month`**
  - It has the same transactions as `v_spend_by_category_month`, split finer.
  - `transaction_category_name` is `unclassified` when not yet categorized.
  - `category_name` is its budget category.
- **`v_budget_status`**
  - `period_end` is exclusive.
  - `fraction` is spent / cap, 4 places.
  - "This month" uses SQLite's local time on the machine running the query.
  - A budget change dated mid-month applies from the next month.
- **`v_account_balances`**
  - It has the newest reading only. The history is in the `balance_snapshots` table (one row per account per sync), which, like other tables, may change between versions.
  - `is_liability` is 0 or 1: credit and loan accounts.
  - `taken_at` is UTC.
  - `current_cents`, `available_cents`, and `limit_cents` may each be empty.
  - `current_cents` is as the bank reports it: on a credit or loan account it is what you owe, as a positive number.

### v_transactions columns

| Columns | Notes |
|---|---|
| `transaction_id`, `account_id`, `item_id`, `lineage_id`, `pending_transaction_id` | |
| `account_name` | |
| `amount_cents`, `spend_cents`, `currency` | |
| `date`, `authorized_date`, `period_date` | |
| `name`, `merchant_name`, `plaid_pfc_primary`, `plaid_pfc_detailed` | |
| `pending` | 0/1 |
| `category_id`, `category_name` | The budget category; empty until categorized |
| `transaction_category_id`, `transaction_category_name` | The finer category that was chosen |
| `counts_toward_spend` | 0/1 |
| `classification_source` | `rule`, `jev`, `manual`, `inherited` |
| `classification_confidence` | |
| `first_seen_at`, `updated_at` | |
| `linked_settlement_id` | Set on a transaction linked to the card or bank charge that paid for it |

A charge that has been linked to the order lines it paid for is superseded: left out here, so the lines carry the spend.
