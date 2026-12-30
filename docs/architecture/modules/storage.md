---
Status: Implemented
---

# storage

## Purpose

Keeps goldman's records in SQLite, behind a transaction interface that an in-memory backend also implements.

## Responsibilities

### Owns

- The `Database` and `Tx` interface and both backends
- The schema, its migrations, and the views outside tools read
- Opening, backing up, copying, and read-only querying of the database file

### Does not own

- What a record means or which changes are allowed beyond its own validity: [domain](domain.md)
- When backups run: [server](server.md)

## Interface

Domain code reaches storage only through `storage::Database` and `storage::Tx` (see [Backends](#backends)).

### `Database` and `Tx`

Defined in: [`storage/tx.rs`](../../../crates/goldman/src/storage/tx.rs)

Each method's doc comment says what a caller can rely on. In use:

```rust
let db = SqliteDb::open(&path)?; // creates and migrates the file; tests use MemoryDb::new()
let mut tx = db.begin()?;        // one BEGIN IMMEDIATE transaction
tx.upsert_item(&item)?;
tx.set_sync_cursor(&cursor)?;
tx.commit()?;                    // dropping `tx` instead rolls back
let rows = db.begin()?.budget_status(&period)?; // reads are Tx methods too
```

### `open`, `migrate`, and backups

Defined in: [`storage/mod.rs`](../../../crates/goldman/src/storage/mod.rs)

`open` creates and migrates a database, copying an existing one first ([STORAGE-B007](#storage-b007-an-existing-database-is-copied-before-it-is-upgraded)). `backup_into` writes a dated copy into a folder and deletes all but the newest.

### Read-only queries and snapshots

Defined in: [`storage/query.rs`](../../../crates/goldman/src/storage/query.rs)

For outside callers: one statement that changes nothing, or a consistent copy of the file.

## Behavior and guarantees

### STORAGE-B001: Uncommitted changes are discarded

Dropping a `Tx` rolls it back. Test: `dropping_without_commit_rolls_back` in [`cases/conformance.rs`](../../../crates/goldman/tests/cases/conformance.rs).

### STORAGE-B002: A second writer waits

Test: `a_writer_waits_for_another_writer_instead_of_failing` in [`integration/storage.rs`](../../../crates/goldman/tests/integration/storage.rs).

### STORAGE-B003: A failing migration changes nothing

The pending migrations apply in one transaction: if one fails, those before it are undone too, and the database keeps the version it had. Test: `a_failing_migration_undoes_those_before_it_too`.

### STORAGE-B004: A newer database is refused

Test: `a_database_newer_than_the_code_is_refused`.

### STORAGE-B005: A database from the Python build opens

Migrated, it matches what Python migrated it to. Test: `every_python_version_migrates_to_what_python_migrates_it_to`.

### STORAGE-B006: Rules match the same transactions after migration 012

Test: `every_rule_matches_the_same_transactions_after_the_upgrade` in [`integration/upgrade.rs`](../../../crates/goldman/tests/integration/upgrade.rs), which compares with the matcher of version 0.38.0.

### STORAGE-B007: An existing database is copied before it is upgraded

`storage::open` writes `backups/pre-v<newest version>-<file name>` beside it.

- The copy is made under the lock that the migrations then run in, so it holds everything up to the upgrade, and only one of several openers makes it.
- It is written under another name and then renamed, and replaces an earlier copy for the same version.
- If it can't be made, nothing is migrated.
- The nightly pruning never matches its name.

Tests: the rest of `integration/upgrade.rs`.

## Transactions

Transaction rules (the cases in [`tests/cases/conformance.rs`](../../../crates/goldman/tests/cases/conformance.rs) check them on both backends):

- `commit` takes the `Tx` by value, so a committed transaction can't be used again. Start a new one for the next step: the send-once protocol is claim (commit), send, mark sent (commit), in two transactions ([`domain/notify.rs`](../../../crates/goldman/src/domain/notify.rs)).
- Transactions are serialized:
  - Every `SqliteTx` is `BEGIN IMMEDIATE` on a connection of its own, read-only ones included. A second one waits up to `storage::BUSY_TIMEOUT` (5 s) instead of failing with a deadlock, then fails with `Error::Storage("... the database is busy; try again")`.
  - `MemoryDb` holds a lock for the whole transaction.
  - Keep transactions short, and never call Plaid, the decision model, or SMTP inside one.
- WAL mode lets outside readers (`sqlite3`, Datasette) read while goldman writes. `POST /db/query` (`storage::query_read_only`) and `GET /db/download` (`storage::snapshot`) open the file read-only, outside any `Tx`.
- Errors:
  - A missing parent record is `Error::NotFound`, a unique-key clash `Error::Duplicate`, a record that breaks its own rules `Error::Invalid`.
  - `fail` in [`storage/sqlite.rs`](../../../crates/goldman/src/storage/sqlite.rs) translates SQLite's foreign-key and unique-constraint failures, without statement parameters.
  - `MemoryDb` checks the same things itself.

`SqliteDb` holds only the path. Each transaction opens its own connection (`storage::connect`: WAL, the busy timeout, `foreign_keys = ON`, `synchronous = NORMAL`) and closes it when it ends, so a `SqliteDb` can be cloned and shared between threads.

## Backends

Storage is one trait, `storage::Tx`: an atomic transaction with a method per read or write (`upsert_item`, `insert_budget`, `budget_status`, …), each documented with its contract. `Database::begin` starts one; dropping it without `commit` rolls back.

Two backends implement it:

| Backend | A transaction is |
|---|---|
| `SqliteDb` | `BEGIN IMMEDIATE` on a fresh connection |
| `MemoryDb` | A copy of the state under a lock |

Domain operations take `&mut impl Tx`, or `&impl Database` when they must call a service between two transactions (`classify_transactions`).

## Data and state

### Schema

Schema (the files in [`crates/goldman/migrations/`](../../../crates/goldman/migrations); all tables `STRICT`):

| Table | Key columns and rules |
|---|---|
| `items` | `item_id` PK, `status` (`ok`, `login_required`, `pending_disconnect`, `removed`), `source` (migration 006: `plaid`, the default, or `amazon`). No secrets. |
| `accounts` | `account_id` PK, `item_id` FK, `retired_at`. |
| `transactions` | `transaction_id` PK, `account_id` FK, `lineage_id`, `amount_cents` (positive = in) and `currency`, `period_date`, `removed_at` (soft delete). |
| `categories` | The budget categories: `category_id` PK, `name` UNIQUE `COLLATE NOCASE`, `counts_toward_spend`, `archived_at`. |
| `transaction_categories` | (migration 008) `transaction_category_id` PK, `name` UNIQUE `COLLATE NOCASE`, `budget_category_id` FK to `categories`, `description`, `archived_at`. |
| `budgets` | `budget_id` PK, `category_id` FK, `period_kind`, `cap_cents` (NULL ends the budget; otherwise > 0), `currency`, `effective_from`, `thresholds_json`. |
| `classifications` | `id` PK, `transaction_id` FK, `transaction_category_id` FK to `transaction_categories`, `source` (`rule`, `jev`, `manual`, `inherited`), `confidence`, `rule_id`, `model`, `is_current`. |
| `rules` | `rule_id` PK, `priority`, `transaction_category_id` FK, `created_from`, `enabled`. Its conditions are in `rule_conditions` (`Tx` reads and writes a `Rule` whole). |
| `rule_conditions` | (migration 012) (`rule_id`, `group_no`, `position`) PK, `rule_id` FK (deleting the rule deletes them), `field`, `op`, and the value columns. |
| `transaction_links` | (migration 006) `detail_id` PK and FK, `settlement_id` FK (indexed), `method` (`auto`, `manual`), `confidence`, `created_at`; a transaction can't link to itself. |
| `refund_links` | (migration 010) `refund_id` PK and FK, `purchase_id` FK (indexed), `method` (`auto`, `manual`), `created_at`. Hides neither side. Undone automatic links are kept in `transaction_link_rejections`. |
| `transaction_link_rejections` | (migration 007) (`detail_id`, `settlement_id`) PK, both FKs, `created_at`: pairs the user unlinked, which reconciliation never offers again. |
| `settings` | (migration 011) `key` PK, `value`: settings every device shares, read with `Tx::setting`. `paydays` is the only key. |
| `sync_cursors` | `item_id` PK and FK, `cursor`, `last_synced_at`. |
| `balance_snapshots` | (migration 005) `snapshot_id` PK, `account_id` FK, `taken_at`, `current_cents`, `available_cents`, `limit_cents`, `currency`. |
| `sent_log` | UNIQUE(`kind`, `period_start`, `category_id`, `threshold`, `subject_id`), all `TEXT NOT NULL` with `''` for "not applicable", because SQLite treats NULLs in a unique key as distinct. `status` `claimed`/`sent`. |

More on some tables:

- **`transactions`:**
  - `period_date` is the authorized date, else date. It is stored so SQL can filter on it.
  - `Tx::upsert_transaction` keeps `first_seen_at`.
- **`categories`:** `description` is a leftover of migration 003; the hint for the decision model now lives on `transaction_categories`.
- **`transaction_categories`:**
  - `budget_category_id` is NOT NULL: spend is counted there.
  - `description` is a hint for the decision model.
- **`classifications`:**
  - A NULL `transaction_category_id` means needs review: the classifier failed.
  - A partial unique index allows one current row per transaction.
  - Migration 009 dropped the suggested category.
- **`rule_conditions`:**
  - The value columns are `value` for a text field, or `min_cents`/`max_cents` (at least one) and `currency` for `amount`.
  - Groups are joined by "or", the conditions in one by "and".
- **`balance_snapshots`:**
  - `current_cents`, `available_cents`, and `limit_cents` are each nullable, as Plaid reports them: on credit and loan accounts `current` is what is owed, positive.
  - Insert-only; one row per live account per sync.
  - Index on (`account_id`, `taken_at`).

Values: money is `INTEGER` cents; calendar days are `YYYY-MM-DD` text; timestamps are UTC ISO 8601 with microseconds (`storage::ts`), so they compare correctly as text. Timestamps read back are UTC.

### Values, views, and migrations

SQLite text formats match the Python build's:

| Value | Written as |
|---|---|
| Timestamps | UTC with microseconds and `+00:00` (`storage::ts`) |
| Budget thresholds | As Python's `json.dumps` wrote them (`[0.5, 1.0]`) |
| Sent-log thresholds | As Python's `repr(float)` (`domain::python_float`) |

A budget version applies to a whole period when its `effective_from <= period.start`; the latest such version (higher `budget_id` breaks ties) is in effect, whatever its `period_kind`.

- `Tx::budget_in_effect` returns it, and callers decide what a version of another kind means.
- `Tx::budget_status` shows only versions whose kind matches the period, for unarchived categories.

Views (`migrations/002_views.sql`) are the contract for outside tools and are documented for users in [Querying your data](../../user-guide/querying-your-data.md#querying-your-data):

- `v_transactions`
- `v_spend_by_category_month`
- `v_budget_status` (current local month, monthly budgets)
- `v_review_queue`
- `v_account_balances` (migration 005): the newest snapshot of each live account, with its institution

Migration 006:

- redefines `v_transactions` (and, since they read it, `v_spend_by_category_month`, `v_budget_status`, `v_review_queue`) to leave out superseded settlements, keeping every existing column;
- adds `v_transaction_links` and the `v_transactions.linked_settlement_id` column.

SQLite views can't take parameters, so `SqliteTx`'s analytics methods (`spend_by_category`, `budget_status`, `monthly_trend`) run parameterized queries over `v_spend` (migration 011) for arbitrary periods. `v_spend` is `v_transactions` as spending counts it:

- a linked refund has its purchase's day and categories;
- in a contribution category, interest and dividends count as contributed.

There are two levels of category:

- Classifications and rules point at `transaction_categories`.
- Budgets, alerts, reports, and the analytics group by the budget category a transaction category belongs to.
- The views do the join: `v_transactions.category_id` is the budget category, `transaction_category_id` the finer one.
- Rust code uses `domain::categories::budget_categories_by_transaction_category`.

Migration 008:

- rebuilt `classifications` and `rules`, renaming `category_id` to `transaction_category_id`, and `suggested_category_id` to `suggested_transaction_category_id`;
- gave every existing category a transaction category with the same id, name, and description that belongs to itself;
- redefined the views, renaming `v_review_queue`'s suggestion columns and adding `v_spend_by_transaction_category_month`.

Migration 009 rebuilt `classifications` again without the suggestion, and `v_review_queue` without its suggestion columns.

Analytics rules (the contract above the analytics methods in `tx.rs`, shared by every backend):

- Removed and superseded transactions are left out.
- A transaction's category is the budget category of its current classification's transaction category.
- Spend is `-amount_cents` (refunds reduce it), except that money in the Plaid primary category `INCOME` adds to a contribution category instead of reducing it.
- A linked refund counts under its purchase's day and category.
- Categories with `counts_toward_spend = 0` are left out.
- Unclassified transactions count under `category_id: None` and the name `unclassified` (`domain::UNCLASSIFIED`).
- Aggregates assume one currency (USD).

Migrations: `storage::migrate` compares `PRAGMA user_version` with `MIGRATIONS` (the numbered files in `migrations/`, embedded in the binary) and applies the newer ones.

- They apply in order inside one `BEGIN IMMEDIATE` transaction, a savepoint each.
- The version is re-read under the lock first, so concurrent processes can't apply one twice or see a database between two of them.
- A database newer than the code is `Error::Storage` ("... Upgrade goldman.").
- `storage::open`, and so `SqliteDb::open`, migrates on every open.
- `POST /db/migrate` migrates both environments' databases.

## Failure, security, and observability

See the error rules under [Transactions](#transactions). `query_read_only` ([`storage/query.rs`](../../../crates/goldman/src/storage/query.rs)) interrupts a statement that runs past its time limit.

## Dependencies

- [domain](domain.md) (the records it stores)
- `rusqlite` with bundled SQLite, `error`

## Testing

### Test seams

`Database`: the same cases run on both backends.

### Required scenarios

Tests: the contracts in `tests/cases/conformance.rs`, run on `MemoryDb` by the `unit` target and on a SQLite file by `integration` (see [Testing](../../DEVELOPER_GUIDE.md#testing)); opening, migrating, pragmas, and the Python databases in `tests/integration/storage.rs`.
