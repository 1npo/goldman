# Testing

Run everything CI runs on Linux with `scripts/capped.sh scripts/ci-check.sh`. Run one test by adding its name as a filter: `scripts/capped.sh cargo test --locked --test unit <name>`.

Tests are in five targets under `crates/goldman/tests/` (each is one binary; a directory's `main.rs` only declares its files):

| Target | Run with | What it is |
|---|---|---|
| `unit/` | `cargo test --locked --test unit` | Unit tests. They read and write no disk and no network (loopback and subprocesses included) and fake every system boundary. A few seconds. |
| `guard.rs` | `cargo test --locked --test guard` | Fails the build when a file in `unit/`, `fakes/`, or `cases/` mentions `std::fs`, `tokio::fs`, `std::net`, `tokio::net`, `std::process`, `tokio::process`, `tempfile`, `reqwest`, `rusqlite`, `SqliteDb`, `TcpListener`, `TcpStream`, or `Command::new` (comment lines are skipped). |
| `integration/` | `cargo test --locked --test integration` | Real SQLite files, TLS and SSE, loopback HTTP and SMTP, file locks, gpg, the `goldman` binary, and the server over a socket. Never counted as unit tests. |
| `golden/` | `cargo test --locked --test golden` | Golden tests: goldman's results on fixtures must equal the Python build's, recorded before the cutover (see below). |
| `sandbox.rs` | `cargo test --locked --test sandbox -- --ignored` | The real Plaid sandbox, Jev, and Pub/Sub; ignored unless asked for. |

## Seams

Code that touches the outside world takes a trait from [`goldman::system`](../../crates/goldman/src/system/mod.rs): `Fs`, `Locks`, `Random`, `Sleeper`, `HttpTransport`, `SmtpClient`, plus `Clock` from `domain`. Constructors keep real defaults (`new()`) and have a `with_system`/`with_transport` form that takes fakes. The API is generic over its database (`AppState<D: Store>`), and what it does to the database file (path, migrate, backup) goes through `Maintenance`. To add a seam: define the narrowest trait that the code needs, give it an `Os*` implementation, add a fake to `tests/fakes/`, and write the unit tests over the fake. Keep one integration test that uses the real implementation.

## Support code

Shared by the targets; the guard scans `fakes/` and `cases/`, not `harness/`.

- `tests/fakes/`: `MemFs`, `MemLocks`, `SeqRandom`, `FakeSleeper`, `FakeHttp`, `MemoryMail`, the fake Plaid and services, in-memory Amazon export zips (`amazon.rs`), `api.rs`, which runs the real router over `MemoryDb` with no socket (`Api::start()`, `get`, `put`, `post`, `delete`, `send`, `events`), and `remote.rs`: `ScriptedTransport` (canned answers for the client) and `RouterRemote`, the CLI's `Remote` over that router.
- `tests/harness/`: real loopback servers (`mock_http`, `fake_smtp`) and the Amazon zip writer, for integration tests.
- `tests/support/`: builders (`item`, `account`, `txn`, `seed_category`, ...), `FakeNotifier`, and `dump.rs` (every table, for the golden tests).
- `tests/cases/`: the backend cases (storage, sync, notify, ...), included by both `unit` and `integration`. Each target defines `backend_cases!` in its own `backends.rs`: `unit` runs them on `MemoryDb`, `integration` on a SQLite file in a temporary directory. `unit_only!` keeps the plain unit tests in `unit` and drops them in `integration`. Run one backend's cases with a filter such as `cargo test --test unit cases::`.

## Adding a test

If it needs no real disk, socket, process, or database file, it is a unit test: put it in `tests/unit/` under the module that matches `src/`, using the fakes. Otherwise it goes in `tests/integration/`. If you reach for `tempfile` in a unit test, the code under test needs a seam.

## Sandbox tests

The sandbox tests call real services with real credentials from the environment (`PLAID_CLIENT_ID`, `PLAID_SECRET` with the sandbox secret, `TYPESAFE_API_KEY`, `GCP_HOME_KEY`). A test whose variables are unset passes and says it was skipped. The Pub/Sub one acknowledges nothing.

```sh
cargo test --locked --test sandbox -- --ignored --nocapture
```

Ask before running them: they use the Plaid sandbox and Jev with real keys.

Every test pins its environment: it builds an `Env`, uses a temporary home, and passes `TZ=UTC` and `LC_ALL=C` to any process it starts.

## Databases from the Python build

`tests/fixtures/python-db/vNN.sql` is a dump of a database the Python migrations built up to version NN (1 to 9), with rows seeded at version 1. `tests/integration/storage.rs` loads each one, migrates it, and requires the schema and every row to equal the v9 dump, so a database from any Python release opens. A test also fails if a file in `migrations/` is missing from `MIGRATIONS` in `src/storage/mod.rs`.

## Golden tests

Four places where goldman must give exactly what the Python build gave. Each compares with an `expected.json` the Python code wrote before the cutover; the scripts that wrote them were removed with the Python code, so the files are frozen. Change one only for a deliberate change in behaviour, by hand, and say why in the commit.

| Test | Fixture | Compares |
|---|---|---|
| `golden/domain.rs` | `fixtures/fixture-db/goldman.sql` (built through the Python repositories, rows in every table) | the review queue, budgets, spend, budget status and trend, every report, the insights of four periods, net worth, alerts, and a reconciliation dry run, as of the day in `expected.json` |
| `golden/sync.rs` | `fixtures/sync-parity/scenario.json`: syncs with Plaid's answers and a fixed time | every table after the syncs, row by row |
| `golden/email.rs` | `fixtures/email/scenario.json`: reports, alerts, and Item statuses with awkward names | the subject, text, and HTML of each email, byte for byte |
| `golden/amazon_import.rs` | `fixtures/amazon/*.csv`: an export with the format's quirks | every table after importing it |

A schema change needs the fixtures to follow: load `goldman.sql` into a database, migrate it, and dump it again (with `PRAGMA foreign_keys = OFF` first, since the dump lists rows by table name).

## Plaid fixtures

`tests/fixtures/plaid/sandbox_sync_initial_*.json` are real sandbox pages (25 transactions each), with account ids, transaction ids, and cursors replaced by `acct-N`, `txn-N`, and `cursor-N`, and `request_id` by `req-fixture`. `sync_pending_page.json` and `sync_mixed_page.json` are hand-written: a pending purchase, then the same purchase posted at a different amount (with the pending one removed), a modified pending coffee, and a deposit.

## Relay tests

Tests (`relay/tests/unit/test_main.py`) sign JWTs with a fresh ES256 key pair from `relay/tests/helpers.py` (`SigningKey`) and use `FakeKeyFetcher`, `FakePublisher`, and `FakeClock`; `PlaidKeyFetcher` gets a fake `urlopen`. One test loads `main.py` through `functions_framework.create_app` to cover the entry point. Run them with:

```sh
uv run --directory relay pytest -q
```

## What is tested by hand

The window itself (Tauri and the JavaScript) has no automated tests; check it on Linux and Windows. No coverage gate is set. Per-module test files are listed in each [module doc](../architecture/overview.md#module-map).

## Speed checks

`cargo build && scripts/ui-speed.sh` (about 40 s) opens Transactions with over 2000 rows in the harness, in a window of 1127×1233 (`SPEED_WIDTH`, `SPEED_HEIGHT`), and checks that changing pages never shows two at once, that every transaction loads and the older ones arrive without moving the page, and times the sidebar's slide, the command palette, and scrolling; then it opens System, draws it again at four places, checks that the section's and the card's titles stay at the top, and sends its log 2000 lines. It fails when one is over its limit in `ui/js/speed-check.js`, which the app loads only when `GOLDMAN_UI_SPEED_CHECK` is set, or when scrolling moves the rows or the columns, or a refresh moves System. Run it after a change to the shell, to `Table`, to Transactions, or to System. It needs a display stack and a GPU (`HARNESS_RENDERER=pixman` does without), so CI doesn't run it.
