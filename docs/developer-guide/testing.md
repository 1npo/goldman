# Testing

Part of the [goldman developer guide](../DEVELOPER_GUIDE.md).

- [Sandbox tests](#sandbox-tests)
- [Databases from the Python build](#databases-from-the-python-build)
- [Golden tests](#golden-tests)
- [Plaid fixtures](#plaid-fixtures)
- [Relay tests](#relay-tests)
- [Release script tests](#release-script-tests)
- [Speed checks](#speed-checks)

## Sandbox tests

The sandbox tests call real services with real credentials from the environment (`PLAID_CLIENT_ID`, `PLAID_SECRET` with the sandbox secret, `TYPESAFE_API_KEY`, `GCP_HOME_KEY`). A test whose variables are unset passes and says it was skipped. The Pub/Sub one acknowledges nothing.

```sh
cargo test --locked --test sandbox -- --ignored --nocapture
```

Ask before running them: they use the Plaid sandbox and Jev with real keys.

Every test pins its environment: it builds an `Env`, uses a temporary home, and passes `TZ=UTC` and `LC_ALL=C` to any process it starts.

## Databases from the Python build

`tests/fixtures/python-db/vNN.sql` is a dump of a database the Python migrations built up to version NN (1 to 9), with rows seeded at version 1.

`tests/integration/storage.rs` loads each one, migrates it, and requires the schema and every row to equal the v9 dump, so a database from any Python release opens.

A test also fails if a file in `migrations/` is missing from `MIGRATIONS` in `src/storage/mod.rs`.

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

`tests/fixtures/plaid/sandbox_sync_initial_*.json` are real sandbox pages (25 transactions each), with these values replaced:

| Real value | Replaced by |
|---|---|
| account ids | `acct-N` |
| transaction ids | `txn-N` |
| cursors | `cursor-N` |
| `request_id` | `req-fixture` |

`sync_pending_page.json` and `sync_mixed_page.json` are hand-written. They hold:

- a pending purchase, then the same purchase posted at a different amount (with the pending one removed);
- a modified pending coffee;
- a deposit.

## Relay tests

Tests (`relay/tests/unit/test_main.py`) sign JWTs with a fresh ES256 key pair from `relay/tests/helpers.py` (`SigningKey`) and use `FakeKeyFetcher`, `FakePublisher`, and `FakeClock`; `PlaidKeyFetcher` gets a fake `urlopen` (`FakePlaid`). One test loads `main.py` through `functions_framework.create_app` to cover the entry point. Run them with:

```sh
uv run --directory relay pytest -q
```

## Release script tests

`scripts/test-release.sh` runs `version-is-new.sh`, `publish-release.sh`, and `release-notes.sh` against a throwaway git repository and remote. Stand-ins for `gh` and `curl` play GitHub, so nothing reaches the network.

- **It needs** `git` and `python3` on Linux.
- **CI and `ci-check.sh`** run it.
- **It can't show** how the real GitHub treats the workflow's token; only a release does.

## Speed checks

Run `cargo build && scripts/ui-speed.sh` (about 40 s). It opens Transactions with over 2000 rows in the harness, in a window of 1127×1233 (`SPEED_WIDTH`, `SPEED_HEIGHT`).

On Transactions it:

- checks that changing pages never shows two at once;
- checks that every transaction loads, and that the older ones arrive without moving the page;
- times the sidebar's slide, the command palette, and scrolling.

Then it opens System and:

- draws it again at four places;
- checks that the section's and the card's titles stay at the top;
- sends its log 2000 lines.

It fails when:

- a measurement is over its limit in `ui/js/speed-check.js`, which the app loads only when `GOLDMAN_UI_SPEED_CHECK` is set;
- scrolling moves the rows or the columns;
- a refresh moves System.

Run it after a change to the shell, to `Table`, to Transactions, or to System. It needs a display stack and a GPU (`HARNESS_RENDERER=pixman` does without), so CI doesn't run it.
