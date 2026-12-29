# Architecture

How goldman fits together. For each module and the dependencies between them, see the [architecture overview](../architecture/overview.md).

- [How it runs](#how-it-runs)
- [How the pieces plug together](#how-the-pieces-plug-together)
- [Layers](#layers)
- [Inputs](#inputs)
- [External systems](#external-systems)
- [Design decisions](#design-decisions)

## How it runs

```mermaid
flowchart LR
    plaid[Plaid] -- webhook --> relay["relay/main.py (Cloud Run)"]
    relay --> pubsub[Pub/Sub]
    server["goldman server<br>src/server/mod.rs"] -- pull --> pubsub
    server --> plaid
    server --> db[(SQLite)]
    server --> pass[("pass store<br>tokens and secrets")]
    server --> smtp[SMTP server]
    server --> jev[Jev]
    cli["goldman CLI<br>src/cli/mod.rs"] -- HTTPS --> server
    app["goldman ui<br>src/ui/app.rs"] -- HTTPS --> server
```

The server owns the database, the token store, and every secret. Clients hold only the server's URL, its pinned certificate fingerprint, and a device token.

`src/main.rs` calls `cli::run`, which starts the server, runs a command, or opens the app. Open [`cli/mod.rs`](../../crates/goldman/src/cli/mod.rs) first to follow any of them.

## How the pieces plug together

The main seams are traits. A new implementation provides the whole trait and passes the existing tests for it.

| Seam | Defined in | A new piece must | Why |
|---|---|---|---|
| Storage: `Database`, `Tx` | [`storage/tx.rs`](../../crates/goldman/src/storage/tx.rs) | meet every method's documented contract | the shared cases run on every backend ([add one](how-to-make-changes.md#add-a-storage-backend)) |
| Decision model: `Classifier` | [`domain/classify.rs`](../../crates/goldman/src/domain/classify.rs) | answer with a transaction category, or fail | a failure queues the transaction for review instead of stopping a sync |
| Mail: `Notifier` | [`domain/notify.rs`](../../crates/goldman/src/domain/notify.rs) | deliver one `Notification`, and report failure as `NotifierError` | the send-once protocol retries from that failure |
| API transport: `Transport` | [`client/mod.rs`](../../crates/goldman/src/client/mod.rs) | send one request and return the answer | tests hand requests to the router in-process |
| Operating system: `Fs`, `Locks`, `Random`, `Sleeper`, `HttpTransport`, `SmtpClient` | [`system/mod.rs`](../../crates/goldman/src/system/mod.rs) | behave as the real one, including its errors | unit tests touch no disk or network |

## Layers

| Layer | Modules | What belongs there |
|---|---|---|
| Entry points | `cli`, `ui`, `server` | arguments, windows, HTTP handlers, jobs, loops |
| Workflows | `sync` | steps that need both services and the domain |
| Domain | `domain` | rules about money and records; no I/O except through `Tx`, `Classifier`, and `Notifier` |
| Adapters | `storage`, `services`, `client` | the database, external services, the server as seen by a client |
| Foundation | `system`, `config`, `secrets`, `error`, `logging` | the operating system, settings, shared types |

Where new code goes:

- A rule that can be decided from records goes in `domain`.
- Code that talks to something outside the process goes in `services` (or `system` for the operating system), behind a trait.
- Code that runs both goes in `sync` or `server`.
- `cli` and `ui` reach the server's data through `client`. The exception is `db shell` on the server's own machine, which opens the database file.

**Imports point down this table.** `domain` and `storage` use each other: `storage` stores the domain's records, and `domain` operates on `storage::Tx`. Nothing enforces the direction, and some imports point the wrong way: see [improper dependencies](../architecture/overview.md#improper-dependencies). Don't add more.

## Inputs

| Input | Sources, highest first | Reaches the code as |
|---|---|---|
| Config file path | `--config`, `GOLDMAN_CONFIG`, `config.toml` in the config directory | the argument to `config`'s loader |
| Settings | `GOLDMAN_DATABASE`, `GOLDMAN_TOKEN_ENTRY`, and `PLAID_ENV`; then `config.toml`; then built-in defaults | `Config`, then `server::services::Settings` for the jobs |
| Secrets | the secret's environment variable; then the `pass` entry `[secrets]` names | `Secrets::resolve`, returning a `Secret` |
| Log level | `--log-level`, `GOLDMAN_LOG_LEVEL`; else `INFO` for `goldman server`, `WARNING` otherwise | `logging::init` |
| Client connection | `[client] url` and `fingerprint` in `config.toml`, and `client-token` beside it (written by `goldman connect`) | `client::Client` |

`main.rs` reads the process environment once, into an `Env`, and passes it down. The user guide lists every [key and variable](../user-guide/index.md#secrets).

## External systems

| System | Used for | Wrapped by | Documentation |
|---|---|---|---|
| Plaid | transactions, balances, Link | `services::plaid`; `relay/main.py` for webhook keys | [Plaid docs](https://plaid.com/docs/) |
| Google Cloud Pub/Sub | the webhook queue | `services::pubsub` | [Pub/Sub](https://cloud.google.com/pubsub/docs) |
| Google Cloud Run | hosts the relay | `relay/` | [Cloud Run](https://cloud.google.com/run/docs) |
| Jev (TypeSafe) | the decision model that classifies | `services::jev` | [TypeSafe](https://docs.typesafe.ai) |
| SMTP server (Proton Bridge) | reports and alerts | `services::email`, `system::smtp` | [Proton Mail Bridge](https://proton.me/mail/bridge) |
| `pass` store, through `gpg` | secrets and Plaid access tokens | `secrets`, `services::tokens`, `services::gpg` | [pass](https://www.passwordstore.org) |
| SQLite (bundled) | the database | `storage` | [SQLite](https://sqlite.org/docs.html) |
| Multicast DNS | finding the server on the LAN | `mdns` | |
| Amazon order export | importing order lines | `services::amazon` | |

Constraints:

- The server needs an unlocked `pass` store to run jobs; while it is locked, they retry.
- SMTP uses the platform's TLS, not rustls (see [Gotchas](gotchas.md)).
- The desktop app needs WebKitGTK on Linux and WebView2 on Windows.

## Design decisions

- Behaviour, inputs, and outputs match the Python build that came before (the plan's compatibility contract): the same commands, flags, exit codes, output, config, database, and token store.
- Nothing reads the process environment or the clock directly. Code takes an `Env` (built once in `main.rs` by `Env::from_process`) and a `Clock`, so tests build both by hand.
- One error type, `goldman::Error`. Its variants match the Python error kinds, and messages are worded as the Python build worded them (`quote` gives Python's `repr` quoting). The CLI prints `error: <message>` and exits 1; clap usage errors exit 2.

- **The server is the only process with the database and the secrets.** Every other command and the app are its clients.

Rules that belong to one module are in its doc: [storage](../architecture/modules/storage.md), [sync](../architecture/modules/sync.md), [services](../architecture/modules/services.md), [domain](../architecture/modules/domain.md), [config](../architecture/modules/config.md). The reasons behind the Rust rewrite are in its [plan](../work/2026-12-06-rust-rewrite/plan.md).
