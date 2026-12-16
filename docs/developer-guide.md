# goldman developer guide

## Contents

- [Overview](#overview)
- [Getting started](#getting-started)
- [Repository layout](#repository-layout)
- [Architecture](#architecture)
- [How to make changes](#how-to-make-changes)
- [Testing](#testing)
- [Code conventions](#code-conventions)
- [Configuration and environment](#configuration-and-environment)
- [Build, release, and deploy](#build-release-and-deploy)
- [Rust build](#rust-build)
- [GCP infrastructure](#gcp-infrastructure)
- [Gotchas](#gotchas)
- [LLM prompts](#llm-prompts)

## Overview

goldman is a personal finance tool for a home Linux server. It captures transactions through Plaid, classifies them into transaction categories (which roll up into budget categories), stores them in SQLite, and emails reports and alerts. The stack is Python 3.13+, `uv`, `typer`, and `pytest`; it targets Linux. The implementation plan is in [docs/plans/001-plan.md](plans/001-plan.md).

## Getting started

Prerequisites: Python 3.13+, [uv](https://docs.astral.sh/uv/), git.

```sh
git clone https://github.com/1npo/goldman.git
cd goldman
uv sync
uv run pytest -q          # N passed
uv run goldman --version  # goldman 0.2.0
```

## Repository layout

```text
src/goldman/
  core/          pure domain code: money, periods, clock, errors, secrets, ports,
                 models (domain records), repositories (persistence protocols),
                 budgets (budget categories and effective-dated budgets),
                 transaction_categories (the finer level the classifier and rules choose),
                 sync (apply /transactions/sync pages to the repositories),
                 classification (rules, the pipeline, review queue), pfc (Plaid category seeds),
                 reports (ReportData, build_report, due_report),
                 notifications (send_once: the sent-log protocol),
                 alerts (threshold and large-charge alerts), webhooks (parse, action_for),
                 orders (apply_amazon_export: order-history export to transactions),
                 reconcile (link order lines to the charges that paid for them)
  adapters/      token_store.py (pass entry goldman/token.json), plaid_gateway.py (plaid-python),
                 amazon_export.py (read_amazon_export: the "Your Orders" zip),
                 jev.py (typesafe-sdk behind Classifier),
                 email.py (render_report, render_alert, render_item_status, SmtpNotifier),
                 pubsub.py (google-cloud-pubsub pull behind MessageSource)
    sqlite/      the SQLite backend: connection.py, mappers.py, repositories.py,
                 analytics.py, migrations/NNN_*.sql
  app/           entry points and wiring: cli.py, config.py, logging.py, container.py,
                 db_cli.py (goldman db), budget_cli.py (goldman budget),
                 import_cli.py (goldman import amazon),
                 reconcile_cli.py (goldman reconcile, reconcile link, reconcile unlink),
                 sync_cli.py (goldman sync, goldman transactions), output.py (tables),
                 classify_cli.py (goldman rules, categorize, review, reclassify),
                 txn_category_cli.py (goldman txn-category),
                 report_cli.py (goldman report, goldman email test),
                 alerts_cli.py (goldman alerts), items_cli.py (goldman items),
                 listen.py (the listen loop), listen_cli.py (goldman listen)
    tui/         the Textual UI: service.py, app.py, screens.py, launch.py
    link/        goldman link: service.py, server.py (Flask), cli.py, templates/link.html
  templates/email/  report emails: base.html.j2, report.html.j2, report.txt.j2
tests/
  unit/          mirrors src/ (src/goldman/app/cli.py -> tests/unit/goldman/app/test_cli.py)
  integration/   conformance/ (repository suite, every backend), SQLite files, Flask test
                 client, multi-process token store, opt-in Plaid sandbox tests
  fakes/         shared test doubles (clock.py: FixedClock; plaid.py: FakePlaidGateway;
                 repositories.py: InMemoryDatabase; classifier.py: FakeClassifier;
                 notifier.py: FakeNotifier; messages.py: FakeMessageSource;
                 listen.py: FakeListenHandler; tui.py: seeded data for TUI tests)
  fixtures/plaid/  Plaid responses as JSON: recorded sandbox pages and hand-written ones
  builders.py    domain objects with defaults: builders.item(), .account(), .transaction(),
                 .plaid_txn(), .sync_page()
  helpers.py     plain() (strip ANSI), CLEARED_ENV for CLI tests, plaid_fixture(name)
  conftest.py    shared fixtures (autouse: restores root logging after each test)
relay/           the webhook relay, its own uv project (pyproject.toml, uv.lock):
                 main.py (Cloud Run function handle_webhook), tests/ (helpers.py, unit/)
deploy/systemd/  user units and timers
docs/            user guide, developer guide, plans/
_version.py      the single source of the version
.github/workflows/  integration.yaml and release.yaml
```

## Architecture

Data flow:

```text
Plaid ──webhook──▶ relay (Cloud Run) ──▶ Pub/Sub ──pull──▶ goldman listen
                                                              │
                                      sync → classify → alerts → SQLite (WAL)
```

Layer rule: imports point downward only. `core` imports nothing from `adapters` or `app`, and has no SQL, HTTP, Plaid, SMTP, or Textual types. `adapters` implement protocols defined in `core`. `app` wires them together and stays thin.

### `core/`

Pure domain code: no I/O, no SQL, HTTP, Plaid, SMTP, or Textual types. Check the layer rule with:

```sh
grep -rnE '^(from|import) (goldman\.(adapters|app)|sqlite3|plaid|flask|textual)' src/goldman/core
# prints nothing
```

| Module | What it holds |
|---|---|
| [`core/money.py`](../src/goldman/core/money.py) | `Money(cents, currency)`: signed integer cents, positive = money in. `Money.parse` for typed text, `Money.from_plaid` for Plaid amounts (flips the sign), arithmetic and comparison that raise `CurrencyMismatchError` across currencies, `format()`. |
| [`core/periods.py`](../src/goldman/core/periods.py) | `PeriodKind`, `Period(kind, start, end)` (half-open), `period_containing`, `previous_period`, `next_period`, `Period.contains`, `.days`, `.label`. |
| [`core/clock.py`](../src/goldman/core/clock.py) | `Clock` protocol and `SystemClock(zone)`. Code takes a `Clock`; it never calls `datetime.now()` or `date.today()`. Tests use `tests/fakes/clock.py` `FixedClock`. |
| [`core/errors.py`](../src/goldman/core/errors.py) | `GoldmanError` and its subclasses. `PlaidError` carries `code` and `transient`. Messages never contain secret values. |
| [`core/models.py`](../src/goldman/core/models.py) | The records repositories store: `Item`, `Account`, `BalanceSnapshot` (`is_liability(type)`: credit and loan), `Transaction` (`period_date`, `spend`), `SyncCursor`, `Category` (a budget category), `TransactionCategory` (belongs to one budget category), `Budget`, `Classification`, `Rule`, `SentLogKey`/`SentLogEntry`, and the analytics results `CategorySpend`, `BudgetStatus`, `MonthSpend`. Timestamps must be timezone-aware (`ValueError` otherwise). Local ids are `None` until `add` returns the stored copy. |
| [`core/repositories.py`](../src/goldman/core/repositories.py) | The persistence protocols: one repository per table, `UnitOfWork`, `AnalyticsRepository`, and `Database` (hands out both). Each method's docstring is its contract; see [Database](#database). |
| [`core/insights.py`](../src/goldman/core/insights.py) | What the TUI's Analytics views show, as pure functions over `Entry` (a transaction plus its category name): `pace`, `cashflow`, `category_trends`, `spend_split`, `detect_recurring`, `anomalies`, `weekday_spend`/`month_day_spend`, `merchant_stats`, `project`, `year_over_year`, and `build_insights`, which gathers them into `Insights`. Recurring charges are detected from transaction history (cadence within a tolerance, amounts within 15% of the median), not from Plaid. The fixed/variable/discretionary split is the `BUCKET_OF_CATEGORY` table over the default category names; other categories count as variable. Income is positive money under the `income` category. Net worth (`worth`, `net_worth`, `net_worth_series`) adds assets and subtracts what credit and loan accounts owe, using each account's newest snapshot (the series carries accounts forward to days they were not read, per UTC day, USD only). |
| [`core/transaction_categories.py`](../src/goldman/core/transaction_categories.py) | The logic behind `goldman txn-category`: `init_transaction_categories`, `add_transaction_category`, `rename_transaction_category`, `assign_transaction_category` (move one to another budget category), `describe_transaction_category`, `archive_transaction_category` (refused while an enabled rule uses it), `find_active`, and `budget_categories_by_transaction_category(uow)`, the lookup alerts, reports, and the TUI use to turn a classification into the budget category that is counted. |
| [`core/budgets.py`](../src/goldman/core/budgets.py) | The logic behind `goldman budget`: `init_categories` (with `with_transaction_categories=True`, also a same-named transaction category per budget category), `add_category` (with `with_transaction_category=True`, also a same-named transaction category), `rename_category`, `archive_category` (refused while transaction categories belong to it), `set_budget`, `end_budget`, `current_budgets`, `budget_history`, `budget_status`. Functions take the unit of work (or analytics) and the dates they need, so tests use `InMemoryDatabase` and fixed dates. Budgets are never edited: each change adds a version, and `BudgetRepository.in_effect` picks the one that applies to a period. Refusals raise `BudgetError`. |
| [`core/ports.py`](../src/goldman/core/ports.py) | Protocols for external services and the dataclasses that cross them. So far `PlaidGateway` (Link, Item, and transactions calls) with `ItemInfo`, `AccountInfo` (with `current_balance`, `available_balance`, `credit_limit`, in Plaid's sign, not goldman's), `PlaidTransaction` (already in goldman's sign), and `SyncPage`; and `Classifier` (`classify(txn, categories, account) -> ClassifierResult(transaction_category_id, confidence, model)`, given `TransactionCategory`s, raising `ClassificationError(transient=)`); and `Notifier` (`send(Notification)`, raising `NotifierError`) with `Notification(subject, text, html, key, covers=())`; and `MessageSource` (`pull(max_messages, timeout_s)`, `ack(ids)`, `extend(ids, seconds)`, raising `MessageSourceError(transient=)`) with `InboundMessage(ack_id, data, attributes, message_id, delivery_attempt)`. |
| [`core/webhooks.py`](../src/goldman/core/webhooks.py) | `parse_webhook(attributes, data) -> Webhook` (attributes first, the JSON body as a fallback; `InvalidWebhookError` without a type and code) and `action_for(webhook)`, which maps each webhook to `SyncItem`, `SetItemStatus(status, error_code)`, or `Ignore(reason, warn)`. See [Listen loop](#listen-loop). |
| [`core/sync.py`](../src/goldman/core/sync.py) | `sync_item(uow_factory, gateway, item, clock, sleep=)` returns a `SyncResult` (counts plus `new_transaction_ids` and `modified_transaction_ids` for later classification and alerts); `sync_items` runs several `LinkedItem`s and returns one `ItemOutcome` each. See [Sync](#sync). |
| [`core/orders.py`](../src/goldman/core/orders.py) | See [Amazon import and transaction links](#amazon-import-and-transaction-links). |
| [`core/reconcile.py`](../src/goldman/core/reconcile.py) | See [Reconciliation](#reconciliation). |
| [`core/classification.py`](../src/goldman/core/classification.py) | See [Classification](#classification). |
| [`core/reports.py`](../src/goldman/core/reports.py), [`core/notifications.py`](../src/goldman/core/notifications.py) | See [Reports and email](#reports-and-email). |
| [`core/alerts.py`](../src/goldman/core/alerts.py) | See [Alerts](#alerts). |
| [`core/pfc.py`](../src/goldman/core/pfc.py) | `PfcSeed(pfc, category, priority)` and `DEFAULT_PFC_SEEDS`: Plaid's personal-finance categories (names from Plaid's published taxonomy CSV) mapped to default category names. Detailed names get priority 900, primaries 1000. |
| [`core/secrets.py`](../src/goldman/core/secrets.py) | `Secret`: `repr`/`str` are `Secret('***')`, `.reveal()` returns the value, equality by value in constant time, unhashable. Every `Secret` registers its value on creation; `redact(text)` replaces registered values (6+ characters) with `***`. |

### `adapters/`

| Module | What it holds |
|---|---|
| [`adapters/email.py`](../src/goldman/adapters/email.py) | See [Reports and email](#reports-and-email) and [Alerts](#alerts). |
| [`adapters/token_store.py`](../src/goldman/adapters/token_store.py) | `TokenStore(entry, backend, lock_path=)` with `load`, `items(environment)`, `get`, `upsert`, `remove`, `location`; `TokenEntry` (access token as a `Secret`), `TokenAccount`, `parse_token_file`. Every write takes `fcntl.flock` on `lock_path` (`default_lock_path`: `$XDG_RUNTIME_DIR/goldman/token.lock`), re-reads, and writes the whole document. `TokenBackend` is the seam: `PassBackend(environ, run=)` decrypts `<store>/<entry>.gpg` with `gpg --decrypt`, and writes by encrypting to the nearest `.gpg-id` (or `PASSWORD_STORE_KEY`) into `<entry>.gpg.tmp`, then `fchmod 0600`, fsync, `os.replace` (`pass insert` writes in place, so it isn't used). gpg's output is never put in errors; failures say to run `encamp secrets unlock`. Reads the Quickstart shape (no `version`, no `accounts`) and writes version 1. |
| [`adapters/pubsub.py`](../src/goldman/adapters/pubsub.py) | `PubSubMessageSource(client, path)` implements `MessageSource` with unary `pull` (`retry=None`, so the loop controls waiting; `DeadlineExceeded` is an empty batch), `acknowledge`, and `modify_ack_deadline`. API errors become `MessageSourceError`, transient for 5xx-like and retry exhaustion, permanent for `PermissionDenied` and `NotFound`. `resolve_credentials(key)` takes credentials and project from the `GCP_HOME_KEY` JSON (`project_id`), else `google.auth.default()`; errors never include the key. `build_message_source(subscription, key)`. |
| [`adapters/sqlite/`](../src/goldman/adapters/sqlite/) | `open_database(path)` returns a migrated `SqliteDatabase` implementing `Database`. See [Database](#database). |
| [`adapters/jev.py`](../src/goldman/adapters/jev.py) | `JevClassifier(api_key: Secret, model=, timeout=, client=)` implements `Classifier` with `typesafe-sdk`: one `Choice` question (`category`) whose criteria are the category names mapped to their descriptions; `build_state` is everything Jev sees (merchant, name, direction, whole-dollar amount, Plaid category, account type; never ids or dates). Authentication errors become a non-transient `ClassificationError` that doesn't echo the key; rate limits, 5xx, and connection errors are transient; an answer that isn't a category name is permanent. `container.build_classifier` returns None when `TYPESAFE_API_KEY` is unset. |
| [`adapters/plaid_gateway.py`](../src/goldman/adapters/plaid_gateway.py) | `PlaidSdkGateway` implements `PlaidGateway` over `plaid-python`; `build_plaid_api(environment, client_id: Secret, secret: Secret)`. Every call goes through `_call`, which maps `ApiException` (by the JSON body's `error_code`/`error_type`) to `PlaidError` or `ItemLoginRequiredError`, marks 429/5xx/`RATE_LIMIT_EXCEEDED`/`API_ERROR`/`INSTITUTION_ERROR` and network errors `transient`, redacts secrets, and raises `from None` so the request (which holds secrets) is not chained. Update-mode link tokens send `access_token` and `update.account_selection_enabled`, never `products` or `transactions`. `sandbox_reset_login` and `sandbox_fire_webhook` refuse outside the sandbox before calling Plaid. `sync_transactions` asks for 500 per page; `sync_page(response)` turns an SDK response or a plain JSON dict into a `SyncPage` (used by the fixtures too). `recurring_transactions(token, account_ids)` calls `/transactions/recurring/get` and `recurring_streams(response)` converts it to `RecurringStream`s in goldman's sign (outflows negative), outflows first; fixture `tests/fixtures/plaid/recurring_get.json`. |

### `app/`

| Module | What it holds |
|---|---|
| [`app/config.py`](../src/goldman/app/config.py) | `load_config(path, environ)` reads TOML into frozen dataclasses (`Config`, `PlaidConfig`, `LinkConfig`, `AlertsConfig`, `EmailConfig`, `PubSubConfig`). `require(config, 'email.host', ...)` raises `ConfigError` for unset keys. `Config.database` is the production database; `database_for('sandbox')` is the sibling with `-sandbox` before the suffix, and `active_database` is the one for `plaid.environment`. Sandbox and production data never share a file. Secrets come only from environment variables: `SECRETS` maps each name to its variable, `secret_is_set(name, environ)` checks it, and `resolve_secret(name, environ)` returns a `Secret` or raises `SecretError` naming the variable. `render_config` produces the TOML for `goldman config show`. |
| [`app/logging.py`](../src/goldman/app/logging.py) | `configure_logging(level)`: one stderr handler with `RedactingFilter`, which renders each record's message, traceback, and stack and runs them through `redact()`. |
| [`app/cli.py`](../src/goldman/app/cli.py) | The typer app. The root callback takes `--config` and `--log-level`, configures logging, and stores a `State` in `ctx.obj`; commands load config with `load_or_exit(ctx)`, which turns a `GoldmanError` into `error: ...` on stderr and exit 1. |
| [`app/container.py`](../src/goldman/app/container.py) | Builds adapters from `Config`: `build_token_store`, `build_plaid_gateway` (calls `require` and `resolve_secret`; imports the Plaid SDK lazily because it takes about a second), `build_clock`, `build_database` (migrates both environments' databases and returns `config.active_database`'s), `database_paths(config)` (production, then sandbox), `migrate_database(path)`. |
| [`app/db_cli.py`](../src/goldman/app/db_cli.py) | `goldman db migrate`, `backup`, `path`, `shell`. `backup` uses `adapters.sqlite.backup_database` (SQLite's online backup into a new `0600` file) and `prune_backups`, which only touches files named `<stem>-YYYYMMDD-HHMMSS<suffix>`. |
| [`core/recurring.py`](../src/goldman/core/recurring.py), [`app/recurring_cli.py`](../src/goldman/app/recurring_cli.py) | `goldman recurring`. `core/recurring.py` is pure: `monthly_amount` (frequency → per-month, half-even rounding), `select` (outflows or inflows, current or all, largest first), `monthly_total`. The CLI asks Plaid per Item for the accounts in the database and prints; nothing is stored. |
| [`app/doctor.py`](../src/goldman/app/doctor.py), [`app/doctor_cli.py`](../src/goldman/app/doctor_cli.py) | `goldman doctor`. `doctor.py` holds the checks as pure functions returning `Check(name, Status, detail)`; network checks take a callable (`check_service`) so tests need no network. `doctor_cli.run_checks` wires them to the container: `SmtpNotifier.check()` (connect, STARTTLS, login, no mail) and `PubSubMessageSource.check()` (`test_iam_permissions` for `pubsub.subscriptions.consume`, which also reports a missing subscription as `NotFound`; no `get_subscription`, since `goldman-home` lacks `pubsub.subscriptions.get`; no pull). To add a check: write the function, append it in `run_checks`, add a row to the user guide table. |
| [`app/budget_cli.py`](../src/goldman/app/budget_cli.py) | `goldman budget …`. Each command parses its input (bad input is `typer.BadParameter`, exit 2), then calls `_run(ctx, action)`, which builds the database and clock and turns a `GoldmanError` into exit 1. All logic lives in `core/budgets.py`; the CLI only formats. |
| [`app/sync_cli.py`](../src/goldman/app/sync_cli.py) | `goldman sync` (maps each `TokenEntry` of the configured environment to a `LinkedItem` with `linked_item`, calls `sync_items`, prints one summary line per Item, classifies, checks alerts, exits 1 if any Item or alert send failed) and `goldman transactions`. |
| [`app/alerts_cli.py`](../src/goldman/app/alerts_cli.py) | `goldman alerts check|list|test`, and `check_alerts(config, db, clock, dry_run=, quiet=) -> AlertCheck`, which `sync`, `categorize`, `review`, and `reclassify` call after they change data. See [Alerts](#alerts). |
| [`app/items_cli.py`](../src/goldman/app/items_cli.py) | `goldman items set-webhook` (`PlaidGateway.update_webhook` per Item with `plaid.webhook_url`; continues past failures, exits 1 if any) and `fire-webhook` (sandbox only, `sandbox_fire_webhook` with a `TRANSACTIONS` code). Items come from the token store for the configured environment; unknown ids fail before any Plaid call. |
| [`app/listen.py`](../src/goldman/app/listen.py) | `Listener`, the `goldman listen` loop, over a `ListenHandler` protocol (`sync`, `after_sync`, `set_item_status`, `linked_items`). No goldman wiring: tests drive it with `FakeMessageSource` and `FakeListenHandler`. See [Listen loop](#listen-loop). |
| [`app/listen_cli.py`](../src/goldman/app/listen_cli.py) | `GoldmanListenHandler` (token store, `sync_item`, `classify_synced`, `check_alerts`, Item-status emails through `send_once`) and the `listen` command (signal handlers, INFO logging unless `--log-level` was given). |
| [`app/tui/`](../src/goldman/app/tui/) | `goldman` and `goldman tui`; see [TUI](#tui). |
| [`app/output.py`](../src/goldman/app/output.py) | `table(headers, rows, right=)` prints a rich table on a TTY and aligned plain text otherwise; `print_json`. |
| [`app/link/`](../src/goldman/app/link/) | `goldman link`; see [Link server](#link-server). |

Why secrets register themselves: adapters (for example the token store) build `Secret`s but must not import `app`. Putting the registry in `core/secrets.py` means any `Secret`, created in any layer, is redacted from logs without extra wiring.

Later phases add classification and the rest; see the plan for the design decisions and their reasons.

### Database

Domain code talks to storage only through the protocols in `core/repositories.py`:

```python
db = container.build_database(config)  # SqliteDatabase; tests use InMemoryDatabase()
with db.unit_of_work() as uow:  # one BEGIN IMMEDIATE transaction
    uow.items.upsert(item)
    uow.sync_cursors.set(cursor)
    uow.commit()  # without this, leaving the block rolls back
rows = db.analytics().budget_status(period)  # read-only, committed data
```

Unit-of-work rules (the conformance suite checks them):

- `commit()` ends the unit of work; using it afterwards (or after the block) raises `RepositoryError`. Open a new one for the next step: Phase 7's send-once protocol is claim (commit), send, mark sent (commit), in two units of work.
- Writers are serialized. SQLite takes the write lock at `BEGIN IMMEDIATE`, so `busy_timeout` (5 s) applies and a second writer waits instead of failing with a deadlock; after 5 s it raises `RepositoryError('... busy ...')`. Never call Plaid, Jev, or SMTP inside a unit of work.
- Readers never block: WAL mode, and `AnalyticsRepository` uses its own short connection per query outside any write transaction.
- Errors: a missing parent record raises `NotFoundError`, a unique-key clash `DuplicateError` (both `RepositoryError`). SQLite's `IntegrityError` is translated in `translate_errors`, without statement parameters.

Each `SqliteUnitOfWork` opens its own connection on entry and closes it on exit, so a `SqliteDatabase` is safe to share between threads.

Schema (`migrations/001_initial.sql`; all tables `STRICT`):

| Table | Key columns and rules |
|---|---|
| `items` | `item_id` PK, `status` (`ok`, `login_required`, `pending_disconnect`, `removed`), `source` (migration 006: `plaid`, the default, or `amazon`). No secrets. |
| `accounts` | `account_id` PK, `item_id` FK, `retired_at`. |
| `transactions` | `transaction_id` PK, `account_id` FK, `lineage_id`, `amount_cents` (positive = in) and `currency`, `period_date` (authorized date, else date; stored so SQL can filter on it), `removed_at` (soft delete). `upsert` keeps `first_seen_at`. |
| `categories` | The budget categories: `category_id` PK, `name` UNIQUE `COLLATE NOCASE`, `counts_toward_spend`, `archived_at`. (`description` is a leftover of migration 003; the hint for Jev now lives on `transaction_categories`.) |
| `transaction_categories` | (migration 008) `transaction_category_id` PK, `name` UNIQUE `COLLATE NOCASE`, `budget_category_id` FK to `categories` (NOT NULL: spend is counted there), `description` (a hint for Jev), `archived_at`. |
| `budgets` | `budget_id` PK, `category_id` FK, `period_kind`, `cap_cents` (NULL ends the budget; otherwise > 0), `currency`, `effective_from`, `thresholds_json`. |
| `classifications` | `id` PK, `transaction_id` FK, `transaction_category_id` FK to `transaction_categories` (NULL = needs review: the classifier failed), `source`, `is_current`; a partial unique index allows one current row per transaction. |
| `rules` | `rule_id` PK, `priority`, `field`, `pattern`, `match_kind`, `min_cents`/`max_cents` and `currency` (bounds on spend), `transaction_category_id` FK, `created_from`, `enabled`. |
| `transaction_links` | (migration 006) `detail_id` PK and FK, `settlement_id` FK (indexed), `method` (`auto`, `manual`), `confidence`, `created_at`; a transaction can't link to itself. |
| `sync_cursors` | `item_id` PK and FK, `cursor`, `last_synced_at`. |
| `balance_snapshots` | (migration 005) `snapshot_id` PK, `account_id` FK, `taken_at`, `current_cents`, `available_cents`, `limit_cents` (each nullable, as Plaid reports them: on credit and loan accounts `current` is what is owed, positive), `currency`. Insert-only; one row per live account per sync. Index on (`account_id`, `taken_at`). |
| `sent_log` | UNIQUE(`kind`, `period_start`, `category_id`, `threshold`, `subject_id`), all `TEXT NOT NULL` with `''` for "not applicable", because SQLite treats NULLs in a unique key as distinct. `status` `claimed`/`sent`. |

Values: money is `INTEGER` cents; calendar days are `YYYY-MM-DD` text; timestamps are UTC ISO 8601 with microseconds (`mappers.ts`), so they compare correctly as text. Domain timestamps come back in UTC.

A budget version applies to a whole period when its `effective_from <= period.start`; the latest such version (higher `budget_id` breaks ties) is in effect, whatever its `period_kind`. `BudgetRepository.in_effect` returns it, and callers decide what a version of another kind means; `budget_status` shows only versions whose kind matches the period.

Views (`migrations/002_views.sql`) are the contract for outside tools and are documented for users in [Querying your data](user-guide.md#querying-your-data): `v_transactions`, `v_spend_by_category_month`, `v_budget_status` (current local month, monthly budgets), `v_review_queue`, and (migration 005) `v_account_balances` (the newest snapshot of each live account, with its institution). Migration 006 redefines `v_transactions` (and, since they read it, `v_spend_by_category_month`, `v_budget_status`, `v_review_queue`) to leave out superseded settlements, keeping every existing column, and adds `v_transaction_links` and the `v_transactions.linked_settlement_id` column. SQLite views can't take parameters, so `SqliteAnalytics` runs parameterized queries over `v_transactions` for arbitrary periods instead of a `v_spend_by_category_period` view.

Two levels of category: classifications and rules point at `transaction_categories`; budgets, alerts, reports, and the analytics group by the budget category a transaction category belongs to. The views do the join (`v_transactions.category_id` is the budget category, `transaction_category_id` the finer one), and Python code uses `budget_categories_by_transaction_category`. Migration 008 rebuilt `classifications` and `rules` (renaming `category_id` to `transaction_category_id`, and `suggested_category_id` to `suggested_transaction_category_id`), gave every existing category a transaction category with the same id, name, and description that belongs to itself, and redefined the views, renaming `v_review_queue`'s suggestion columns and adding `v_spend_by_transaction_category_month`.

Analytics rules (shared by every backend): removed and superseded transactions are left out, a transaction's category is the budget category of its current classification's transaction category, spend is `-amount_cents` (refunds reduce it), categories with `counts_toward_spend = 0` are left out, and unclassified transactions count under `category_id = None` / `unclassified`. Aggregates assume one currency (USD).

Migrations: `migrate(conn)` compares `PRAGMA user_version` with the numbered files and applies each newer one in its own `BEGIN IMMEDIATE` transaction, re-reading the version under the lock, so concurrent processes can't apply one twice. A database newer than the code raises `RepositoryError`. `open_database` migrates on every open.

### Sync

`core/sync.py` `sync_item` for one Item:

1. Read the cursor (a short unit of work).
2. Fetch pages with `gateway.sync_transactions(token, cursor)` until `has_more` is false, with no unit of work open. A transient `PlaidError` is retried on the same page, 3 tries in all, waiting 2 s then 4 s. On `TRANSACTIONS_SYNC_MUTATION_DURING_PAGINATION` the whole fetch starts again from the cursor read in step 1, never the last page's, up to 3 restarts (then `SyncError`). The sandbox raises this for real while it is still loading history.
3. Read balances with `gateway.get_accounts(token)` (`/accounts/get`: the bank's last refresh, cheap, never `/accounts/balance/get`), with the same retries and still no unit of work open. A failure is logged and the sync goes on without balances, since the transactions are worth keeping.
4. Apply everything in **one** unit of work: ensure the `items` row (a good sync clears `login_required`), upsert the accounts from the pages and from step 3 (pages win; `retired_at` is kept), add one `BalanceSnapshot` per live account that reported any balance (every sync, changed or not), apply each page's added, modified, then removed, retire replaced Items, store `next_cursor` (skipped when Plaid returns `''`, which it does before an Item has data), commit. If the stored cursor is no longer the one from step 1 (another sync won the race), nothing is applied and the fetch restarts from the new cursor.

Any error before the commit leaves the old cursor, so a re-run is always safe.

Rules inside step 4:

| Case | What happens |
|---|---|
| Sign | `PlaidTransaction.amount` is already goldman's sign: `Money.from_plaid` in the adapter is the only flip. |
| Added, `pending_transaction_id` set | `lineage_id` = the pending transaction's `lineage_id` if stored, else the pending id itself. The posted one inherits the pending one's current category (`source='inherited'`, same confidence), unless that was "needs review". The pending one is soft-removed if Plaid hasn't removed it. |
| Added or modified, already stored | Fields are replaced; `lineage_id`, `first_seen_at`, and `removed_at` are kept, and classifications are untouched. Counted as modified, unless it was added in the same sync. |
| Modified, not stored | Stored as new. |
| Removed | Soft delete (`removed_at`). Ids goldman never stored are ignored and not counted. |
| Replaced Items (`TokenEntry.replaces`) | The old Item gets `status='removed'` and its accounts `retired_at`. Its transactions dated on or after the new Item's earliest transaction are soft-removed, so the re-downloaded history isn't counted twice; this runs on every sync because a later historical update can move that date earlier. It makes the view change Phase 3 suggested for `v_transactions` unnecessary. |

`sync_items` catches `PlaidError` per Item: `ItemLoginRequiredError` sets `status='login_required'` with the error code in its own unit of work; others are logged. Database errors propagate.

**Plaid fixtures.** `tests/fixtures/plaid/sandbox_sync_initial_*.json` are real sandbox pages (25 transactions each, so there are several), with account ids, transaction ids, and cursors replaced by `acct-N`, `txn-N`, and `cursor-N`, and `request_id` by `req-fixture`. `sync_pending_page.json` and `sync_mixed_page.json` are hand-written: a pending purchase, then the same purchase posted at a different amount (with the pending one removed), a modified pending coffee, and a deposit. To re-record (the recorder links a throwaway sandbox Item and removes it afterwards):

```sh
GOLDMAN_RECORD_FIXTURES=1 PLAID_CLIENT_ID=... PLAID_SECRET=... uv run pytest -m sandbox tests/integration/adapters/test_plaid_sync_sandbox.py
```

Without `GOLDMAN_RECORD_FIXTURES=1` the same test only checks the sync and `/transactions/refresh` against the sandbox.

### Amazon import and transaction links

Amazon is an Item (`amazon`, `source = 'amazon'`) with one account (`amazon-orders`, type `other`, subtype `amazon`); each order line is a `Transaction` in it. Plaid-only paths never see it: sync reads the token store, and the TUI Balances, net worth, status, and `goldman doctor` skip Items whose source isn't Plaid.

`goldman import amazon ZIP` runs `adapters/amazon_export.read_amazon_export` (opens the zip with `zipfile`, never extracts, decodes `utf-8-sig`, returns `OrderExport` with the kept lines and refunds, rows read, and skip counts by reason), then `core/orders.apply_amazon_export` in one unit of work, then classifies the added and changed ids: order lines first, then `core/orders.inherit_refund_categories` gives each new refund the category of its order's lines when they all have the same one (classification source `inherited`), then the classifier sees the refunds that are left.

`Digital Content Orders.csv` is optional (older exports lack it). `_digital` writes one `ExportOrderLine` per `Digital Order Item ID`, summing `Transaction Amount` over its `Price Amount` and `Tax` rows (the tax row is 0.0 in the real data), dated by `Order Date`, with no card and `raw['Digital'] = 'yes'`. Free (0.0) and non-`SUCCESS` items are skipped and counted. Digital lines flow through `AmazonClaims` unchanged: no card makes the claim `unique_only`, so it links only to a single candidate.

| Rule | Value |
|---|---|
| Line id | `amazon:<order id>:<asin>:<n>`; `n` numbers repeats of one ASIN in an order, in file order |
| Refund id | `amazon:refund:<order id>:<date>:<n>` |
| Amount | `-Total Amount` (per line, tax included); refunds are positive |
| Date | ship date; the order date and `pending` until it ships |
| `merchant_name` / `name` | `Amazon` / the product name (a refund: `Refund: <product>`) |
| `raw_json` | the kept columns (no addresses) plus `card_last4`, which reconciliation will match on |
| Re-import | an identical row is untouched (`updated_at` stays), a changed one is updated, nothing is removed |
| Default `--since` | the oldest transaction on any non-Amazon account (`core.orders.default_since`) |

A merchant rule never matches an Amazon account's transactions (`classification._texts` returns the name), so lines reach Jev instead of one rule swallowing them all.

**Links.** `transaction_links` says a settlement (a bank or card charge) is explained by detail transactions (order lines, PayPal payments). A settlement with a link whose detail is not removed is superseded: `v_transactions` and `TransactionRepository.list` leave it out unless `TransactionFilter(include_superseded=True)`. A link to a removed detail is ignored, and removing the link restores the settlement. `TransactionLinkRepository` (`uow.links`) has `add` (replaces the detail's link), `remove`, `for_detail`, `for_settlement`, `settlements_with_links`, `reject`, and `rejected_for`. `core/reconcile.py` creates them (next section); the plumbing is also tested with hand-made ones (`tests/integration/conformance/test_links.py`).

### Reconciliation

`core/reconcile.py` links details to the settlement that paid for them. It is source-agnostic: a `ClaimSource` (`handles(account)`, `claims_from(details)`, `looks_like(txn)`) turns unlinked detail transactions into `Claim`s (detail ids, signed `total`, `on` date, a `window` of day offsets, optional `card_last4`, an optional `group`, `unique_only`). `AmazonClaims` and `PayPalClaims` are the sources (`DEFAULT_SOURCES`); a new source adds a class and the matcher doesn't change. `PayPalClaims.handles` is the Plaid subtype check (`account.subtype == 'paypal'`): each transaction on such an account is its own one-transaction claim with no card, so any non-detail account can match it. `looks_like` is a PayPal marker (`PAYPAL` in the merchant or name, or `payment_meta.payment_processor` of `PayPal` in `raw_json`) and breaks date ties.

`reconcile(uow, clock, sources, since=)` writes `auto` links into the unit of work (the caller commits); `reconcile_database(db, clock, ..., dry_run=)` wraps it. It returns a `ReconcileResult` with ids, amounts, and dates only.

| Rule | Value |
|---|---|
| Candidate settlement | a posted, live transaction on an account that is not a detail account (the Amazon account, or Plaid subtype `paypal`), not already a settlement or a detail |
| Match | `amount == claim.total` (exact, same currency), on the account whose `mask` is the claim's `card_last4` when it has one, `claim.window[0] <= period_date - claim.on <= claim.window[1]` |
| Windows (named constants) | `AMAZON_WINDOW = (-5, 3)`, `AMAZON_REFUND_WINDOW = (-3, 10)`, `PAYPAL_WINDOW = (-2, 5)` |
| Rejections | a pair in `transaction_link_rejections` is never offered for a claim containing that detail; the claim is still reported unmatched |
| Ranking of several candidates | nearest date, then `looks_like`; a tie that remains is reported as ambiguous and links nothing. `unique_only` claims (an Amazon shipment with no card, a refund) never rank |
| One charge, one claim | claims run oldest first; a charge that a claim took, or that tied for one, is not offered to another claim (that claim is reported ambiguous) |
| Lump | unmatched claims of one order are retried together as one claim; only an exact sum links |
| Confidence | 1.0 for a single candidate, 0.9 when ranking decided |
| Stale | each run first removes `auto` links whose settlement is gone or no longer equals the sum of its live details; `manual` links are kept and flagged in `stale_manual` |
| Free shipments | a claim whose total is 0 is not made |

`is_superseded(uow, id)` answers "does a live detail link here"; classification skips such transactions (no Jev call), and alerts evaluate large charges over the settlements, skipping their linked details, so one purchase alerts once. Threshold alerts and budgets use `v_transactions`, which already leaves settlements out.

Where it runs: the end of `goldman import amazon`, `classify_synced` (so after `goldman sync` and each `listen` sync, before classifying), and `goldman reconcile`. The manual commands are `goldman reconcile link|unlink` because `goldman link` is Plaid linking. `unlink` of an `auto` link (CLI, or `u` in the TUI via `TuiService.unlink`) records a rejection (migration 007, `transaction_link_rejections`; `uow.links.reject` and `rejected_for`), so the next run does not remake it. A `manual` `links.add` of the pair clears the rejection. `ReconcileResult` splits unmatched claims and charges by `source`; the CLI reports PayPal ones as a count and dollar total. The TUI (`app/tui/service.py`) shows superseded charges (`include_superseded=True`, dimmed, `covers`), marks details (`linked_to`), and offers `unlink`, `link_candidates`/`link`, and `linked_ids` (`u`, `l`, `g`); `only_ids` on `TransactionQuery` is the `g` filter.

Test exports are synthetic: `builders.amazon_export_zip(tmp_path, orders, refunds)` writes a small zip with the real column order. Never put a real export in the repo.

### Classification

`core/classification.py` holds the rules engine and the pipeline; `app/classify_cli.py` is the CLI over it.

- `rule_matches(rule, txn, account_name, check_spend=True)`: case-insensitive `exact`/`contains`/`regex` against the field's text (`merchant` falls back to `name`; `plaid_pfc` tries primary and detailed; `account` is the account name). Spend bounds are inclusive and don't match across currencies. Regexes are compiled once (`lru_cache`); `validate_rule` rejects a bad one (`RuleError`) and `add_rule` validates before storing.
- `classify(txn, account, rules, classifier, categories, now)` (`categories` are every non-archived transaction category) decides one transaction and touches nothing. `rules` must already be in `RuleRepository.list()` order. It returns None only when no rule matched and there is no classifier. The classifier's answer (its most probable transaction category) is always kept, whatever its confidence. A classifier error returns a queued classification (`transaction_category_id=None`, `source='jev'`), so a transaction isn't asked about again on every sync.
- `classify_transactions(db, ids, classifier, clock, redo=())` reads in one unit of work, calls the classifier with none open, then writes in a second one that re-checks for a `manual` classification made meanwhile. It skips removed transactions and ones with a current classification, unless that classification's source is in `redo`. `manual` is never replaced. Returns `ClassifySummary(rule, jev, queued, unclassified)`; `describe()` is the `Classified N: ...` line.
- `goldman sync` classifies `new_transaction_ids` and `modified_transaction_ids` after the sync commits. A modified transaction that already has a classification keeps it; reclassifying is `goldman reclassify`. Pending to posted inheritance stays in `core/sync.py` (`source='inherited'`), so the pipeline never asks Jev about it.
- The review queue is `review_queue(uow)` (current transactions whose current classification is missing or has no category, oldest first), not the `v_review_queue` view, which exists for outside tools and has the same rows. `categorize` and `review` use `correct` (a `manual` classification with confidence 1.0) and `rule_for_correction`.
- `init_rules(uow)` seeds `plaid_pfc` rules from `DEFAULT_PFC_SEEDS`, skipping transaction categories that don't exist and rules that already exist.

### Reports and email

- `core/reports.py`: `build_report(period, database) -> ReportData` reads through the analytics and repositories and decides what a report says; it renders nothing. `due_report(kind, today, week_start)` is the period that just ended. Budget lines come from `budget_status` per calendar month and are summed, so a quarterly report adds up its months' caps (and a daily or weekly one shows the month so far). Money in and out are gross sums from transactions, leaving out categories that don't count toward spend (but keeping `income` for money in); `spend` is the analytics net figure, so it can differ from money out when refunds exist.
- `adapters/email.py`: `render_report(report)` fills `templates/email/report.html.j2` (extends `base.html.j2`, inline CSS) and `report.txt.j2` with Jinja (`StrictUndefined`, autoescape for HTML) and returns a `Notification` whose `key` is `SentLogKey('report-<name>', period.start)`. `SmtpNotifier` sends `text/plain` plus `text/html`, STARTTLS with `ssl.create_default_context(cafile=email.ca_file)`, login with `SMTP_PASSWORD`, 30 second timeout; smtplib and OS errors become `NotifierError`.
- `core/notifications.py`: `send_once` claims the key (commit), sends with no unit of work open, then marks it sent (commit). A claim that is `sent` skips; a claim older than `CLAIM_TTL` (30 minutes) is taken over with `reclaim` and sent again (at-least-once); a younger one is left (`IN_PROGRESS`). A `NotifierError` leaves the claim in place. `force_send` backs `--force`.
- Tests: `FakeNotifier` records notifications; `tests/unit/goldman/adapters/test_email.py` snapshots the rendered HTML and text with syrupy (`uv run pytest --snapshot-update` after a deliberate template change, then read the diff) and drives `SmtpNotifier` with a fake `smtplib.SMTP`.
- To add a report section: add a field to `ReportData`, fill it in `build_report`, render it in both templates, and update the snapshots and the user guide.
- `Notification.covers` lists extra keys a message stands for. After a successful send, `send_once` and `force_send` mark the key and every covered key sent (claiming any that aren't in the log; one already sent keeps its `sent_at`). A failed send logs no covered key.

### Alerts

`core/alerts.py` decides; `adapters/email.py` `render_alert` renders (`alert.txt.j2`, `alert.html.j2`); `app/alerts_cli.py` `check_alerts` wires them.

- **Stateless evaluation.** `evaluate_alerts(db, today, thresholds=, single_charge_over=, category_limits=, week_start=)` returns every alert that applies to committed data, sent or not. `unsent(db, alerts, now)` drops those whose key is sent or freshly claimed. `send_alerts(db, notifier, alerts, render, clock)` calls `send_once` for each and stops at the first `NotifierError` (`AlertRun(sent, error, not_sent)`), since the mail server is then probably down. Because evaluation reads the current state, anything not sent is simply found again by the next check: no queue, no retry bookkeeping.
- **Keys** (`sent_log` columns `kind, period_start, category_id, threshold, subject_id`):

  | Alert | Key | Covers |
  |---|---|---|
  | `ThresholdAlert` | `('budget_threshold', period.start, category_id, highest crossed, None)` | the same key for each lower crossed threshold |
  | `ChargeAlert` | `('single_charge', None, None, None, lineage_id)` | none |

  Covering the lower thresholds is what stops a refund-then-spend from re-announcing 50% after 80% went out. The charge key has no limit or category, so reclassifying a charge or changing `single_charge_over` or `alerts.category_limits` never re-alerts it (`limit_for` picks the limit by casefolded category name; `ChargeAlert.limit` records the one that applied), and the posted version of a pending charge shares its lineage key.
- **Threshold math.** `crossed_thresholds(spent, cap, thresholds)` compares `Decimal(str(t)) * cap.cents <= spent.cents`, so 0.7 of $100 is exactly $70. Spend and the budget come from `AnalyticsRepository.budget_status(period)` (pending included, refunds subtracted, the version in effect at the period's start), queried for each `PeriodKind` and each period from `recent_periods`.
- **Recent only.** `RECENT_DAYS = 7`: periods overlapping `[today - 7, today]` and charges with `period_date` in that range. This keeps a new Item's two years of history from alerting.
- **Large charges** (`is_large_charge`): current, same currency as the limit, spend strictly over it, and a category that counts toward spend (no category counts).
- **`check_alerts`** builds the notifier only when something is due, so commands work without email until then. It returns `AlertCheck.OK`, `NOT_CONFIGURED` (notifier couldn't be built: warning), or `FAILED` (a send failed: error). `sync` exits 1 only for `FAILED`; `alerts check` for both; `categorize`, `review`, and `reclassify` ignore it.
- Tests: data-driven cases in `tests/unit/goldman/core/test_alerts.py` (each sequence marks alerts sent and re-evaluates, standing in for the sent log), snapshots in `test_email.py`, CLI and sync wiring in `tests/integration/app/test_alerts_cli.py` and `test_sync_cli.py` `TestSyncAlerts`.
- To add an alert kind: a dataclass with `key`, `covers`, and `keys`; evaluate it in `evaluate_alerts`; add its kind to `ALERT_KINDS` (so `alerts list` shows it); render it in `render_alert`; document it in the user guide's [Alerts](user-guide.md#alerts).

### Link server

`goldman link` runs a Flask app (`app/link/server.py`) with werkzeug's `make_server('127.0.0.1', port, threaded=True)`. The logic lives in `LinkService` (`app/link/service.py`), which the CLI subcommands reuse; Flask only parses requests and renders `templates/link.html`, a single page that loads `https://cdn.plaid.com/link/v2/stable/link-initialize.js`.

| Route | Does |
|---|---|
| `GET /` | The page: Items for the configured environment (never tokens), embedded as escaped JSON. Sets the session cookie. |
| `GET /oauth-return` | Re-opens Link with the last link token and `receivedRedirectUri` (only for `plaid.redirect_uri`). |
| `POST /api/link_token` `{item_id?}` | New link token, or update mode for that Item. Remembers it for `/oauth-return`. |
| `POST /api/duplicates` `{metadata}` | Existing entries at the same institution sharing an account mask (or with no masks recorded). |
| `POST /api/exchange` `{public_token, metadata, replaces?}` | Exchange, **persist first** from Link's metadata, then best-effort `get_item`/`get_institution_name`/`get_accounts` and save again, then remove each replaced Item. If the first save fails, the token is printed once to the terminal (not the page or log) and the response is `500 TOKEN_STORE_FAILED`. |
| `POST /api/update_done` `{item_id}` | After update mode: set `updated_at`, refresh accounts. No exchange: the access token doesn't change. |
| `POST /api/remove` `{item_id}` | `/item/remove`, then delete the entry. `ITEM_NOT_FOUND` from Plaid still deletes it; other errors keep it. |
| `POST /api/status` | `get_item` per Item: `ok` or Plaid's error code. |

Errors are `{"error": {"code", "message"}}`: 400 bad body, 403 refused, 404 unknown Item (or one from the other environment), 409 no pending OAuth link, 500 token store, 502 Plaid.

Security checks, all in `create_app`:

- **Host allowlist** (`before_request`): `127.0.0.1:<port>`, `localhost:<port>`, and the host of `plaid.redirect_uri`. Blocks DNS rebinding.
- **Session key**: `secrets.token_urlsafe(16)` per run, printed in the URL as `?k=`. Pages need `k` or the `goldman_link` cookie (HttpOnly, SameSite=Lax, so it survives the OAuth redirect back). `/api/*` needs the `X-Goldman-Key` header; a custom header forces a CORS preflight the app never answers, so other sites can't call it. Compared with `hmac.compare_digest`. The key is wrapped in a `Secret` so log redaction hides it in werkzeug's request lines.
- **Headers**: `Referrer-Policy: no-referrer` (the URL carries the key, and the page loads Plaid's script), `Cache-Control: no-store`, `X-Frame-Options: DENY`, `X-Content-Type-Options: nosniff`.
- **No tokens out**: responses and the page are built from `_item_view`, which has no token field. Tests assert `access-` never appears in any response.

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

### Listen loop

`goldman listen` is one thread running `Listener.step()` until `stop()`:

1. **Pull** up to 50 messages, with a timeout of at most 10 s, shorter when an Item is due or a deadline needs extending sooner. A transient `MessageSourceError` backs off (5 s, doubling to 60 s); a permanent one ends the command with exit 1.
2. **Receive** each message: `parse_webhook`, drop other environments, then `action_for`. `SyncItem` adds the ack id to the Item's held group (`first_seen`, `last_seen`, `deadline`). `SetItemStatus` calls the handler at once and acks if it returns true. Everything else is acked at once.
3. **Extend** groups whose deadline is within 20 s, by 60 s (the subscription's ack deadline).
4. **Sync** each due group: `now ≥ min(last_seen + debounce, first_seen + max_wait)`, and not before `retry_at`. Before each sync, held groups are leased for 300 s, so a slow sync doesn't let any message redeliver. Then `handler.sync(item_id)`:

   | Outcome | Ack | Then |
   |---|---|---|
   | `SYNCED` | yes, after the handler returns (the sync has committed) | the result goes to `after_sync` (classify, then `check_alerts`), once per step |
   | `SKIPPED` (not linked here, needs a new login) | yes | nothing; a retry wouldn't help |
   | `FAILED` | no | the group stays held, `retry_at` = now + 60 s × 2^(failures−1), at most 30 min |

5. **Idle sync**: with nothing held and no message for 6 hours, sync every `linked_items()`.

`stop()` (SIGTERM or SIGINT) lets the current `handler.sync` finish and ack, starts no other, and `run()` then releases every held message with `extend(ids, 0)` so another run gets it at once.

Why failures hold instead of letting messages redeliver: the usual failures (a locked password store, a Plaid outage) last longer than the 5 deliveries Pub/Sub allows before dead-lettering, which would be about 5 minutes. Held, the webhooks wait as long as needed and the dead-letter queue only collects messages from a `listen` that crashed repeatedly. A webhook carries no data, so even a lost one costs only latency: the next sync of the Item fetches everything since its cursor.

Ack rules, in short: never before the Item's sync commit; always for messages that need no sync; never on shutdown. An ack that fails is logged and the group dropped; Pub/Sub redelivers, and the next sync is a harmless no-op.

`GoldmanListenHandler` reads the token store on every sync (so new Items need no restart) and logs a `TokenStoreError` once until reads work again. Item status: `_record_status` does nothing for a `removed` Item or an unchanged status; otherwise, for `login_required` and `pending_disconnect`, it emails first (`render_item_status`, key `('item_status', today, None, None, '<item_id>:<status>')` through `send_once`) and only then stores the status. A failed send returns false, so the message isn't acked and the email is retried on redelivery; email that isn't configured logs a warning and stores the status anyway.

Tests: the loop in `tests/unit/goldman/app/test_listen.py` (bursts, debounce, max wait, backoff, extensions, leases, shutdown, idle sync), the handler in `test_listen_cli.py`, the command end to end in `tests/integration/app/test_listen_cli.py` (a fake source that sends the process SIGTERM), the adapter in `tests/unit/goldman/adapters/test_pubsub.py`, and one opt-in pull from the real subscription in `tests/integration/adapters/test_pubsub_sandbox.py` (needs `GCP_HOME_KEY`; acks nothing).

### TUI

`app/tui/` is the Textual app that `goldman` (on a terminal) and `goldman tui` open.

| Module | Role |
|---|---|
| `service.py` | `TuiService`: everything the UI reads and writes, over `Database`, with no Textual import. Each method opens its own short unit of work, so no write transaction is held while the user decides. Reads: `budgets`, `transactions(TransactionQuery)`, `balances` (`BalancesView`: a `BalanceRow` per live account, today's `NetWorth`, and the net-worth series), `analytics` (the SQL aggregates plus `core.insights.build_insights` over two years of `Entry`s read through `_entries`), `status`, `categories`, `accounts`. Writes: `set_budget(category, kind, cap_text)` (`budgets.set_budget` with `now=True`); `rule_options(transaction_id, category)` lists the `RuleOption`s the app offers (no rule, exact, contains, exact name); `recategorize(transaction_id, category, rule=None)` calls `classification.correct`, adds the rule, re-runs the rules over the review queue, then calls `on_categorized`. |
| `app.py` | `GoldmanApp(service)`: a `TabbedContent` of four tabs (Budgets, Transactions, Analytics, Balances; the Analytics tab holds a second `TabbedContent` of five views), a status line, the filter actions, sorting, and drill-down. `check_action` hides the filter keys off the Transactions tab, the sort keys on the Analytics tab, and `v`/`V` everywhere but Analytics. Sorting is `SortColumn(label, key)` tuples (`BUDGET_COLUMNS`, `TRANSACTION_COLUMNS`, `BALANCE_COLUMNS`) applied by `sort_items` to the rows before they are added, so `self._rows` and `self._statuses` are in display order and cursor row indexes still map to them; headers are rebuilt on every refresh (`sort_labels`) to show the arrow. Analytics and Balances tables record a drill target per row in `self._drills`, which `Enter` turns into a `TransactionQuery` (a Balances row filters by account; `_refresh_analytics` keeps the Balances targets). |
| `render.py` | Pure functions from numbers to `rich.text.Text`: `bar`, `sparkline`, `pace_bar`, and the summary strip, projection, split, year-over-year, and calendar panels. |
| `screens.py` | Modals: `PickScreen` (a list), `PromptScreen` (one line), `HelpScreen`. |
| `launch.py` | `build_app(config)` wires the real database, clock, and `on_categorized`, which runs `check_alerts` with its output captured so nothing prints over the screen. |

Gotchas when changing the app:

- Don't name an attribute `query` on the app: it is `DOMNode.query`, and replacing it hangs Textual. The filter state is `self.filters`.
- Don't focus a widget from a `TabbedContent.TabActivated` handler: focusing inside a tab raises the event again, in a loop. Focus after switching tabs in `action_show_tab`.
- Escape `[` in `Static` text as `\[`; Rich reads it as markup.

Tests: `tests/unit/goldman/app/tui/test_service.py` covers the service over `InMemoryDatabase`; `tests/integration/tui/test_app.py` drives the app with `App.run_test()` and `Pilot`, and takes SVG snapshots of each tab at 120×40 (`pytest-textual-snapshot`). Data comes from `tests/fakes/tui.py` (`seeded_service()`) with a `FixedClock`. Textual runs on asyncio, so `pyproject.toml` sets `asyncio_mode = "auto"` (`pytest-asyncio`) and `--allow-unix-socket`; network sockets stay blocked. After an intended layout change, refresh the snapshots and review the diff:

```sh
uv run pytest tests/integration/tui --snapshot-update
```

The screenshot in the README and user guide, `docs/images/tui.svg`, is `app.export_screenshot()` of the Transactions tab with the same seeded data; regenerate it when the layout changes.

## How to make changes

**Add a config key**

1. Add the field with its default to the right dataclass in `src/goldman/app/config.py`.
2. Read it in `load_config` with `t.get('<key>', <default>, <converter>)`; write a converter next to the others if none fits (raise `_Invalid` with a message that completes "`<key>` ...").
3. Add it to the matching list in `render_config`, so `config show` prints it and the output still loads back.
4. Test in `tests/unit/goldman/app/test_config.py`: the default, a loaded value, and an invalid value (add a row to `test_invalid_value_raises_naming_key_and_file`).
5. Document it in the user guide: the example `config.toml` and the [Config keys](user-guide.md#config-keys) table.

**Add a secret**

1. Add `'<name>': '<ENV_VAR>'` to `SECRETS` in `src/goldman/app/config.py`.
2. Get the value with `resolve_secret('<name>', os.environ)` in `app/container.py`; pass the `Secret` along and call `.reveal()` only at the library call that needs the plain value.
3. Add the row to the user guide's [Secrets](user-guide.md#secrets) table.

**Add a CLI command**

1. Add a function decorated with `@app.command()` (or on a sub-app such as `config_app`) in `src/goldman/app/cli.py`, taking `ctx: typer.Context` and calling `load_or_exit(ctx)` for config. A command group with several subcommands gets its own module (like `app/link/cli.py` or `app/budget_cli.py`) and is registered with `app.add_typer`. Build adapters through `app/container.py`, so tests can swap them with `monkeypatch.setattr(container, 'build_plaid_gateway', ...)`.
2. Use `typing.Annotated[..., typer.Option(...)]` for options (ruff's B008 rejects `typer.Option` as a plain default).
3. Test with `typer.testing.CliRunner` and an `env` dict that points `HOME` at `tmp_path` and sets every name in `tests/helpers.py` `CLEARED_ENV` to `None` (see `tests/unit/goldman/app/test_cli.py`). Strip colour with `plain()` before asserting on help text.
4. Document it under [Reference](user-guide.md#reference) in the user guide.

**Change the database schema**

1. Add `src/goldman/adapters/sqlite/migrations/NNN_<what>.sql` with the next number (no gaps; lowercase names). Never edit a migration that has been released: databases already at that version won't rerun it.
2. To change a view, `DROP VIEW` and `CREATE VIEW` it in the new file, and update the views table in the user guide's [Querying your data](user-guide.md#querying-your-data).
3. Update the domain type in `core/models.py`, the mapper pair in `adapters/sqlite/mappers.py` (and its round-trip test), the repository protocol's docstring, `tests/fakes/repositories.py`, and the SQLite repository.
4. Add or change tests in `tests/integration/conformance/`; they run against both backends.
5. Update the schema table in [Database](#database).

**Add a rule field**

1. Add the value to `RuleField` in `core/models.py` and to the `CHECK` on `rules.field` through a new migration (SQLite can't alter a `CHECK`: create a new table, copy, drop, rename).
2. Return the text to match from `_texts` in `core/classification.py`; pass in anything it needs through `rule_matches` (as `account_name` is).
3. Add the choice to `FieldChoice` in `app/classify_cli.py` and the field to the user guide's [Rules](user-guide.md#rules) list.
4. Add cases to `TestRuleMatches` in `tests/unit/goldman/core/test_classification.py`.

**Add a repository method**

1. Write its contract as the docstring in `core/repositories.py`.
2. Write the conformance test first (`tests/integration/conformance/`, using the `db` fixture), then implement it in `tests/fakes/repositories.py` and `adapters/sqlite/repositories.py` until both params pass.

**Add a storage backend**

1. Implement `Database`, `UnitOfWork`, every repository, and `AnalyticsRepository` from `core/repositories.py`.
2. Add a param for it to the `db` fixture in `tests/integration/conformance/conftest.py`. The backend is done when the suite passes unchanged.
3. Provide the same views (names and columns) for outside tools, and choose it in `app/container.py` `build_database`.

## Testing

- Run everything: `uv run pytest`, and the relay's tests with `uv run --directory relay pytest` (see [Webhook relay](#webhook-relay)).
- Unit tests live in `tests/unit/` and mirror `src/`. Each unit gets a `Test<Unit>` class; methods are named `test_<scenario>_<expected result>`.
- Shared scaffolding (fixtures, fakes) lives at the `tests/` root.
- Unit tests never touch the network: `pytest-socket` enforces this through `--disable-socket`.
- Tests that call Plaid sandbox or GCP carry `@pytest.mark.sandbox` (and `@pytest.mark.enable_socket`) and are skipped by default. Run them with `uv run pytest -m sandbox`. They read credentials like goldman does (`PLAID_CLIENT_ID` and `PLAID_SECRET`) and skip when none are set:

  ```sh
  PLAID_CLIENT_ID=... PLAID_SECRET=... uv run pytest -m sandbox
  ```

- The repository conformance suite (`tests/integration/conformance/`) runs every test once per backend through the parametrized `db` fixture (`memory`, `sqlite`): `uv run pytest -q tests/integration/conformance`. Build records with `tests/builders.py` (`builders.transaction('t1', spend='12.34')` is a $12.34 purchase; `T0` is a fixed instant).
- `InMemoryDatabase` (`tests/fakes/repositories.py`) is the backend for unit tests of domain logic. It copies its state on entry to a unit of work and swaps it in on commit, and serializes units of work with a lock (5 s timeout, then `RepositoryError`), as SQLite does.
- `core/sync.py` is tested in `tests/unit/goldman/core/test_sync.py` over `InMemoryDatabase`, and again on SQLite with the recorded fixtures in `tests/integration/core/test_sync_sqlite.py`.
- Unit tests of SQLite code are pure (`mappers`, migration-name parsing); anything that opens a database, even `:memory:`, is an integration test (`tests/integration/adapters/test_sqlite_database.py`: migrations, pragmas, busy timeout, WAL readers, views).
- Integration tests (`tests/integration/`) use real files in `tmp_path`, the Flask test client with `FakePlaidGateway`, `multiprocessing` for token-store locking, and a throwaway GnuPG keyring and password store (`test_token_store_pass.py`, skipped without `gpg`).
- Token-store tests use `FakeTokenBackend` / `fake_token_store(tmp_path)` (`tests/fakes/token_backend.py`), which keeps the document as a plain file; `PassBackend` unit tests inject a fake gpg through `run=`. CLI tests monkeypatch `container.build_token_store`.
- `FakePlaidGateway` (`tests/fakes/plaid.py`) records every call in `calls` (with `Secret`s revealed, so tests can assert which token was sent), serves Items added with `add_item`, and raises whatever is in `failures[method]`. For `sync_transactions`, `script_pages(token, pages, start=None)` chains pages by cursor, and `script_sync(token, cursor, *answers)` queues pages or `PlaidError`s for one cursor (the last answer repeats). Load JSON fixtures with `adapters.plaid_gateway.sync_page(helpers.plaid_fixture('sync_mixed_page'))`. Fake tokens come from `FAKE_ACCESS_TOKEN` / `fake_access_token(n)`, so `grep -rn "access-" src tests` finds only that constant, the `access-token` config-key test, and `access-` assertions.
- CLI tests set `GOLDMAN_DATABASE` to `tmp_path / 'g.db'`, but with the default environment (sandbox) commands use `g-sandbox.db` beside it; open that one to check what a command wrote.
- Unit tests never read the real clock, `$HOME`, or files outside `tmp_path`. Pass `environ` (with `HOME` and `TZ`) to `load_config`, a `source` to `SystemClock`, and use `FixedClock` elsewhere.
- Secrets in tests are obviously fake (`access-sandbox-00000000-test`). Values must be at least 6 characters to be redacted.
- Coverage: `uv run coverage run -m pytest && uv run coverage report`. Target: `core/` at 95% or more (`--include='src/goldman/core/*'`), overall 85% or more.

## Code conventions

- Python 3.13+, type hints everywhere, single quotes, line length 90.
- Domain types are frozen dataclasses with `slots=True`.
- Money:
  - Never use `float` for money. Use `Money`, which holds signed integer cents (positive = money in).
  - Parse typed amounts with `Money.parse` (rejects more than two decimal places). Convert Plaid amounts only with `Money.from_plaid`, the one place the sign flips.
  - Config amounts are TOML strings (`"250.00"`), never TOML floats.
- Dates and time:
  - Take a `Clock`; never call `datetime.now()` or `date.today()`. `Clock.today()` is the date in the configured zone, not UTC.
  - Periods are half-open `[start, end)`. Weekdays use `date.weekday()` numbering (Monday 0, Sunday 6).
  - Week labels use the ISO week containing the week's Thursday, so Monday-start weeks match ISO exactly and Sunday-start weeks still get distinct labels.
- Imports from `tests.fakes` are first-party (`[tool.ruff.lint.isort]` in `pyproject.toml`).
- Check style before committing:

```sh
uv run ruff check .
uv run ruff format --check .
```

## Configuration and environment

User-facing details (keys, defaults, precedence, secret sources) are in the user guide's [Configuration](user-guide.md#configuration) section. Inspect the effective settings with:

```sh
uv run goldman config show
uv run goldman --config ./dev.toml config show
```

For development, keep a sandbox config outside the repo (or in an ignored path) and export `PLAID_CLIENT_ID` / `PLAID_SECRET` from `pass` (`export PLAID_SECRET="$(pass show plaid/secret_sandbox)"`). `.gitignore` already excludes `token.json`, `*.db`, `.env`, `*.pem`, and `*-key.json`.

## Build, release, and deploy

- The version lives only in `_version.py`. Bump it with `uvx hatch version <major|minor|patch>`, then `uv lock`.
- Work happens on `<type>/<short-kebab-description>` branches, merged to `main` with `git merge --no-ff`. There are no pull requests.
- CI (`.github/workflows/`):
  - `integration.yaml` runs `uv sync --locked`, `ruff check`, `ruff format --check`, and `pytest` on every non-`main` branch and is reusable. Its `relay` job runs `uv sync --locked --directory relay` and the relay's tests. The root `ruff` covers `relay/` (its `pyproject.toml` extends the root ruff config); the root `pytest` doesn't collect it.
  - `release.yaml` runs on push to `main`: it calls integration, then tags `vX.Y.Z` if that tag does not exist. Publishing is a no-op for now.
- Release: branch `chore/release-X.Y.Z` from `main`, bump, commit `Bump version to X.Y.Z`, merge `--no-ff`, push. Never create tags by hand; CI does.
- Deployment to the home server is manual (`uv tool install`, `systemctl --user`); the steps are in the user guide's [Running on a server](user-guide.md#running-on-a-server).
- `deploy/systemd/` holds the user units: `goldman-sync.service` and `.timer`, `goldman-report@.service` (the instance name is the report kind), one `goldman-report-<kind>.timer` per kind, and `goldman-refresh.service` and `.timer` (06:45: `sync --refresh`, `sleep 120`, `sync`; the same secrets and hardening as sync; not enabled by default because the add-on is billed), `goldman-backup.service` and `.timer` (nightly `goldman db backup`; no secrets, so no `pass`), and `goldman-listen.service` (`Type=simple`, `Restart=on-failure` after 30 s, backing off to 15 min with `RestartSteps`/`RestartMaxDelaySec` so a locked store at boot doesn't log every 30 s all day; `TimeoutStopSec=2min` lets a sync finish on stop). Each service sets `PASSWORD_STORE_GPG_OPTS=--pinentry-mode=error` and fills its secrets as env vars from `pass` in `ExecStart`: `/bin/sh -c 'set -e; X="$$(pass show ...)"; export X; exec goldman ...'`. `$$` is systemd's escape for `$`, and `set -e` makes a locked store stop the run before goldman starts. The sync and listen services load `SMTP_PASSWORD` too, because they send alerts; listen also loads `GCP_HOME_KEY`.
- `tests/unit/deploy/systemd/test_units.py` parses the units with configparser, so a typo fails CI. After editing a unit, also run `systemd-analyze verify --user deploy/systemd/*` and `systemd-analyze calendar '<expr>'` locally, since CI may not have systemd.

## Rust build

goldman is being rewritten in Rust on the long-lived branch `rewrite/rust`, following [docs/plans/003-rust-rewrite-plan.md](plans/003-rust-rewrite-plan.md). The Python build stays in production on `main` until the plan's phase 6. Until then both builds live in this tree and CI checks both.

Prerequisites: [rustup](https://rustup.rs/), plus a C compiler, `make`, and `perl` on Linux (SQLite and OpenSSL are built from source, so no `-dev` packages are needed). The first build takes several minutes, mostly OpenSSL. The toolchain is pinned in [rust-toolchain.toml](../rust-toolchain.toml); `rustup toolchain install` in the repo root installs it. Debug builds keep line tables only (`[profile.dev]` in [Cargo.toml](../Cargo.toml)); for a debugger session that needs variables, set `CARGO_PROFILE_DEV_DEBUG=full`.

```sh
cargo build                     # target/debug/goldman
cargo run -- --version          # goldman 0.20.0 (api v1)
cargo run -- config show        # the same output as the Python build
TZ=UTC cargo test --locked      # every Rust test; the parity target skips itself
```

### Layout

```
Cargo.toml               workspace: one version for every crate, shared lints
rust-toolchain.toml      the pinned stable toolchain
clippy.toml              words clippy accepts in docs (SQLite, PayPal)
crates/goldman/
  migrations/            the numbered SQL files, embedded in the binary
  src/main.rs            calls cli::run
  src/cli/               clap commands (mod.rs), `connect` (connect.rs), tables (output.rs);
                         prints results, maps errors to exit codes
  src/client/            the API client: Client, the Transport seam, PinnedTransport and
                         probe (tls.rs), EventStream (sse.rs)
  src/mdns.rs            multicast DNS: the server's Advertisement and the client's browse
  src/config/            Env (environment snapshot), Paths, config.toml loading and rendering,
                         client.rs ([client] and client-token)
  src/secrets.rs         SecretName, Secret, redaction, env-then-pass resolution, GpgPass
  templates/email/       the five minijinja email templates, embedded
  src/domain/            Money, Period, Clock, the records (model.rs), and the operations on
                         them: categories.rs, budgets.rs, classify.rs, notify.rs (send once
                         per sent-log key), alerts.rs, reports.rs (report data),
                         reconcile.rs, recurring.rs, orders.rs (the Amazon import),
                         webhooks.rs (parse one, decide what it asks for), insights.rs
                         (the Analytics view: pace, trends, recurring, anomalies, net worth).
                         No I/O but
                         through Tx and the Classifier and Notifier traits
  src/services/          the outside world: plaid.rs (Plaid, PlaidClient), gpg.rs (Gpg,
                         SystemGpg), tokens.rs (TokenStore over PassBackend), jev.rs
                         (JevClient, a Classifier), email.rs (rendering, and SmtpNotifier, a
                         Notifier), amazon.rs (reads the export zip), pubsub.rs
                         (MessageSource, PubSubClient)
  src/sync.rs            sync_item and sync_items, then classify_synced and check_alerts; it
                         sits outside domain/ because it calls services
  src/storage/           the Database and Tx traits (tx.rs), SqliteDb (sqlite.rs),
                         MemoryDb (memory.rs), connect, migrate
  src/server/            `goldman server`: mod.rs (RunningServer, run), api.rs (the router,
                         device-token middleware, version headers, JSON errors), devices.rs
                         (DeviceStore), tls.rs (the self-signed certificate)
  src/logging.rs         tracing to stderr through the redactor
  src/error.rs           the one Error enum
  tests/                 integration tests, one file per seam (see Testing below)
scripts/make-db-fixtures.py   rebuilds tests/fixtures/python-db from the Python migrations
scripts/make-fixture-db.py    rebuilds tests/fixtures/fixture-db through the Python repositories
scripts/domain-snapshot.py    prints what the Python domain code computes from a database
scripts/sync-snapshot.py      rebuilds tests/fixtures/sync-parity/expected.json with the Python sync
scripts/email-snapshot.py     rebuilds tests/fixtures/email/expected.json with the Python renderer
scripts/amazon-snapshot.py    rebuilds tests/fixtures/amazon/expected.json with the Python importer
```

Phase 7 adds `ui/` beside these. Each module has a small public interface; the rest stays private.

### Design rules

- Behaviour, inputs, and outputs match the Python build (the plan's compatibility contract). The code doesn't: read the Python and its tests to learn what a feature does, then write idiomatic Rust.
- Nothing reads the process environment or the clock directly. Code takes an `Env` (built once in `main.rs` by `Env::from_process`) and a `Clock`, so tests build both by hand.
- One error type, `goldman::Error`. Its variants match the Python error kinds, and messages are worded as the Python build worded them (`quote` gives Python's `repr` quoting). The CLI prints `error: <message>` and exits 1; clap usage errors exit 2.
- Storage is one trait, `storage::Tx`: an atomic transaction with a method per read or write (`upsert_item`, `insert_budget`, `budget_status`, …), each documented with its contract. `Database::begin` starts one; dropping it without `commit` rolls back. Two backends implement it: `SqliteDb` (`BEGIN IMMEDIATE` on a fresh connection) and `MemoryDb` (a copy of the state under a lock). Domain operations take `&mut impl Tx`, or `&impl Database` when they must call a service between two transactions (`classify_transactions`).
- Services the domain calls are traits with fakes in the tests: `Classifier` (Jev) and `Notifier` (email). A failed send is `Error::Notifier`, so callers such as `send_alerts` can stop at a mail outage yet still return storage errors.
- Services are blocking (reqwest's blocking client), like the synchronous `Classifier` and `Notifier`; the server will call them on blocking threads. `PubSubClient` holds a one-thread tokio runtime of its own, because `google-cloud-auth` is async. No transaction is open during a network call.
- `sync_item` fetches every page, then applies them and the new cursor in one transaction, so a failed sync changes nothing and can be run again. Retries wait through a `sleep` the caller passes in.
- Records with a local id (`Category`, `Budget`, `Rule`, `Classification`, …) carry it in `id`; an `insert_*` method assigns it and ignores the one given, so build new records with `id: 0`.
- SQLite text formats match the Python build's: timestamps are UTC with microseconds and `+00:00` (`storage::ts`), budget thresholds are written as Python's `json.dumps` wrote them (`[0.5, 1.0]`), and sent-log thresholds as Python's `repr(float)` (`domain::python_float`).
- Money is `i64` cents plus a `Currency`. Adding or subtracting across currencies is a bug and panics, and `Money` is `PartialOrd` but not `Ord`.
- `[secrets]` in `config.toml` may only name pass entries (`plaid-secret = "pass:plaid/secret"`). Any other value there, or any secret-looking key elsewhere, is refused without echoing the value. Only the first line of a pass entry counts, except for `gcp-home-key`, a multi-line JSON key.
- `[server]` and `[schedule]` are used by `goldman server`, `[client]` by every other command (see [Client](#client)). `plaid.redirect_uri` still loads, with a warning, because OAuth redirects are dropped.

### Testing

Tests are in four targets under `crates/goldman/tests/` (each is one binary; a directory's `main.rs` only declares its files):

| Target | Run with | What it is |
|---|---|---|
| `unit/` | `cargo test --locked --test unit` | Unit tests. They read and write no disk and no network (loopback and subprocesses included) and fake every system boundary. About 780 tests, a few seconds. |
| `guard.rs` | `cargo test --locked --test guard` | Fails the build when a file in `unit/`, `fakes/`, or `cases/` mentions `std::fs`, `tokio::fs`, `std::net`, `tokio::net`, `std::process`, `tokio::process`, `tempfile`, `reqwest`, `rusqlite`, `SqliteDb`, `TcpListener`, `TcpStream`, or `Command::new` (comment lines are skipped). |
| `integration/` | `cargo test --locked --test integration` | Real SQLite files, TLS and SSE, loopback HTTP and SMTP, file locks, gpg, the `goldman` binary, and the server over a socket. Never counted as unit tests. |
| `parity/` | `GOLDMAN_DIFF_PY=$PWD/.venv/bin/goldman cargo test --locked --test parity` | Differential tests against the Python build (see below). They skip themselves without `GOLDMAN_DIFF_PY`. Removed with the Python code. |
| `sandbox.rs` | `cargo test --locked --test sandbox -- --ignored` | The real Plaid sandbox, Jev, and Pub/Sub; ignored unless asked for. |

**Seams.** Code that touches the outside world takes a trait from [`goldman::system`](../crates/goldman/src/system/mod.rs): `Fs`, `Locks`, `Random`, `Sleeper`, `HttpTransport`, `SmtpClient`, plus `Clock` from `domain`. Constructors keep real defaults (`new()`) and have a `with_system`/`with_transport` form that takes fakes. The API is generic over its database (`AppState<D: Store>`), and what it does to the database file (path, migrate, backup) goes through `Maintenance`. To add a seam: define the narrowest trait that the code needs, give it an `Os*` implementation, add a fake to `tests/fakes/`, and write the unit tests over the fake. Keep one integration test that uses the real implementation.

**Support code** (shared by the targets; the guard scans `fakes/` and `cases/`, not `harness/`):

- `tests/fakes/`: `MemFs`, `MemLocks`, `SeqRandom`, `FakeSleeper`, `FakeHttp`, `MemoryMail`, the fake Plaid and services, in-memory Amazon export zips (`amazon.rs`), `api.rs`, which runs the real router over `MemoryDb` with no socket (`Api::start()`, `get`, `put`, `post`, `delete`, `send`, `events`), and `remote.rs`: `ScriptedTransport` (canned answers for the client) and `RouterRemote`, the CLI's `Remote` over that router.
- `tests/harness/`: real loopback servers (`mock_http`, `fake_smtp`) and the Amazon zip writer, for integration tests.
- `tests/support/`: builders (`item`, `account`, `txn`, `seed_category`, ...), `FakeNotifier`, and `dump.rs` (every table, for parity).
- `tests/cases/`: the backend cases (storage, sync, notify, ...), included by both `unit` and `integration`. Each target defines `backend_cases!` in its own `backends.rs`: `unit` runs them on `MemoryDb`, `integration` on a SQLite file in a temporary directory. `unit_only!` keeps the plain unit tests in `unit` and drops them in `integration`. Run one backend's cases with a filter such as `cargo test --test unit cases::`.

**Adding a test.** If it needs no real disk, socket, process, or database file, it is a unit test: put it in `tests/unit/` under the module that matches `src/`, using the fakes. Otherwise it goes in `tests/integration/`. If you reach for `tempfile` in a unit test, the code under test needs a seam.

The sandbox tests call real services with real credentials from the environment (`PLAID_CLIENT_ID`, `PLAID_SECRET` with the sandbox secret, `TYPESAFE_API_KEY`, `GCP_HOME_KEY`). A test whose variables are unset passes and says it was skipped. The Pub/Sub one acknowledges nothing.

```sh
cargo test --locked --test sandbox -- --ignored --nocapture
```

Every test pins its environment: it builds an `Env`, uses a temporary home, and passes `TZ=UTC` and `LC_ALL=C` to any process it starts.

**Python-built databases.** `tests/fixtures/python-db/vNN.sql` is a dump of a database the Python migrations built up to version NN, with rows seeded at version 1. `tests/integration/storage.rs` loads each one, migrates it with the Rust code, and requires the schema and every row to equal the Python-migrated v9. After adding or changing a migration, copy it into `crates/goldman/migrations/`, list it in `MIGRATIONS` in `src/storage/mod.rs`, and regenerate the dumps:

```sh
uv run python scripts/make-db-fixtures.py
```

A test fails if a file in `migrations/` is missing from `MIGRATIONS`, or if a Rust copy differs from the Python one.

**Differential harness.** `tests/parity/diff.rs` runs each case's command line through the Python CLI and the Rust CLI with the same clean environment and fixture configs (`tests/fixtures/diff/`). Exit codes must match, and stdout and stderr must match byte for byte, except in help and usage-error cases. It runs only when `GOLDMAN_DIFF_PY` names the Python executable:

```sh
uv sync
GOLDMAN_DIFF_PY=$PWD/.venv/bin/goldman cargo test --locked --test parity diff::
```

To add a case, add an entry to `CASES`. Use `normalize` only for differences the plan makes on purpose, such as `(api v1)` in `--version`.

The cases that read records (`DB_CASES`) run Python over a copy of the fixture database and the Rust CLI connected to a `goldman server` (loopback, pinned TLS) over another copy. The server's config turns off the timed jobs; sync can't be turned off, but every job fails before reaching a service, because the environment is cleared and the home is temporary.

`python_and_rust_print_the_same_from_a_copy_of_a_real_database` does the same over copies of a real database, with command lines built from its data: every budget category's history, every account by id and by name, `rules test` on recent merchants, `--since` windows, and budget status and reports for periods counted back from the newest transaction (or `GOLDMAN_PARITY_TODAY`). The names stay out of the source, so none is committed. It runs only on request, never in CI. `GOLDMAN_PARITY_CONFIG` names the `config.toml` whose `timezone`, `week_start`, and `[alerts]` to use (nothing else is copied, so no secret, token store, subscription, or mail server reaches either build); when that file sets no `timezone`, which means the machine's zone, set `GOLDMAN_PARITY_TZ`:

```sh
GOLDMAN_PARITY_DB=~/.local/share/goldman/goldman.db \
GOLDMAN_PARITY_CONFIG=~/.config/goldman/config.toml GOLDMAN_PARITY_TZ=America/New_York \
GOLDMAN_DIFF_PY=$PWD/.venv/bin/goldman cargo test --locked --test parity diff::python_and_rust_print_the_same_from_a_copy
```

**Domain parity.** Until the CLI reads the database (phase 5), parity with the Python build is checked one level down. `scripts/domain-snapshot.py DATABASE DAY` prints, as JSON, what the Python domain code computes: the review queue, current budgets, spend, budget status and trend, every report (due and so far), the insights of four periods, net worth now and over time, alerts, and a reconciliation dry run. `tests/parity/parity.rs` builds the same JSON with the Rust code and compares, naming each difference by its path.

- The fixture, `tests/fixtures/fixture-db/goldman.sql`, is built through the Python repositories with rows in every table and the edge cases the domain code treats specially; `expected.json` is its snapshot as of 2026-11-22. This runs in every `cargo test`. After changing the snapshot or the schema, regenerate both with `uv run python scripts/make-fixture-db.py`.
- A copy of a real database: set `GOLDMAN_PARITY_DB` to it and `GOLDMAN_DIFF_PY` to the Python `goldman` in a virtualenv (its sibling `python` runs the script). The test copies the database twice with `VACUUM INTO` through a read-only connection, one copy for each build, so the original is never written. `GOLDMAN_PARITY_TODAY` sets the day; the default is today in UTC.

```sh
GOLDMAN_PARITY_DB=~/.local/share/goldman/goldman.db \
GOLDMAN_DIFF_PY=$PWD/.venv/bin/goldman cargo test --locked --test parity parity::
```

**Sync parity.** `tests/fixtures/sync-parity/scenario.json` is a list of syncs, each with Plaid's answers and a fixed time: the recorded sandbox pages, pending to posted with an inherited category, modified and removed transactions, a replaced Item, Items that need a new login, and a failed `/accounts/get`. `scripts/sync-snapshot.py` runs it through the Python sync, each answer parsed by the Python gateway, and writes every table to `expected.json`; `tests/parity/sync_parity.rs` does the same with the Rust code and compares row by row. After changing the scenario or the schema:

```sh
uv run python scripts/sync-snapshot.py
```

**Email and Amazon parity.** The same arrangement for the two other places where output must equal Python's. `tests/fixtures/email/scenario.json` holds reports, alerts, and Item statuses with awkward names; the rendered subject, text, and HTML must match byte for byte. `tests/fixtures/amazon/*.csv` is an export with the format's quirks; every table must match after importing it. After changing a fixture or the Python code:

```sh
PYTHONPATH=. uv run python scripts/email-snapshot.py
uv run python scripts/amazon-snapshot.py
```

### Server

`goldman server` (hidden alias `listen`) serves HTTPS on `[server] bind` and `port`, by default `0.0.0.0:24443`. The files live in the data directory (`~/.local/share/goldman`):

| File | What |
|---|---|
| `server-cert.pem`, `server-key.pem` | A self-signed certificate (ECDSA P-256, naming `localhost`, the hostname, and the machine's addresses when it was made) and its key, mode 0600. Made on first start and never regenerated by the server, because clients pin its SHA-256 fingerprint. To change it, delete both files and re-connect every client. |
| `devices.json`, `devices.lock` | The device tokens: name, SHA-256 hash of the token, creation time. Mode 0600. Read on every request, so `server token revoke` works on a running server. The database isn't used, so the Python build, which refuses a newer schema, still works on it. |

Unless it is bound to a loopback address, the server advertises itself with multicast DNS as `_goldman._tcp.local.` (instance name: the hostname; TXT `version`), so `goldman connect` can find it. A failure to advertise is a warning; clients can still be given the URL.

TLS is 1.3 only, with no client certificates. `goldman server token add NAME` prints a token (64 hex digits, 256 random bits) once; clients send it as `Authorization: Bearer <token>`. `token list` and `token revoke NAME` manage them. `SIGTERM` or Ctrl-C stops the server after in-flight requests finish (10 s at most).

**API.** JSON under `/api/v1`. Every response, errors included, carries `X-Goldman-Version` (the app version) and `X-Goldman-Api-Version`. Every path needs a token, so an unknown path without one is a 401. The code is in `crates/goldman/src/server/api/`, one file per group of endpoints; `tests/unit/server/api.rs` calls each in-process and `tests/integration/api.rs` covers TLS, tokens, and the event stream.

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
| `GET /status` | `{"last_sync": [{"institution", "last_synced_at"}], "attention": [Item], "review_count"}` |
| `GET /items` | Every Item, removed ones too. |
| `GET /accounts?include_retired=` | Accounts by id. |
| `GET /categories?include_archived=` | Budget categories by name. |
| `GET /transaction-categories?include_archived=` | Transaction categories by name; each names its `budget_category_id`. |
| `GET /budgets?kind=&date=` | `[{"category", "budget", "spent", "remaining", "fraction"}]` for the budgets of one kind. |
| `GET /budgets/history?category=` | Every version of the category's budget, oldest first. |
| `GET /transactions` | Rows `{"transaction", "account_name", "category", "source", "budget_category", "is_detail", "linked_to", "covers"}`, newest first. Filters: `text` (merchant or description, ignoring case), `category_id` (a budget category), `account_id`, `since` and `until` (inclusive days), `review_only`, `only_ids` (comma-separated), `limit` (default 500). `covers` > 0 means live details pay for the charge: it is superseded, and `review_only` leaves it out. |
| `GET /transactions/{id}/linked` | The transaction, its charge, and that charge's other details. |
| `GET /transactions/{id}/link-candidates?limit=` | Charges within 10 days that a detail could be linked to: same amount first, then nearest. |
| `GET /transactions/{id}/rule-options?category_id=` | `[{"label", "rule"}]`, "No rule" first: the rules worth offering after a correction. |
| `GET /analytics?kind=&date=` | `{"period", "by_category", "trend", "merchants", "insights"}` for the Analytics view. |
| `GET /balances` | `{"rows", "net_worth", "series"}`: each live account with its newest balance and what it adds to net worth. |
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
| `POST /transaction-categories` | `{"name", "budget_category", "hint"?}` |
| `POST /transaction-categories/rename`, `/assign`, `/describe`, `/archive` | `{"old", "new"}`, `{"name", "budget_category"}`, `{"name", "hint"?}`, `{"name"}`. `/assign` answers `{"category", "alerts"}`: moving a category moves its spending, so the server sends the alerts that came due (`alerts` as `/alerts/check` answers; `null` on a server without mail). |
| `POST /rules` | `{"field", "match_kind", "pattern", "category", "priority"?, "min_spend"?, "max_spend"?}` |
| `POST /rules/{id}/enable`, `/disable` | none |
| `PUT /transactions/{id}/category` | `{"category_id" or "category" (an active one, by name), "rule"?, "suggested_rule"?, "classify"?}`; `rule` is `{"field", "match_kind", "pattern"}`, as an entry of `rule-options` has it, and `suggested_rule: true` adds the rule the correction suggests (exact merchant, else exact name) instead. A new rule runs over `classify` (transaction ids), or over the review queue when that is left out; a suggested rule runs over nothing. Answers `{"category", "rule", "also_classified", "alerts"}`: the server sends the alerts the change caused. |
| `PUT /transactions/{id}/link` | `{"settlement_id"}`: a manual link, whatever the amounts. Both transactions must exist (404). |
| `POST /rules/init` | none; a rule for each Plaid category that maps to an existing default transaction category: `{"created": [Rule], "missing": [name]}`. |
| `DELETE /transactions/{id}/link` | Undoes the links of a detail, or of every detail of a charge: `{"removed"}`. An automatic link that is undone is remembered. |
| `POST /reconcile` | `{"since"?, "dry_run"?}`; answers what it linked and what it could not. |
| `POST /import/amazon?since=&all=&dry_run=` | The export zip as the raw request body (up to 256 MiB). Answers `{"rows_read", "skipped": {reason: count}, "since", "applied", "reconciled", "waiting"}`; classifies with Jev when the server has it. |
| `POST /db/migrate` | none; creates every environment's database if needed and migrates it: `{"databases": [{"environment", "path", "before", "after"}]}`. |
| `POST /db/backup` | `{"keep"?, "to"?}` (default 14; `to` is a folder on the server, default `backups/` beside each database); copies each database that exists: `{"backups": [{"path", "copy", "deleted"}]}`. |
| `POST /db/query` | `{"sql"}`: one statement that changes nothing, run on the active database opened read-only (`query_only`, no `ATTACH`, stopped after 30 seconds): `{"columns", "rows", "truncated"}`, at most 10,000 rows. Values are JSON numbers, strings, and nulls; a blob is `"X'hex'"` text. A statement that would change something, more than one statement, or a mistake is 422 with SQLite's words. `db shell` from a client uses it. |
| `GET /db/download` | The active database as `application/octet-stream`: a consistent copy made with SQLite's online backup. `db backup --download FILE` uses it. |

<a id="events"></a>
*Events.* `GET /events` is a Server-Sent Events stream. It starts with `hello`, then sends one event per change, with the type as the SSE event name and `{"type": "..."}` as the data: `budget_changed`, `categories_changed`, `rules_changed`, `categorized`, `link_changed`, `job_finished`. The events carry no data; a client refetches what it shows. A client that falls more than 64 events behind skips ahead, and a stream sends a keep-alive comment while idle. `job_finished` is sent when a scheduled job, a requested sync, or a webhook-driven sync finishes.

*Scheduler.* `server::schedule` replaces the systemd timers. `[schedule]` in `config.toml` takes `sync-every-hours` (default 4, at hours 0, N, 2N, ...), `sync-minute` (15), and local times `"HH:MM"` or `"off"` for `refresh` (06:45), `report-daily` (07:00), `report-weekly` (Monday 07:05), `report-monthly` (the 1st, 07:10), `report-quarterly` (1 Jan/Apr/Jul/Oct, 07:15), `report-annual` (1 Jan, 07:20), and `backup` (03:30). Unknown keys and bad values are errors, all reported together. The server looks at the clock every 5 seconds and runs what is due, one job at a time, on a blocking thread. A run missed while the server was down is not made up. A job that fails in a way that may pass (a locked password store, an unreadable token store, a transient Plaid error) is retried after 1 minute, doubling to 30 minutes, until its next regular time replaces it. `GET /jobs` lists the newest 100 runs (`job`, `started_at`, `finished_at`, `status` of `ok`, `failed`, or `retrying`, and `message`); they are kept in memory.

*Secrets at job time.* `server::services` holds the work behind the jobs and the API (`Services`), and `Backend` is everything that needs a secret or the network: the Plaid client, the token store, the classifier, the mailer. `SystemBackend` resolves secrets each time it is asked, so the server starts with the password store locked and the jobs retry until it opens. Tests use a fake `Backend` (`tests/unit/server/services.rs`). The jobs are `sync` (sync, classify, check alerts), `refresh` (ask Plaid, wait 2 minutes, sync), the five reports (sent once per period), and `backup` (into `backups/` beside the database, keeping 14).

*Webhook loop.* `server::listener` is the hold-until-committed loop the Python `listen` had: it pulls up to 50 messages, holds a `TRANSACTIONS` webhook per Item until it has been quiet for `pubsub.debounce_seconds` (or held `pubsub.max_wait_seconds`), syncs, and acks only after the sync committed. A failed sync keeps its messages and retries after 1 minute, doubling to 30. Held messages' deadlines are extended, an Item status webhook is recorded (and mailed) at once, and with no webhook for 6 hours every Item is synced. On stop it finishes the sync in progress and hands held messages back unacked. `LazyPubSub` connects on first use, so a locked store delays it instead of stopping the server.

*Operations that need secrets.* `POST /sync` (`{"item_id"?, "refresh": bool}`) answers `{"environment", "items": [line], "refresh_errors", "classified", "alerts", "error", "ok"}`; no `items` means nothing is linked, and an unknown `item_id` is 404. `POST /email/test` answers `{"to": [address]}`. `POST /reports/send` (`{"kind", "period_of", "force"}`) answers `{"outcome": "sent"|"already_sent"|"in_progress", "period"}`. `POST /alerts/check` (`{"dry_run": bool}`) answers `{"dry_run", "subjects", "not_sent", "not_configured", "error"}`: what was sent (or would be), and why the rest was not. The CLI prints all of these as the Python build printed them. A locked store or token store is 503 `unavailable`, an unconfigured mailer 422 `not_configured`, a Plaid failure 502 `plaid`, and a mail failure 502 `email`; without secrets at all (a test server) they are 503.

*More operations.* `POST /alerts/test` (a sample alert, tagged `[test]`, not logged; `{"to"}`). `POST /classify` (`{"since": date, "source": "rule"|"jev"}`) runs the rules and Jev again over automatic classifications, then sends the alerts that came due: `{"summary", "alerts"}`; manual and inherited choices stay. `POST /link/token` (`{"item_id"}` for update mode) returns `{"link_token"}`. `POST /link/exchange` (`{"public_token", "metadata", "replaces": [item ids]}`) stores the Item, fills in the institution and accounts from Plaid, and removes the Items it replaces; a lookup that fails is a `warnings` entry and the link stays. If the token store cannot be written, the answer is 503 naming the Item (never the access token); remove that Item at Plaid and link again. `POST /items/webhook` (`{"item_ids": [...]}`, all Items when left out) points webhooks at `plaid.webhook_url`: `{"url", "environment", "items": [{"name", "error"}]}`. `POST /items/{id}/fire-webhook` (`{"code"}`, sandbox only). `GET /recurring?inflows=&all=` asks Plaid on every call and stores nothing; an Item Plaid cannot answer for is an `errors` line, not a failure. `GET /doctor` returns `{"ok", "checks": [{"name", "status", "detail"}]}`; the checks are pure functions in `doctor.rs` over facts the server gathers through the `Backend`.

*Linked Items* (the token store, never the access tokens). `GET /link/items` answers `{"environment", "location", "items": [{"item_id", "environment", "institution_id", "institution_name", "accounts": [{"account_id", "name", "official_name", "mask", "subtype", "kind"}], "linked"}]}`, `linked` being the day in the server's time zone. `POST /link/duplicates` (`{"metadata"}` as Link reports it) answers `{"duplicates": [item]}`: Items at the same institution that share an account mask, or where either side has no masks. `POST /link/update-done` (`{"item_id"}`) refreshes an Item's accounts after Link's update mode: `{"item_id", "warnings"}`. `GET /link/status` asks Plaid about each Item: `{"items": [{"item_id", "status"}]}`, `status` being `ok` or an error code (the Link page groups the codes into Connected, Needs your login, Bank unavailable, and broken). `DELETE /link/items/{id}` removes the Item at Plaid (one Plaid no longer knows is fine) and from the token store. `POST /link/items/{id}/reset-login` is sandbox only. `POST /link/import?dry_run=` takes a token document (goldman's or the Plaid Quickstart's `tokens.json`) as the raw body and imports the Items the store doesn't hold: `{"location", "skipped", "new": [item], "lookup_skipped", "warnings"}`. It then looks up the details of the new Items of the server's environment; a lookup that fails is a warning, and a locked Plaid secret is `lookup_skipped`.

*Testing the services.* `Services` is generic over the database, and every outside effect (token store, secrets, mail, Pub/Sub, Plaid, the database backup, sleeping) is a `Backend` method, so `tests/unit/server/services.rs` runs on `MemoryDb` and a fake backend with no disk or network.

### Client

Every command but `server` is a client of the API, even on the server's own machine. The CLI reads `[client] url` and `fingerprint` from `config.toml` and the device token from `client-token` beside it (mode 0600); `goldman connect` writes all three. Without them a command fails with "This machine is not connected to a goldman server. Run goldman connect." The one exception is `config show`, which prints the local file as the Python build did until `[client] url` is set, and then the server's configuration (`GET /config`) followed by the client's.

- `client::Client` sends JSON (`get`, `post`, `put`, `delete`, `upload`) with the token, and opens the event stream (`events`, an iterator of `ServerEvent`). An error answer becomes `Error::Api { status, code, message }`, and the CLI prints the message as it prints its own errors.
- Every answer is checked: a server whose `X-Goldman-Api-Version` differs is refused, naming the side to upgrade; a different app version is a one-line note on stderr after the command (`take_notice`).
- `client::PinnedTransport` is blocking reqwest over rustls, TLS 1.3 only, with a certificate verifier that accepts exactly the pinned SHA-256 fingerprint (names and issuers are not checked) and still checks the handshake signature. `client::probe(url)` reads the fingerprint without trusting it, for `connect` to show.
- `connect [URL]` takes `https://HOST:PORT`, `HOST:PORT`, or `HOST` (port 24443). Without a URL it browses mDNS for 3 seconds and offers what it finds, by address. It shows the fingerprint, asks for confirmation and a token, checks the token with `GET /about`, then saves. `[client]` is edited line by line (`config::client::set_server`), so comments and other tables stay; a `[client]` written with dotted keys or as an inline table is left for the user to change.

- `doctor` prints the server's checks (`GET /doctor`), then the client's: `connection` (the URL answers, with the server's versions), `device token` (accepted, and as which device), and `versions` (a warning when the app versions differ). Without a connection only the client's checks run. It exits 1 when any check fails.
- `db shell` opens `sqlite3` on the database when the configured database file is on this machine (the server's own machine), after migrating both environments' databases, as the Python build did. Elsewhere it is a read-only SQL prompt over `POST /db/query`: statements end with `;`, and `.tables`, `.schema [TABLE]`, `.help`, and `.quit` are understood. From a pipe, a refused statement makes the exit status 1.
- `review` walks the queue on a terminal, as the Python build did, and lists it otherwise or with `--list`. Each pick is a `PUT /transactions/{id}/category` with the rule chosen, run over the rest of the queue; a rule the server refuses (422) is reported and the pick is sent again without it. The alerts the picks sent are printed after the summary.
- `link` serves the Link page (`cli/link.rs`) on `127.0.0.1:[link] port`. The page holds no secret: it passes each call on to the server as this device (`/link/token`, `/link/exchange`, `/link/duplicates`, `/link/update-done`, `/link/status`, `DELETE /link/items/{id}`). It answers only requests whose `Host` is `127.0.0.1:PORT` or `localhost:PORT`, and only to the session key printed in the URL (or the cookie the first visit sets); API calls must send the key in `X-Goldman-Key`. The template is `crates/goldman/templates/link/link.html`; it loads Plaid's script from Plaid's CDN. OAuth redirects are not supported. `link list`, `import`, `remove`, and `reset-login` call the `/link/...` endpoints.

**Testing the CLI.** `cli::run_with` takes a `System` (the `Fs`, a `Remote`, a `Host`, the fallback time zone) and a `Console` (stdin, stdout, stderr). `tests/unit/cli/` runs it with `MemFs`, `FakeHost` (which records the shells, pages, and browsers asked for, and keeps the Link page's router so tests can call it), and `RouterRemote`, whose transport hands each request to the real router over `MemoryDb`, so a command's arguments, output, exit code, and API calls are tested without a socket. `tests/integration/client.rs` covers the real transport: the probe, a right and a wrong pin, the event stream, and mDNS (skipped when the machine has no network interface but loopback).

### Checks and CI

`scripts/ci-check.sh` runs the Python checks, then `cargo fmt --all --check`, `cargo clippy --all-targets --all-features --locked -- -D warnings` (pedantic lints, `unsafe_code` forbidden), and `cargo test --locked --test guard --test unit`, then `--test integration`, then the rest (parity, with the harness pointed at `.venv-ci`). The `rust` job in `integration.yaml` runs the same on `ubuntu-latest` and on `windows-latest`, where the harness skips itself.

### Gotchas

- TLS uses rustls with the `aws-lc-rs` provider, which compiles C. Checking the Windows target from Linux (`cargo clippy --target x86_64-pc-windows-gnu`) therefore needs `x86_64-w64-mingw32-gcc`. Without it, point `CC_x86_64_pc_windows_gnu` and `AR_x86_64_pc_windows_gnu` at stub scripts that only create their output files, and use a separate `CARGO_TARGET_DIR`: clippy never links.
- SMTP is the exception to rustls: lettre uses `native-tls` (vendored OpenSSL on Linux, SChannel on Windows). Proton Bridge's certificate is marked as a CA and presented by the server itself, which rustls refuses.
- The email templates in `crates/goldman/templates/email/` are copies of the Python ones, except that dates arrive as text. `services/email.rs` escapes HTML as Jinja does, not as minijinja does by default.
- The Rust build writes `token.json` with non-ASCII characters as UTF-8, where Python wrote `\u` escapes. Both builds read either.
- `MemoryDb` holds its lock for the life of a `Tx`, so beginning a second transaction while one is open deadlocks (on SQLite the second waits for the busy timeout, then fails). Finish one before calling anything that begins another.
- rusqlite's bundled SQLite turns foreign keys on by default, and Python's `sqlite3` doesn't. To load a SQL dump, run `PRAGMA foreign_keys = OFF` first.
- `.gitattributes` keeps `crates/**` at LF on Windows checkouts, because the SQL is embedded with `include_str!` and the fixtures are compared byte for byte.
- Rule regexes use the `regex` crate, which has no look-around or backreferences, unlike Python's `re`. `validate_rule` refuses such a pattern; a stored one is skipped with a warning when classifying. Check the user's rules before the cutover.
- Rules match text ignoring case with `to_lowercase`, where Python used `casefold`; they differ only for a few letters such as `ß`.
- `goldman` and `goldman config` without a subcommand print clap's help, not the Python build's Rich help. The exit codes match (0 and 2).

## GCP infrastructure

The [webhook relay](#webhook-relay) and its queue live in the Google Cloud project `goldman-1npo` (display name `goldman`; the ID `goldman` was taken), region `us-east1`. Relay URL: `https://goldman-relay-532034962511.us-east1.run.app`.

| Resource | Settings |
|---|---|
| Cloud Run service `goldman-relay` | Function `handle_webhook` from `relay/`, base image `python313`, service account `goldman-relay`, public (`--allow-unauthenticated`), at most 2 instances. Env `PLAID_ENV`, `PUBSUB_TOPIC`; secrets `PLAID_CLIENT_ID`, `PLAID_SECRET`. |
| Topic `goldman-plaid` | Verified webhooks. |
| Subscription `goldman-plaid` | Pull, ack deadline 60 s, retention 7 days, dead letters to `goldman-plaid-dlq` after 5 deliveries. `goldman listen` pulls it. |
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
- **Rotate the home key:** `(user)` create a new key into `pass` as in the setup, restart `goldman-listen`, then delete the old one: `gcloud iam service-accounts keys list --iam-account=goldman-home@goldman-1npo.iam.gserviceaccount.com --managed-by=user` and `gcloud iam service-accounts keys delete <key-id> --iam-account=...`.
- **Inspect dead letters:** `gcloud pubsub subscriptions pull goldman-plaid-dlq --limit 5 --project goldman-1npo` (add `--auto-ack` to discard them).

## Gotchas

- Typer colours its help output when `GITHUB_ACTIONS` is set, so CLI tests that assert on help text must strip ANSI codes (use `plain()` from `tests/helpers.py`). Reproduce CI locally with `GITHUB_ACTIONS=true uv run pytest`.
- `uv sync` builds the project, so `README.md` and `src/goldman/` must exist.
- Typer help text is Rich markup: square brackets such as `[default: x]` disappear. Use parentheses.
- `configure_logging` writes to whatever `sys.stderr` is at write time, not at setup, because `CliRunner` and pytest swap `sys.stderr`. It only replaces its own handler, so pytest's capture handlers survive.
- `redact()` skips values under 6 characters (`MIN_REDACT_CHARS`), so very short strings in logs are not mangled. Real secrets are much longer.
- Flask's `request.host` includes the port, and the Link page's host check compares it exactly. An SSH tunnel must use the same port on both ends.
- `import plaid` takes about a second. Keep it out of module-level imports on the CLI path (`app/container.py` imports it inside `build_plaid_gateway`), so `goldman --version` stays fast.
- `flock` locks belong to the open file description, so two threads that each open `token.lock` exclude each other as well as two processes. The Link server is threaded and relies on this.
- SQLite connections use `autocommit=True` (Python 3.12+), not `isolation_level=None`: in the legacy mode `executescript` commits any open transaction first, which would break running a migration inside `BEGIN IMMEDIATE`.
- `COLLATE NOCASE` folds ASCII only, so `Café` and `CAFÉ` are different category names. The in-memory fake folds the same way.
- A `SentLogKey` with `subject_id=''` is the same key as `None`, and an `int` threshold equals the `float` one; `SentLogKey` normalizes both, so the memory and SQLite backends agree.
- After a version bump, `uv run goldman --version` can still print the old version, because the editable install's metadata is stale. Refresh it with `uv sync --reinstall-package goldman`.
- Plaid sandbox can report `HISTORICAL_UPDATE_COMPLETE` for a new Item before any transactions exist, and raises `TRANSACTIONS_SYNC_MUTATION_DURING_PAGINATION` while history is still loading. The sandbox recorder waits for data and restarts; `sync_item` restarts too.
- Amazon's export has quirks the parser handles and the tests reproduce: one row per order *line*; `Total Amount` is per line and includes tax; two timestamps joined by ` and ` in `Ship Date` (the first wins); `Not Available` for unshipped; amounts like `'-0.65'` with literal quotes; a blank `Payment Method Type`; non-USD rows (kept in their own currency); cancelled orders (skipped); and a UTF-8 BOM, which `utf-8-sig` strips. `Digital Content Orders.csv` has two rows per item (`Price Amount` and `Tax`) and about 80 columns including addresses; the charge is the sum of `Transaction Amount`, its `Payment Information` names no card, and only a whitelist of columns is kept.
- PayPal reconciliation facts from real data: Plaid returns a PayPal purchase twice (on the PayPal account and on the card or bank that funded it), the funding charge posts from 2 days before to 5 days after the PayPal date (most within a day), and more than half of PayPal-account transactions (food delivery, rides) have no funding charge in the data at all, so they are the only record and must keep counting. A +6 day window linked one $5.00 payment with two same-amount neighbours that nothing real needed, so the window stops at +5. A claim with no card and several equal-amount payments (the same $5.00 on several days) is the usual source of ambiguity.
- Reconciliation facts from real data: every linked order sat 0 to 4 days before its ship date (inside the `(-5, 3)` window), the card's last four agreed on every link, and a shipment is the unit that matches a charge, not an order. Zero-dollar shipments (gift cards, free items) make no claim. Two orders of the same amount on the same card within the window share candidate charges, so they come out ambiguous rather than guessed.
- `Digital Content Orders.csv` in the export is not imported. Its `Transaction Amount` is positive on some rows, so it may be real spend; see the plan's phase 1 record.
- `~` in config and env paths expands from the `HOME` in the `environ` passed to `load_config`, not the process's, so tests stay inside `tmp_path`.

## LLM prompts

Each prompt assumes the repo root as the working directory.

**Fix a failing test or build**

> Run `uv run pytest -q` and `uv run ruff check .`. Read `docs/developer-guide.md` (Testing, Code conventions). Find the root cause of each failure and fix it without weakening tests. Done means pytest and ruff both pass.

**Add a feature**

> Read `docs/plans/001-plan.md` (Shared context and the relevant phase) and `docs/developer-guide.md`. Work test-first, keep the layer rule, and update `docs/user-guide.md` and this guide. Done means tests, ruff, and docs are all updated.

**Review a change**

> Review `git diff main` for correctness, layer-rule violations, floats used for money, and secrets in code or logs. Report findings with file and line.

**Update docs after a change**

> Read `git diff main`, then update `README.md`, `docs/user-guide.md`, and `docs/developer-guide.md` wherever behavior, setup, or structure changed. Every command shown must be run first.
