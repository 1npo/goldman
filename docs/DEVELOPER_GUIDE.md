# goldman developer guide

What a developer needs to maintain goldman, from clone to release. To use goldman, read the [user guide](USER_GUIDE.md) instead.

## Contents

- [Overview](#overview)
- [Getting started](#getting-started)
  - [Run it against a test server](#run-it-against-a-test-server)
  - [Run the desktop app in a headless harness](#run-the-desktop-app-in-a-headless-harness)
  - [Retake the screenshots](#retake-the-screenshots)
- [Repository layout](#repository-layout)
- [Architecture](#architecture)
  - [How it runs](#how-it-runs)
  - [How the pieces plug together](#how-the-pieces-plug-together)
  - [Layers](#layers)
  - [Inputs](#inputs)
  - [External systems](#external-systems)
  - [Design decisions](#design-decisions)
- [How to make changes](#how-to-make-changes)
  - [Add a config key](#add-a-config-key)
  - [Add a secret](#add-a-secret)
  - [Add a CLI command](#add-a-cli-command)
  - [Add an API endpoint](#add-an-api-endpoint)
  - [Change the database schema](#change-the-database-schema)
  - [Add a rule field](#add-a-rule-field)
  - [Add a `Tx` method](#add-a-tx-method)
  - [Add a storage backend](#add-a-storage-backend)
  - [Add a report section](#add-a-report-section)
  - [Add an alert kind](#add-an-alert-kind)
  - [Add a desktop app view](#add-a-desktop-app-view)
  - [Add a bridge command](#add-a-bridge-command)
  - [Add a dependency](#add-a-dependency)
- [Testing](#testing)
  - [Seams](#seams)
  - [Support code](#support-code)
  - [Adding a test](#adding-a-test)
  - [Sandbox tests](#sandbox-tests)
  - [Databases from the Python build](#databases-from-the-python-build)
  - [Golden tests](#golden-tests)
  - [Plaid fixtures](#plaid-fixtures)
  - [Release script tests](#release-script-tests)
  - [Relay tests](#relay-tests)
  - [What is tested by hand](#what-is-tested-by-hand)
  - [Speed checks](#speed-checks)
- [Code conventions](#code-conventions)
- [Configuration and environment](#configuration-and-environment)
- [Build, release, and deploy](#build-release-and-deploy)
  - [Release](#release)
  - [CI/CD pipelines](#cicd-pipelines)
  - [Artifacts and deployment](#artifacts-and-deployment)
- [GCP infrastructure](#gcp-infrastructure)
  - [Set it up](#set-it-up)
  - [Day-to-day operations](#day-to-day-operations)
- [Debugging](#debugging)
  - [Get detailed logs](#get-detailed-logs)
  - [Run one part alone](#run-one-part-alone)
  - [Reproduce a production failure](#reproduce-a-production-failure)
  - [Common failures](#common-failures)
  - [Diagnostic scripts and tools](#diagnostic-scripts-and-tools)
- [Gotchas](#gotchas)
- [LLM prompts](#llm-prompts)

## Overview

goldman is a personal finance tool for a home server. It captures transactions through Plaid, classifies them into transaction categories (which roll up into budget categories), stores them in SQLite, and emails reports and alerts. It is one Rust binary, `goldman`, that is the server (`goldman server`: an HTTPS API, the scheduled jobs, and the Plaid webhook loop), the command-line client (every other command), and, with the `ui` feature (on by default), the desktop app (`goldman ui`, Tauri v2). It targets Linux and Windows on x86_64. The webhook relay in `relay/` is a separate Python service on Cloud Run.

goldman was a Python application until 0.20.0. The Rust rewrite kept its commands, outputs, config, database schema, and token store (the compatibility contract in [docs/work/plans/plan-2026-12-06-rust-rewrite.md](work/plans/plan-2026-12-06-rust-rewrite.md)), so a database or `config.toml` from a Python release works unchanged. The plan records the design decisions and their reasons, phase by phase.

## Getting started

Prerequisites: [rustup](https://rustup.rs/), git, and on Linux a C compiler, `make`, `perl` (SQLite and OpenSSL are built from source), and for the desktop app (the default `ui` feature) WebKitGTK and xdo: `sudo apt install libwebkit2gtk-4.1-dev libxdo-dev`. `cargo build --no-default-features` builds the headless binary without them. The toolchain is pinned in [rust-toolchain.toml](../rust-toolchain.toml); `rustup toolchain install` in the repository root installs it. The first build takes several minutes, mostly OpenSSL. For the relay, [uv](https://docs.astral.sh/uv/). For the app's JavaScript tests, [Node.js](https://nodejs.org) 22.7 or later (20.19 or later on the 20 line).

```sh
git clone https://github.com/1npo/goldman.git
cd goldman
scripts/capped.sh cargo build       # target/debug/goldman
target/debug/goldman --version      # goldman X.Y.Z (api v2)
scripts/capped.sh scripts/ci-check.sh   # everything CI runs on Linux, under the build cap
```

`scripts/capped.sh` runs a command under the machine's build memory cap (see [AGENTS.md](../AGENTS.md), "Size build limits to the machine"). Run every build and test command through it, including those below that are shown without it.

Debug builds keep line tables only (`[profile.dev]` in [Cargo.toml](../Cargo.toml)); for a debugger session that needs variables, set `CARGO_PROFILE_DEV_DEBUG=full`.

### Run it against a test server

Give the server and the app their own directories, so neither touches your real configuration. The config also names its own token entry, because the password store doesn't move with those directories, and a made-up subscription, so a machine with Google Cloud credentials doesn't pull (and discard) real webhooks:

```sh
export XDG_CONFIG_HOME=/tmp/g/server-cfg XDG_DATA_HOME=/tmp/g/server-data
mkdir -p $XDG_CONFIG_HOME/goldman
printf 'token_entry = "goldman-dev/token.json"\n[plaid]\nenvironment = "sandbox"\n[pubsub]\nsubscription = "goldman-dev-none"\n[server]\nbind = "127.0.0.1"\nport = 24999\n' > $XDG_CONFIG_HOME/goldman/config.toml
cargo run -- server token add dev       # prints the token
cargo run -- server &
XDG_CONFIG_HOME=/tmp/g/client-cfg cargo run -- ui   # connect to https://127.0.0.1:24999
```

To give it data, load the fixture database (transactions from September to November 2026, budgets, links) before starting the server. A sandbox server's database is `goldman-sandbox.db` in `$XDG_DATA_HOME/goldman`; no `sqlite3` is needed:

```sh
python3 -c 'import sqlite3, sys; sqlite3.connect(sys.argv[1]).executescript(open(sys.argv[2]).read())' \
  $XDG_DATA_HOME/goldman/goldman-sandbox.db crates/goldman/tests/fixtures/fixture-db/goldman.sql
```

### Run the desktop app in a headless harness

To look at the app (and to check a UI change by eye) without touching the desktop session, use `scripts/ui-harness.sh`. `start [sandbox|production]` starts a headless sway of its own, a throwaway `goldman server` over a copy of the fixture database (its own XDG directories, on `HARNESS_PORT`, else the first free port from 18765), a client profile pinned to it, and the debug build of the app (`cargo build` first; `GOLDMAN_BIN` names another binary); `HARNESS_FRESH=1` leaves out the saved connection so the Connect card shows, `HARNESS_SQL=FILE` runs an SQL file over the fixture (more rows, long names; [`scripts/sample-data.sql`](../scripts/sample-data.sql) is a made-up current month with Plaid categories, every way a category is chosen, a PayPal purchase and its card charge, a charge for three Amazon items, a refund, pending and struck-through rows, long category names, and 45 days of balances), `HARNESS_JOBS=FILE` gives the server a job history (a `jobs.json`, the list of runs `GET /jobs` returns; without it the history starts empty), and `HARNESS_WIDTH`, `HARNESS_HEIGHT`, and `HARNESS_RENDERER` (`gles2` for the GPU; `pixman` by default) set the window. Then `shot NAME` (a PNG in the state directory, `$GOLDMAN_HARNESS_DIR`, default `/tmp/goldman-harness-$UID-NAME`, `NAME` being the checkout's directory), `keys` (wtype arguments), `move X Y`, `click`, `drag X1 Y1 X2 Y2`, `scroll N`, `resize W H`, `theme day|dusk|night|auto|system` (`light` and `dark` mean day and night), `cli` and `server-cli` (the CLI as the client or the server), and `stop`. Two worktrees can each run one at the same time: each has its own state directory and Wayland display, and takes a free port. The server's token store is a throwaway GPG key and `pass` store in the state directory, with a made-up token for each linked institution of the database, so Institutions lists them; the server gets none of your Plaid, decision model, SMTP, or Google Cloud secrets, so each one's status reads **Unknown**. To see the app when the decision model fails or is slow, set `HARNESS_MODEL_PROXY=http://127.0.0.1:PORT` to a proxy of your own that answers each request with an error, after any delay you like: the server then gets a made-up model key and sends its requests to that proxy, which must be on this machine. Everything it starts is stopped by PID. Every call targets the headless compositor's Wayland display and IPC socket, never the caller's. The UI is embedded at build time, so rebuild and `stop`/`start` after a frontend change. Pointer input comes from `scripts/vptr.c`, a client of `zwlr_virtual_pointer_v1` (built on first use with `wayland-scanner` and `gcc`; the two interfaces it needs are in `scripts/wlr-virtual-pointer-unstable-v1.xml`). It keeps one virtual pointer for the compositor's lifetime and takes its commands from a FIFO. Keys sent with `wtype` reach the app only once it has seen the virtual keyboard, so the harness pauses before them. The harness's mDNS browse also finds real servers on the LAN: never connect it to one. To keep it off your network, run it in a network namespace of its own, as `scripts/screenshots.sh` does (`unshare --map-current-user --keep-caps --net`, then `ip link set lo up`).

To check the Transactions page's speed there, see [Speed checks](#speed-checks).

### Retake the screenshots

`scripts/screenshots.sh` rewrites the images in `docs/images/`: Budgets in day, dusk and night for the README, and the other pages and Connect in night for the [screenshot gallery](user-guide/screenshots.md), all 936×961. It builds the debug app and drives it in the harness over `scripts/sample-data.sql`, in network and host-name namespaces of its own, so it needs what the harness needs and unprivileged user namespaces (`unshare`). The images carry the built version and dates relative to today, so retake them after a version bump, and look at each one before committing it: none may show real data.

## Repository layout

```text
Cargo.toml               workspace: one version for every crate, shared lints
Cargo.lock               locked dependencies (cargo writes it; don't edit)
AGENTS.md                rules for agents: pushing, CI checks, build limits (CLAUDE.md imports it)
rust-toolchain.toml      the pinned stable toolchain
clippy.toml              words clippy accepts in docs (SQLite, PayPal)
crates/goldman/
  Cargo.toml             the published crate, its `ui` feature, and the .deb metadata
  build.rs               records the commit; with `ui`, Tauri's build step
  tauri.conf.json        the app's identifier, embedded frontend (ui/), CSP, icons
  capabilities/          what each window may call: main.json, link.json (Tauri permissions)
  gen/, permissions/autogenerated/   written by Tauri's build step, not in git; don't edit
  icons/                 the app icon: icon.svg (the design), icon.png, icon.ico
  ui/                    the desktop app's frontend (vendor/ is third-party; see vendor/README.md)
  migrations/            the numbered SQL files, embedded in the binary
  templates/             the email templates and the Link page, embedded
  src/main.rs, lib.rs    the entry point and the module list
  src/cli/               the command line
  src/client/            the API client
  src/ui/                the desktop app's Rust side (feature `ui`)
  src/server/            `goldman server`
  src/domain/            money, records, and the rules that act on them
  src/sync.rs            syncing Plaid into storage
  src/storage/           the database
  src/services/          Plaid, the token store, the classifier, email, Amazon, Pub/Sub
  src/system/            the seams to the operating system, gpg included
  src/config/            config.toml, the environment, and paths
  src/secrets.rs         secrets and redaction
  src/doctor.rs          the doctor checks
  src/logging.rs         logging, with the log book in logging/
  src/protocol.rs        what the server and its clients both know: headers, port, shared answers
  src/mdns.rs            multicast DNS
  src/error.rs           the error type
  tests/                 the test targets (see Testing)
deploy/goldman-server.service   the systemd user unit
deploy/goldman.desktop   the app's menu entry (the .deb and the Linux archive)
relay/                   the webhook relay, its own uv project (main.py, tests/)
scripts/ci-check.sh      runs what CI runs on Linux
scripts/capped.sh        runs a command under the machine's build memory cap
scripts/draw-icon.py     rasterizes icons/icon.svg to icon.png and icon.ico (ImageMagick, Pillow)
scripts/ci-watch.sh      follows a GitHub Actions run until it ends
scripts/windows-check.sh lints and tests the Windows build under Wine
scripts/version-is-new.sh  whether a version is still to be released
scripts/release-notes.sh writes a release's notes
scripts/publish-release.sh tags and creates the GitHub Release (run by CI only)
scripts/github-releases.sh asks GitHub which releases are published (sourced by those three)
scripts/test-release.sh  tests the release scripts with stand-ins for GitHub
scripts/ui-harness.sh    drives the desktop app in a headless sway
scripts/sample-data.sql  made-up data for that harness (HARNESS_SQL)
scripts/screenshots.sh   retakes the images in docs/images/
scripts/ui-speed.sh      times the Transactions page in that harness
scripts/vptr.c           the harness's virtual pointer (with wlr-virtual-pointer-unstable-v1.xml)
docs/                    user guide, developer guide, architecture, and records
.github/workflows/       integration.yaml and release.yaml
```

Each `src/` module has a doc listing its files; see the [module map](architecture/overview.md#module-map).

## Architecture

How goldman fits together. For each module and the dependencies between them, see the [architecture overview](architecture/overview.md).

### How it runs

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

`src/main.rs` calls `cli::run`, which starts the server, runs a command, or opens the app. Open [`cli/mod.rs`](../crates/goldman/src/cli/mod.rs) first to follow any of them.

### How the pieces plug together

The main seams are traits. A new implementation provides the whole trait and passes the existing tests for it.

| Seam | Defined in | A new piece must | Why |
|---|---|---|---|
| Storage: `Database`, `Tx` | [`storage/tx.rs`](../crates/goldman/src/storage/tx.rs) | meet every method's documented contract | the shared cases run on every backend ([add one](#add-a-storage-backend)) |
| Decision model: `Classifier` | [`domain/classify.rs`](../crates/goldman/src/domain/classify.rs) | answer with a transaction category, or fail | a failure leaves the transaction needing a category instead of stopping a sync |
| Mail: `Notifier` | [`domain/notify.rs`](../crates/goldman/src/domain/notify.rs) | deliver one `Notification`, and report failure as `NotifierError` | the send-once protocol retries from that failure |
| API transport: `Transport` | [`client/mod.rs`](../crates/goldman/src/client/mod.rs) | send one request and return the answer | tests hand requests to the router in-process |
| Operating system: `Fs`, `Locks`, `Random`, `Sleeper`, `HttpTransport`, `SmtpClient` | [`system/mod.rs`](../crates/goldman/src/system/mod.rs) | behave as the real one, including its errors | unit tests touch no disk or network |

### Layers

| Layer | Modules | What belongs there |
|---|---|---|
| Entry points | `cli`, `ui`, `server` | arguments, windows, HTTP handlers, jobs, loops |
| Workflows | `sync` | steps that need both services and the domain |
| Domain | `domain` | rules about money and records; no I/O except through `Tx`, `Classifier`, and `Notifier` |
| Adapters | `storage`, `services`, `client` | the database, external services, the server as seen by a client |
| Foundation | `system`, `config`, `secrets`, `error`, `logging`, `protocol` | the operating system, settings, shared types |

Where new code goes:

- A rule that can be decided from records goes in `domain`.
- Code that talks to something outside the process goes in `services` (or `system` for the operating system), behind a trait.
- Code that runs both goes in `sync` or `server`.
- `cli` and `ui` reach the server's data through `client`. The exception is `db shell` on the server's own machine, which opens the database file.

**Imports point down this table.** `domain` and `storage` use each other: `storage` stores the domain's records, and `domain` operates on `storage::Tx`. Nothing enforces the direction, and some imports point the wrong way: see [improper dependencies](architecture/overview.md#improper-dependencies). Don't add more.

### Inputs

| Input | Sources, highest first | Reaches the code as |
|---|---|---|
| Config file path | `--config`, `GOLDMAN_CONFIG`, `config.toml` in the config directory | the argument to `config`'s loader |
| Settings | `GOLDMAN_DATABASE`, `GOLDMAN_TOKEN_ENTRY`, and `PLAID_ENV`; then `config.toml`; then built-in defaults | `Config`, then `server::services::Settings` for the jobs |
| Secrets | the secret's environment variable; then the `pass` entry `[secrets]` names | `Secrets::resolve`, returning a `Secret` |
| Log level | `--log-level`, `GOLDMAN_LOG_LEVEL`; else `INFO` for `goldman server`, `WARNING` otherwise | `logging::init` |
| Client connection | `[client] url` and `fingerprint` in `config.toml`, `client-token` beside it, and `client-about.json` (the device's name and the server's version for that token), written by `goldman connect` and the app | `client::Client`, `config::client` |

`main.rs` reads the process environment once, into an `Env`, and passes it down. The user guide lists every [key and variable](USER_GUIDE.md#secrets).

### External systems

| System | Used for | Wrapped by | Documentation |
|---|---|---|---|
| Plaid | transactions, balances, Link | `services::plaid`; `relay/main.py` for webhook keys | [Plaid docs](https://plaid.com/docs/) |
| Google Cloud Pub/Sub | the webhook queue | `services::pubsub` | [Pub/Sub](https://cloud.google.com/pubsub/docs) |
| Google Cloud Run | hosts the relay | `relay/` | [Cloud Run](https://cloud.google.com/run/docs) |
| Jev (TypeSafe) | the decision model that classifies | `services::jev` | [TypeSafe](https://docs.typesafe.ai) |
| SMTP server (Proton Bridge) | reports and alerts | `services::email`, `system::smtp` | [Proton Mail Bridge](https://proton.me/mail/bridge) |
| `pass` store, through `gpg` | secrets and Plaid access tokens | `secrets`, `services::tokens`, `system::gpg` | [pass](https://www.passwordstore.org) |
| SQLite (bundled) | the database | `storage` | [SQLite](https://sqlite.org/docs.html) |
| Multicast DNS | finding the server on the LAN | `mdns` | |
| Amazon order export | importing order lines | `services::amazon` | |

Constraints:

- The server needs an unlocked `pass` store to run jobs; while it is locked, they retry.
- SMTP uses the platform's TLS, not rustls (see [Gotchas](#gotchas)).
- The desktop app needs WebKitGTK on Linux and WebView2 on Windows.

### Design decisions

- At cutover, behaviour, inputs, and outputs matched the Python build that came before (the plan's compatibility contract): commands, flags, exit codes, output, config, database, and token store. They have changed since.
- Nothing reads the process environment or the clock directly. Code takes an `Env` (built once in `main.rs` by `Env::from_process`) and a `Clock`, so tests build both by hand.
- One error type, `goldman::Error`. Its variants match the Python error kinds, and messages are worded as the Python build worded them (`quote` gives Python's `repr` quoting). The CLI prints `error: <message>` and exits 1; clap usage errors exit 2.
- **The server is the only process with the database and the secrets.** Every other command and the app are its clients.

Rules that belong to one module are in its doc: [storage](architecture/modules/storage.md), [sync](architecture/modules/sync.md), [services](architecture/modules/services.md), [domain](architecture/modules/domain.md), [config](architecture/modules/config.md). The reasons behind the Rust rewrite are in its [plan](work/plans/plan-2026-12-06-rust-rewrite.md).

## How to make changes

### Add a config key

1. Add the field to the right struct in [`config/mod.rs`](../crates/goldman/src/config/mod.rs) (`Config`, `PlaidConfig`, `AlertsConfig`, `EmailConfig`, ...).
2. Read it in its table's function in [`config/load.rs`](../crates/goldman/src/config/load.rs) (`alerts`, `email`, ...) with `t.get(p, "<key>", <default>, <converter>)`. Write a converter beside the others (`int`, `boolean`, `positive_money`, ...) if none fits; its error message completes "`<table>.<key>` ...". A key that no `t.get` reads is already refused as unknown. (`[schedule]` is kept as written and read by `server::schedule::Schedule::from_table`.)
3. Add it to `render` in [`config/render.rs`](../crates/goldman/src/config/render.rs), so `config show` prints it and the output still loads back.
4. If the server's jobs need it, carry it in `server::services::Settings` (`Settings::from_config`).
5. Test in [`tests/unit/config/load.rs`](../crates/goldman/tests/unit/config/load.rs): the default (`a_missing_default_file_gives_defaults`), a loaded value (`a_full_file_is_loaded`), an invalid value (a case in `invalid_values_are_refused_naming_the_key_and_file`), and the rendering (`render_matches_the_python_output_for_defaults`, `rendered_config_loads_back_to_the_same_settings`).
6. Document it in the user guide: the example `config.toml` and the [Config keys](USER_GUIDE.md#config-keys) table.

### Add a secret

1. Add a variant to `SecretName` in [`secrets.rs`](../crates/goldman/src/secrets.rs), to `SecretName::ALL`, and to `as_str` (its `[secrets]` key, such as `smtp-password`) and `env_var` (its environment variable); add it to `is_multiline` if its pass entry is more than one line. `[secrets]` then accepts the key, and `config show` lists the secret.
2. Resolve it where it is used with `Secrets::resolve` (the environment variable, then the pass entry `[secrets]` names). In the server that is a method of `SystemBackend` in [`server/services/system.rs`](../crates/goldman/src/server/services/system.rs), which resolves secrets each time it is asked, so a locked password store fails one request or job instead of the start. Pass the `Secret` along and call `expose()` only at the call that needs the value.
3. Add the row to the user guide's [Secrets](USER_GUIDE.md#secrets) table.

### Add a CLI command

1. Add a variant to `Command`, or to a subcommand enum such as `BudgetCommand`, in [`cli/args.rs`](../crates/goldman/src/cli/args.rs) with clap's derive attributes, and its arm in [`cli/dispatch.rs`](../crates/goldman/src/cli/dispatch.rs). Put the work in the file of its group (`read.rs`, `write.rs`, `review.rs`, `link.rs`, `admin.rs`, `connect.rs`).
2. Every command but `server` is a client: if it reads or writes the server's data, add an API endpoint (next recipe) and call it with `ctx.call(|c| c.get(...))` (or `post`, `put`, `delete`, `upload`). Print with `ctx.print` and `ctx.eprint`; return an `Error` to print `error: <message>` and exit 1.
3. Test in [`tests/unit/cli/`](../crates/goldman/tests/unit/cli) with `Machine` (`Machine::connected()`, or `connected_with(ops)` for commands that need Plaid or mail, with `ScriptedOps` from `tests/fakes/ops.rs`). It runs `cli::run_with` over `MemFs`, `FakeHost`, and `RouterRemote`, the real router over `MemoryDb`, so the arguments, output, exit code, and API calls are tested without a socket.
4. Document it under [Reference](USER_GUIDE.md#reference) in the user guide.

### Add an API endpoint

1. Write the handler in the file of its group in [`server/api/`](../crates/goldman/src/server/api) as `async fn name<D: Store>(State(state): State<AppState<D>>, ...) -> Result<Json<Value>, ApiError>`. Take a JSON body with `Body<T>` and query parameters with `Params<T>` (both answer 400 when they don't parse). Do the storage work inside `blocking(...)` with one `Tx` from `state.db.begin()`. An `Error` becomes the status and `code` of the error table in [server](architecture/modules/server.md#errors).
2. Route it under `/api/v2/` in `router` in [`server/api/mod.rs`](../crates/goldman/src/server/api/mod.rs); the token check and the version headers apply to every route.
3. A write announces itself: `state.events.send(Event::...)`, adding a variant to `Event` in `server/api/events.rs` if none fits.
4. If it needs a secret or the network, add a method to `Operations` in `server/services/operations.rs`, implement it there on `Services` through the `Backend` (a long body goes in its concern's file), call it from the handler with `ops(&state)?` (as in `server/api/operations.rs`; a server without it answers 503), and add it to `ScriptedOps` in `tests/fakes/ops.rs`.
5. Test it in [`tests/unit/server/api.rs`](../crates/goldman/tests/unit/server/api.rs) (`Api::start()`, or `Api::start_with(ops)`), and what `Services` does in `tests/unit/server/services.rs` with the fake `Backend`.
6. Add it to the API tables in [server](architecture/modules/server.md#http-api).

### Change the database schema

1. Add `crates/goldman/migrations/NNN_<what>.sql` with the next number (no gaps; lowercase names) and list it in `MIGRATIONS` in [`storage/mod.rs`](../crates/goldman/src/storage/mod.rs); a test fails if a file is missing from the list. Never edit a migration that has been released: databases already at that version won't rerun it.
2. To change a view, `DROP VIEW` and `CREATE VIEW` it (and the views that read it, from the bottom up) in the new file, and update the views table in the user guide's [Querying your data](USER_GUIDE.md#querying-your-data).
3. Update the record in `domain/model.rs`, the contracts of the affected `Tx` methods in `storage/tx.rs`, and both backends: the SQL and the row readers (`to_*`) in `storage/sqlite.rs`, and `storage/memory.rs`.
4. Add or change cases in `tests/cases/conformance.rs`; they run on both backends.
5. Update the schema table in [storage](architecture/modules/storage.md#schema).
6. Make the fixtures follow: raise `LATEST` in `tests/integration/storage.rs`, and the version in the name of the pre-upgrade copy in `tests/integration/upgrade.rs`. If the migration moves data the Python build wrote, put it back in `dump_as_python` (`tests/support/dump.rs`) rather than editing a golden `expected.json`. Don't add a dump to `tests/fixtures/python-db/`; the Python dumps stop at v09. For the golden fixtures, see the note in [Testing](#testing).

### Add a rule field

1. Add the value to `RuleField` (`text_enum!` in `domain/model.rs`) and to the `CHECK` on `rule_conditions.field` through a new migration (SQLite can't alter a `CHECK`: create a new table, copy, drop, rename, as migration 008 did for `rules`).
2. In `domain/matching.rs`, give `Subject` the text to match, from a transaction and from a `Sample` (`None` when the sample lacks it), and read it in `Check::holds`. Pass anything a transaction doesn't hold through `rule_matches` (as `account_name` is).
3. If a sample can carry it, add it to `Sample`, to `TestBody` in `server/api/manage.rs`, and to `goldman rules test`.
4. Add it to `FIELDS` and `TEXT_FIELDS` in `cli/conditions.rs`, to `FIELDS` in `ui/js/rules.js` (and, if a sample can carry it, to the sample inputs in `ui/js/rule-dialog.js`), and to the user guide's [Rules](USER_GUIDE.md#rules).
5. Add cases to `tests/cases/classify.rs`.

### Add a `Tx` method

1. Declare it on `Tx` in [`storage/tx.rs`](../crates/goldman/src/storage/tx.rs) with its contract as the doc comment (the rules every method follows are in the module docs). A method that other methods can answer can be a default method, like `is_superseded`.
2. Write the case first, in `backend_cases!` in `tests/cases/conformance.rs`, then implement it in `SqliteTx` (`storage/sqlite.rs`) and `MemoryTx` (`storage/memory.rs`) until it passes in both targets (`unit` runs it on `MemoryDb`, `integration` on a SQLite file).

### Add a storage backend

1. Implement `Database` and `Tx` from `storage/tx.rs`, every method to its contract.
2. Run the shared cases on it: `backend_cases!` in `tests/unit/backends.rs` and `tests/integration/backends.rs` binds `$db` to one backend per target. Give the new backend a binding, in `integration` if it touches the disk or the network (the guard keeps them out of `unit`). It is done when `tests/cases/` passes unchanged.
3. The server opens `SqliteDb` in `RunningServer::start` (`server/mod.rs`) and for its `Services` in `cli/serve.rs`, and the database file's operations (`db path`, `db migrate`, `db backup`, `db shell` queries, `db backup --download`) go through `Maintenance` (`SqliteMaintenance` in `server/api/admin.rs`). Outside tools read the SQLite views, so a backend that replaces SQLite must provide the same views (names and columns).

### Add a report section

Add a field to `ReportData`, fill it in `build_report`, pass it to the templates in `render_report`, render it in both templates, update the golden expectations by hand (see [Testing](#testing)), and update the user guide's [Reports](USER_GUIDE.md#reports).

### Add an alert kind

Add a struct with a `key` (and `covers`, if it stands for other keys), a variant of `Alert` with arms in `Alert::key` and `Alert::covers`, evaluate it in `evaluate_alerts`, add its kind to `ALERT_KINDS` (so `GET /alerts` and `alerts list` show it), render it in `render_alert`, and document it in the user guide's [Alerts](USER_GUIDE.md#alerts).

### Add a desktop app view

[`views/alerts.js`](../crates/goldman/ui/js/views/alerts.js) is the smallest real example.

1. Add `ui/js/views/<name>.js`, exporting an object with `id`, `title`, `icon`, `needsServer`, and `mount(root, app, options)`, and, if needed, `refresh()`, `focus()`, `unmount()`, `commands`, and `can(id)`.
2. In [`ui/js/main.js`](../crates/goldman/ui/js/main.js): import it, add it to `VIEWS` and to a group in `NAV`, add `"view.<name>"` to `COMMANDS`, and to `NEEDS_SERVER` if it needs the server. Its icon comes from `ui/js/icons.js` (only if it is a new one).
3. In [`ui/keys.rs`](../crates/goldman/src/ui/keys.rs), add a `global("view.<name>", ...)` entry to `COMMANDS`, and an `in_view("<name>", ...)` entry for each command of the view.
4. For each API call the page makes that isn't allowed yet, add it to `ALLOWED` in [`ui/bridge.rs`](../crates/goldman/src/ui/bridge.rs). Without it the call fails as `refused`.
5. Test the keys in `tests/unit/ui/keys.rs` and the allowed calls in `tests/unit/ui/bridge.rs`. Put the view's sums and formatting in functions that `tests/js/` can test ([Testing](#testing)); for the view itself, build, then look at it in the [harness](#run-the-desktop-app-in-a-headless-harness). Run `scripts/capped.sh scripts/ci-check.sh`.
6. Describe the view in the [user guide](USER_GUIDE.md).

Forgetting step 3 breaks silently: the view shows in the sidebar, but no key or palette entry opens it.

### Add a bridge command

You need one only when the page must do something on this machine. To call another API endpoint, add it to `ALLOWED` (step 4 above) instead.

1. Add a method to `Bridge` in [`ui/bridge.rs`](../crates/goldman/src/ui/bridge.rs), so it can be tested without a window.
2. In [`ui/app.rs`](../crates/goldman/src/ui/app.rs), add a `#[tauri::command]` function that calls it, and list it in `tauri::generate_handler!`.
3. Add its name to `COMMANDS` in [`build.rs`](../crates/goldman/build.rs).
4. Add `allow-<command-with-hyphens>` to [`capabilities/main.json`](../crates/goldman/capabilities/main.json), or to `link.json` for the Link window.
5. Call it from the page with `invoke("<command>", args)` (`ui/js/tauri.js`).
6. Test the method in `tests/unit/ui/bridge.rs`, add the row to the [command table](architecture/modules/ui.md#commands), and run `scripts/capped.sh scripts/ci-check.sh`.

Without steps 3 and 4 the build succeeds and the page's `invoke` is refused at run time.

### Add a dependency

For the Rust crate:

1. Add it to [`crates/goldman/Cargo.toml`](../crates/goldman/Cargo.toml). The existing entries turn default features off where they can and name the ones used. A crate only the app needs is `optional = true` and listed in the `ui` feature; a platform-specific one goes under its `[target.'cfg(...)'.dependencies]` table.
2. Build, and commit the updated `Cargo.lock`: CI builds with `--locked`.
3. Build without the app too: `scripts/capped.sh cargo build --no-default-features`.
4. Run `scripts/capped.sh scripts/ci-check.sh`, and `scripts/windows-check.sh clippy` if the crate touches the operating system.
5. Only if it needs a system library: add the package to the `apt-get` lines in both workflows and to [Getting started](#getting-started). The `.deb`'s `Depends` is read from the binary.

For the relay, run `uv add --directory relay <package>` and commit `pyproject.toml` and `uv.lock`; the Cloud Run build installs from the lock file.

For the frontend, there is no package manager: copy the published file into `ui/vendor/`, record its version, source, license, and SHA-256 in [`vendor/README.md`](../crates/goldman/ui/vendor/README.md), and load it from `index.html`. The content security policy refuses anything loaded from the network.

## Testing

Run everything CI runs on Linux with `scripts/capped.sh scripts/ci-check.sh`. Run one test by adding its name as a filter: `scripts/capped.sh cargo test --locked --test unit <name>`.

Tests are in five targets under `crates/goldman/tests/` (each is one binary; a directory's `main.rs` only declares its files):

| Target | Run with | What it is |
|---|---|---|
| `unit/` | `cargo test --locked --test unit` | Unit tests. They read and write no disk and no network (loopback and subprocesses included) and fake every system boundary. A few seconds. |
| `guard.rs` | `cargo test --locked --test guard` | Fails the build when a file in `unit/`, `fakes/`, or `cases/` mentions `std::fs`, `tokio::fs`, `std::net`, `tokio::net`, `std::process`, `tokio::process`, `tempfile`, `reqwest`, `rusqlite`, `SqliteDb`, `TcpListener`, `TcpStream`, or `Command::new` (comment lines are skipped). |
| `integration/` | `cargo test --locked --test integration` | Real SQLite files, TLS and SSE, loopback HTTP and SMTP, file locks, gpg, the `goldman` binary, and the server over a socket. Never counted as unit tests. The tests that need gpg or a network interface for multicast are ignored; run them with `-- --ignored`, as CI does on Linux. |
| `golden/` | `cargo test --locked --test golden` | Golden tests: goldman's results on fixtures must equal the Python build's, recorded before the cutover (see below). |
| `sandbox.rs` | `cargo test --locked --test sandbox -- --ignored` | The real Plaid sandbox, Jev, and Pub/Sub; ignored unless asked for. |

The app's JavaScript has its own tests in `crates/goldman/tests/js/`, run by Node's test runner with no packages to install: `node --test crates/goldman/tests/js/*.test.mjs`. They cover its pure functions (money, dates, escaping, sums). They live outside `ui/`, which is embedded in the app, and each test file imports `support.mjs` first to pin the locale and time zone.

### Seams

Code that touches the outside world takes a trait from [`goldman::system`](../crates/goldman/src/system/mod.rs): `Fs`, `Locks`, `Random`, `Sleeper`, `HttpTransport`, `SmtpClient`, plus `Clock` from `domain`. Constructors keep real defaults (`new()`) and have a `with_system`/`with_transport` form that takes fakes. The API is generic over its database (`AppState<D: Store>`), and what it does to the database file (path, migrate, backup) goes through `Maintenance`. To add a seam: define the narrowest trait that the code needs, give it an `Os*` implementation, add a fake to `tests/fakes/`, and write the unit tests over the fake. Keep one integration test that uses the real implementation.

### Support code

Shared by the targets; the guard scans `fakes/` and `cases/`, not `harness/`.

- `tests/fakes/`: `MemFs`, `MemLocks`, `SeqRandom`, `FakeSleeper`, `FakeHttp`, `MemoryMail`, the fake Plaid and services, in-memory Amazon export zips (`amazon.rs`), `api.rs`, which runs the real router over `MemoryDb` with no socket (`Api::start()`, `get`, `put`, `post`, `delete`, `send`, `events`), and `remote.rs`: `ScriptedTransport` (canned answers for the client) and `RouterRemote`, the CLI's `Remote` over that router.
- `tests/harness/`: real loopback servers (`mock_http`, `fake_smtp`) and the Amazon zip writer, for integration tests.
- `tests/support/`: builders (`item`, `account`, `txn`, `seed_category`, ...), `FakeNotifier`, and `dump.rs` (every table, for the golden tests).
- `tests/cases/`: the backend cases (storage, sync, notify, ...), included by both `unit` and `integration`. Each target defines `backend_cases!` in its own `backends.rs`: `unit` runs them on `MemoryDb`, `integration` on a SQLite file in a temporary directory. `unit_only!` keeps the plain unit tests in `unit` and drops them in `integration`. Run one backend's cases with a filter such as `cargo test --test unit cases::`.

### Adding a test

If it needs no real disk, socket, process, or database file, it is a unit test: put it in `tests/unit/` under the module that matches `src/`, using the fakes. Otherwise it goes in `tests/integration/`. If you reach for `tempfile` in a unit test, the code under test needs a seam.

### Sandbox tests

The sandbox tests call real services with real credentials from the environment (`PLAID_CLIENT_ID`, `PLAID_SECRET` with the sandbox secret, `TYPESAFE_API_KEY`, `GCP_HOME_KEY`). A test whose variables are unset passes and says it was skipped. The Pub/Sub one acknowledges nothing.

```sh
cargo test --locked --test sandbox -- --ignored --nocapture
```

Ask before running them: they use the Plaid sandbox and Jev with real keys.

Every test pins its environment: it builds an `Env`, uses a temporary home, and passes `TZ=UTC` and `LC_ALL=C` to any process it starts.

### Databases from the Python build

`tests/fixtures/python-db/vNN.sql` is a dump of a database the Python migrations built up to version NN (1 to 9), with rows seeded at version 1. `tests/integration/storage.rs` loads each one, migrates it, and requires the schema and every row to equal the v9 dump, so a database from any Python release opens. A test also fails if a file in `migrations/` is missing from `MIGRATIONS` in `src/storage/mod.rs`.

### Golden tests

Four places where goldman must give exactly what the Python build gave. Each compares with an `expected.json` the Python code wrote before the cutover; the scripts that wrote them were removed with the Python code, so the files are frozen. Change one only for a deliberate change in behaviour, by hand, and say why in the commit.

| Test | Fixture | Compares |
|---|---|---|
| `golden/domain.rs` | `fixtures/fixture-db/goldman.sql` (built through the Python repositories, rows in every table) | the review queue, budgets, spend, budget status and trend, every report, the insights of four periods, net worth, alerts, and a reconciliation dry run, as of the day in `expected.json` |
| `golden/sync.rs` | `fixtures/sync-parity/scenario.json`: syncs with Plaid's answers and a fixed time | every table after the syncs, row by row |
| `golden/email.rs` | `fixtures/email/scenario.json`: reports, alerts, and Item statuses with awkward names | the subject, text, and HTML of each email, byte for byte |
| `golden/amazon_import.rs` | `fixtures/amazon/*.csv`: an export with the format's quirks | every table after importing it |

A schema change needs the fixtures to follow: load `goldman.sql` into a database, migrate it, and dump it again (with `PRAGMA foreign_keys = OFF` first, since the dump lists rows by table name).

### Plaid fixtures

`tests/fixtures/plaid/sandbox_sync_initial_*.json` are real sandbox pages (25 transactions each), with account ids, transaction ids, and cursors replaced by `acct-N`, `txn-N`, and `cursor-N`, and `request_id` by `req-fixture`. `sync_pending_page.json` and `sync_mixed_page.json` are hand-written: a pending purchase, then the same purchase posted at a different amount (with the pending one removed), a modified pending coffee, and a deposit.

### Relay tests

Tests (`relay/tests/unit/test_main.py`) sign JWTs with a fresh ES256 key pair from `relay/tests/helpers.py` (`SigningKey`) and use `FakeKeyFetcher`, `FakePublisher`, and `FakeClock`; `PlaidKeyFetcher` gets a fake `urlopen` (`FakePlaid`). One test loads `main.py` through `functions_framework.create_app` to cover the entry point. Run them with:

```sh
uv run --directory relay pytest -q
```

### Release script tests

`scripts/test-release.sh` runs `version-is-new.sh`, `publish-release.sh`, and `release-notes.sh` against a throwaway git repository and remote, with stand-ins for `gh` and `curl` that play GitHub, so nothing reaches the network. It needs `git` and `python3` on Linux. CI and `ci-check.sh` run it. What it can't show is how the real GitHub treats the workflow's token; only a release does.

### What is tested by hand

The window itself (Tauri, and the JavaScript that draws it and handles input) has no automated tests; check it on Linux and Windows. No coverage gate is set. Per-module test files are listed in each [module doc](architecture/overview.md#module-map).

### Speed checks

`cargo build && scripts/ui-speed.sh` (about 40 s) opens Transactions with over 2000 rows in the harness, in a window of 1127×1233 (`SPEED_WIDTH`, `SPEED_HEIGHT`), and checks that changing pages never shows two at once, that every transaction loads and the older ones arrive without moving the page, and times the sidebar's slide, the command palette, and scrolling; then it opens System, draws it again at four places, checks that the section's and the card's titles stay at the top, and sends its log 2000 lines. It fails when one is over its limit in `ui/js/speed-check.js`, which the app loads only when `GOLDMAN_UI_SPEED_CHECK` is set, or when scrolling moves the rows or the columns, or a refresh moves System. Run it after a change to the shell, to `Table`, to Transactions, or to System. It needs a display stack and a GPU (`HARNESS_RENDERER=pixman` does without), so CI doesn't run it.

## Code conventions

- Edition 2024, `rustfmt` defaults, and clippy's pedantic lints with `-D warnings` (`[workspace.lints]` in [Cargo.toml](../Cargo.toml)). `unsafe_code` is denied; the one exception is in `ui::console` (see [the desktop app](architecture/modules/ui.md)).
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
scripts/capped.sh cargo clippy --all-targets --all-features --locked -- -D warnings
scripts/capped.sh cargo clippy -p goldman --all-targets --no-default-features --locked -- -D warnings   # headless
```

- Errors are one type, `goldman::Error` (see [error handling](#design-decisions)). Nothing enforces the money, time, or secret rules above; review for them.

## Configuration and environment

User-facing details (keys, defaults, precedence, secrets) are in the user guide's [Configuration](USER_GUIDE.md#configuration) section. Inspect a configuration with:

```sh
cargo run -- config show
cargo run -- --config ./dev.toml config show
```

For development, keep a sandbox config outside the repository (or in an ignored path), run `cargo run -- server --config ./dev.toml` with `[server] port` set to a free port, and connect a client to it with its own `XDG_CONFIG_HOME`. Export `PLAID_CLIENT_ID` and `PLAID_SECRET` from `pass` (`export PLAID_SECRET="$(pass show plaid/secret_sandbox)"`), or name the entries in `[secrets]`. `.gitignore` already excludes `token.json`, `*.db`, `.env`, `*.pem`, and `*-key.json`.

## Build, release, and deploy

### Release

- Work happens on `<type>/<short-kebab-description>` branches, merged to `main` with `git merge --no-ff`. There are no pull requests.
- The version lives in `[workspace.package]` in the root [Cargo.toml](../Cargo.toml); every crate inherits it. Bump it with [cargo-edit](https://github.com/killercup/cargo-edit) (`cargo install cargo-edit --locked`) on a `chore/release-X.Y.Z` branch, commit `Bump version to X.Y.Z`, merge `--no-ff`, and push:

  ```sh
  cargo set-version --workspace --bump minor   # or major, patch; also updates Cargo.lock
  ```

- Before any push of a version that isn't released (the one that carries the bump, and every fix pushed after a failed release):
  1. Run `scripts/capped.sh scripts/ci-check.sh`, and push only if it passes. CI tests nothing until an unreleased version is pushed, and nothing enforces this.
  2. If the changes touch paths, files, locks, processes, or `cfg(unix)`/`cfg(windows)` code, run `scripts/windows-check.sh clippy` and `scripts/windows-check.sh test` (once: `scripts/windows-check.sh setup`, which needs sudo).
- Each change adds its line under `[Unreleased]` in [CHANGELOG.md](../CHANGELOG.md). On the release branch, move those lines into a section for the new version and update the links, in the bump commit.
- After bumping, [retake the screenshots](#retake-the-screenshots): they show the version.
- After the push, run `scripts/ci-watch.sh`; it exits 0 only if the run succeeded.
- The API has its own version, `API_VERSION` in `src/lib.rs`. Raise it only for a change that breaks existing clients or servers; clients refuse a server whose API version differs. `goldman --version` prints both (`goldman X.Y.Z (api v2)`).

### CI/CD pipelines

| Pipeline | Trigger | What it does |
|---|---|---|
| [`release.yaml`](../.github/workflows/release.yaml) (Release) | every push to `main` | Reads the version and asks whether it is released ([`version-is-new.sh`](../scripts/version-is-new.sh)). If not: runs `integration.yaml`, builds and packages for Linux and Windows, writes the notes ([`release-notes.sh`](../scripts/release-notes.sh)), tags and creates the GitHub Release ([`publish-release.sh`](../scripts/publish-release.sh)), then runs `cargo publish`. If it is, it stops there. |
| [`integration.yaml`](../.github/workflows/integration.yaml) (Integration) | called by `release.yaml`; by hand (Actions, Integration, Run workflow) | `rust` job on `ubuntu-latest` and `windows-latest`: format check, clippy (all features, then headless), and the test targets (sandbox tests are compiled, not run); on Linux, the [release script tests](#release-script-tests), the JavaScript tests, and the ignored integration tests too. `relay` job: ruff and pytest. |

- So CI runs only for an unreleased version, normally a version bump. Other pushes, documentation included, run nothing but the version check.
- [`ci-check.sh`](../scripts/ci-check.sh) runs the Linux steps of `integration.yaml` locally. Keep the two in step.
- Publishing to crates.io is skipped, with a notice, while the `CARGO_REGISTRY_TOKEN` repository secret is unset.
- **A version is released only when its GitHub Release is published.** A tag alone doesn't count.
- `version-is-new.sh` and `release-notes.sh` also run locally. Both need `curl`, `python3`, and an answer from GitHub's API (a `GH_TOKEN` is optional); `release-notes.sh` also needs the tags fetched.

#### When a release fails

Until the GitHub Release is published, a failed release needs no second bump: re-run the failed jobs, or push the fix to `main`. If the run left the tag `vX.Y.Z` without a Release (a runner that died), the next run deletes the tag and applies it again, to the commit it is releasing. A published Release and its tag are never touched.

| The run says | What to do |
|---|---|
| `Can't tell whether vX.Y.Z is released`, `Can't tell whether vX.Y.Z's Release is published`, `Can't tell which version was released last`, or `Can't tell which version was released before X.Y.Z` | GitHub didn't answer. Nothing changed: re-run the job. |
| `X.Y.Z is older than the newest Release` | Bump the version above the newest one. |
| `vX.Y.Z is already released from another commit` (a warning; the run passes) | This commit isn't released. Bump the version to release it. |
| `Can't push the tag vX.Y.Z` | Fix the cause the log shows, then re-run or push. See the known limit below. |
| `Creating the Release failed, so the tag vX.Y.Z was deleted` | Fix the cause the log shows, then re-run or push. |
| `Creating the Release failed, and the tag vX.Y.Z couldn't be deleted`, or `... GitHub can't say whether it is published` | Re-run the job: if there is no Release, it deletes the tag and tries again. |

- **After the Release is published, a failed crates.io upload is retried only by re-running the failed jobs.** A push, or re-running all jobs, finds the version released and stops.
- A failed run can leave a draft Release. It has no effect; delete it on GitHub if you like.
- Release jobs run one at a time, and waiting ones are queued, so two runs can't delete each other's tag.
- **Known limit:** if you push a second version bump that also changes a workflow file while the first is still building, GitHub refuses to let the first run push its tag, and it fails. The second run releases its own version.

### Artifacts and deployment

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
- Never create tags by hand; CI does.
- Deployment is manual: install the release on the server machine and restart `goldman-server`; the steps are in the user guide's [Running on a server](USER_GUIDE.md#running-on-a-server). `deploy/goldman-server.service` is the one systemd user unit: `Type=simple`, `Restart=on-failure` after 30 s, backing off to 15 min (`RestartSteps`, `RestartMaxDelaySec`) so a locked store at boot doesn't log every 30 s; `TimeoutStopSec=2min` lets a sync finish on stop; `PASSWORD_STORE_GPG_OPTS=--pinentry-mode=error`; write access only to the data and config directories, the token store folder, and the runtime directory (the token lock). Its `ExecStart` is `/usr/bin/goldman`, where the `.deb` installs it. After editing it, run `systemd-analyze verify --user deploy/goldman-server.service`.

## GCP infrastructure

The [webhook relay](architecture/modules/relay.md) and its queue live in the Google Cloud project `goldman-1npo` (display name `goldman`; the ID `goldman` was taken), region `us-east1`. Relay URL: `https://goldman-relay-532034962511.us-east1.run.app`.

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

Then set `plaid.webhook_url` and run `goldman items set-webhook --all` (user guide [Set up webhooks](USER_GUIDE.md#set-up-webhooks)). Check the result:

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
- **Logs:** `gcloud logging read 'resource.type="cloud_run_revision" AND resource.labels.service_name="goldman-relay"' --project goldman-1npo --limit 20 --format='value(timestamp,textPayload)'`. Rejections log their reason (`rejected webhook: body hash mismatch`); webhooks it couldn't check, which Plaid retries, log `could not check webhook: ...`.
- **Switch the relay to production** (one relay serves one Plaid environment): `(user)` add the production secret as a new version (`pass show plaid/secret | head -n1 | tr -d '\n' | gcloud secrets versions add goldman-plaid-secret --data-file=- --project goldman-1npo`), then `gcloud run services update goldman-relay --region us-east1 --project goldman-1npo --update-env-vars PLAID_ENV=production`, and `PLAID_ENV=production goldman items set-webhook --all`. Sandbox Items' webhooks then fail verification (401) until a second, sandbox relay is deployed.
- **Rotate the Plaid secret:** add a new version as above; the next new relay instance reads `latest`. Force it with `gcloud run services update goldman-relay --region us-east1 --project goldman-1npo --update-labels rotated=$(date +%s)`. Then disable the old version (`gcloud secrets versions disable <n> --secret goldman-plaid-secret --project goldman-1npo`).
- **Rotate the home key:** `(user)` create a new key into `pass` as in the setup, restart `goldman-server`, then delete the old one: `gcloud iam service-accounts keys list --iam-account=goldman-home@goldman-1npo.iam.gserviceaccount.com --managed-by=user` and `gcloud iam service-accounts keys delete <key-id> --iam-account=...`.
- **Inspect dead letters:** `gcloud pubsub subscriptions pull goldman-plaid-dlq --limit 5 --project goldman-1npo` (add `--auto-ack` to discard them).

## Debugging

### Get detailed logs

| Log | How |
|---|---|
| A command | `goldman --log-level DEBUG <command>` (stderr) |
| The server, from any client | `goldman logs --limit 200`, or the app's System page |
| The server, on its machine | `journalctl --user -u goldman-server`, or `logs/server.jsonl` in its data directory |
| The server, at debug level | start it with `--log-level DEBUG` or `GOLDMAN_LOG_LEVEL=DEBUG`; its log keeps only what that level lets through |
| Job runs | `goldman jobs` |
| The app's own | System's Logs card, set to this app (kept in memory, newest 2000 lines) |
| The relay | [Day-to-day operations](#day-to-day-operations) |

### Run one part alone

- **Server and clients:** [Run it against a test server](#run-it-against-a-test-server).
- **Desktop app:** [the headless harness](#run-the-desktop-app-in-a-headless-harness).
- **Relay:** its [tests](#relay-tests). Nothing in the repository runs it locally as a service.
- **One module:** the unit tests of that module, such as `scripts/capped.sh cargo test --locked --test unit domain::`.

### Reproduce a production failure

1. Copy the server's database: `goldman db backup --download <file>`. It holds real financial data: keep it outside the repository and delete it when you finish.
2. Set up a [test server](#run-it-against-a-test-server), and put the copy in its data directory as `goldman-sandbox.db` before starting it.
3. Leave `[email]` out of its `config.toml`, so it can't send reports or alerts.
4. Give it no Google Cloud credentials (`GCP_HOME_KEY`, a `gcp-home-key` entry in `[secrets]`, or Application Default Credentials). With them it pulls from the real subscription and can acknowledge messages meant for the real server.

For a sync problem, write the failing Plaid answer as a case in `tests/cases/sync.rs` over the fake Plaid, with invented data.

### Common failures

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
| The app's `invoke` is refused | the command isn't in `build.rs` and a capability | [Add a bridge command](#add-a-bridge-command) |
| The app's API call fails as `refused` | it isn't in `bridge::ALLOWED` | add it |
| A build or test is killed | it passed the memory cap | size the cap in `.build-mem-max` (see [AGENTS.md](../AGENTS.md)) |

### Diagnostic scripts and tools

| Tool | What it does | Needs |
|---|---|---|
| `goldman doctor` | checks config, secrets, the token store, the database, Items, SMTP, Pub/Sub, and the client's connection | a connection, for the server's checks |
| `goldman db shell` | SQL over the database (read-only from another machine) | `sqlite3`, on the server's machine |
| `scripts/ui-harness.sh` | drives the app headless, with screenshots | a Linux debug build, sway, wtype, grim, `gcc`, `wayland-scanner`, `python3`, and `gpg` (without it, Institutions is empty) |
| `scripts/ui-speed.sh` | times the Transactions page | the harness's needs, and a GPU unless `HARNESS_RENDERER=pixman` |
| `scripts/windows-check.sh` | lints and tests the Windows build | `scripts/windows-check.sh setup` (sudo) |
| `scripts/ci-watch.sh` | follows the CI run of a commit | `curl`, `python3` |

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
- Plaid sandbox can report `HISTORICAL_UPDATE_COMPLETE` for a new Item before any transactions exist, and raises `TRANSACTIONS_SYNC_MUTATION_DURING_PAGINATION` while history is still loading. `sync_item` restarts when that happens.
- Amazon's export has quirks the parser handles and the tests reproduce: one row per order *line*; `Total Amount` is per line and includes tax; two timestamps joined by ` and ` in `Ship Date` (the first wins); `Not Available` for unshipped; amounts like `'-0.65'` with literal quotes; a blank `Payment Method Type`; non-USD rows (kept in their own currency); cancelled orders (skipped); and a UTF-8 BOM, which `utf-8-sig` strips. `Digital Content Orders.csv` has two rows per item (`Price Amount` and `Tax`) and about 80 columns including addresses; the charge is the sum of `Transaction Amount`, its `Payment Information` names no card, and only a whitelist of columns is kept.
- PayPal reconciliation facts from real data: Plaid returns a PayPal purchase twice (on the PayPal account and on the card or bank that funded it), the funding charge posts from 2 days before to 5 days after the PayPal date (most within a day), and more than half of PayPal-account transactions (food delivery, rides) have no funding charge in the data at all, so they are the only record and must keep counting. A +6 day window linked one $5.00 payment with two same-amount neighbours that nothing real needed, so the window stops at +5. A claim with no card and several equal-amount payments (the same $5.00 on several days) is the usual source of ambiguity.
- Reconciliation facts from real data: every linked order sat 0 to 4 days before its ship date (inside the `(-5, 3)` window), the card's last four agreed on every link, and a shipment is the unit that matches a charge, not an order. Zero-dollar shipments (gift cards, free items) make no claim. Two orders of the same amount on the same card within the window share candidate charges, so they come out ambiguous rather than guessed.

- **The server won't start with half a certificate.** It makes one only when neither `server-cert.pem` nor `server-key.pem` exists; a new pair would break every client's pin. A crash during the very first start can leave the key alone: delete it. Back up both.

## LLM prompts

Each prompt assumes the repository root as the working directory.

**Fix a failing test or build**

> Run `scripts/capped.sh scripts/ci-check.sh`. Read `docs/DEVELOPER_GUIDE.md` (Testing, Code conventions). Find the root cause of each failure and fix it without weakening tests or editing golden fixtures. Done means it passes.

**Add a feature**

> Read `docs/DEVELOPER_GUIDE.md` (Architecture, How to make changes), and the module docs in `docs/architecture/modules/` for what you touch. Work test-first: unit tests over the fakes, an integration test only where a real disk, socket, or process is the point. Update `docs/USER_GUIDE.md`, `docs/DEVELOPER_GUIDE.md`, and `docs/architecture/`. Done means `scripts/capped.sh scripts/ci-check.sh` passes and the docs are updated.

**Review a change**

> Review `git diff main` for correctness, floats used for money, secrets in code or logs, I/O in `domain/`, unit tests that touch the system, and API changes without a matching client change. Report findings with file and line.

**Update docs after a change**

> Read `git diff main`, then update `README.md`, `docs/USER_GUIDE.md`, `docs/DEVELOPER_GUIDE.md`, and `docs/architecture/` wherever behaviour, setup, or structure changed. Every command shown must be run first.
