# Debugging

Part of the [goldman developer guide](../DEVELOPER_GUIDE.md).

- [Get detailed logs](#get-detailed-logs)
- [Run one part alone](#run-one-part-alone)
- [Reproduce a production failure](#reproduce-a-production-failure)
- [Common failures](#common-failures)
- [Diagnostic scripts and tools](#diagnostic-scripts-and-tools)

## Get detailed logs

| Log | How |
|---|---|
| A command | `goldman --log-level DEBUG <command>` (stderr) |
| The server, from any client | `goldman logs --limit 200`, or the app's System page |
| The server, on its machine | `journalctl --user -u goldman-server`, or `logs/server.jsonl` in its data directory |
| The server, at debug level | start it with `--log-level DEBUG` or `GOLDMAN_LOG_LEVEL=DEBUG`; its log keeps only what that level lets through |
| Job runs | `goldman jobs` |
| The app's own | System's Logs card, set to this app (kept in memory, newest 2000 lines) |
| The relay | [Day-to-day operations](gcp-infrastructure.md#day-to-day-operations) |

## Run one part alone

- **Server and clients:** [Run it against a test server](../DEVELOPER_GUIDE.md#run-it-against-a-test-server).
- **Desktop app:** [the headless harness](../DEVELOPER_GUIDE.md#run-the-desktop-app-in-a-headless-harness).
- **Relay:** its [tests](testing.md#relay-tests). Nothing in the repository runs it locally as a service.
- **One module:** the unit tests of that module, such as `scripts/capped.sh cargo test --locked --test unit domain::`.

## Reproduce a production failure

1. Copy the server's database: `goldman db backup --download <file>`. It holds real financial data: keep it outside the repository and delete it when you finish.
2. Set up a [test server](../DEVELOPER_GUIDE.md#run-it-against-a-test-server), and put the copy in its data directory as `goldman-sandbox.db` before starting it.
3. Leave `[email]` out of its `config.toml`, so it can't send reports or alerts.
4. Give it no Google Cloud credentials (`GCP_HOME_KEY`, a `gcp-home-key` entry in `[secrets]`, or Application Default Credentials). With them it pulls from the real subscription and can acknowledge messages meant for the real server.

For a sync problem, write the failing Plaid answer as a case in `tests/cases/sync.rs` over the fake Plaid, with invented data.

## Common failures

| Symptom | Cause | Fix |
|---|---|---|
| `This machine is not connected to a goldman server. Run goldman connect.` | no `[client]` settings or token | `goldman connect` |
| `... presented a certificate that does not match the one this machine trusts.` | the server's certificate changed: it was reinstalled, or `server-cert.pem` and `server-key.pem` were both deleted | restore the server's `server-cert.pem` and `server-key.pem`, or run `goldman connect` on every client |
| `Cannot use the server certificate: ...` when the server starts | one of the two files is missing, unreadable, or damaged, or they don't match; the message says which | restore it from a backup, or delete both and run `goldman connect` on every client |
| `The server speaks API v... and this client speaks API v...` | different API versions | upgrade the side the message names |
| `... the database is busy; try again` | another write held the database for over 5 seconds | run it again; if it persists, look for a long transaction |
| `... Upgrade goldman.` when opening the database | the database was migrated by a newer goldman | install that version |
| `Cannot read the pass entry ...` | the password store is locked | unlock it (`encamp secrets unlock`); scheduled jobs retry by themselves |
| Webhook warning on every command | the webhook loop is failing or stopped | `goldman doctor`, then `goldman logs` |
| The app's `invoke` is refused | the command isn't in `build.rs` and a capability | [Add a bridge command](making-changes.md#add-a-bridge-command) |
| The app's API call fails as `refused` | it isn't in `bridge::ALLOWED` | add it |
| A build or test is killed | it passed the memory cap | size the cap in `.build-mem-max` (see [AGENTS.md](../../AGENTS.md)) |

## Diagnostic scripts and tools

| Tool | What it does | Needs |
|---|---|---|
| `goldman doctor` | checks config, secrets, the token store, the database, Items, SMTP, Pub/Sub, and the client's connection | a connection, for the server's checks |
| `goldman db shell` | SQL over the database (read-only from another machine) | `sqlite3`, on the server's machine |
| `scripts/ui-harness.sh` | drives the app headless, with screenshots | a Linux debug build, sway, wtype, grim, `gcc`, `wayland-scanner`, `python3`, and `gpg` (without it, Institutions is empty) |
| `scripts/ui-speed.sh` | times the Transactions page | the harness's needs, and a GPU unless `HARNESS_RENDERER=pixman` |
| `scripts/windows-check.sh` | lints and tests the Windows build | `scripts/windows-check.sh setup` (sudo) |
| `scripts/ci-watch.sh` | follows the CI run of a commit | `curl`, `python3` |
