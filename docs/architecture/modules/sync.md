---
Status: Implemented
---

# sync

## Purpose

Fetches what Plaid has for each linked Item, stores it, then links, classifies, and alerts on what changed.

## Responsibilities

### Owns

- The cursor protocol and applying pages
- Pending-to-posted lineage and category inheritance
- Retiring what a new link replaces or takes over, and moving what the user set on the hidden transactions to their new copies
- Running classification and alerts after a sync

### Does not own

- Calling Plaid and reading tokens: [services](services.md)
- Deciding categories and alerts: [domain](domain.md)
- Deciding when to sync: [server](server.md)

## Interface

Each operation takes the database, the Plaid client or classifier or notifier, and a clock. Retries wait through a `sleep` the caller passes. The module sits outside `domain/` because it calls services. The steps are in [How it works](#how-it-works).

### `sync_item`

Defined in: [`sync.rs`](../../../crates/goldman/src/sync.rs)

Syncs one Item. A failure stores nothing, so it is safe to run again.

### `sync_items`

Defined in: [`sync.rs`](../../../crates/goldman/src/sync.rs)

Syncs each Item in turn and answers an outcome for each. A Plaid error stops only its Item; a storage error stops the run.

### `classify_synced`

Defined in: [`sync.rs`](../../../crates/goldman/src/sync.rs)

Reconciles, links refunds, and classifies what the syncs added or changed. Call it after the syncs have committed.

### `check_alerts`

Defined in: [`sync.rs`](../../../crates/goldman/src/sync.rs)

Sends the alerts that came due. It asks for a notifier only when something is due.

## Behavior and guarantees

### SYNC-B001: A failed sync changes nothing

The stored cursor stays, so syncing again is safe. Test: `an_error_on_a_later_page_stores_nothing` in [`cases/sync.rs`](../../../crates/goldman/tests/cases/sync.rs).

### SYNC-B002: Data changing during pagination restarts from the first cursor

Tests: `a_mutation_restarts_from_the_first_cursor_not_the_last_page`, `too_many_mutations_give_up_and_store_nothing`.

### SYNC-B003: A transient Plaid error is retried

Three tries in all. Tests: `a_transient_error_is_retried_with_backoff`, `a_transient_error_three_times_fails_and_stores_nothing`.

### SYNC-B004: A posted transaction keeps its pending one's category

Test: `the_posted_inherits_the_pending_category_and_confidence`.

### SYNC-B005: A balance failure does not fail the sync

Test: `a_balance_failure_does_not_fail_the_sync`.

### SYNC-B006: A bank linked again counts nothing twice

Each account the Item takes over is retired and hidden from the new account's earliest date on, so older history stays; an account nothing takes over is left alone. Tests: `taking_over` in [`cases/sync.rs`](../../../crates/goldman/tests/cases/sync.rs).

### SYNC-B007: What the user set on a hidden transaction is not left behind

A hand-chosen category, manual charge and refund links, and unlinked pairs of a transaction a takeover hides move to its copy when there is exactly one, a choice on the copy wins, and no link stays on a row a takeover hid. A token entry without `resumes` moves nothing ([Taking over accounts](#taking-over-accounts)). Tests: `carrying_over` in `cases/sync.rs`.

## How it works

`sync::sync_item` ([`sync.rs`](../../../crates/goldman/src/sync.rs)) for one Item (a `LinkedItem`: an entry of the token store):

1. Read the cursor (a short `Tx`).
2. Fetch pages with `Plaid::sync_transactions(token, cursor)` until `has_more` is false, with no transaction open.
   - A transient `PlaidError` is retried on the same page, `MAX_ATTEMPTS` (3) tries in all, waiting `BACKOFF` (2 s) then 4 s through the `sleep` the caller passes.
   - On `TRANSACTIONS_SYNC_MUTATION_DURING_PAGINATION` the whole fetch starts again from the cursor read in step 1, never the last page's, up to `MAX_RESTARTS` (3) restarts. Then the sync fails with a transient `Error::Plaid` carrying that code.
   - The sandbox returns that code for real while it is still loading history.
3. Read balances with `Plaid::get_accounts(token)` (`/accounts/get`: the bank's last refresh, cheap, never `/accounts/balance/get`), with the same retries and still no transaction open. A failure is logged and the sync goes on without balances, since the transactions are worth keeping.
4. Apply everything in **one** transaction:
   1. Ensure the `items` row (a good sync clears `login_required`).
   2. Upsert the accounts from step 3 and the pages (pages win; `retired_at` is kept).
   3. Add one `BalanceSnapshot` per live account that reported any balance (every sync, changed or not).
   4. Apply each page's added, modified, then removed.
   5. [Retire what the Item replaces or takes over](#taking-over-accounts).
   6. Store `next_cursor` (skipped when Plaid returns `""`, which it does before an Item has data).
   7. Commit.

   If the stored cursor is no longer the one from step 1 (another sync won the race), nothing is applied and the fetch starts again from the new cursor. This counts toward `MAX_RESTARTS`.

Any error before the commit leaves the old cursor, so a re-run is always safe.

Rules inside step 4:

| Case | What happens |
|---|---|
| Sign | `PlaidTransaction.amount` is already goldman's sign: `Money::from_plaid` in `services::plaid` is the only flip. |
| Added, `pending_transaction_id` set | It takes the pending one's lineage and category ([below](#a-posted-transaction-with-a-pending-one)). |
| Added or modified, already stored | Fields are replaced; `lineage_id`, `first_seen_at`, and `removed_at` are kept, and classifications are untouched. Counted as modified, unless it was added in the same sync. |
| Modified, not stored | Stored as new. |
| Removed | Soft delete (`removed_at`). Ids goldman never stored are ignored and not counted. |

### A posted transaction with a pending one

- Its `lineage_id` is the pending transaction's `lineage_id` if stored, else the pending id itself.
- It inherits the pending one's current category (`ClassificationSource::Inherited`, same confidence), unless that was "needs review".
- The pending one is soft-removed if Plaid hasn't removed it.

### Taking over accounts

A token entry names the Items it replaces (`replaces`, from **Replace**) and the older accounts it takes over (`resumes`, pairs of a new account and an old one; the [server](server.md) decides them when the link is made). Every sync of such an Item, in the same transaction as its pages:

1. Each replaced Item gets `status = removed` and its accounts `retired_at`.
2. Each account in `resumes` that is taken over is retired, and its live transactions dated on or after the new account's earliest live one are soft-removed. This runs on every sync because a later historical update can move that date earlier.
3. For the rows just hidden, a **copy** is the new account's one live transaction with the same date, amount, and name, when the hidden rows have only one with them too. Then:

| What a hidden row has | What happens |
|---|---|
| A current classification that is `manual`, or `inherited` from a `manual` one in its lineage | Its copy gets it as `manual`, unless the copy has such a choice already |
| A `manual` charge link or refund link | Removed, and made between where its two sides are now (the copy of a hidden one). Dropped if a side has no copy, the copy has a `manual` link, or that pair was unlinked |
| An `auto` charge link or refund link | Removed; reconciling and refund linking find it again |
| A rejected pair | Rejected for the copies too, removing an `auto` link between them |

An entry without `resumes` was linked before goldman recorded them: the replaced Items' transactions dated on or after the new Item's earliest one are soft-removed, and nothing moves.

`sync_items` syncs each Item in turn and returns an `ItemOutcome` per Item. A Plaid error stops only that Item: one that needs a new login (`PlaidError::is_login_required`) gets `status = login_required` with the error code in its own transaction; others are logged. Storage errors stop the run.

Where it runs: the scheduled `sync` and `refresh` jobs (`Services::sync_all`), `POST /sync` (`goldman sync`), and the [webhook loop](server.md#webhook-loop), one Item at a time. After each, `sync::classify_synced` reconciles and classifies what the syncs added or changed, then `sync::check_alerts` sends the alerts that came due ([Alerts](domain.md#alerts)).

## Data and state

The cursor per Item (`sync_cursors`), written in the same transaction as the data it covers. No transaction is open during a network call.

## Failure, security, and observability

A Plaid error stops only its Item; a storage error stops the run. Access tokens are `Secret`s and are not logged.

## Dependencies

- [storage](storage.md), [domain](domain.md), [services](services.md) (`plaid`, `tokens` types), `secrets`, `error`

## Testing

### Test seams

`Plaid`, `Database`, `Classifier`, `Notifier`, `Clock`, and `sleep`.

### Required scenarios

Tests: `tests/cases/sync.rs` (a fake Plaid into each backend, and what runs after), `tests/unit/services/plaid.rs` (the client, over the recorded pages in `tests/fixtures/plaid/`; see [Testing](../../DEVELOPER_GUIDE.md#testing)), `tests/golden/sync.rs`, and `plaid_syncs_a_new_sandbox_item` in `tests/sandbox.rs` against the real sandbox. Nothing in the Rust build re-records the fixtures.
