# goldman developer guide

## Contents

- [Overview](#overview)
- [Getting started](#getting-started)
- [Repository layout](#repository-layout)
- [Architecture](#architecture)
  - [Design rules](#design-rules)
  - [Database](#database)
  - [Sync](#sync)
  - [Amazon import and transaction links](#amazon-import-and-transaction-links)
  - [Reconciliation](#reconciliation)
  - [Classification](#classification)
  - [Reports and email](#reports-and-email)
  - [Alerts](#alerts)
  - [Server](#server)
  - [Webhook loop](#webhook-loop)
  - [Client](#client)
  - [Desktop app](#desktop-app)
  - [Webhook relay](#webhook-relay)
- [How to make changes](#how-to-make-changes)
- [Testing](#testing)
- [Code conventions](#code-conventions)
- [Configuration and environment](#configuration-and-environment)
- [Build, release, and deploy](#build-release-and-deploy)
- [GCP infrastructure](#gcp-infrastructure)
- [Gotchas](#gotchas)
- [LLM prompts](#llm-prompts)

## Overview

goldman is a personal finance tool for a home server. It captures transactions through Plaid, classifies them into transaction categories (which roll up into budget categories), stores them in SQLite, and emails reports and alerts. It is one Rust binary, `goldman`, that is the server (`goldman server`: an HTTPS API, the scheduled jobs, and the Plaid webhook loop), the command-line client (every other command), and, with the `ui` feature (on by default), the desktop app (`goldman ui`, Tauri v2). It targets Linux and Windows on x86_64. The webhook relay in `relay/` is a separate Python service on Cloud Run.

goldman was a Python application until 0.20.0. The Rust rewrite kept its commands, outputs, config, database schema, and token store (the compatibility contract in [docs/plans/003-rust-rewrite-plan.md](plans/003-rust-rewrite-plan.md)), so a database or `config.toml` from a Python release works unchanged. The plan records the design decisions and their reasons, phase by phase.

## Getting started

Prerequisites: [rustup](https://rustup.rs/), git, and on Linux a C compiler, `make`, `perl` (SQLite and OpenSSL are built from source), and for the desktop app (the default `ui` feature) WebKitGTK and xdo: `sudo apt install libwebkit2gtk-4.1-dev libxdo-dev`. `cargo build --no-default-features` builds the headless binary without them. The toolchain is pinned in [rust-toolchain.toml](../rust-toolchain.toml); `rustup toolchain install` in the repository root installs it. The first build takes several minutes, mostly OpenSSL. For the relay, [uv](https://docs.astral.sh/uv/).

```sh
git clone https://github.com/1npo/goldman.git
cd goldman
cargo build                         # target/debug/goldman
cargo run -- --version              # goldman 0.21.1 (api v1)
scripts/capped.sh scripts/ci-check.sh   # everything CI runs on Linux, under the build cap
```

`scripts/capped.sh` runs a command under the machine's build memory cap (see `CLAUDE.md`, "Size build limits to the machine").

Debug builds keep line tables only (`[profile.dev]` in [Cargo.toml](../Cargo.toml)); for a debugger session that needs variables, set `CARGO_PROFILE_DEV_DEBUG=full`.

## Repository layout

```text
Cargo.toml               workspace: one version for every crate, shared lints
rust-toolchain.toml      the pinned stable toolchain
clippy.toml              words clippy accepts in docs (SQLite, PayPal)
crates/goldman/
  Cargo.toml             the published crate, its `ui` feature, and the .deb metadata
  build.rs               with `ui`: Tauri's build step (reads tauri.conf.json, capabilities/)
  tauri.conf.json        the app's identifier, embedded frontend (ui/), CSP, icons
  capabilities/          what each window may call: main.json, link.json (Tauri permissions)
  icons/                 the app icon: icon.svg (the design), icon.png, icon.ico
  ui/                    the desktop app's frontend, embedded: index.html, link.html, app.css, js/,
                         vendor/ (Basecoat, Chart.js, Geist; see vendor/README.md)
  migrations/            the numbered SQL files, embedded in the binary
  templates/email/       the five minijinja email templates, embedded
  templates/link/        the Link page, embedded
  src/main.rs            calls cli::run
  src/cli/               clap commands, one file per group (read, write, review, link,
                         admin, connect), tables (output.rs); prints results, maps errors
                         to exit codes
  src/client/            the API client: Client, the Transport seam, PinnedTransport and
                         probe (tls.rs), EventStream (sse.rs)
  src/ui/                `goldman ui` (feature `ui`): bridge.rs (what the webview may ask,
                         testable without a window), keys.rs (commands, default keys,
                         keybindings.toml), link.rs (the Link window's session), app.rs
                         (Tauri: commands, windows, event stream)
  src/mdns.rs            multicast DNS: the server's advertisement and the client's browse
  src/config/            Env (environment snapshot), Paths, config.toml loading and rendering,
                         client.rs ([client] and client-token)
  src/secrets.rs         SecretName, Secret, redaction, env-then-pass resolution, GpgPass
  src/domain/            Money, Period, Clock, the records (model.rs), and the operations on
                         them: categories, budgets, classify, notify (send once per sent-log
                         key), alerts, reports (report data), reconcile, recurring, orders
                         (the Amazon import), webhooks (parse one, decide what it asks for),
                         insights (pace, trends, recurring, anomalies, net worth). No I/O
                         but through Tx and the Classifier and Notifier traits
  src/services/          the outside world: plaid.rs (Plaid, PlaidClient), gpg.rs (Gpg,
                         SystemGpg), tokens.rs (TokenStore over PassBackend), jev.rs
                         (JevClient, a Classifier), email.rs (rendering, and SmtpNotifier, a
                         Notifier), amazon.rs (reads the export zip), pubsub.rs
                         (MessageSource, PubSubClient)
  src/sync.rs            sync_item and sync_items, then classify_synced and check_alerts; it
                         sits outside domain/ because it calls services
  src/doctor.rs          the doctor checks, as pure functions
  src/storage/           the Database and Tx traits (tx.rs), SqliteDb (sqlite.rs),
                         MemoryDb (memory.rs), connect, migrate, backup, read-only queries
  src/server/            `goldman server`: RunningServer and run (mod.rs), api/ (the router,
                         one file per group of endpoints), devices.rs (device tokens),
                         tls.rs (the self-signed certificate), schedule.rs, listener.rs
                         (the webhook loop), services.rs (the jobs, and Backend),
                         runtime.rs (job history, log book, schedule control,
                         webhook health, facts about the server), clients.rs (who is
                         connected)
  src/system/            the seams to the operating system: Fs, Locks, Random, Sleeper,
                         HttpTransport, SmtpClient; browser.rs opens a web page
  src/logging.rs         tracing to stderr through the redactor
  src/error.rs           the one Error enum
  tests/                 the test targets (see Testing)
deploy/goldman-server.service   the systemd user unit
deploy/goldman.desktop   the app's menu entry (the .deb and the Linux archive)
relay/                   the webhook relay, its own uv project (main.py, tests/)
scripts/ci-check.sh      runs what CI runs on Linux
scripts/capped.sh        runs a command under the machine's build memory cap
scripts/draw-icon.py     rasterizes icons/icon.svg to icon.png and icon.ico (ImageMagick, Pillow)
scripts/ci-watch.sh      follows a GitHub Actions run until it ends
scripts/windows-check.sh lints and tests the Windows build under Wine
scripts/release-notes.sh writes a release's notes
docs/                    user guide, developer guide, plans/
.github/workflows/       integration.yaml and release.yaml
```

Each module has a small public interface; the rest stays private.

## Architecture

Data flow:

```text
Plaid ──webhook──▶ relay (Cloud Run) ──▶ Pub/Sub ──pull──▶ goldman server ◀──HTTPS── goldman (CLI)
                                                              │
                                      sync → classify → alerts → SQLite (WAL)
```

The server owns the database, the token store, and every secret. Clients hold only the server's URL, its pinned certificate fingerprint, and a device token.

### Design rules

- Behaviour, inputs, and outputs match the Python build that came before (the plan's compatibility contract): the same commands, flags, exit codes, output, config, database, and token store.
- Nothing reads the process environment or the clock directly. Code takes an `Env` (built once in `main.rs` by `Env::from_process`) and a `Clock`, so tests build both by hand.
- One error type, `goldman::Error`. Its variants match the Python error kinds, and messages are worded as the Python build worded them (`quote` gives Python's `repr` quoting). The CLI prints `error: <message>` and exits 1; clap usage errors exit 2.
- Storage is one trait, `storage::Tx`: an atomic transaction with a method per read or write (`upsert_item`, `insert_budget`, `budget_status`, …), each documented with its contract. `Database::begin` starts one; dropping it without `commit` rolls back. Two backends implement it: `SqliteDb` (`BEGIN IMMEDIATE` on a fresh connection) and `MemoryDb` (a copy of the state under a lock). Domain operations take `&mut impl Tx`, or `&impl Database` when they must call a service between two transactions (`classify_transactions`).
- Services the domain calls are traits with fakes in the tests: `Classifier` (the decision model) and `Notifier` (email). A failed send is `Error::Notifier`, so callers such as `send_alerts` can stop at a mail outage yet still return storage errors.
- Services are blocking (reqwest's blocking client), like the synchronous `Classifier` and `Notifier`; the server calls them on blocking threads. `PubSubClient` holds a one-thread tokio runtime of its own, because `google-cloud-auth` is async. No transaction is open during a network call.
- `sync_item` fetches every page, then applies them and the new cursor in one transaction, so a failed sync changes nothing and can be run again. Retries wait through a `sleep` the caller passes in.
- Records with a local id (`Category`, `Budget`, `Rule`, `Classification`, …) carry it in `id`; an `insert_*` method assigns it and ignores the one given, so build new records with `id: 0`.
- SQLite text formats match the Python build's: timestamps are UTC with microseconds and `+00:00` (`storage::ts`), budget thresholds are written as Python's `json.dumps` wrote them (`[0.5, 1.0]`), and sent-log thresholds as Python's `repr(float)` (`domain::python_float`).
- Money is `i64` cents plus a `Currency`. Adding or subtracting across currencies is a bug and panics, and `Money` is `PartialOrd` but not `Ord`.
- `[secrets]` in `config.toml` may only name pass entries (`plaid-secret = "pass:plaid/secret"`). Any other value there, or any secret-looking key elsewhere, is refused without echoing the value. Only the first line of a pass entry counts, except for `gcp-home-key`, a multi-line JSON key.
- `[server]` and `[schedule]` are used by `goldman server`, `[client]` by every other command (see [Client](#client)). `plaid.redirect_uri` still loads, with a warning, because OAuth redirects are dropped.

### Database

Domain code reaches storage only through `storage::Database` and `storage::Tx` ([`storage/tx.rs`](../crates/goldman/src/storage/tx.rs); the backends are described under [Design rules](#design-rules)):

```rust
let db = SqliteDb::open(&path)?; // creates and migrates the file; tests use MemoryDb::new()
let mut tx = db.begin()?;        // one BEGIN IMMEDIATE transaction
tx.upsert_item(&item)?;
tx.set_sync_cursor(&cursor)?;
tx.commit()?;                    // dropping `tx` instead rolls back
let rows = db.begin()?.budget_status(&period)?; // reads are Tx methods too
```

Transaction rules (the cases in [`tests/cases/conformance.rs`](../crates/goldman/tests/cases/conformance.rs) check them on both backends):

- `commit` takes the `Tx` by value, so a committed transaction can't be used again. Start a new one for the next step: the send-once protocol is claim (commit), send, mark sent (commit), in two transactions ([`domain/notify.rs`](../crates/goldman/src/domain/notify.rs)).
- Transactions are serialized. Every `SqliteTx` is `BEGIN IMMEDIATE` on a connection of its own, read-only ones included, so a second one waits up to `storage::BUSY_TIMEOUT` (5 s) instead of failing with a deadlock, then fails with `Error::Storage("... the database is busy; try again")`. `MemoryDb` holds a lock for the whole transaction. Keep transactions short, and never call Plaid, the decision model, or SMTP inside one.
- WAL mode lets outside readers (`sqlite3`, Datasette) read while goldman writes. `POST /db/query` (`storage::query_read_only`) and `GET /db/download` (`storage::snapshot`) open the file read-only, outside any `Tx`.
- Errors: a missing parent record is `Error::NotFound`, a unique-key clash `Error::Duplicate`, a record that breaks its own rules `Error::Invalid`. `fail` in [`storage/sqlite.rs`](../crates/goldman/src/storage/sqlite.rs) translates SQLite's foreign-key and unique-constraint failures, without statement parameters; `MemoryDb` checks the same things itself.

`SqliteDb` holds only the path. Each transaction opens its own connection (`storage::connect`: WAL, the busy timeout, `foreign_keys = ON`, `synchronous = NORMAL`) and closes it when it ends, so a `SqliteDb` can be cloned and shared between threads.

Schema (the files in [`crates/goldman/migrations/`](../crates/goldman/migrations); all tables `STRICT`):

| Table | Key columns and rules |
|---|---|
| `items` | `item_id` PK, `status` (`ok`, `login_required`, `pending_disconnect`, `removed`), `source` (migration 006: `plaid`, the default, or `amazon`). No secrets. |
| `accounts` | `account_id` PK, `item_id` FK, `retired_at`. |
| `transactions` | `transaction_id` PK, `account_id` FK, `lineage_id`, `amount_cents` (positive = in) and `currency`, `period_date` (authorized date, else date; stored so SQL can filter on it), `removed_at` (soft delete). `Tx::upsert_transaction` keeps `first_seen_at`. |
| `categories` | The budget categories: `category_id` PK, `name` UNIQUE `COLLATE NOCASE`, `counts_toward_spend`, `archived_at`. (`description` is a leftover of migration 003; the hint for the decision model now lives on `transaction_categories`.) |
| `transaction_categories` | (migration 008) `transaction_category_id` PK, `name` UNIQUE `COLLATE NOCASE`, `budget_category_id` FK to `categories` (NOT NULL: spend is counted there), `description` (a hint for the decision model), `archived_at`. |
| `budgets` | `budget_id` PK, `category_id` FK, `period_kind`, `cap_cents` (NULL ends the budget; otherwise > 0), `currency`, `effective_from`, `thresholds_json`. |
| `classifications` | `id` PK, `transaction_id` FK, `transaction_category_id` FK to `transaction_categories` (NULL = needs review: the classifier failed), `source` (`rule`, `jev`, `manual`, `inherited`), `confidence`, `rule_id`, `model`, `is_current`; a partial unique index allows one current row per transaction. Migration 009 dropped the suggested category. |
| `rules` | `rule_id` PK, `priority`, `field`, `pattern`, `match_kind`, `min_cents`/`max_cents` and `currency` (bounds on spend), `transaction_category_id` FK, `created_from`, `enabled`. |
| `transaction_links` | (migration 006) `detail_id` PK and FK, `settlement_id` FK (indexed), `method` (`auto`, `manual`), `confidence`, `created_at`; a transaction can't link to itself. |
| `refund_links` | (migration 010) `refund_id` PK and FK, `purchase_id` FK (indexed), `method` (`auto`, `manual`), `created_at`. Hides neither side. Undone automatic links are kept in `transaction_link_rejections`. |
| `transaction_link_rejections` | (migration 007) (`detail_id`, `settlement_id`) PK, both FKs, `created_at`: pairs the user unlinked, which reconciliation never offers again. |
| `settings` | (migration 011) `key` PK, `value`: settings every device shares, read with `Tx::setting`. `paydays` is the only key. |
| `sync_cursors` | `item_id` PK and FK, `cursor`, `last_synced_at`. |
| `balance_snapshots` | (migration 005) `snapshot_id` PK, `account_id` FK, `taken_at`, `current_cents`, `available_cents`, `limit_cents` (each nullable, as Plaid reports them: on credit and loan accounts `current` is what is owed, positive), `currency`. Insert-only; one row per live account per sync. Index on (`account_id`, `taken_at`). |
| `sent_log` | UNIQUE(`kind`, `period_start`, `category_id`, `threshold`, `subject_id`), all `TEXT NOT NULL` with `''` for "not applicable", because SQLite treats NULLs in a unique key as distinct. `status` `claimed`/`sent`. |

Values: money is `INTEGER` cents; calendar days are `YYYY-MM-DD` text; timestamps are UTC ISO 8601 with microseconds (`storage::ts`), so they compare correctly as text. Timestamps read back are UTC.

A budget version applies to a whole period when its `effective_from <= period.start`; the latest such version (higher `budget_id` breaks ties) is in effect, whatever its `period_kind`. `Tx::budget_in_effect` returns it, and callers decide what a version of another kind means; `Tx::budget_status` shows only versions whose kind matches the period, for unarchived categories.

Views (`migrations/002_views.sql`) are the contract for outside tools and are documented for users in [Querying your data](user-guide.md#querying-your-data): `v_transactions`, `v_spend_by_category_month`, `v_budget_status` (current local month, monthly budgets), `v_review_queue`, and (migration 005) `v_account_balances` (the newest snapshot of each live account, with its institution). Migration 006 redefines `v_transactions` (and, since they read it, `v_spend_by_category_month`, `v_budget_status`, `v_review_queue`) to leave out superseded settlements, keeping every existing column, and adds `v_transaction_links` and the `v_transactions.linked_settlement_id` column. SQLite views can't take parameters, so `SqliteTx`'s analytics methods (`spend_by_category`, `budget_status`, `monthly_trend`) run parameterized queries over `v_transactions` for arbitrary periods.

Two levels of category: classifications and rules point at `transaction_categories`; budgets, alerts, reports, and the analytics group by the budget category a transaction category belongs to. The views do the join (`v_transactions.category_id` is the budget category, `transaction_category_id` the finer one), and Rust code uses `domain::categories::budget_categories_by_transaction_category`. Migration 008 rebuilt `classifications` and `rules` (renaming `category_id` to `transaction_category_id`, and `suggested_category_id` to `suggested_transaction_category_id`), gave every existing category a transaction category with the same id, name, and description that belongs to itself, and redefined the views, renaming `v_review_queue`'s suggestion columns and adding `v_spend_by_transaction_category_month`. Migration 009 rebuilt `classifications` again without the suggestion, and `v_review_queue` without its suggestion columns.

Analytics rules (the contract above the analytics methods in `tx.rs`, shared by every backend): removed and superseded transactions are left out, a transaction's category is the budget category of its current classification's transaction category, spend is `-amount_cents` (refunds reduce it), categories with `counts_toward_spend = 0` are left out, and unclassified transactions count under `category_id: None` and the name `unclassified` (`domain::UNCLASSIFIED`). Aggregates assume one currency (USD).

Migrations: `storage::migrate` compares `PRAGMA user_version` with `MIGRATIONS` (the numbered files in `migrations/`, embedded in the binary) and applies each newer one in its own `BEGIN IMMEDIATE` transaction, re-reading the version under the lock, so concurrent processes can't apply one twice. A database newer than the code is `Error::Storage` ("... Upgrade goldman."). `storage::open`, and so `SqliteDb::open`, migrates on every open; `POST /db/migrate` migrates both environments' databases.

Tests: the contracts in `tests/cases/conformance.rs`, run on `MemoryDb` by the `unit` target and on a SQLite file by `integration` (see [Testing](#testing)); opening, migrating, pragmas, and the Python databases in `tests/integration/storage.rs`.

### Sync

`sync::sync_item` ([`sync.rs`](../crates/goldman/src/sync.rs)) for one Item (a `LinkedItem`: an entry of the token store):

1. Read the cursor (a short `Tx`).
2. Fetch pages with `Plaid::sync_transactions(token, cursor)` until `has_more` is false, with no transaction open. A transient `PlaidError` is retried on the same page, `MAX_ATTEMPTS` (3) tries in all, waiting `BACKOFF` (2 s) then 4 s through the `sleep` the caller passes. On `TRANSACTIONS_SYNC_MUTATION_DURING_PAGINATION` the whole fetch starts again from the cursor read in step 1, never the last page's, up to `MAX_RESTARTS` (3) restarts; then the sync fails with a transient `Error::Plaid` carrying that code. The sandbox returns this for real while it is still loading history.
3. Read balances with `Plaid::get_accounts(token)` (`/accounts/get`: the bank's last refresh, cheap, never `/accounts/balance/get`), with the same retries and still no transaction open. A failure is logged and the sync goes on without balances, since the transactions are worth keeping.
4. Apply everything in **one** transaction: ensure the `items` row (a good sync clears `login_required`), upsert the accounts from step 3 and the pages (pages win; `retired_at` is kept), add one `BalanceSnapshot` per live account that reported any balance (every sync, changed or not), apply each page's added, modified, then removed, retire replaced Items, store `next_cursor` (skipped when Plaid returns `""`, which it does before an Item has data), commit. If the stored cursor is no longer the one from step 1 (another sync won the race), nothing is applied and the fetch starts again from the new cursor; this counts toward `MAX_RESTARTS`.

Any error before the commit leaves the old cursor, so a re-run is always safe.

Rules inside step 4:

| Case | What happens |
|---|---|
| Sign | `PlaidTransaction.amount` is already goldman's sign: `Money::from_plaid` in `services::plaid` is the only flip. |
| Added, `pending_transaction_id` set | `lineage_id` = the pending transaction's `lineage_id` if stored, else the pending id itself. The posted one inherits the pending one's current category (`ClassificationSource::Inherited`, same confidence), unless that was "needs review". The pending one is soft-removed if Plaid hasn't removed it. |
| Added or modified, already stored | Fields are replaced; `lineage_id`, `first_seen_at`, and `removed_at` are kept, and classifications are untouched. Counted as modified, unless it was added in the same sync. |
| Modified, not stored | Stored as new. |
| Removed | Soft delete (`removed_at`). Ids goldman never stored are ignored and not counted. |
| Replaced Items (`LinkedItem.replaces`, from the token entry) | The old Item gets `status = removed` and its accounts `retired_at`. Its transactions dated on or after the new Item's earliest transaction are soft-removed, so the re-downloaded history isn't counted twice; this runs on every sync because a later historical update can move that date earlier. |

`sync_items` syncs each Item in turn and returns an `ItemOutcome` per Item. A Plaid error stops only that Item: one that needs a new login (`PlaidError::is_login_required`) gets `status = login_required` with the error code in its own transaction; others are logged. Storage errors stop the run.

Where it runs: the scheduled `sync` and `refresh` jobs (`Services::sync_all`), `POST /sync` (`goldman sync`), and the [webhook loop](#webhook-loop), one Item at a time. After each, `sync::classify_synced` reconciles and classifies what the syncs added or changed, then `sync::check_alerts` sends the alerts that came due ([Alerts](#alerts)).

Tests: `tests/cases/sync.rs` (a fake Plaid into each backend, and what runs after), `tests/unit/services/plaid.rs` (the client, over the recorded pages in `tests/fixtures/plaid/`; see [Testing](#testing)), `tests/golden/sync.rs`, and `plaid_syncs_a_new_sandbox_item` in `tests/sandbox.rs` against the real sandbox. Nothing in the Rust build re-records the fixtures.

### Amazon import and transaction links

Amazon is an Item (`AMAZON_ITEM_ID`, `amazon`, `source = 'amazon'`) with one account (`AMAZON_ACCOUNT_ID`, `amazon-orders`, named "Amazon orders", type `other`, subtype `amazon`); each order line is a `Transaction` in it. Plaid-only paths never see it: sync reads the token store, and `GET /balances` (balances and net worth), `GET /status`, and `goldman doctor` skip Items whose source isn't Plaid.

`goldman import amazon ZIP` uploads the zip to `POST /import/amazon`. The server reads it with `services::amazon::read_export_from` ([`services/amazon.rs`](../crates/goldman/src/services/amazon.rs)): it opens the zip in memory and never extracts it, finds each CSV by name (also inside a folder), strips the byte-order mark from the headers, and refuses a file that lacks a needed column (`Error::ExportFormat`). It returns an `OrderExport` with the kept lines and refunds, rows read, and skip counts by reason. `domain::orders::import_orders` ([`domain/orders.rs`](../crates/goldman/src/domain/orders.rs)) then stores it with `apply_export` in one transaction (a dry run stops here and rolls back), runs `reconcile_database`, classifies the added and changed order lines, gives each new refund the category of its order's lines when they all have the same one (`inherit_refund_categories`, classification source `inherited`), then classifies the refunds that are left. It classifies with the decision model when the server has the key.

`Digital Content Orders.csv` is optional (older exports lack it). `digital_lines` writes one `OrderLine` per `Digital Order Item ID`, summing `Transaction Amount` over its rows (Amazon writes a price row and a tax row), dated by `Order Date`, with no card and `raw["Digital"] = "yes"`. Free items and items whose `Order Status` isn't `Success` (ignoring case) are skipped and counted. Digital lines go through `ClaimSource::Amazon` unchanged: no card makes the claim `unique_only`, so it links only to a single candidate.

| Rule | Value |
|---|---|
| Line id | `amazon:<order id>:<asin>:<n>`; `n` numbers repeats of one ASIN in an order, in file order |
| Refund id | `amazon:refund:<order id>:<date>:<n>`; `n` numbers one order's refunds of a day |
| Amount | `-Total Amount` (per line, tax included); refunds are positive |
| Date | ship date; the order date and `pending` until it ships |
| `merchant_name` / `name` | `Amazon` / the product name (`Amazon item` when it is blank); a refund: `Refund: <product>` (`Amazon refund` when the export has no line of its order) |
| `raw_json` | the kept columns (no names or addresses) plus `card_last4`, which reconciliation matches on |
| Re-import | an identical row is untouched (`updated_at` stays), a changed one is updated, nothing is removed |
| Default start | the oldest `period_date` on any non-Amazon account (`orders::default_since`); `--since DAY` or `--all` overrides it |

A merchant rule never matches an Amazon account's transactions by merchant: `classify.rs` matches it against the product name, so lines reach the decision model instead of one rule swallowing them all.

**Plan.** [`domain/plan.rs`](../crates/goldman/src/domain/plan.rs) is the Budgets view's model. `BudgetStatus::standing` judges a budget: over only past its cap, and for a category with `is_contribution` (migration 010) short under its target and met from it on. `upcoming_income` finds each income stream's cadence (an account and merchant: weekly, biweekly, or monthly) and projects it into a period; a late paycheck doesn't shift the ones after it. `sources` splits income into paychecks and the rest; `unallocated` is expected income and interest less every budget (the view's Surplus, when positive).

**Paydays.** [`domain/paydays.rs`](../crates/goldman/src/domain/paydays.rs) holds the schedule (`Paydays`, in `settings`). `count_on_paydays` finds the income streams that arrive on it (within `Paydays::window`: `early_days` weekdays before, 0 when early deposits are off, to `LATE_DAYS` after) and moves their entries to their payday, in memory only. The plan and `/analytics` call it, so they fetch `LATE_DAYS` past the period; the emailed report doesn't. Tests: `tests/unit/domain/paydays.rs`, `tests/cases/plan.rs`.

**Interest on contributions.** In a category with `is_contribution`, a transaction whose Plaid primary category is `INCOME` adds to contributions instead of reducing them. The rule is in two places that must agree: `Transaction::spend_in` (`MemoryDb`, `Entry::spend_cents`) and the `v_spend` view (migration 011).

**Refunds.** [`domain/refunds.rs`](../crates/goldman/src/domain/refunds.rs) links refunds to purchases. A linked refund counts under the purchase's category and day everywhere: the `v_spend` view and `MemoryDb::counted` for the storage totals, `counted_transactions` for reports and insights. A new total must read one of these, not `v_transactions`. `link_refunds` runs after classifying (`classify_synced`, `import_orders`) and in `POST /reconcile`. Tests: `tests/cases/plan.rs`.

**Links.** `transaction_links` says a settlement (a bank or card charge) is explained by detail transactions (order lines, PayPal payments). A settlement with a link whose detail is not removed is superseded: `v_transactions` and `Tx::transactions` leave it out unless `TransactionFilter { include_superseded: true, .. }`. A link to a removed detail is ignored, and removing the link restores the settlement. The `Tx` methods are `add_link` (replaces the detail's link; a manual one also clears a rejection of the pair), `remove_link`, `link_for_detail`, `links_for_settlement`, `settlements_with_links`, `reject_link`, `rejected_for`, and `is_superseded`. `domain::reconcile` creates links (next section); the plumbing is also tested with hand-made ones in `tests/cases/conformance.rs`.

Tests: reading in `tests/unit/services/amazon.rs` (zips built in memory by `tests/fakes/amazon.rs`) and `tests/integration/amazon.rs` (a zip on disk, from `tests/harness/amazon.rs`); storing and the whole import in `tests/cases/orders.rs`; `tests/golden/amazon_import.rs` against `tests/fixtures/amazon/`. Test exports are synthetic; never put a real export in the repo.

### Reconciliation

[`domain/reconcile.rs`](../crates/goldman/src/domain/reconcile.rs) links details to the settlement that paid for them. A `Claim` is a set of details that one charge should cover: the detail ids, a signed `total`, an `on` date, a `window` (`Window { earliest, latest }`, day offsets), an optional `card_last4`, an optional `group` (an order), and `unique_only`. The sources are the `ClaimSource` enum, `Amazon` and `PayPal` (`ClaimSource::ALL`), each with `handles(account)`, `claims_from(details)`, and `looks_like(txn)`; the matcher doesn't care which source a claim came from, so a new source is a new variant with those three arms.

- `Amazon` handles the `amazon-orders` account. Order lines are grouped by (order, ship day) into one claim, on the card the lines name if they all name the same one; each refund is its own `unique_only` claim.
- `PayPal.handles` is the Plaid subtype check (`account.subtype == "paypal"`): each transaction on such an account is its own claim with no card, so any non-detail account can match it.
- `looks_like` is a merchant check on the settlement (`amazon` or `amzn`; for PayPal, `paypal` in the merchant or name, or a `payment_meta.payment_processor` of PayPal in `raw_json`), and breaks date ties.
- Pending, removed, and zero-total details make no claim.

`reconcile(tx, now, since)` writes `auto` links into the `Tx` it is given (the caller commits); `reconcile_database(db, clock, since, dry_run)` runs it in its own transaction and commits unless `dry_run`. Both return a `ReconcileResult` (`linked`, `ambiguous`, `unmatched_claims`, `unmatched_charges`, `dropped_stale`, `stale_manual`) with ids, amounts, and dates only.

| Rule | Value |
|---|---|
| Candidate settlement | a posted, live transaction on an unretired account that is not a detail account (`is_detail_account`: the Amazon account, or Plaid subtype `paypal`), not already a settlement or a detail |
| Match | `amount == claim.total` (exact, same currency), on the account whose `mask` is the claim's `card_last4` when it has one, `window.earliest <= period_date - claim.on <= window.latest` |
| Windows (named constants) | `AMAZON_WINDOW` (-5, 3), `AMAZON_REFUND_WINDOW` (-3, 10), `PAYPAL_WINDOW` (-2, 5) |
| Rejections | a pair in `transaction_link_rejections` is never offered for a claim containing that detail; the claim is still reported unmatched |
| Ranking of several candidates | nearest date, then `looks_like`; a tie that remains is reported as ambiguous and links nothing. `unique_only` claims (an Amazon shipment with no card, a refund) never rank: several candidates are ambiguous |
| One charge, one claim | claims run oldest first; a charge that a claim took, or that tied for one, is not offered to another claim (that claim is reported ambiguous) |
| Lump | two or more unmatched claims of one order are retried together as one claim, dated at the earliest, with a window that covers each member's; only an exact sum links |
| Confidence | 1.0 for a single candidate, 0.9 when ranking decided |
| Stale | each run first removes `auto` links whose settlement is gone or no longer equals the sum of its live details; `manual` links are kept and listed in `stale_manual` |
| Free shipments | a claim whose total is 0 is not made |
| `since` | claims dated before it are left alone |

`Tx::is_superseded(id)` answers "does a live detail link here". `classify_transactions` skips such transactions (no decision-model call), and `evaluate_alerts` evaluates large charges over the settlements, skipping their linked details, so one purchase alerts once. Threshold alerts and budgets use the analytics methods, which already leave settlements out.

Where it runs: the end of `goldman import amazon` (`import_orders`), `sync::classify_synced` (so after every sync, scheduled, requested, or webhook-driven, before classifying), and `goldman reconcile` (`POST /reconcile`). The manual commands are `goldman reconcile link|unlink` (`PUT` and `DELETE /transactions/{id}/link`, in [`server/api/links.rs`](../crates/goldman/src/server/api/links.rs)), because `goldman link` is Plaid linking. Undoing an `auto` link records a rejection (`Tx::reject_link`; migration 007), so the next run does not remake it; `DELETE` on a charge undoes the links of all its details. A manual link of the pair clears the rejection. `ReconcileResult` splits unmatched claims and charges by `source`; the CLI (`describe_reconcile` in [`cli/write.rs`](../crates/goldman/src/cli/write.rs)) reports PayPal ones as a count and dollar total. `GET /transactions` marks superseded charges (`covers`) and details (`is_detail`, `linked_to`), and `GET /transactions/{id}/linked` and `link-candidates` serve the link picker.

Tests: `tests/cases/reconcile.rs`; the dry run on the fixture database in `tests/golden/domain.rs`.

### Classification

[`domain/classify.rs`](../crates/goldman/src/domain/classify.rs) holds the rules engine, the pipeline, and the review queue. The API calls it: rules in [`server/api/manage.rs`](../crates/goldman/src/server/api/manage.rs), corrections in `server/api/links.rs` (`PUT /transactions/{id}/category`, and for many `PUT /transactions/category` with its undo), and `Operations::reclassify` and `preview_reclassify` (`POST /classify` and `/classify/preview`).

- `rule_matches(rule, txn, account_name, check_spend)`: case-insensitive `exact`/`contains`/`regex` (a regex may match anywhere) against the field's text (`merchant` falls back to `name`, and on the Amazon account is the name; `plaid_pfc` tries primary and detailed; `account` is the account name). A disabled rule never matches. Spend bounds are inclusive and don't match across currencies; `check_spend: false` ignores them (`rules test`). `validate_rule` refuses a blank pattern, a regex that doesn't compile, or bounds that disagree (`Error::Rule`), and `add_rule` validates before `Tx::insert_rule`, which doesn't.
- Regexes use the `regex` crate, which lacks the look-around and backreferences Python's `re` allowed. `classify_transactions` compiles each rule once per run and skips, with a warning, a stored rule that doesn't compile, rather than stopping every sync.
- `classify(txn, account, rules, classifier, categories, now)` (`categories` are every non-archived transaction category) decides one transaction and touches nothing. `rules` must be in `Tx::rules` order (priority, then id). It returns None only when no rule matched and there is no classifier. A rule's classification has confidence 1.0 and its `rule_id`. The classifier's answer is always kept, whatever its confidence. A classifier error gives a queued classification (`transaction_category_id: None`, source `jev`), so a transaction isn't asked about again on every sync.
- `classify_transactions(db, ids, classifier, clock, redo)` reads in one transaction, calls the classifier with none open, then writes in a second one that re-checks for a `manual` classification made meanwhile. It skips removed transactions, superseded settlements, and ones with a current classification, unless that classification's source is in `redo`. `manual` is never replaced. It returns `ClassifySummary { rule, jev, queued, unclassified }`, whose `Display` is the `Classified N: ...` line.
- After a sync, `classify_synced` classifies `new_transaction_ids` and `modified_transaction_ids` with an empty `redo`, so a modified transaction that already has a classification keeps it; reclassifying is `goldman reclassify` (`redo` of rule, jev, or both). Pending-to-posted inheritance stays in `sync.rs` (`inherited`), so the pipeline never asks the decision model about it.
- `redo_transactions` is `classify_transactions` plus a report of what moved (`Redone`: examined, changed, without a category, and the first `MOVES_LISTED` changes by category name), and `preview_redo` counts what it would do by trying the rules only, never the classifier. The preview is a route of its own rather than a flag on `/classify`, so that a server too old to know it answers 404 instead of running. When the classifier fails on a transaction that already has a category, `classify_transactions` writes nothing, so a redo can't empty it.
- A run reports `RedoProgress` through a callback before and after each transaction. `Services` keeps the running one in memory (a second run is refused while it is there) and `GET /classify/progress` answers it, which the dialog polls twice a second. `POST /classify/selected` and its `/preview` take `ids` in place of `since` (at most `BULK_LIMIT`); they are routes of their own so that an older server answers 404 instead of redoing everything.
- The client's one dialog for it is [`ui/js/recategorize.js`](../crates/goldman/ui/js/recategorize.js), which also holds `suggestRecategorize`, the debounced offer the Categories view makes after a change.
- The pipeline applies the rules first, then asks the classifier about the rest `Classifier::concurrency` at a time on scoped threads (1 by default, 64 for Jev); only the calling thread writes and reports progress. TypeSafe limits requests and tokens per second for each organization, and returns 429 (or 529 when overloaded) ([models](https://docs.typesafe.ai/models.md), [errors](https://docs.typesafe.ai/api/errors.md)). `JevClient` starts requests at least 15 ms apart (`REQUEST_SPACING`: 4,000 a minute, under 5,000,000 tokens while a request averages under 1,250), and adapts when refused: a throttled request pauses all of them for `retry-after-ms`/`retry-after` or a jittered exponential backoff (at most 10 s), then requests are spaced out (250 ms, doubling to 4 s, shrinking with each success). Throttled requests are retried 6 times within 2 minutes; other transient failures twice within 30 s.
- `Classifier` is a trait; `services::jev::JevClient` is the real one, which `Backend::classifier` builds when `TYPESAFE_API_KEY` resolves. Without it the server classifies by rules only.
- The review queue is `review_queue(tx)` (current, unsuperseded transactions whose current classification is missing or has no category, oldest first), not the `v_review_queue` view, which exists for outside tools and has the same rows. `categorize` and `review` send `PUT /transactions/{id}/category`, which records `correct` (a `manual` classification with confidence 1.0) and can add a rule, such as `rule_for_correction` (exact merchant, else exact name).
- `update_rule` validates and replaces a stored rule (keeping `created_from`); `delete_rule` deletes one, and the classifications it made stay with no `rule_id`. `preview_rule(tx, rule, limit)` and `apply_rule(db, id, clock)` share `rule_effect`, which judges every current transaction the rule's condition matches: a manual or inherited choice stays, one already in the rule's category stays, one an earlier enabled rule (by priority, then id) also matches stays, the rest would change. The client's Rules page loads its Matches column from `POST /rules/preview` with `{id}`, four rules at a time.
- `init_rules(tx, &DEFAULT_PFC_SEEDS)` seeds exact `plaid_pfc` rules (detailed categories at priority 900, primaries at 1000), skipping transaction categories that don't exist (returned as missing) and rules that already exist, disabled ones included.

Tests: `tests/cases/classify.rs`; the Jev client in `tests/unit/services/jev.rs`.

### Reports and email

- [`domain/reports.rs`](../crates/goldman/src/domain/reports.rs): `build_report(tx, period) -> ReportData` reads through the `Tx` and decides what a report says; it renders nothing. `due_report(kind, today, week_start)` is the period that just ended. Budget lines come from `Tx::budget_status` per calendar month and are summed, so a quarterly report adds up its months' caps (and a daily or weekly one shows the month it ends in, so far). Money in and out are gross sums from transactions, leaving out categories that don't count toward spend (but keeping `income` for money in); `spend` is the net figure, the sum of the category lines, so it can differ from money out when refunds exist.
- [`services/email.rs`](../crates/goldman/src/services/email.rs): `render_report(&report)` fills `templates/email/report.html.j2` (extends `base.html.j2`, inline CSS) and `report.txt.j2`, embedded in the binary, with minijinja (strict undefined values, HTML escaping for `.html.j2` as the Python build escaped), and returns a `Notification` whose `key` is a `SentLogKey` of kind `report-<name>` and the period's start. `SmtpNotifier` (built by `Backend::notifier` with `SMTP_PASSWORD`) sends `text/plain` plus `text/html` through the `SmtpClient` seam (lettre): STARTTLS unless `email.starttls` is off, trusting only `email.ca_file` when it is set, a login, and a 30 second timeout. A failure becomes `NotifierError`, with secrets redacted. A config missing `host`, `username`, `from`, or `to` can't build one ("Email is not configured: ..."), and the server then treats mail as not configured.
- [`domain/notify.rs`](../crates/goldman/src/domain/notify.rs): `send_once` claims the key (commit), sends with no transaction open, then marks it sent (commit). A key already `sent` is `AlreadySent`; a claim older than `CLAIM_TTL` (30 minutes) is taken over with `Tx::reclaim` and sent again (at-least-once); a younger one is left (`InProgress`). A failed send (`Error::Notifier`) leaves the claim in place. `force_send` backs `--force`.
- `Notification.covers` lists extra keys a message stands for. After a successful send, `send_once` and `force_send` mark the key and every covered key sent (claiming any that aren't in the log; one already sent keeps its `sent_at`). A failed send logs no covered key.
- Tests: `FakeNotifier` (`tests/support/`) records notifications. `tests/unit/services/email.rs` drives `SmtpNotifier` with fakes and checks the keys; `tests/integration/email.rs` sends to a loopback SMTP server; `tests/golden/email.rs` compares every rendered email with the Python build's, byte for byte; `tests/cases/reports.rs` and `tests/cases/notify.rs` cover the data and the sent log.
- To add a report section: add a field to `ReportData`, fill it in `build_report`, pass it to the templates in `render_report`, render it in both templates, update the golden expectations by hand (see [Testing](#testing)), and update the user guide's [Reports](user-guide.md#reports).

### Alerts

[`domain/alerts.rs`](../crates/goldman/src/domain/alerts.rs) decides; `services::email::render_alert` renders (`alert.txt.j2`, `alert.html.j2`); `sync::check_alerts` wires them. The server checks after every sync and after a change that moves spending (`Services::alerts_after`, `Services::alerts_after_change`).

- **Stateless evaluation.** `evaluate_alerts(db, today, &AlertSettings)` (`thresholds`, `single_charge_over`, `category_limits` from `[alerts]`, and `week_start`) returns every alert that applies to committed data, sent or not. `unsent(db, alerts, now)` drops those whose key is sent or claimed within `CLAIM_TTL`. `send_alerts(db, notifier, alerts, render, clock)` calls `send_once` for each and stops at the first `Error::Notifier` (`AlertRun { sent, error, not_sent }`), since the mail server is then probably down; other errors are returned. Because evaluation reads the current state, anything not sent is simply found again by the next check: no queue, no retry bookkeeping.
- **Keys** (`sent_log` columns `kind, period_start, category_id, threshold, subject_id`):

  | Alert | Key | Covers |
  |---|---|---|
  | `Alert::Threshold(ThresholdAlert)` | `("budget_threshold", period.start, category_id, highest crossed, none)` | the same key for each lower crossed threshold |
  | `Alert::Charge(ChargeAlert)` | `("single_charge", none, none, none, lineage_id)` | none |

  Covering the lower thresholds is what stops a refund-then-spend from re-announcing 50% after 80% went out. The charge key has no limit or category, so reclassifying a charge or changing `single_charge_over` or `alerts.category_limits` never re-alerts it (`limit_for` picks the limit by lowercased category name; `ChargeAlert.limit` records the one that applied), and the posted version of a pending charge shares its lineage key.
- **Threshold math.** `crossed_thresholds(spent, cap, thresholds)` compares each threshold as the decimal it is written as (`threshold * cap <= spent` in exact integer arithmetic), so 0.7 of $100 is exactly $70. A budget's own thresholds replace `[alerts] thresholds`. Spend and the budget come from `Tx::budget_status(period)` (pending included, refunds subtracted, the version in effect at the period's start), queried for each `PeriodKind` and each period from `recent_periods`.
- **Recent only.** `RECENT_DAYS = 7`: periods overlapping `[today - 7, today]` and charges with `period_date` in that range. This keeps a new Item's two years of history from alerting.
- **Large charges** (`is_large_charge`): current, same currency as the limit, spend strictly over it, and a category that counts toward spend (no category counts). A lineage alerts once, naming its newest member.
- **`check_alerts`** asks for the notifier only when something is due, so a server without email still syncs. It returns `AlertCheck::Quiet`, `NotSent { due, why }` (no notifier: email isn't configured), or `Sent(AlertRun)`. The API answers with an `AlertReport` (`subjects`, `not_sent`, `not_configured`, `error`), which the CLI prints with `print_alerts`: `goldman sync` exits 1 for a failed send but only warns when email isn't configured, `alerts check` exits 1 for both, and `categorize`, `review`, `reclassify`, and `txn-category assign` print the alerts their change sent without changing the exit status.
- Tests: `tests/cases/alerts.rs` (evaluation, keys, and sending, on both backends), the rendered alerts in `tests/unit/services/email.rs` and `tests/golden/email.rs`, the alerts of the fixture database in `tests/golden/domain.rs`, and the wiring in `tests/unit/server/services.rs` and `tests/unit/cli/write.rs`.
- To add an alert kind: a struct with a `key` (and `covers`, if it stands for other keys), a variant of `Alert` with arms in `Alert::key` and `Alert::covers`, evaluate it in `evaluate_alerts`, add its kind to `ALERT_KINDS` (so `GET /alerts` and `alerts list` show it), render it in `render_alert`, and document it in the user guide's [Alerts](user-guide.md#alerts).


### Server

`goldman server` (hidden alias `listen`) serves HTTPS on `[server] bind` and `port`, by default `0.0.0.0:24443`. The files live in the data directory (`~/.local/share/goldman`):

| File | What |
|---|---|
| `server-cert.pem`, `server-key.pem` | A self-signed certificate (ECDSA P-256, naming `localhost`, the hostname, and the machine's addresses when it was made) and its key, mode 0600. Made on first start and never regenerated by the server, because clients pin its SHA-256 fingerprint. To change it, delete both files and re-connect every client. |
| `devices.json`, `devices.lock` | The device tokens: name, SHA-256 hash of the token, creation time. Mode 0600. Read on every request, so `server token revoke` works on a running server. The database isn't used, so the Python build, which refuses a newer schema, still works on it. |

Unless it is bound to a loopback address, the server advertises itself with multicast DNS as `_goldman._tcp.local.` (instance name: the hostname; TXT `version`), so `goldman connect` can find it. A failure to advertise is a warning; clients can still be given the URL.

TLS is 1.3 only, with no client certificates. `goldman server token add NAME` prints a token (64 hex digits, 256 random bits) once; clients send it as `Authorization: Bearer <token>`. `token list` and `token revoke NAME` manage them. `SIGTERM` or Ctrl-C stops the server after in-flight requests finish (10 s at most).

**API.** JSON under `/api/v1`. Every response, errors included, carries `X-Goldman-Version` (the app version) and `X-Goldman-Api-Version`, and, while the webhook loop is failing (3 or more failed pulls in a row, or stopped), `X-Goldman-Warning` with the reason (`Health::warning` in `server/runtime.rs`); the client prints it after each command. Every path needs a token, so an unknown path without one is a 401. The code is in `crates/goldman/src/server/api/`, one file per group of endpoints; `tests/unit/server/api.rs` calls each in-process and `tests/integration/api.rs` covers TLS, tokens, and the event stream.

*Errors* are `{"error": {"code": "...", "message": "..."}}` with the matching status:

| Status | `code` | When |
|---|---|---|
| 400 | `bad_request` | A query parameter or JSON body that doesn't parse (`since=yesterday`, a missing field, an unknown period kind). |
| 401 | `unauthorized` | No token, or one that isn't a device's. |
| 404 | `not_found` | A transaction, category, or rule that doesn't exist, or an unknown path. |
| 409 | `duplicate` | A name that is already taken (names are unique ignoring case). |
| 422 | `invalid` | The request is well formed but the change is refused: a cap that isn't positive, an unknown budget category, an archived one, a bad rule, a file that isn't an Amazon export. The message is the same text the CLI prints. |
| 500 | `internal` | Anything else; the cause is in the server log, not the response. |

*Conventions.* Money is `{"amount": "-12.34", "currency": "USD"}`: exact decimal text, never a float. Dates are `YYYY-MM-DD`, instants RFC 3339 in UTC, and a period is `{"kind", "start", "end"}` with `end` exclusive. Enums are lowercase text (`"login_required"`, `"manual"`). A request that takes a dollar amount takes it as typed (`"250"`, `"$1,250.50"`). `kind` is `day`, `week`, `month`, `quarter`, or `year`, and `date` picks the period that holds a day; without `date` the period holding today. A transaction's `raw_json` is never sent. A write returns what it stored, and announces itself on the [event stream](#events).

*Reads*

| Endpoint | Answer |
|---|---|
| `GET /about` | `{"app_version", "api_version", "device"}` |
| `GET /server` | The machine and files: `{"hostname", "os", "arch", "pid", "started_at", "time_zone", "address", "data_dir", "log_file", "database": {"path", "bytes"}}`. |
| `GET /clients` | `{"clients": [{"device", "address", "program", "version", "platform", "connected_since", "connected_since_known", "first_seen", "last_seen", "requests"}], "devices": [{"name", "created_at"}]}`: who has called since the server started, connected ones first (`connected_since` is null for the others; `connected_since_known` says whether it is the client's word or only when its stream opened), and every device with a token. |
| `GET /status` | `{"last_sync": [{"item_id", "institution", "status", "last_synced_at"}], "attention": [Item], "review_count", "webhooks"}`. `webhooks` is the webhook loop's state: `{"state": "off"}`, `"starting"`, `{"state": "running", "since"}`, `{"state": "retrying", "message", "failures", "since"}` (`since` is the first failure), or `{"state": "stopped", "message", "since"}`. |
| `GET /jobs?limit=` | `{"runs": [{"job", "started_at", "finished_at", "status", "message", "detail"?}]}`, newest first; `detail` (a sync run only; absent on other jobs and on runs from before it existed) lists each Item as in `item_results` below; `status` is `ok`, `failed`, or `retrying`. |
| `GET /logs?limit=&level=&since=&until=` | `{"entries": [{"time", "level", "message"}]}`, oldest first: the newest `limit` (default 100, at most 5000) at `level` (`ERROR`, `WARNING`, `INFO` (default), `DEBUG`) and worse, from `since` on and up to `until`. Empty on a server that keeps no log. |
| `GET /logs/stream?limit=&level=` | The log as it is written, as Server-Sent Events (see *Server log* below). |
| `GET /schedule` | `{"entries": [{"key", "value", "default", "next"}]}`: every `[schedule]` key, its value as text, whether that is the default, and the next run (`null` when off). |
| `GET /items` | Every Item, removed ones too. |
| `GET /accounts?include_retired=` | Accounts by id. |
| `GET /categories?include_archived=` | Budget categories by name. |
| `GET /transaction-categories?include_archived=&counts=` | Transaction categories by name; each names its `budget_category_id`. With `counts=true` each also has `transactions`: how many `/transactions?txn_category_id=` lists without a limit. |
| `GET /budgets?kind=&date=` | `[{"category", "budget", "spent", "remaining", "fraction"}]` for the budgets of one kind. |
| `GET /budgets/plan?date=` | The month holding the day: `income`, `expected_income`, `upcoming`, `allocated`, `unallocated`, `spent`, `spending_cap`, `contributed`, `contribution_target`, `interest` (`received`, `expected`), `sources` (each a `kind`, `paychecks` or `other`, with `received` and `expected`), `left`, `budgets` (as `GET /budgets`, each with a `standing`: `ok`, `near`, `over`, `short`, `met`), and `unbudgeted`. |
| `GET /paydays`, `PUT /paydays` | `{"every": "week"\|"two_weeks"\|"month", "day": "YYYY-MM-DD", "early_days": 0-5}` (`early_days` is 2 when left out; 0 turns early deposits off); both answer with it, `next` (the next three paydays), and `windows` (`{"payday", "from", "until"}` for each: the days its paycheck may arrive). |
| `GET /budgets/history?category=` | Every version of the category's budget, oldest first. |
| `GET /period?kind=&date=` | `{"kind", "start", "end"}`: the period holding the day, so a client can name it and step to the next (`end`) or previous (`start` − 1 day) without knowing `week_start`. |
| `GET /transactions` | Rows `{"transaction", "account_name", "category", "source", "budget_category", "is_detail", "linked_to", "linked", "covers", "covered", "covered_more"}`, newest first. `linked` is the charge that paid for a detail (`{"transaction_id", "name", "merchant_name", "amount", "date", "account_name"}`, else null); `covered` lists a charge's live details, up to 20, in the same shape plus `category` and `budget_category`, and `covered_more` counts the rest. Filters: `text` (merchant, description, or the name of a category the row shows, ignoring case; a charge with live details shows theirs), `category_id` (a budget category), `txn_category_id` (a transaction category), `linked` (`true`: with a link, `false`: without), `account_id`, `since` and `until` (inclusive days), `review_only`, `only_ids` (comma-separated), `limit` (default 500). `covers` > 0 means live details pay for the charge: it is superseded, and `review_only` leaves it out. |
| `GET /transactions/{id}/linked` | The transaction, its charge, and that charge's other details. |
| `GET /transactions/{id}/refund-candidates?limit=` | Purchases a refund could be for, likeliest first, each with its `likeness`. |
| `GET /transactions/{id}/link-candidates?limit=` | Charges within 10 days that a detail could be linked to: same amount first, then nearest. |
| `GET /transactions/{id}/rule-options?category_id=` | `[{"label", "rule"}]`, "No rule" first: the rules worth offering after a correction. |
| `GET /analytics?kind=&date=` | `{"period", "by_category", "trend", "merchants", "insights"}` for the Analytics view. `insights` is `domain::insights::Insights` plus what its methods derive (`api::analytics::insights_json`): `pace[].gap`, `projection.total`, `trends[].delta`, `recurring[].annual` and `.increase`, `anomalies[].merchant` and `.flagged`, `merchants[].average` and `.change`, `year_over_year.change` and `.ytd_change`. |
| `GET /balances` | `{"rows", "net_worth", "series"}`: each live account with its newest balance, what it adds to net worth (`worth`), and whether it is a liability; net worth now and per day (`{assets, liabilities, net}`). |
| `GET /reports?kind=&date=` | The data of a report. Without `date`, the report that is due (the period that just ended). |
| `GET /rules?include_disabled=` | Rules in the order they are tried. |
| `GET /alerts?since=` | The alerts sent so far, from the sent log. |
| `GET /db/path` | `{"path"}` of the database. |
| `GET /config` | `{"text"}`: the server's configuration as `config show` prints it, secrets redacted, rendered when the server started. |

*Writes* (JSON bodies; each answers with the record it made or changed unless noted)

| Endpoint | Body |
|---|---|
| `PUT /budgets` | `{"category", "kind", "cap", "effective"?, "thresholds"?}`. `effective` is `"next"` (the default: the next period), `"now"`, or a day. |
| `POST /budgets/end` | `{"category", "effective"?}` |
| `POST /categories` | `{"name", "counts_toward_spend"?, "with_transaction_category"?}` |
| `POST /categories/init` | `{"with_transaction_categories"?}`; answers with the categories it created, none when run again. |
| `POST /categories/rename` | `{"old", "new"}` |
| `POST /categories/archive` | `{"name", "force"?}`; `force` ends its budget first. |
| `POST /categories/contribution` | `{"name", "contribution"}`: whether the budget is a target. 422 for a category that doesn't count toward spending. |
| `POST /categories/restore` | `{"name"}`; undoes the archive. A budget the archive ended stays ended. |
| `POST /transaction-categories` | `{"name", "budget_category", "hint"?}` |
| `POST /transaction-categories/rename`, `/assign`, `/describe`, `/archive`, `/restore` | `{"old", "new"}`, `{"name", "budget_category"}`, `{"name", "hint"?}`, `{"name"}`, `{"name"}`. `/restore` is refused while its budget category is archived. `/assign` answers `{"category", "alerts"}`: moving a category moves its spending, so the server sends the alerts that came due (`alerts` as `/alerts/check` answers; `null` on a server without mail). |
| `POST /rules` | `{"field", "match_kind", "pattern", "category", "priority"?, "min_spend"?, "max_spend"?}` |
| `POST /rules/{id}/enable`, `/disable` | none |
| `PUT /rules/{id}` | `{"field", "match_kind", "pattern", "category_id" or "category", "priority"?, "min_spend"?, "max_spend"?, "enabled"?}`: replaces every setting (`update_rule`, validated like a new rule); a missing `priority` is 100, a missing bound none, a missing `enabled` as it was. The id and `created_from` stay. An archived category is refused (422). Sends `rules_changed`. |
| `DELETE /rules/{id}` | none; `{"deleted": id}`. The classifications the rule made stay, with `rule_id` cleared (`Tx::delete_rule`; the column is a foreign key). |
| `POST /rules/preview` | `{"rule"?, "id"?}`: a draft (`rule`, shaped as for `PUT`), a stored rule (`id`), or a stored rule as edited (both). Answers `preview_rule`: `{"matches", "change", "manual", "already", "earlier", "recent"}`, the counts of current transactions the rule's condition matches by what the rule would do (`PreviewOutcome`: `change`; `manual`, a manual or inherited choice; `already` in its category; `earlier`, an enabled rule tried before it matches too), and the newest 20 as `{"transaction", "account_name", "transaction_category_id", "source", "outcome"}`. A disabled rule is judged as if on; a draft is placed after the rules of its priority. Changes nothing. |
| `POST /rules/{id}/apply` | none; `apply_rule` runs the stored, enabled rule over the transactions whose outcome is `change` (through `classify_transactions` with `redo` of rule and jev, and no classifier, so the first matching rule decides as in a sync). Answers `{"changed": [{"transaction_id", "name", "date", "amount", "from"}], "alerts"}`, newest first, `from` the transaction category before. A disabled rule is refused (422). Sends `categorized` when something moved. |
| `PUT /schedule` | `{"key", "value"}`, `value` text as `goldman schedule set` takes it, or `null` for the default. Checked as at start (422 `invalid` for a bad key or value), saved in the server's `config.toml` by `config::edit::set_key` (line by line, so comments stay), and handed to the scheduler, which uses it at its next tick. Answers as `GET /schedule`, and sends `schedule_changed`. |
| `PUT /transactions/{id}/category` | `{"category_id" or "category" (an active one, by name), "rule"?, "suggested_rule"?, "classify"?}`; `rule` is `{"field", "match_kind", "pattern"}`, as an entry of `rule-options` has it, and `suggested_rule: true` adds the rule the correction suggests (exact merchant, else exact name) instead. A new rule runs over `classify` (transaction ids), or over the review queue when that is left out; a suggested rule runs over nothing. Answers `{"category", "rule", "also_classified", "alerts"}`: the server sends the alerts the change caused. |
| `PUT /transactions/category` | `{"ids", "category_id" or "category"}`: the same manual choice for many (`correct_many`), at most 500 (`BULK_LIMIT`), in one database transaction: an empty list, too many, an archived category (422), or any unknown id (404, all named) changes none. A transaction already manually in that category is skipped. Answers `{"category", "changed", "skipped", "alerts"}`; each of `changed` is `{"transaction_id", "classification_id", "previous"}`, `previous` being the classification it replaced (or `null`). Sends `categorized`. |
| `POST /transactions/category/undo` | `{"changes"}`, the `changed` list as the bulk change answered it (only `transaction_id`, `classification_id`, and `previous.id` are read). `undo_corrections` makes each `previous` current again (`Tx::restore_classification`: no row is deleted; with no previous, the transaction has no current classification, as before), unless the transaction's current classification is no longer the one the change made. Answers `{"restored", "skipped", "alerts"}`. |
| `PUT /transactions/{id}/link` | `{"settlement_id"}`: a manual link, whatever the amounts. Both transactions must exist (404). |
| `POST /rules/init` | none; a rule for each Plaid category that maps to an existing default transaction category: `{"created": [Rule], "missing": [name]}`. |
| `PUT /transactions/{id}/refund` | `{"purchase_id"}`: links a refund to its purchase by hand. Both must be posted (422). |
| `DELETE /transactions/{id}/refund` | Undoes a refund's link, or every refund link of a purchase: `{"removed"}`. |
| `DELETE /transactions/{id}/link` | Undoes the links of a detail, or of every detail of a charge: `{"removed"}`. An automatic link that is undone is remembered. |
| `POST /reconcile` | `{"since"?, "dry_run"?}`; answers what it linked and what it could not. |
| `POST /import/amazon?since=&all=&dry_run=` | The export zip as the raw request body (up to 256 MiB). Answers `{"rows_read", "skipped": {reason: count}, "since", "applied", "reconciled", "waiting"}`; classifies with the decision model when the server has it. |
| `POST /db/migrate` | none; creates every environment's database if needed and migrates it: `{"databases": [{"environment", "path", "before", "after"}]}`. |
| `POST /db/backup` | `{"keep"?, "to"?}` (default 14; `to` is a folder on the server, default `backups/` beside each database); copies each database that exists: `{"backups": [{"path", "copy", "deleted"}]}`. |
| `POST /db/query` | `{"sql"}`: one statement that changes nothing, run on the active database opened read-only (`query_only`, no `ATTACH`, stopped after 30 seconds): `{"columns", "rows", "truncated"}`, at most 10,000 rows. Values are JSON numbers, strings, and nulls; a blob is `"X'hex'"` text. A statement that would change something, more than one statement, or a mistake is 422 with SQLite's words. `db shell` from a client uses it. |
| `GET /db/download` | The active database as `application/octet-stream`: a consistent copy made with SQLite's online backup. `db backup --download FILE` uses it. |

<a id="events"></a>
*Events.* `GET /events` is a Server-Sent Events stream. It starts with `hello`, then sends one event per change, with the type as the SSE event name and `{"type": "..."}` as the data: `budget_changed`, `categories_changed`, `rules_changed`, `categorized`, `link_changed`, `job_finished`, `schedule_changed`, `clients_changed` (another client opened or closed its event stream). A client counts as connected while its stream is open (`Clients` in `server/clients.rs`, in memory, at most 100); its program, version, and platform come from its `User-Agent`, `goldman/VERSION (app; linux x86_64)` (clients from before 0.36 send only the version, and are the app if they ever opened a stream). `?connected_for=SECONDS` says how long the client has been connected over earlier streams, so that `connected_since` survives a restart of the server; `ui::session::Session` keeps it, through breaks of up to 5 minutes. The events carry no data; a client refetches what it shows. A client that falls more than 64 events behind skips ahead, and a stream sends a keep-alive comment while idle. `job_finished` is sent when a scheduled job, a requested sync, or a webhook-driven sync finishes.

*Scheduler.* `server::schedule` replaces the systemd timers. `[schedule]` in `config.toml` takes `sync-every-hours` (default 4, at hours 0, N, 2N, ...), `sync-minute` (15), and local times `"HH:MM"` or `"off"` for `refresh` (06:45), `report-daily` (07:00), `report-weekly` (`"DAY HH:MM"`, default `"mon 07:05"`; a bare `"HH:MM"` means Monday), `report-monthly` (the 1st, 07:10), `report-quarterly` (1 Jan/Apr/Jul/Oct, 07:15), `report-annual` (1 Jan, 07:20), and `backup` (03:30). Unknown keys and bad values are errors, all reported together. The server looks at the clock every 5 seconds and runs what is due, one job at a time, on a blocking thread. A run missed while the server was down is not made up. A job that fails in a way that may pass (a locked password store, an unreadable token store, a transient Plaid error) is retried after 1 minute, doubling to 30 minutes, until its next regular time replaces it. Each run is logged when it starts and ends, and recorded in `History`, which keeps the newest 500 and, in `goldman server`, saves them to `jobs.json` in the data directory after each run. `PUT /schedule` changes the schedule while the server runs: `ScheduleControl` holds the pending `Schedule`, and the scheduler thread takes it at its next tick (`Scheduler::replace` keeps the state of jobs whose times didn't change). Each tick also calls `JobRunner::poll`, which `Services` uses to send status emails again (see [Webhook loop](#webhook-loop)).

*Server log.* `logging::Capture` copies every event the stderr subscriber lets through (`--log-level`; `INFO` by default for `goldman server`), redacted, into the `LogBook` that `logging::keep_in` installs. `goldman server` keeps it in `logs/server.jsonl` in the data directory (`FileLog`: one JSON object per line, mode 0600, rotated to `server.1.jsonl` at 4 MiB). `GET /logs` reads it. `GET /logs/stream` follows it: a `start` event with the newest `limit` entries, then `lines` events with new ones, each `{"entries": [...], "missed": 0}`. `LogBook::follow` starts a follower between two entries, so none is lost or repeated. New entries are collected every 100 ms and sent as one event, so a busy log costs ten events a second at most; a follower more than 2048 entries behind skips some, and `missed` counts them. After 5 s without entries an empty `lines` goes out, which is how a client that left is noticed. What a client asks for must be in the log too, or following it shows nothing: `sync_now` logs its start, each Item, and its end, as a scheduled sync does. Sending must not write log lines, or a followed log would feed itself. This stream doesn't count its client as connected.

*Secrets at job time.* `server::services` holds the work behind the jobs and the API (`Services`), and `Backend` is everything that needs a secret or the network: the Plaid client, the token store, the classifier, the mailer. `SystemBackend` resolves secrets each time it is asked, so the server starts with the password store locked and the jobs retry until it opens. Tests use a fake `Backend` (`tests/unit/server/services.rs`). The jobs are `sync` (sync, classify, check alerts), `refresh` (ask Plaid, wait 2 minutes, sync), the five reports (sent once per period), and `backup` (into `backups/` beside the database, keeping 14).

*Webhook loop.* `server::listener` pulls Plaid webhooks from Pub/Sub on a thread of its own and syncs each Item after a quiet spell; see [Webhook loop](#webhook-loop).

*Operations that need secrets.* `POST /sync` (`{"item_id"?, "refresh": bool}`) answers `{"environment", "items": [line], "item_results": [{"item_id", "institution", "added", "modified", "removed", "outcome": "ok"|"needs_login"|"failed", "error"?}], "refresh_errors", "classified", "alerts", "error", "ok"}`; no `items` means nothing is linked, and an unknown `item_id` is 404. `POST /email/test` answers `{"to": [address]}`. `POST /reports/send` (`{"kind", "period_of", "force"}`) answers `{"outcome": "sent"|"already_sent"|"in_progress", "period"}`. `POST /alerts/check` (`{"dry_run": bool}`) answers `{"dry_run", "subjects", "not_sent", "not_configured", "error"}`: what was sent (or would be), and why the rest was not. The CLI prints all of these as the Python build printed them. A locked store or token store is 503 `unavailable`, an unconfigured mailer 422 `not_configured`, a Plaid failure 502 `plaid`, and a mail failure 502 `email`; without secrets at all (a test server) they are 503.

*More operations.* `POST /alerts/test` (a sample alert, tagged `[test]`, not logged; `{"to"}`). `POST /classify` (`{"since": date, "source": "rule"|"jev"}`) runs the rules and the decision model again over automatic classifications, then sends the alerts that came due: `{"summary", "alerts"}`; manual and inherited choices stay. `POST /link/token` (`{"item_id"}` for update mode) returns `{"link_token"}`. `POST /link/exchange` (`{"public_token", "metadata", "replaces": [item ids]}`) stores the Item, fills in the institution and accounts from Plaid, and removes the Items it replaces; a lookup that fails is a `warnings` entry and the link stays. If the token store cannot be written, the answer is 503 naming the Item (never the access token); remove that Item at Plaid and link again. `POST /items/webhook` (`{"item_ids": [...]}`, all Items when left out) points webhooks at `plaid.webhook_url`: `{"url", "environment", "items": [{"name", "error"}]}`. `POST /items/{id}/fire-webhook` (`{"code"}`, sandbox only). `GET /recurring?inflows=&all=` asks Plaid on every call and stores nothing; an Item Plaid cannot answer for is an `errors` line, not a failure. `GET /doctor` returns `{"ok", "checks": [{"name", "status", "detail"}]}`; the checks are pure functions in `doctor.rs` over facts the server gathers through the `Backend`.

*Linked Items* (the token store, never the access tokens). `GET /link/items` answers `{"environment", "location", "items": [{"item_id", "environment", "institution_id", "institution_name", "accounts": [{"account_id", "name", "official_name", "mask", "subtype", "kind"}], "linked"}]}`, `linked` being the day in the server's time zone. `POST /link/duplicates` (`{"metadata"}` as Link reports it) answers `{"duplicates": [item]}`: Items at the same institution that share an account mask, or where either side has no masks. `POST /link/update-done` (`{"item_id"}`) refreshes an Item's accounts after Link's update mode: `{"item_id", "warnings"}`. `GET /link/status` asks Plaid about each Item: `{"items": [{"item_id", "status"}]}`, `status` being `ok` or an error code (the Link page groups the codes into Connected, Needs your login, Bank unavailable, and broken). `DELETE /link/items/{id}` removes the Item at Plaid (one Plaid no longer knows is fine) and from the token store. `POST /link/items/{id}/reset-login` is sandbox only. `POST /link/import?dry_run=` takes a token document (goldman's or the Plaid Quickstart's `tokens.json`) as the raw body and imports the Items the store doesn't hold: `{"location", "skipped", "new": [item], "lookup_skipped", "warnings"}`. It then looks up the details of the new Items of the server's environment; a lookup that fails is a warning, and a locked Plaid secret is `lookup_skipped`.

*Testing the services.* `Services` is generic over the database, and every outside effect (token store, secrets, mail, Pub/Sub, Plaid, the database backup, sleeping) is a `Backend` method, so `tests/unit/server/services.rs` runs on `MemoryDb` and a fake backend with no disk or network.


### Webhook loop

`goldman server` runs the webhook loop on a thread of its own (`goldman-webhooks`): `Listener::run` in [`server/listener.rs`](../crates/goldman/src/server/listener.rs) calls `step()` until its `StopFlag` is set. Messages come from a `MessageSource`; the server's is `LazyPubSub` ([`server/services.rs`](../crates/goldman/src/server/services.rs)) over `services::pubsub::PubSubClient`, which connects on first use, so a locked password store is a transient error the loop retries instead of a server that won't start. Each step:

1. **Pull** up to `PULL_MAX_MESSAGES` (50), waiting at most `PULL_TIMEOUT` (10 s), less when an Item is due or a deadline needs extending sooner (never under 0.5 s). A transient `SourceError` backs off (5 s, doubling to 60 s); a permanent one ends the loop with an error in the log, while the API and the scheduled jobs go on. Every pull's outcome goes to `runtime::Health` (`pulled`, `pull_failed`), and the loop's end to `Health::set`; clients see it through `X-Goldman-Warning`, `GET /status`, and the doctor's `webhook loop` check.
2. **Receive** each message: `domain::webhooks::parse_webhook` (the attributes first, the JSON body as a fallback), drop other environments (a message that names none is used), then `action_for`. `Action::SyncItem` (every `TRANSACTIONS` webhook) adds the ack id to the Item's held group (`first_seen`, `last_seen`, `deadline`). `Action::SetItemStatus` (the `ITEM` codes `ERROR` with `ITEM_LOGIN_REQUIRED`, `PENDING_DISCONNECT`, `PENDING_EXPIRATION`, and `LOGIN_REPAIRED`) calls `ListenHandler::set_item_status` at once and acks if it returns true. Everything else (`Action::Ignore`, a message that isn't a Plaid webhook, one that names no Item) is logged and acked at once.
3. **Extend** groups whose deadline is within 20 s, by 60 s (the subscription's ack deadline).
4. **Sync** each due group: `now ≥ min(last_seen + debounce, first_seen + max_wait)` (`[pubsub] debounce_seconds` and `max_wait_seconds`), and not before its retry time. Before each sync, held groups are leased for 300 s, so a slow sync doesn't let any message redeliver. Then `ListenHandler::sync(item_id)`:

   | `SyncAttempt` | Ack | Then |
   |---|---|---|
   | `Synced(result)` | yes, after the handler returns (the sync has committed) | the step's results go to `after_sync` together: reconcile and classify, check alerts, then the `job_finished` event |
   | `Skipped` (not linked here, needs a new login) | yes | nothing; a retry wouldn't help |
   | `Failed` | no | the group stays held, retried after 60 s × 2^(failures−1), at most 30 min |

5. **Idle sync**: with nothing held and no message for 6 hours (`IDLE_SYNC_AFTER`), sync every Item `linked_items()` returns.

Stopping the server sets the flag before the API stops. The current sync finishes and acks, no other starts, and `run` then releases every held message with `extend(ids, 0)` so the next server gets it at once. Pull backoffs sleep through `sleep_unless_stopped`, so a stop doesn't wait one out.

Why failures hold instead of letting messages redeliver: the usual failures (a locked password store, a Plaid outage) last longer than the 5 deliveries Pub/Sub allows before dead-lettering, which would be about 5 minutes. Held, the webhooks wait as long as needed and the dead-letter queue only collects messages from a server that crashed repeatedly. A webhook carries no data, so even a lost one costs only latency: the next sync of the Item fetches everything since its cursor.

Ack rules, in short: never before the Item's sync commit; always for messages that need no sync; never on shutdown. An ack that fails is logged and the group dropped; Pub/Sub redelivers, and the next sync is a harmless no-op.

`Services` is the `ListenHandler`. `sync` reads the token store on every call (`Backend::linked`), so new Items need no restart; a store it can't read is `Failed`, which keeps the messages. A Plaid error that needs a new login records the status (below) and is `Skipped`. Item status (`record_status`) does nothing for a `removed` Item or an unchanged status and error code. Otherwise, for `login_required` and `pending_disconnect`, it emails first (`services::email::render_item_status`, key `("item_status", today, none, none, "<item_id>:<status>")` through `send_once`) and only then stores the status, adding the Item to the database if it isn't there yet; `ok` is stored without an email. A failed send is queued in `Services` (`MailRetry`, in memory) and the status stored anyway; `retry_mail`, called from `JobRunner::poll` on each scheduler tick, sends it again with `force_send` after 1, 2, 4, 8, 16, and 32 minutes, and after `MAIL_ATTEMPTS` (7) tries in all drops it with an error. Email that isn't configured logs a warning and stores the status anyway. A status webhook for an Item that isn't linked in this environment is acked and ignored.

Tests: the loop in `tests/unit/server/listener.rs` with a fake source and handler (bursts, debounce, max wait, backoff, extensions, leases, failures, status webhooks, idle sync, stopping), parsing and actions in `tests/unit/domain/webhooks.rs`, the handler in `tests/unit/server/services.rs`, the Pub/Sub client in `tests/unit/services/pubsub.rs`, a webhook at a running server through to the `job_finished` event in `tests/integration/webhook.rs`, and one opt-in pull from the real subscription in `tests/sandbox.rs` (`pubsub_reaches_the_subscription`; needs `GCP_HOME_KEY`, acks nothing).


### Client

Every command but `server` is a client of the API, even on the server's own machine. The CLI reads `[client] url` and `fingerprint` from `config.toml` and the device token from `client-token` beside it (mode 0600); `goldman connect` writes all three. Without them a command fails with "This machine is not connected to a goldman server. Run goldman connect." The one exception is `config show`, which prints the local file as the Python build did until `[client] url` is set, and then the server's configuration (`GET /config`) followed by the client's.

- `client::Client` sends JSON (`get`, `post`, `put`, `delete`, `upload`) with the token, and opens the event stream (`events`, an iterator of `ServerEvent`). An error answer becomes `Error::Api { status, code, message }`, and the CLI prints the message as it prints its own errors.
- Every answer is checked: a server whose `X-Goldman-Api-Version` differs is refused, naming the side to upgrade; a different app version, and any `X-Goldman-Warning`, is a note on stderr after the command (`take_notice`; each note once).
- `client::PinnedTransport` is blocking reqwest over rustls, TLS 1.3 only, with a certificate verifier that accepts exactly the pinned SHA-256 fingerprint (names and issuers are not checked) and still checks the handshake signature. `client::probe(url)` reads the fingerprint without trusting it, for `connect` to show.
- `connect [URL]` takes `https://HOST:PORT`, `HOST:PORT`, or `HOST` (port 24443). Without a URL it browses mDNS for 3 seconds and offers what it finds, by address. It shows the fingerprint, asks for confirmation and a token (on a terminal through `Host::read_secret`, which `OsHost` implements with crossterm raw mode: `*` per character, Tab to show or hide; from a pipe as a line), checks the token with `GET /about`, then saves. `[client]` is edited line by line (`config::client::set_server`), so comments and other tables stay; a `[client]` written with dotted keys or as an inline table is left for the user to change.

- `doctor` prints the server's checks (`GET /doctor`), then the client's: `connection` (the URL answers, with the server's versions), `device token` (accepted, and as which device), and `versions` (a warning when the app versions differ). Without a connection only the client's checks run. It exits 1 when any check fails.
- `db shell` opens `sqlite3` on the database when the configured database file is on this machine (the server's own machine), after migrating both environments' databases, as the Python build did. Elsewhere it is a read-only SQL prompt over `POST /db/query`: statements end with `;`, and `.tables`, `.schema [TABLE]`, `.help`, and `.quit` are understood. From a pipe, a refused statement makes the exit status 1.
- `review` walks the queue on a terminal, as the Python build did, and lists it otherwise or with `--list`. Each pick is a `PUT /transactions/{id}/category` with the rule chosen, run over the rest of the queue; a rule the server refuses (422) is reported and the pick is sent again without it. The alerts the picks sent are printed after the summary.
- `link` serves the Link page (`cli/link.rs`) on `127.0.0.1:[link] port`. The page holds no secret: it passes each call on to the server as this device (`/link/token`, `/link/exchange`, `/link/duplicates`, `/link/update-done`, `/link/status`, `DELETE /link/items/{id}`). It answers only requests whose `Host` is `127.0.0.1:PORT` or `localhost:PORT`, and only to the session key printed in the URL (or the cookie the first visit sets); API calls must send the key in `X-Goldman-Key`. The template is `crates/goldman/templates/link/link.html`; it loads Plaid's script from Plaid's CDN. OAuth redirects are not supported. `link list`, `import`, `remove`, and `reset-login` call the `/link/...` endpoints.

**Testing the CLI.** `cli::run_with` takes a `System` (the `Fs`, a `Remote`, a `Host`, the fallback time zone) and a `Console` (stdin, stdout, stderr). `tests/unit/cli/` runs it with `MemFs`, `FakeHost` (which records the shells, pages, and browsers asked for, and keeps the Link page's router so tests can call it), and `RouterRemote`, whose transport hands each request to the real router over `MemoryDb`, so a command's arguments, output, exit code, and API calls are tested without a socket. `tests/integration/client.rs` covers the real transport: the probe, a right and a wrong pin, the event stream, and mDNS (skipped when the machine has no network interface but loopback).


### Desktop app

`goldman ui` (and bare `goldman` with a display: `DISPLAY` or `WAYLAND_DISPLAY`, always on Windows) calls `Host::open_ui`, which runs `ui::run`: one Tauri v2 window (WebKitGTK on Linux, WebView2 on Windows) over the frontend in `crates/goldman/ui/`, embedded at build time by `tauri::generate_context!`. The `ui` Cargo feature pulls in `tauri` and `tauri-build`; without it (`--no-default-features`, the headless release) the `ui` module isn't built and `goldman ui` says so.

**The main window never touches the network.** Two policies apply to `index.html`, and a load must pass both: the Content Security Policy in `tauri.conf.json`, which is loosened for the Link window (below), and a `<meta>` policy in `index.html` that allows only the app's own files and Tauri's IPC (`connect-src ipc: http://ipc.localhost`), no inline script or style, and no frames. Tauri's `freezePrototype` is off, because Plaid's script assigns to built-in prototypes; `index.html` loads `js/freeze.js` (`Object.freeze(Object.prototype)`) first instead. A refused load is logged (`securitypolicyviolation`, in `js/tauri.js`). The main window may open no other window (`on_new_window` denies). The page calls Tauri commands; each is a method of `ui::bridge::Bridge`, run on a blocking thread so a slow server doesn't freeze the window:

| Command | Bridge method | Does |
|---|---|---|
| `state` | `state` | The saved server (when there is a token too), the theme, the versions, the config file. |
| `browse`, `probe`, `connect` | same | Connect: mDNS, the certificate's fingerprint, then the token checked with `GET /about` and saved (`config::client::save_connection`, shared with `goldman connect`). |
| `details` | `details` | System: this app's machine, process, and files. |
| `follow_log` | (in `app.rs`) | System's Logs card: sends the page `source`'s log (`server`, or `client`: this app's own, the newest 2000 lines in memory, `RecentLog`) as `log-lines` events, from a thread that ends when the page follows another log or leaves. `id` numbers the follower, and the page drops events with an older one. `kind` is `start`, `lines`, `lost` (tried again after 1 s, up to 30 s), or `failed`; a 404 is a server from before 0.37, whose log the page then loads with `GET /logs`. |
| `call` | `call(method, path, body)` | One API call with the pinned client and the token, if `(method, path)` is in `bridge::ALLOWED` (`{}` matches one id segment; the query is free). Answers `{data, notice}`, `notice` being what `Client::take_notice` says (a version difference, `X-Goldman-Warning`). The token never reaches the page. |
| `set_theme` | `set_theme` | `[client] theme`, edited line by line (`config::client::save_theme`). |
| `keybindings`, `bind`, `reset_keys` | same | The keymap, and changes saved to `keybindings.toml`. |
| `connection`, `ready`, `quit`, `log` | (in `app.rs`) | The event stream's state; show the window once the page has its theme (it starts hidden, shown after 4 s anyway); quit; JavaScript errors into the log. |
| `open_link` | `LinkFlow::open` | `{itemId?}`: a link token (`POST /link/token`; with an Item, update mode), then the Link window. One at a time. |

**Commands per window.** `build.rs` lists every command (`AppManifest::commands`), so none is allowed by default; Tauri generates `allow-<command>` permissions (into `permissions/autogenerated/`, ignored by git) and each window's capability grants its own. A command added to `app.rs` must be added to `build.rs` and to a capability, or the page's `invoke` is refused.

**The Link window** (`link.html`, `js/link.js`, `ui::link::LinkFlow`) runs Plaid's script, which must come from Plaid's CDN (`https://cdn.plaid.com/link/v2/stable/link-initialize.js`), so it is a window apart from the one that holds the app. Its capability (`capabilities/link.json`) allows only `link_start`, `link_succeeded`, `link_choose`, `link_exited`, and `log`; it can't `call` the API. The global CSP allows that script, Plaid's frame (`frame-src https://cdn.plaid.com`), its API origins, and inline styles, which Plaid's script needs. Plaid opens an OAuth bank's login with `window.open`; `on_new_window` makes that an `oauth-N` window with no capability. The flow, all in Rust so the link token, the public token, and the Link metadata never pass through the main window:

1. `link_start` gives the page the token and the theme; the page loads Plaid's script and opens Link.
2. Plaid's `onSuccess` calls `link_succeeded(publicToken, metadata)`. In update mode that is `POST /link/update-done`. Otherwise `POST /link/duplicates`: with none, `POST /link/exchange`; with some, the page asks (`Step::Ask`), and `link_choose` replaces them (`exchange` with `replaces`), fixes the old Item instead (a new update-mode token, `Step::Reopen`), or cancels.
3. `onExit` calls `link_exited(error?)`. Closing the window cancels too.

Each ends with `link-finished {kind, message, warnings}` to the main window, which toasts it and reloads Institutions and the status. `bridge::ALLOWED` holds only `GET /link/items`, `GET /link/status`, and `DELETE /link/items/{}` of the `/link` endpoints, so the main window can list and remove Items but not link them. `tests/unit/ui/link.rs` drives `LinkFlow` against the real router and a fake Plaid.

Errors reach the page as `UiError {kind, message, status, code}`: `not_connected`, `api` (the server's status and code), `unreachable`, `refused` (a call not in `ALLOWED`), `invalid`, `config`.

**Live updates.** `app::follow` runs a thread (`goldman-events`) that opens `GET /events` and emits `server-event {name}` for each event and `connection {state}` (`live` on `hello`, `lost` when the stream fails, retried after 1 s doubling to 30 s, `none` without a connection). A new connection bumps a generation counter, and the old follower stops at its next event. The page reloads the view on screen (once per burst of events, after 250 ms) and the sidebar's counts (`GET /status`).

**Keybindings** (`ui::keys`). `COMMANDS` lists every command the UI offers (id, title, scope, default keys); the palette and the settings screen list them in that order. `ui/js/main.js` maps the global ids to what they do; a view's commands are in the view's `commands`, and its `can(id)` says whether one applies now (to the selected row, say). A command whose scope is a view only works there, and only commands whose scopes overlap can conflict: the same keys, or one the first stroke of the other's chord. `parse_keys` writes keys one way (modifiers `Ctrl+Alt+Shift+Meta` in that order, letters in capitals, Shift implied by other characters, named keys such as `ArrowUp`), and `ui/js/keys.js` (`strokeOf`) writes key presses the same way, so the two compare as text. `Keymap::parse` reads `keybindings.toml` (quoted dotted names or tables), keeps what it can use, and reports the rest as warnings.

**The frontend** is plain HTML, CSS, and ES modules, no build step. `index.html` is the shell (sidebar, top bar, palette dialog, toaster); `js/main.js` holds the app state, the router, the commands, and the banners; each view in `js/views/` has `mount(root, app, options)`, and optionally `refresh()` (called on Refresh, and after a burst of server events unless the view has `onServerEvent(name)`), `focus()`, `unmount()`, `commands` (id → `(view) => …`), and `can(id)`. Views keep their state between visits (the Transactions filters, the Analytics tab); the period is one for Budgets and Analytics, in `js/period.js` (`shown`, `periodHead`, `bindPeriodHead`, `stepPeriod`); `app.go("transactions", {filters})` opens Transactions with filters. Shared pieces: `js/overview.js` (`overview`: the Budgets view's Overview card; `sums` is its arithmetic, in cents), `js/table.js` (`Table`: sorting by column, one selected row moved by the arrow keys, Enter for the row's main action; with `reorderable` and a `storageKey` its columns can be moved and hidden, saved through `js/prefs.js`, and with `stickyHeader` its headings stay in view, provided no element between the table and `#view` scrolls; with `multiSelect` a checkbox leads each row and rows are *checked* apart from the one *selected* row, which stays the keyboard cursor and keeps `aria-selected` (Space, Ctrl/Shift+click, Shift with the moving keys, Ctrl+A, Escape; `checked` holds keys, `checkRange` runs from `anchorKey`, `setRows` drops the keys of rows gone, `check(rows)` hears every change and a live region says "N selected"); Transactions uses all of these, Categories only `stickyHeader`, under a `.sticky-bar` that sets `--table-top`), `js/tooltip.js` (every tooltip shows at once, on hover or keyboard focus: views write a plain `title`, and `titleTooltips`, called once at start, shows it instead of the browser's delayed one; use `setTip` to change the text of an element already on the page; `tooltips` gives formatted ones), `js/spinner.js` (`spinner`, `waiting`, `pageLoader`: LDRS's Dot Spinner, the one loading animation, from icon size in buttons and toasts to the page loader `app.go` shows; it animates only transforms and opacity, so it keeps moving while the page is built), `js/transition.js` (`crossfade`: the 120 ms fade between pages, a view transition in which only `#main` takes part; `app.go` holds it until the page is mounted or 120 ms have passed, then fades to the page or the loader), `js/scrolling.js` (marks what casts the shadow at the top of the page; the card titles stick by CSS, so a `.card` clips with `overflow: clip`, never `hidden`, which would make it the scroller), `js/slide.js` (`slide`: the sidebar's slide lays the page out once, in its new place, and moves it there with a transform; never animate a width or margin that the page depends on, which is a layout at every frame), `js/row-window.js` (`RowWindow`, used by `Table` for more than 60 rows: only the rows on screen and 8 on either side are in the page, between two bodies of empty room, because every element on the page costs time at each layout and restyle, even when a dialog opens over it; so look rows up in `table.order`, never in the DOM, and expect a row's element to come and go; rows with the longest texts stay in the table without height so that the columns keep their widths), `js/results.js` (`resultTable`: compact read-only tables; `parseSyncSummary` turns a sync's one-line message into the rows of `syncResultTable` for job runs recorded before the server kept the numbers), `js/picker.js` (`choose`: a filterable list in the `#picker` command dialog, resolving with the value picked or null), `js/schedule.js` (the schedule's wording and the dialog that changes it), `js/about.js` (`showAbout`: the About dialog, in the palette's frame; its facts are the bridge state's, the commit among them being `GOLDMAN_BUILD`, which `build.rs` takes from git, or `unknown`; its link calls `open_repository`, which takes no address and opens the package's `repository` through `system::browser`), `js/form.js` (`form`: a Basecoat dialog whose `save` runs with the dialog open, so a refusal from the server is shown in it; with no fields it is a confirm, focused on its submit button), `js/rules.js` (`ruleDialog`: the add-or-edit rule dialog, which previews the draft through `POST /rules/preview` as the user types and shows the server's refusal there; `offerApply` and `applyRule` run a saved rule over existing transactions; the Rules view and Transactions' **Make a rule from this** share them; `bridge::ALLOWED` holds every rules endpoint but `POST /rules/init`), and `js/chart.js` (`chart`: Chart.js through Basecoat's chart helper, `vendor/basecoat/chart.min.js`, which takes the theme's `--chart-N` colours and redraws on a theme change; `timeline` places rows by date on a linear day axis, since no Chart.js date adapter is vendored; `zoom` takes a `ChartZoom` from `js/zoom.js`, which holds the window of days and dollars shown and the wheel, drag, and arrow-key handling, and which Balances keeps between visits; `clearCharts` destroys them, with their tooltips, before a redraw or when the view unmounts; `sparkline`: inline SVG). Analytics has several tables per tab; the one that last had the focus is the one its row commands act on. The server works out every figure the views show (`/analytics` and `/balances` carry the derived ones too), so the JavaScript only adds cents for totals and never rounds money. `js/dom.js`'s `html` tagged template escapes every interpolated value; markup passes through only as `raw(...)` (icons, fragments built with `html`). The CSP refuses `style` attributes, so markup gives sizes as `data-width` and `data-left` (percentages), which `render` sets through the DOM. Never change an inherited custom property on `<body>` or a page while something moves: it restyles every element under it (250 to 500 ms with 500 transactions). Set it on the element that uses it, or set the plain property. Styles are Basecoat's Nova components (`.btn`, `.card`, `.table`, `.alert`, `.badge`, `.kbd`, the sidebar, the command dialog, toasts) plus `app.css`; colours use Basecoat's tokens. **Themes:** the three themes are classes on `<html>`, exactly one of `day`, `dusk`, `night` (a class, not a `data-` attribute, because Basecoat's chart helper redraws only when `class` changes). `ui/themes.css` holds the palettes (`:root` is day, `html.night` the former dark values, `html.dusk` new), loaded after Basecoat and before `app.css`, and `js/theme.js` applies them: the *choice* (`day|dusk|night|auto|system`, saved) gives the *theme* through the pure `themeFor`, and `auto` re-checks the clock on a timer (`nextBoundary`) and on `visibilitychange`. Dusk and night also get `html.dark`, which stays only as Basecoat's flag for its own dark component rules (the vendored CSS keys on it and is never edited); goldman's own CSS never names a theme class, only tokens (`--sticky-shadow`, `--link-hue`, `--gold`, …). To add a token, define it in all three palettes; to add a theme, add a class block that sets every token, a name in `THEMES`/`APPLIED`, and a label in the picker and Settings. The guard tests in `tests/guard.rs` (`every_theme_sets_every_token`, `no_rule_outside_the_palettes_names_a_theme`) fail when a palette lacks a token Basecoat's dark or light set has, or `app.css` names a theme. The picker is in the sidebar footer (`themePicker` in `main.js`), the auto hours in Settings; `app.setTheme` saves the choice and redraws both. Vendored files are pinned with their hashes in `ui/vendor/README.md`. The icon is `icons/icon.svg` (a bank in a ring, on a white disc for dark panels), rasterized by `scripts/draw-icon.py` into `icon.png` and `icon.ico` (rerun it after changing the design). `ui/icon.svg` is the same without the disc; the app paints it through a CSS mask (`.logo`), gold beside the name (the sidebar and System). `app.go` fades the old page out before the new one is mounted and faded in (`js/transition.js`): the two are never on screen together. Don't use the View Transitions API for it: it fades two pictures over each other, and WebKitGTK flashes when it swaps them. A new scrolling element goes in the scrollbar rule near the top of `app.css` (a rule for every element would slow the sidebar's slide). The bridge calls `Client::answer`, which gives each answer its own notices, as pages make several calls at once. On System, what is added to a value is a tag or a chip from `withTags(value, ...tags)`: a data point, not a sentence; an error gets a row of its own. Transactions asks for the newest 100, then for all (`loadRest`), as `GET /transactions` answers only 500 without a `limit`.

**Running it against a test server.** Give the server and the app their own directories, so neither touches your real configuration:

```sh
export XDG_CONFIG_HOME=/tmp/g/server-cfg XDG_DATA_HOME=/tmp/g/server-data
mkdir -p $XDG_CONFIG_HOME/goldman
printf '[plaid]\nenvironment = "sandbox"\n[server]\nbind = "127.0.0.1"\nport = 24999\n' > $XDG_CONFIG_HOME/goldman/config.toml
cargo run -- server token add dev       # prints the token
cargo run -- server &
XDG_CONFIG_HOME=/tmp/g/client-cfg cargo run -- ui   # connect to https://127.0.0.1:24999
```

To give it data, load the fixture database (transactions from September to November 2026, budgets, links) before starting the server. A sandbox server's database is `goldman-sandbox.db` in `$XDG_DATA_HOME/goldman`; no `sqlite3` is needed:

```sh
python3 -c 'import sqlite3, sys; sqlite3.connect(sys.argv[1]).executescript(open(sys.argv[2]).read())' \
  $XDG_DATA_HOME/goldman/goldman-sandbox.db crates/goldman/tests/fixtures/fixture-db/goldman.sql
```

To look at the app (and to check a UI change by eye) without touching the desktop session, use `scripts/ui-harness.sh`. `start [sandbox|production]` starts a headless sway of its own, a throwaway `goldman server` over a copy of the fixture database (its own XDG directories, port 18765), a client profile pinned to it, and the debug build of the app (`cargo build` first; `GOLDMAN_BIN` names another binary); `HARNESS_FRESH=1` leaves out the saved connection so the Connect card shows, `HARNESS_SQL=FILE` runs an SQL file over the fixture (more rows, long names), and `HARNESS_JOBS=FILE` gives the server a job history (a `jobs.json`, the list of runs `GET /jobs` returns; without it the history starts empty), and `HARNESS_WIDTH`, `HARNESS_HEIGHT`, and `HARNESS_RENDERER` (`gles2` for the GPU; `pixman` by default) set the window. Then `shot NAME` (a PNG in the state directory, `$GOLDMAN_HARNESS_DIR`, default `/tmp/goldman-harness-$UID`), `keys` (wtype arguments), `move X Y`, `click`, `drag X1 Y1 X2 Y2`, `scroll N`, `resize W H`, `theme day|dusk|night|auto|system` (`light` and `dark` mean day and night), `cli` and `server-cli` (the CLI as the client or the server), and `stop`. Everything it starts is stopped by PID. Every call targets the headless compositor's Wayland display and IPC socket, never the caller's. The UI is embedded at build time, so rebuild and `stop`/`start` after a frontend change. Pointer input comes from `scripts/vptr.c`, a client of `zwlr_virtual_pointer_v1` (built on first use with `wayland-scanner` and `gcc`; the two interfaces it needs are in `scripts/wlr-virtual-pointer-unstable-v1.xml`). It keeps one virtual pointer for the compositor's lifetime and takes its commands from a FIFO. Keys sent with `wtype` reach the app only once it has seen the virtual keyboard, so the harness pauses before them. The harness's mDNS browse also finds real servers on the LAN: never connect it to one.

**Tests.** `tests/unit/ui/` covers the bridge over `RouterRemote` and `MemFs` (state, connect, the allow-list, API errors, the event stream, theme and keybinding files) and `keys` (writing keys, the defaults, the file, conflicts, keys shared between views); `tests/unit/cli/ui.rs` covers `goldman ui` and bare `goldman`. The window itself (Tauri, the JavaScript) has no automated tests in CI; check it by hand on Linux and Windows.

**Speed.** `cargo build && scripts/ui-speed.sh` (about 40 s) opens Transactions with over 2000 rows in the harness, in a window of 1127×1233 (`SPEED_WIDTH`, `SPEED_HEIGHT`), and checks that changing pages never shows two at once, that every transaction loads and the older ones arrive without moving the page, and times the sidebar's slide, the command palette, and scrolling; then it opens System, draws it again at four places, checks that the section's and the card's titles stay at the top, and sends its log 2000 lines. It fails when one is over its limit in `ui/js/speed-check.js`, which the app loads only when `GOLDMAN_UI_SPEED_CHECK` is set, or when scrolling moves the rows or the columns, or a refresh moves System. Run it after a change to the shell, to `Table`, to Transactions, or to System. It needs a display stack and a GPU (`HARNESS_RENDERER=pixman` does without), so CI doesn't run it.

### Webhook relay

`relay/` is a Cloud Run function that receives Plaid's webhooks and publishes each verified one to the Pub/Sub topic `goldman-plaid`, where `goldman listen` pulls it. It is a separate uv project with three dependencies (`functions-framework`, `PyJWT[crypto]`, `google-cloud-pubsub`) and no goldman code, so its image stays small. It reads `PLAID_ENV`, `PLAID_CLIENT_ID`, `PLAID_SECRET`, and `PUBSUB_TOPIC` from the environment; one deployment serves one Plaid environment, because the verification keys come from that environment.

`handle_webhook` accepts only `POST` with a body up to 64 KiB, then `Relay.handle` checks the `Plaid-Verification` JWT (`verify`):

1. The unverified header's `alg` is `ES256` and it has a `kid`. Anything else is rejected before any key fetch.
2. The key for `kid` comes from `KeyCache`, which calls `/webhook_verification_key/get` on first use and again after an hour (to see a newly set `expired_at`). A key whose `expired_at` has passed is rejected. A `kid` Plaid answers 4xx for is remembered for five minutes, so forged `kid`s can't make the relay call Plaid on every request.
3. The signature verifies, `iat` is at most five minutes old (and at most a minute in the future), and `request_body_sha256` equals the SHA-256 hex of the raw body, compared with `hmac.compare_digest`. The body is never parsed or re-serialized before this check: Plaid hashes its exact bytes, whitespace included.

| Outcome | Status | Logged |
|---|---|---|
| Verified and published | 200 | `relayed TRANSACTIONS/SYNC_UPDATES_AVAILABLE item=... message=...` |
| Missing or invalid JWT, unknown or expired key, key fetch failed | 401, empty body | the reason only (`token too old`, `body hash mismatch`) |
| Verified, but the body isn't a JSON object | 400 | the reason |
| Publish failed or timed out (10 s) | 500, so Plaid retries | the exception type |
| Not `POST` / body over 64 KiB | 405 / 413 | nothing |

The message data is the raw body. Its attributes are the body's `item_id`, `webhook_type`, `webhook_code`, and `environment`, where present as non-empty strings. Request bodies, headers, and the Plaid secret are never logged.

Tests (`relay/tests/unit/test_main.py`) sign JWTs with a fresh ES256 key pair from `relay/tests/helpers.py` (`SigningKey`) and use `FakeKeyFetcher`, `FakePublisher`, and `FakeClock`; `PlaidKeyFetcher` gets a fake `urlopen`. One test loads `main.py` through `functions_framework.create_app` to cover the entry point. Run them with:

```sh
uv run --directory relay pytest -q   # 59 passed
```


## How to make changes

**Add a config key**

1. Add the field to the right struct in [`config/mod.rs`](../crates/goldman/src/config/mod.rs) (`Config`, `PlaidConfig`, `AlertsConfig`, `EmailConfig`, ...).
2. Read it in its table's function in [`config/load.rs`](../crates/goldman/src/config/load.rs) (`alerts`, `email`, ...) with `t.get(p, "<key>", <default>, <converter>)`. Write a converter beside the others (`int`, `boolean`, `positive_money`, ...) if none fits; its error message completes "`<table>.<key>` ...". A key that no `t.get` reads is already refused as unknown. (`[schedule]` is kept as written and read by `server::schedule::Schedule::from_table`.)
3. Add it to `render` in [`config/render.rs`](../crates/goldman/src/config/render.rs), so `config show` prints it and the output still loads back.
4. If the server's jobs need it, carry it in `server::services::Settings` (`Settings::from_config`).
5. Test in [`tests/unit/config/load.rs`](../crates/goldman/tests/unit/config/load.rs): the default (`a_missing_default_file_gives_defaults`), a loaded value (`a_full_file_is_loaded`), an invalid value (a case in `invalid_values_are_refused_naming_the_key_and_file`), and the rendering (`render_matches_the_python_output_for_defaults`, `rendered_config_loads_back_to_the_same_settings`).
6. Document it in the user guide: the example `config.toml` and the [Config keys](user-guide.md#config-keys) table.

**Add a secret**

1. Add a variant to `SecretName` in [`secrets.rs`](../crates/goldman/src/secrets.rs), to `SecretName::ALL`, and to `as_str` (its `[secrets]` key, such as `smtp-password`) and `env_var` (its environment variable); add it to `is_multiline` if its pass entry is more than one line. `[secrets]` then accepts the key, and `config show` lists the secret.
2. Resolve it where it is used with `Secrets::resolve` (the environment variable, then the pass entry `[secrets]` names). In the server that is a method of `SystemBackend` in [`server/services.rs`](../crates/goldman/src/server/services.rs), which resolves secrets each time it is asked, so a locked password store fails one request or job instead of the start. Pass the `Secret` along and call `expose()` only at the call that needs the value.
3. Add the row to the user guide's [Secrets](user-guide.md#secrets) table.

**Add a CLI command**

1. Add a variant to `Command`, or to a subcommand enum such as `BudgetCommand`, in [`cli/mod.rs`](../crates/goldman/src/cli/mod.rs) with clap's derive attributes, and its arm in `dispatch`. Put the work in the file of its group (`read.rs`, `write.rs`, `review.rs`, `link.rs`, `admin.rs`, `connect.rs`).
2. Every command but `server` is a client: if it reads or writes the server's data, add an API endpoint (next recipe) and call it with `ctx.call(|c| c.get(...))` (or `post`, `put`, `delete`, `upload`). Print with `ctx.print` and `ctx.eprint`; return an `Error` to print `error: <message>` and exit 1.
3. Test in [`tests/unit/cli/`](../crates/goldman/tests/unit/cli) with `Machine` (`Machine::connected()`, or `connected_with(ops)` for commands that need Plaid or mail, with `ScriptedOps` from `tests/fakes/ops.rs`). It runs `cli::run_with` over `MemFs`, `FakeHost`, and `RouterRemote`, the real router over `MemoryDb`, so the arguments, output, exit code, and API calls are tested without a socket.
4. Document it under [Reference](user-guide.md#reference) in the user guide.

**Add an API endpoint**

1. Write the handler in the file of its group in [`server/api/`](../crates/goldman/src/server/api) as `async fn name<D: Store>(State(state): State<AppState<D>>, ...) -> Result<Json<Value>, ApiError>`. Take a JSON body with `Body<T>` and query parameters with `Params<T>` (both answer 400 when they don't parse). Do the storage work inside `blocking(...)` with one `Tx` from `state.db.begin()`. An `Error` becomes the status and `code` of the error table in [Server](#server).
2. Route it under `/api/v1/` in `router` in [`server/api/mod.rs`](../crates/goldman/src/server/api/mod.rs); the token check and the version headers apply to every route.
3. A write announces itself: `state.events.send(Event::...)`, adding a variant to `Event` in `server/api/events.rs` if none fits.
4. If it needs a secret or the network, add a method to `Operations` in `server/services.rs`, implement it on `Services` through the `Backend`, call it from the handler with `ops(&state)?` (as in `server/api/operations.rs`; a server without it answers 503), and add it to `ScriptedOps` in `tests/fakes/ops.rs`.
5. Test it in [`tests/unit/server/api.rs`](../crates/goldman/tests/unit/server/api.rs) (`Api::start()`, or `Api::start_with(ops)`), and what `Services` does in `tests/unit/server/services.rs` with the fake `Backend`.
6. Add it to the API tables in [Server](#server).

**Change the database schema**

1. Add `crates/goldman/migrations/NNN_<what>.sql` with the next number (no gaps; lowercase names) and list it in `MIGRATIONS` in [`storage/mod.rs`](../crates/goldman/src/storage/mod.rs); a test fails if a file is missing from the list. Never edit a migration that has been released: databases already at that version won't rerun it.
2. To change a view, `DROP VIEW` and `CREATE VIEW` it (and the views that read it, from the bottom up) in the new file, and update the views table in the user guide's [Querying your data](user-guide.md#querying-your-data).
3. Update the record in `domain/model.rs`, the contracts of the affected `Tx` methods in `storage/tx.rs`, and both backends: the SQL and the row readers (`to_*`) in `storage/sqlite.rs`, and `storage/memory.rs`.
4. Add or change cases in `tests/cases/conformance.rs`; they run on both backends.
5. Update the schema table in [Database](#database).
6. Make the fixtures follow. `tests/integration/storage.rs` pins `LATEST` and requires every dump in `tests/fixtures/python-db/`, migrated, to equal the newest dump: raise `LATEST` and add the new version's dump (load the previous one, migrate it, dump it). The golden fixtures need the same treatment; see the note in [Testing](#testing).

**Add a rule field**

1. Add the value to `RuleField` (`text_enum!` in `domain/model.rs`) and to the `CHECK` on `rules.field` through a new migration (SQLite can't alter a `CHECK`: create a new table, copy, drop, rename, as migration 008 did).
2. Return the text to match from `Matcher::matches` in `domain/classify.rs`; pass anything it needs through `rule_matches` (as `account_name` is).
3. Add the choice to `FieldChoice` in `cli/mod.rs`, with its arm where the choice becomes the field's text, and the field to the user guide's [Rules](user-guide.md#rules).
4. Add cases to `tests/cases/classify.rs`.

**Add a `Tx` method**

1. Declare it on `Tx` in [`storage/tx.rs`](../crates/goldman/src/storage/tx.rs) with its contract as the doc comment (the rules every method follows are in the module docs). A method that other methods can answer can be a default method, like `is_superseded`.
2. Write the case first, in `backend_cases!` in `tests/cases/conformance.rs`, then implement it in `SqliteTx` (`storage/sqlite.rs`) and `MemoryTx` (`storage/memory.rs`) until it passes in both targets (`unit` runs it on `MemoryDb`, `integration` on a SQLite file).

**Add a storage backend**

1. Implement `Database` and `Tx` from `storage/tx.rs`, every method to its contract.
2. Run the shared cases on it: `backend_cases!` in `tests/unit/backends.rs` and `tests/integration/backends.rs` binds `$db` to one backend per target. Give the new backend a binding, in `integration` if it touches the disk or the network (the guard keeps them out of `unit`). It is done when `tests/cases/` passes unchanged.
3. The server opens `SqliteDb` in `RunningServer::start` (`server/mod.rs`) and for its `Services` in `cli/mod.rs`, and the database file's operations (`db path`, `db migrate`, `db backup`, `db shell` queries, `db backup --download`) go through `Maintenance` (`SqliteMaintenance` in `server/api/admin.rs`). Outside tools read the SQLite views, so a backend that replaces SQLite must provide the same views (names and columns).


## Testing

Tests are in five targets under `crates/goldman/tests/` (each is one binary; a directory's `main.rs` only declares its files):

| Target | Run with | What it is |
|---|---|---|
| `unit/` | `cargo test --locked --test unit` | Unit tests. They read and write no disk and no network (loopback and subprocesses included) and fake every system boundary. A few seconds. |
| `guard.rs` | `cargo test --locked --test guard` | Fails the build when a file in `unit/`, `fakes/`, or `cases/` mentions `std::fs`, `tokio::fs`, `std::net`, `tokio::net`, `std::process`, `tokio::process`, `tempfile`, `reqwest`, `rusqlite`, `SqliteDb`, `TcpListener`, `TcpStream`, or `Command::new` (comment lines are skipped). |
| `integration/` | `cargo test --locked --test integration` | Real SQLite files, TLS and SSE, loopback HTTP and SMTP, file locks, gpg, the `goldman` binary, and the server over a socket. Never counted as unit tests. |
| `golden/` | `cargo test --locked --test golden` | Golden tests: goldman's results on fixtures must equal the Python build's, recorded before the cutover (see below). |
| `sandbox.rs` | `cargo test --locked --test sandbox -- --ignored` | The real Plaid sandbox, Jev, and Pub/Sub; ignored unless asked for. |

**Seams.** Code that touches the outside world takes a trait from [`goldman::system`](../crates/goldman/src/system/mod.rs): `Fs`, `Locks`, `Random`, `Sleeper`, `HttpTransport`, `SmtpClient`, plus `Clock` from `domain`. Constructors keep real defaults (`new()`) and have a `with_system`/`with_transport` form that takes fakes. The API is generic over its database (`AppState<D: Store>`), and what it does to the database file (path, migrate, backup) goes through `Maintenance`. To add a seam: define the narrowest trait that the code needs, give it an `Os*` implementation, add a fake to `tests/fakes/`, and write the unit tests over the fake. Keep one integration test that uses the real implementation.

**Support code** (shared by the targets; the guard scans `fakes/` and `cases/`, not `harness/`):

- `tests/fakes/`: `MemFs`, `MemLocks`, `SeqRandom`, `FakeSleeper`, `FakeHttp`, `MemoryMail`, the fake Plaid and services, in-memory Amazon export zips (`amazon.rs`), `api.rs`, which runs the real router over `MemoryDb` with no socket (`Api::start()`, `get`, `put`, `post`, `delete`, `send`, `events`), and `remote.rs`: `ScriptedTransport` (canned answers for the client) and `RouterRemote`, the CLI's `Remote` over that router.
- `tests/harness/`: real loopback servers (`mock_http`, `fake_smtp`) and the Amazon zip writer, for integration tests.
- `tests/support/`: builders (`item`, `account`, `txn`, `seed_category`, ...), `FakeNotifier`, and `dump.rs` (every table, for the golden tests).
- `tests/cases/`: the backend cases (storage, sync, notify, ...), included by both `unit` and `integration`. Each target defines `backend_cases!` in its own `backends.rs`: `unit` runs them on `MemoryDb`, `integration` on a SQLite file in a temporary directory. `unit_only!` keeps the plain unit tests in `unit` and drops them in `integration`. Run one backend's cases with a filter such as `cargo test --test unit cases::`.

**Adding a test.** If it needs no real disk, socket, process, or database file, it is a unit test: put it in `tests/unit/` under the module that matches `src/`, using the fakes. Otherwise it goes in `tests/integration/`. If you reach for `tempfile` in a unit test, the code under test needs a seam.

The sandbox tests call real services with real credentials from the environment (`PLAID_CLIENT_ID`, `PLAID_SECRET` with the sandbox secret, `TYPESAFE_API_KEY`, `GCP_HOME_KEY`). A test whose variables are unset passes and says it was skipped. The Pub/Sub one acknowledges nothing.

```sh
cargo test --locked --test sandbox -- --ignored --nocapture
```

Ask before running them: they use the Plaid sandbox and Jev with real keys.

Every test pins its environment: it builds an `Env`, uses a temporary home, and passes `TZ=UTC` and `LC_ALL=C` to any process it starts.

**Databases from the Python build.** `tests/fixtures/python-db/vNN.sql` is a dump of a database the Python migrations built up to version NN (1 to 9), with rows seeded at version 1. `tests/integration/storage.rs` loads each one, migrates it, and requires the schema and every row to equal the v9 dump, so a database from any Python release opens. A test also fails if a file in `migrations/` is missing from `MIGRATIONS` in `src/storage/mod.rs`.

**Golden tests.** Four places where goldman must give exactly what the Python build gave. Each compares with an `expected.json` the Python code wrote before the cutover; the scripts that wrote them were removed with the Python code, so the files are frozen. Change one only for a deliberate change in behaviour, by hand, and say why in the commit.

| Test | Fixture | Compares |
|---|---|---|
| `golden/domain.rs` | `fixtures/fixture-db/goldman.sql` (built through the Python repositories, rows in every table) | the review queue, budgets, spend, budget status and trend, every report, the insights of four periods, net worth, alerts, and a reconciliation dry run, as of the day in `expected.json` |
| `golden/sync.rs` | `fixtures/sync-parity/scenario.json`: syncs with Plaid's answers and a fixed time | every table after the syncs, row by row |
| `golden/email.rs` | `fixtures/email/scenario.json`: reports, alerts, and Item statuses with awkward names | the subject, text, and HTML of each email, byte for byte |
| `golden/amazon_import.rs` | `fixtures/amazon/*.csv`: an export with the format's quirks | every table after importing it |

A schema change needs the fixtures to follow: load `goldman.sql` into a database, migrate it, and dump it again (with `PRAGMA foreign_keys = OFF` first, since the dump lists rows by table name).

**Plaid fixtures.** `tests/fixtures/plaid/sandbox_sync_initial_*.json` are real sandbox pages (25 transactions each), with account ids, transaction ids, and cursors replaced by `acct-N`, `txn-N`, and `cursor-N`, and `request_id` by `req-fixture`. `sync_pending_page.json` and `sync_mixed_page.json` are hand-written: a pending purchase, then the same purchase posted at a different amount (with the pending one removed), a modified pending coffee, and a deposit.


## Code conventions

- Edition 2024, `rustfmt` defaults, and clippy's pedantic lints with `-D warnings` (`[workspace.lints]` in [Cargo.toml](../Cargo.toml)). `unsafe_code` is forbidden.
- Money:
  - Never use `f64` for money. Use `Money`, which holds signed `i64` cents and a `Currency` (positive = money in).
  - Parse typed amounts with `Money::parse` (it refuses more than two decimal places). Plaid amounts are converted in one place, `services::plaid`, which flips the sign.
  - Config amounts are TOML strings (`"250.00"`), never TOML floats.
- Dates and time:
  - Take a `Clock`; never call `Timestamp::now()` or read the system zone outside `main.rs`. `Clock::today()` is the date in the configured zone, not UTC.
  - Periods are half-open `[start, end)`. Week labels use the ISO week containing the week's Thursday, so Monday-start weeks match ISO exactly and Sunday-start weeks still get distinct labels.
- Secrets are `Secret`; reveal the value only at the call that needs it. Log through `tracing`, whose output goes through the redactor.
- Check style before committing:

```sh
cargo fmt --all --check
cargo clippy --all-targets --all-features --locked -- -D warnings
```


## Configuration and environment

User-facing details (keys, defaults, precedence, secrets) are in the user guide's [Configuration](user-guide.md#configuration) section. Inspect a configuration with:

```sh
cargo run -- config show
cargo run -- --config ./dev.toml config show
```

For development, keep a sandbox config outside the repository (or in an ignored path), run `cargo run -- server --config ./dev.toml` with `[server] port` set to a free port, and connect a client to it with its own `XDG_CONFIG_HOME`. Export `PLAID_CLIENT_ID` and `PLAID_SECRET` from `pass` (`export PLAID_SECRET="$(pass show plaid/secret_sandbox)"`), or name the entries in `[secrets]`. `.gitignore` already excludes `token.json`, `*.db`, `.env`, `*.pem`, and `*-key.json`.


## Build, release, and deploy

- Work happens on `<type>/<short-kebab-description>` branches, merged to `main` with `git merge --no-ff`. There are no pull requests.
- The version lives in `[workspace.package]` in the root [Cargo.toml](../Cargo.toml); every crate inherits it. Bump it with [cargo-edit](https://github.com/killercup/cargo-edit) (`cargo install cargo-edit --locked`) on a `chore/release-X.Y.Z` branch, commit `Bump version to X.Y.Z`, merge `--no-ff`, and push:

  ```sh
  cargo set-version --workspace --bump minor   # or major, patch; also updates Cargo.lock
  ```

- The API has its own version, `API_VERSION` in `src/lib.rs`. Raise it only for a change that breaks existing clients or servers; clients refuse a server whose API version differs. `goldman --version` prints both (`goldman 0.21.0 (api v1)`).
- CI (`.github/workflows/`):
  - CI runs only for a version bump: a push to `main` whose `Cargo.toml` version has no `vX.Y.Z` tag yet. Other pushes (documentation, say) start `release.yaml`, which reads the version, finds it tagged, and stops in seconds. `integration.yaml` is reusable (called by `release.yaml`) and can be run by hand on a branch (Actions, Integration, Run workflow). The `rust` job installs the WebKitGTK and xdo development packages on Linux (the `ui` feature is on), then runs `cargo fmt --check`, `cargo clippy -- -D warnings`, and the `guard`, `unit`, `integration`, `golden`, and `sandbox` (ignored) targets with `--locked` and `TZ=UTC`, on `ubuntu-latest` and `windows-latest`. The `relay` job runs the relay's ruff and pytest. [scripts/ci-check.sh](../scripts/ci-check.sh) runs the Linux steps locally; keep the two in step.
  - `release.yaml` runs on push to `main`: it reads the version from `Cargo.toml`. If `vX.Y.Z` is not tagged yet, it calls `integration.yaml` (the tests), then builds every artifact, and only when all of them built does it tag, create the GitHub Release with notes from [scripts/release-notes.sh](../scripts/release-notes.sh) (the components changed since the last tag, whether the API version moved, the commits), and run `cargo publish -p goldman`. Publishing is skipped, with a notice, while the `CARGO_REGISTRY_TOKEN` repository secret is unset.
  - Artifacts: each OS builds headless (`--no-default-features`) and packages it, then builds with the app and packages that, since both builds write `target/release/goldman`.

    | Artifact | Holds |
    |---|---|
    | `goldman_X.Y.Z_amd64.deb` | cargo-deb, the default metadata in `crates/goldman/Cargo.toml`: `/usr/bin/goldman`, the user unit (not enabled), `deploy/goldman.desktop`, the icon (PNG and SVG in `hicolor`). `Depends` comes from the binary (`$auto`), so it lists `libwebkit2gtk-4.1-0`; the workflow fails if it doesn't. |
    | `goldman-headless_X.Y.Z_amd64.deb` | the `headless` variant: the binary and the user unit. The two packages conflict and replace each other. |
    | `goldman-X.Y.Z-linux-x86_64.tar.gz` | the binary, `LICENSE`, `README.md`, `goldman.desktop`, `goldman.png` |
    | `goldman-headless-X.Y.Z-linux-x86_64.tar.gz` | the binary, `LICENSE`, `README.md` |
    | `goldman-X.Y.Z-windows-x86_64.zip`, `goldman-headless-X.Y.Z-windows-x86_64.zip` | `goldman.exe`, `LICENSE`, `README.md` |

    The `.deb`s are built on `ubuntu-latest`, so they need its glibc (2.39) or newer. The desktop entry runs `goldman ui`; its `StartupWMClass` is `goldman`, the window's app id (GTK's program name, since Tauri's `enableGTKAppId` is off). Check a packaging change locally with `cargo deb -p goldman --no-build` after a release build, and `dpkg-deb -f`/`-c` on the result.
  - `goldman.exe` is a console program, because it is the CLI too. Started from Explorer, Windows gives it a console window; `ui::console` (Windows only) frees it when goldman is the only process attached, which closes it. It is goldman's one `unsafe` code, so the workspace lint is `unsafe_code = "deny"` with an `allow` on that function, not `forbid`.
- Never create tags by hand; CI does. A build that fails leaves no tag, so fix it and push again.
- Deployment is manual: install the release on the server machine and restart `goldman-server`; the steps are in the user guide's [Running on a server](user-guide.md#running-on-a-server). `deploy/goldman-server.service` is the one systemd user unit: `Type=simple`, `Restart=on-failure` after 30 s, backing off to 15 min (`RestartSteps`, `RestartMaxDelaySec`) so a locked store at boot doesn't log every 30 s; `TimeoutStopSec=2min` lets a sync finish on stop; `PASSWORD_STORE_GPG_OPTS=--pinentry-mode=error`; write access only to the data directory, the token store folder, and the runtime directory (the token lock). Its `ExecStart` is `/usr/bin/goldman`, where the `.deb` installs it. After editing it, run `systemd-analyze verify --user deploy/goldman-server.service`.


## GCP infrastructure

The [webhook relay](#webhook-relay) and its queue live in the Google Cloud project `goldman-1npo` (display name `goldman`; the ID `goldman` was taken), region `us-east1`. Relay URL: `https://goldman-relay-532034962511.us-east1.run.app`.

| Resource | Settings |
|---|---|
| Cloud Run service `goldman-relay` | Function `handle_webhook` from `relay/`, base image `python313`, service account `goldman-relay`, public (`--allow-unauthenticated`), at most 2 instances. Env `PLAID_ENV`, `PUBSUB_TOPIC`; secrets `PLAID_CLIENT_ID`, `PLAID_SECRET`. |
| Topic `goldman-plaid` | Verified webhooks. |
| Subscription `goldman-plaid` | Pull, ack deadline 60 s, retention 7 days, dead letters to `goldman-plaid-dlq` after 5 deliveries. `goldman server` pulls it. |
| Topic and subscription `goldman-plaid-dlq` | Messages that failed 5 deliveries, kept 7 days for inspection. |
| Secrets `goldman-plaid-client-id`, `goldman-plaid-secret` | Plaid credentials for the relay's key fetch; replicated in `us-east1` only. The secret holds the sandbox or production secret, matching the relay's `PLAID_ENV`. |
| Service account `goldman-relay` | Publisher on topic `goldman-plaid`; secret accessor on the two secrets. Nothing else. |
| Service account `goldman-home` | Subscriber on subscription `goldman-plaid`. Nothing else. Its key is in `pass` at `gcp/home-key.json` (`GCP_HOME_KEY` for goldman). |
| Pub/Sub service agent `service-<number>@gcp-sa-pubsub.iam.gserviceaccount.com` | Publisher on `goldman-plaid-dlq`, subscriber on `goldman-plaid`, so it can move dead letters. |

All bindings are on the resource, not the project. Source deploys also create the Artifact Registry repository `cloud-run-source-deploy` in `us-east1`.

### Set it up

The order matters. Run as an owner of the project; `P`, `N` (project number), and `R` are set in the first block. Steps marked **(user)** enter secrets and are run only by the user.

```sh
P=goldman-1npo; R=us-east1
gcloud projects create $P --name=goldman
# (user) link a billing account: https://console.cloud.google.com/billing/linkedaccount?project=goldman-1npo
N=$(gcloud projects describe $P --format='value(projectNumber)')
gcloud services enable run.googleapis.com pubsub.googleapis.com secretmanager.googleapis.com \
  cloudbuild.googleapis.com artifactregistry.googleapis.com --project $P

gcloud pubsub topics create goldman-plaid goldman-plaid-dlq --project $P
gcloud pubsub subscriptions create goldman-plaid --topic=goldman-plaid --ack-deadline=60 \
  --dead-letter-topic=goldman-plaid-dlq --max-delivery-attempts=5 \
  --message-retention-duration=7d --project $P
gcloud pubsub subscriptions create goldman-plaid-dlq --topic=goldman-plaid-dlq \
  --message-retention-duration=7d --project $P

AGENT=serviceAccount:service-$N@gcp-sa-pubsub.iam.gserviceaccount.com
gcloud pubsub topics add-iam-policy-binding goldman-plaid-dlq --member=$AGENT \
  --role=roles/pubsub.publisher --project $P
gcloud pubsub subscriptions add-iam-policy-binding goldman-plaid --member=$AGENT \
  --role=roles/pubsub.subscriber --project $P

gcloud iam service-accounts create goldman-relay --display-name="goldman webhook relay" --project $P
gcloud iam service-accounts create goldman-home --display-name="goldman home server (listen)" --project $P
RELAY=serviceAccount:goldman-relay@$P.iam.gserviceaccount.com
HOME_SA=serviceAccount:goldman-home@$P.iam.gserviceaccount.com
gcloud pubsub topics add-iam-policy-binding goldman-plaid --member=$RELAY \
  --role=roles/pubsub.publisher --project $P
gcloud pubsub subscriptions add-iam-policy-binding goldman-plaid --member=$HOME_SA \
  --role=roles/pubsub.subscriber --project $P
for s in goldman-plaid-client-id goldman-plaid-secret; do
  gcloud secrets create $s --replication-policy=user-managed --locations=$R --project $P
  gcloud secrets add-iam-policy-binding $s --member=$RELAY \
    --role=roles/secretmanager.secretAccessor --project $P
done

# (user) secret values, straight from pass; nothing is printed
pass show plaid/client_id | head -n1 | tr -d '\n' |
  gcloud secrets versions add goldman-plaid-client-id --data-file=- --project $P
pass show plaid/secret_sandbox | head -n1 | tr -d '\n' |
  gcloud secrets versions add goldman-plaid-secret --data-file=- --project $P

gcloud run deploy goldman-relay --source relay --function handle_webhook --base-image python313 \
  --region $R --service-account goldman-relay@$P.iam.gserviceaccount.com \
  --allow-unauthenticated --max-instances=2 \
  --set-env-vars PLAID_ENV=sandbox,PUBSUB_TOPIC=projects/$P/topics/goldman-plaid \
  --set-secrets PLAID_CLIENT_ID=goldman-plaid-client-id:latest,PLAID_SECRET=goldman-plaid-secret:latest \
  --project $P --quiet
# Service URL: https://goldman-relay-532034962511.us-east1.run.app

# (user) the home key goes straight into pass; the file lives on tmpfs for a moment
K="$XDG_RUNTIME_DIR/goldman-home-key.json"
gcloud iam service-accounts keys create "$K" \
  --iam-account=goldman-home@$P.iam.gserviceaccount.com --project $P &&
  pass insert -m gcp/home-key.json < "$K"; rm -f "$K"
```

Then set `plaid.webhook_url` and run `goldman items set-webhook --all` (user guide [Set up webhooks](user-guide.md#set-up-webhooks)). Check the result:

```sh
gcloud pubsub subscriptions describe goldman-plaid --project $P \
  --format='yaml(ackDeadlineSeconds,deadLetterPolicy,messageRetentionDuration)'
gcloud run services describe goldman-relay --region $R --project $P \
  --format='value(spec.template.spec.serviceAccountName,spec.template.metadata.annotations."autoscaling.knative.dev/maxScale")'
# goldman-relay@goldman-1npo.iam.gserviceaccount.com	2
```

The buildpack installs the relay's dependencies from `relay/uv.lock` with uv (no `requirements.txt`; one would take precedence) and picks Python from `--base-image`. `relay/.gcloudignore` keeps `.venv/` and the tests out of the upload.

### Day-to-day operations

- **Redeploy the relay** after changing `relay/`: run the `gcloud run deploy` command again. Env vars and secrets stay as they were unless the flags change them.
- **Logs:** `gcloud logging read 'resource.type="cloud_run_revision" AND resource.labels.service_name="goldman-relay"' --project goldman-1npo --limit 20 --format='value(timestamp,textPayload)'`. Rejections log their reason (`rejected webhook: body hash mismatch`).
- **Switch the relay to production** (one relay serves one Plaid environment): `(user)` add the production secret as a new version (`pass show plaid/secret | head -n1 | tr -d '\n' | gcloud secrets versions add goldman-plaid-secret --data-file=- --project goldman-1npo`), then `gcloud run services update goldman-relay --region us-east1 --project goldman-1npo --update-env-vars PLAID_ENV=production`, and `PLAID_ENV=production goldman items set-webhook --all`. Sandbox Items' webhooks then fail verification (401) until a second, sandbox relay is deployed.
- **Rotate the Plaid secret:** add a new version as above; the next new relay instance reads `latest`. Force it with `gcloud run services update goldman-relay --region us-east1 --project goldman-1npo --update-labels rotated=$(date +%s)`. Then disable the old version (`gcloud secrets versions disable <n> --secret goldman-plaid-secret --project goldman-1npo`).
- **Rotate the home key:** `(user)` create a new key into `pass` as in the setup, restart `goldman-server`, then delete the old one: `gcloud iam service-accounts keys list --iam-account=goldman-home@goldman-1npo.iam.gserviceaccount.com --managed-by=user` and `gcloud iam service-accounts keys delete <key-id> --iam-account=...`.
- **Inspect dead letters:** `gcloud pubsub subscriptions pull goldman-plaid-dlq --limit 5 --project goldman-1npo` (add `--auto-ack` to discard them).


## Gotchas

- TLS uses rustls with the `aws-lc-rs` provider, which compiles C. Checking the Windows target from Linux (`cargo clippy --target x86_64-pc-windows-gnu`) therefore needs `x86_64-w64-mingw32-gcc`. Without it, point `CC_x86_64_pc_windows_gnu` and `AR_x86_64_pc_windows_gnu` at stub scripts that only create their output files, and use a separate `CARGO_TARGET_DIR`: clippy never links.
- SMTP is the exception to rustls: lettre uses `native-tls` (vendored OpenSSL on Linux, SChannel on Windows). Proton Bridge's certificate is marked as a CA and presented by the server itself, which rustls refuses.
- The email templates in `crates/goldman/templates/email/` are copies of the Python ones, except that dates arrive as text. `services/email.rs` escapes HTML as Jinja does, not as minijinja does by default.
- goldman writes `token.json` with non-ASCII characters as UTF-8, where the Python build wrote `\u` escapes. It reads either.
- `MemoryDb` holds its lock for the life of a `Tx`, so beginning a second transaction while one is open deadlocks (on SQLite the second waits for the busy timeout, then fails). Finish one before calling anything that begins another.
- rusqlite's bundled SQLite turns foreign keys on by default, and Python's `sqlite3` doesn't. To load a SQL dump, run `PRAGMA foreign_keys = OFF` first.
- `.gitattributes` keeps `crates/**` at LF on Windows checkouts, because the SQL is embedded with `include_str!` and the fixtures are compared byte for byte.
- Rule regexes use the `regex` crate, which has no look-around or backreferences, unlike Python's `re`. `validate_rule` refuses such a pattern; a rule stored by the Python build that uses one is skipped with a warning when classifying.
- Rules match text ignoring case with `to_lowercase`, where the Python build used `casefold`; they differ only for a few letters such as `ß`.
- `goldman` and `goldman config` without a subcommand print clap's help; the exit codes match the Python build's (0 and 2).
- `redact()` skips values under 6 characters (`MIN_REDACT_CHARS`), so very short strings in logs are not mangled. Real secrets are much longer.
- `COLLATE NOCASE` folds ASCII only, so `Café` and `CAFÉ` are different category names. The in-memory fake folds the same way.
- Plaid sandbox can report `HISTORICAL_UPDATE_COMPLETE` for a new Item before any transactions exist, and raises `TRANSACTIONS_SYNC_MUTATION_DURING_PAGINATION` while history is still loading. The sandbox recorder waits for data and restarts; `sync_item` restarts too.
- Amazon's export has quirks the parser handles and the tests reproduce: one row per order *line*; `Total Amount` is per line and includes tax; two timestamps joined by ` and ` in `Ship Date` (the first wins); `Not Available` for unshipped; amounts like `'-0.65'` with literal quotes; a blank `Payment Method Type`; non-USD rows (kept in their own currency); cancelled orders (skipped); and a UTF-8 BOM, which `utf-8-sig` strips. `Digital Content Orders.csv` has two rows per item (`Price Amount` and `Tax`) and about 80 columns including addresses; the charge is the sum of `Transaction Amount`, its `Payment Information` names no card, and only a whitelist of columns is kept.
- PayPal reconciliation facts from real data: Plaid returns a PayPal purchase twice (on the PayPal account and on the card or bank that funded it), the funding charge posts from 2 days before to 5 days after the PayPal date (most within a day), and more than half of PayPal-account transactions (food delivery, rides) have no funding charge in the data at all, so they are the only record and must keep counting. A +6 day window linked one $5.00 payment with two same-amount neighbours that nothing real needed, so the window stops at +5. A claim with no card and several equal-amount payments (the same $5.00 on several days) is the usual source of ambiguity.
- Reconciliation facts from real data: every linked order sat 0 to 4 days before its ship date (inside the `(-5, 3)` window), the card's last four agreed on every link, and a shipment is the unit that matches a charge, not an order. Zero-dollar shipments (gift cards, free items) make no claim. Two orders of the same amount on the same card within the window share candidate charges, so they come out ambiguous rather than guessed.
- `Digital Content Orders.csv` in the export is not imported. Its `Transaction Amount` is positive on some rows, so it may be real spend; see the plan's phase 1 record.

## LLM prompts

Each prompt assumes the repository root as the working directory.

**Fix a failing test or build**

> Run `scripts/ci-check.sh`. Read `docs/developer-guide.md` (Testing, Code conventions). Find the root cause of each failure and fix it without weakening tests or editing golden fixtures. Done means `ci-check.sh` passes.

**Add a feature**

> Read `docs/developer-guide.md` (Architecture, How to make changes). Work test-first: unit tests over the fakes, an integration test only where a real disk, socket, or process is the point. Update `docs/user-guide.md` and this guide. Done means `scripts/ci-check.sh` passes and the docs are updated.

**Review a change**

> Review `git diff main` for correctness, floats used for money, secrets in code or logs, I/O in `domain/`, unit tests that touch the system, and API changes without a matching client change. Report findings with file and line.

**Update docs after a change**

> Read `git diff main`, then update `README.md`, `docs/user-guide.md`, and `docs/developer-guide.md` wherever behaviour, setup, or structure changed. Every command shown must be run first.

