---
Status: Done
Date: 2026-12-06
Request: "Rewrite goldman in Rust as a server and clients, with a desktop app"
---

# goldman: Rust rewrite, client/server split, and Tauri UI

This plan rewrites goldman in Rust, splits it into a server and clients that talk over the LAN, replaces the Textual TUI with a native Tauri app (`goldman ui`), and ports the Cloud Run webhook relay to Rust.

The decisions below came out of a design interview with the user on 2026-12-06. Each phase is self-contained: a session told "Start phase N as outlined in docs/work/2026-12-06-rust-rewrite/plan.md" reads [Shared context](#shared-context) and then its own phase section, and nothing else is needed.

## Contents

- [Shared context](#shared-context)
  - [The rewrite principle](#the-rewrite-principle)
  - [Skills every phase loads](#skills-every-phase-loads)
  - [Working rules](#working-rules)
  - [Decisions](#decisions)
  - [Workspace layout](#workspace-layout)
  - [Compatibility contract](#compatibility-contract)
  - [Server, API, and security](#server-api-and-security)
  - [Commands: where they run](#commands-where-they-run)
  - [Config, secrets, and files](#config-secrets-and-files)
  - [The UI](#the-ui)
  - [Testing and parity](#testing-and-parity)
  - [Branches, CI, builds, and releases](#branches-ci-builds-and-releases)
  - [Reminders owed to the user](#reminders-owed-to-the-user)
- [Phase 1: Worktree, workspace, CI, and foundations](#phase-1-worktree-workspace-ci-and-foundations)
- [Phase 2: Domain core and repositories](#phase-2-domain-core-and-repositories)
- [Phase 3: External services and sync](#phase-3-external-services-and-sync)
- [Phase 4: The server](#phase-4-the-server)
- [Phase 5: The CLI as a client, and parity](#phase-5-the-cli-as-a-client-and-parity)
- [Phase 6: Cutover](#phase-6-cutover)
- [Phase 7: Tauri UI foundation](#phase-7-tauri-ui-foundation)
- [Phase 8: Tauri UI complete, and UI releases](#phase-8-tauri-ui-complete-and-ui-releases)
- [Phase 9: The relay in Rust](#phase-9-the-relay-in-rust)
- [Risks](#risks)

---

## Shared context

Every phase reads this whole section first.

### The rewrite principle

This is **not** a line-by-line translation of the Python. Parity is required only for:

- **functionality**: everything goldman does today, it still does;
- **inputs**: CLI commands, arguments, flags, exit codes, config files and keys, environment variables, secret names, file and database paths, the database schema, the token store;
- **outputs**: CLI output, exports (JSON/CSV), emails, the data points the UI shows.

Everything behind those is designed fresh, as the most idiomatic, simple, clear, concise, maintainable, performant, and safe Rust. Read the Python to learn *what* a feature does and what its edge cases are (its tests are the best record of that), never to copy *how*. Don't port Python module boundaries, class hierarchies, or helper functions because they exist; don't keep a Python workaround unless the problem it works around also exists in Rust.

### Skills every phase loads

- `git-workflow` and `git-commit` before any branch or commit.
- `docs-project` (and `docs-user-guide` / `docs-dev-guide` when a change touches them).
- `mattpocock-skills:tdd` when writing a feature test-first.
- `git-release` in the phases that release (6, 8, 9).

There is no Rust conventions skill yet. Phase 6 asks the user whether to write one (`rust-projects`), alongside the Rust sections it adds to `git-release`.

### Working rules

- Follow `CLAUDE.md` exactly. In particular: run `scripts/ci-check.sh` before every push (the hook enforces it), watch the CI run afterwards, and never pin a test to the machine (time zone, locale, terminal size, file order). From phase 1 on, `ci-check.sh` runs the Rust checks too.
- Never read from or write to the user's real database, token store, or password store in tests. The [differential harness](#testing-and-parity) works on a *copy* of the real database, read-only commands only.
- Python stays in production on `main` until [Phase 6](#phase-6-cutover). Fixes made on `main` in the meantime are merged into `rewrite/rust` and given a Rust equivalent.
- At the end of each phase, record what was done, cut, or decided under that phase's **Results** heading, and commit the plan with the work.
- Each phase starts by reading the **Results** of the earlier phases and `git log` for work that was moved to it.

### Decisions

| Area | Decision |
|---|---|
| Language | Rust, stable toolchain pinned in `rust-toolchain.toml`. |
| Delivery | Phases 1–5 on a long-lived branch `rewrite/rust`, worked in a git worktree at `~/goldman-rust`, pushed to the same remote. Merging it to `main` (phase 6) is the production switch. |
| Binaries | **One binary per target, `goldman`**, doing everything: CLI, server, and (with the `ui` feature) the Tauri app. Headless installs build without `ui`. |
| Targets | Linux x86_64 and Windows x86_64. |
| Client/server | All data access goes through the server's HTTPS API, including the CLI on the server machine itself. Only `goldman server` (alias `listen`) is server-only. |
| Security | TLS 1.3, self-signed server cert pinned by the client after the user confirms its fingerprint (trust on first use). Per-device bearer tokens, stored hashed, revocable. No mTLS. |
| Discovery | mDNS (`_goldman._tcp.local`, crate `mdns-sd`) plus manual URL entry; the client saves the URL. |
| Scheduling | The server daemon owns every schedule: webhook-driven sync, scheduled sync, refresh, the five reports, and backup, all configured in `config.toml`. One systemd user service on Linux; on Windows, no service support (the user guide gives suggestions only). |
| Webhooks | Kept: Plaid → relay (Cloud Run) → Pub/Sub → server. Pub/Sub accessed by unary REST calls (pull, acknowledge, modifyAckDeadline, testIamPermissions), keeping today's hold-until-committed semantics. |
| Relay | Rewritten in Rust (crate `goldman-relay`, `publish = false`) with a Dockerfile that Cloud Build builds remotely; deployed by hand, never in CI. Last phase. |
| UI | Tauri v2; vanilla HTML/CSS/a little JS; Basecoat UI with the **Nova** style plus Chart.js; assets vendored and embedded, no build step, no CDN. Functional parity with the TUI, fresh design. |
| Plaid Link | Runs inside the Tauri webview. No OAuth redirect support. |
| Versioning | One app version in `[workspace.package]`, bumped with `cargo set-version --workspace --bump <part>` (cargo-edit). Separate API version (`/api/v1`). |
| Releases | Unchanged trigger: a version bump merged to `main` makes CI tag `vX.Y.Z` and release. Artifacts: Linux `.tar.gz` and `.deb`, Windows `.exe` in a `.zip`, each with and without UI; `cargo publish` for `goldman`. |

### Workspace layout

```
Cargo.toml              [workspace], [workspace.package] version, shared lints
rust-toolchain.toml
crates/
  goldman/              the published crate: lib + `goldman` binary
    migrations/         the numbered SQL files (001_initial.sql …), embedded
    templates/          minijinja email templates (and the Link page)
    ui/                 frontend assets, embedded (feature `ui`)
    src/ …              module layout decided in phase 1
  goldman-relay/        Cloud Run relay (publish = false), phase 9
deploy/                 goldman-server.service (systemd user unit)
scripts/ci-check.sh
```

The module layout inside `crates/goldman` is a phase 1 design decision. Aim for a few deep modules with small interfaces (domain, storage, external services, server, client, CLI, UI) rather than mirroring `src/goldman/`.

Likely crates (confirm each when it's first needed; prefer fewer dependencies): `clap` (derive), `serde`, `toml`, `rusqlite` (bundled), `tokio`, `axum`, `rustls`/`tokio-rustls`, `rcgen`, `reqwest` (rustls), `google-cloud-auth`, `lettre`, `minijinja`, `mdns-sd`, `tracing`, `thiserror`, `anyhow` (binary edges only), `rust_decimal` or integer cents for money, `jiff` or `chrono` for dates, `fs4` for file locks, `tauri` v2 (feature `ui`), `jsonwebtoken` (relay).

### Compatibility contract

The Rust build must work, unmodified, on a machine that ran the Python build:

- **Database**: opens the existing `goldman.db`, same schema. Migrations are the existing `001`–`009` SQL files plus any new ones, tracked by `PRAGMA user_version`; each runs in its own `BEGIN IMMEDIATE` transaction with the version re-read under the lock; a database newer than the newest migration is refused; WAL mode.
- **Config**: the same `config.toml`, same keys and meaning, same XDG paths on Linux (`$XDG_CONFIG_HOME/goldman`, `$XDG_DATA_HOME/goldman`, …). New tables: `[server]`, `[client]`, `[secrets]`, `[schedule]`. A key that is no longer used (for example `plaid.redirect_uri`, since OAuth redirects are dropped) is accepted with a warning, not an error.
- **Token store**: `~/.password-store/goldman/token.json.gpg`, version 1 JSON keyed by item_id, written with `gpg --encrypt` to recipients from the nearest `.gpg-id`, tmp file then rename, under an exclusive file lock. The legacy Quickstart shape is still read.
- **Secrets**: the same names and environment variables (`PLAID_CLIENT_ID`, `PLAID_SECRET`, `TYPESAFE_API_KEY`, `SMTP_PASSWORD`, `GCP_HOME_KEY`, …).
- **CLI**: the same commands, subcommands, arguments, flags, and exit codes, except `tui` (removed; `ui` replaces it) and `listen` (now `server`, with `listen` kept as a hidden alias). New commands: `server token add|list|revoke`, `connect`, `ui`.
- **Outputs**: JSON and CSV byte-identical; human tables equivalent (same data, same order, same formatting of money and dates); emails equivalent in content and look.
- **Windows** has no Python predecessor: it uses `%APPDATA%\goldman` for config, data, and state, Gpg4win for the token store and secrets, and Windows file locking.

### Server, API, and security

- `goldman server` runs the HTTPS API, the scheduler, and the Pub/Sub webhook source in one process. Bind address and port come from `[server]` (default `0.0.0.0` and one fixed port chosen in phase 4, avoiding common ones).
- **TLS**: on first start the server generates a key and self-signed cert covering its hostname, `localhost`, and its current LAN IPs (`rcgen`), stored with mode 0600 in its data directory. TLS 1.3 only.
- **Tokens**: `goldman server token add <device>` prints a random 256-bit token once; the server stores its hash with the device name. `token list` and `token revoke <device>` manage them.
- **Connecting**: `goldman connect [URL]` (or the UI's connect screen) browses mDNS when no URL is given, shows the server cert's SHA-256 fingerprint for the user to confirm, pins it, asks for the token, and saves URL + fingerprint in `[client]` and the token in `client-token`.
- **API**: JSON under `/api/v1`. Every response carries an `X-Goldman-Version` header (app version) and the API version. A client refuses a server whose API major version differs and says which side to upgrade; other differences only produce a notice.
- **Events**: `GET /api/v1/events` is a Server-Sent Events stream. The server sends a small typed event when data changes (sync committed, budget edited, link changed, job finished); clients refetch what is on screen.
- **Plaid secrets never leave the server.** Link tokens are created and public tokens exchanged through the API.

### Commands: where they run

| Command | Behaviour |
|---|---|
| `server` (`listen`) | Server only. |
| `db migrate` | Asks the server to migrate. |
| `db backup [--download FILE]` | The server backs up to its configured location; `--download` also copies it to the client. |
| `db path` | Prints the server's database path. |
| `db shell` | On the server machine (local DB present): read-write `sqlite3` shell, as today. From a client: read-only SQL REPL, queries run by the server. |
| `import amazon FILE` | Uploads the file; the server imports it. |
| `doctor` | The server's checks (config, secrets, token store, database, items) then the client's (connection, pin, token, version). |
| `config show` | Server config with secrets redacted, then client config. |
| `link …` | `link` opens a temporary localhost page on the client machine that drives Plaid Link through the server API. `list`, `import`, `remove`, `reset-login` go through the API. |
| everything else | Through the API. |

### Config, secrets, and files

- Secret resolution order: environment variable, then `[secrets]` in `config.toml`, whose values name a password-store entry (`plaid-client-id = "pass:plaid/client_id"`) that goldman decrypts itself with `gpg`. If the store is locked when the daemon starts or a job runs, the daemon logs it and retries with backoff rather than exiting.
- Client files, next to `config.toml`: `[client]` table (server URL, pinned fingerprint, UI settings such as theme), `client-token` (0600 on Linux, user-only ACL on Windows), `keybindings.toml`.
- A machine that is both server and client has both sets; its client connects to `https://localhost:<port>`.

### The UI

- `goldman ui`, or bare `goldman` when the build has `ui` and a display (`$DISPLAY`/`$WAYLAND_DISPLAY` on Linux; always on Windows), opens the app. Otherwise bare `goldman` prints the CLI help. A headless build answers `goldman ui` with "this build has no UI; install the `goldman` build with the UI".
- Frontend: vanilla HTML and CSS, a little vanilla JS for transitions and flourishes. Basecoat UI `basecoat-nova` stylesheet (no Tailwind; Basecoat component classes plus our own CSS), Basecoat JS for interactive components, Chart.js for charts. All vendored under `crates/goldman/ui/` and embedded in the binary.
- The JS never touches the network. It calls Tauri commands; the Rust side holds the API client (TLS pin, token) and the SSE subscription and forwards events to the webview.
- **Functionality**: everything the TUI does (Budgets with editing and adding caps; Transactions with search, filters by category/account/dates, review-only, sorting, re-categorizing, linking and unlinking orders, showing linked; Analytics: Overview, Trends, Spending, Recurring, Anomalies; Balances; period navigation), plus connect, Link, settings, and About. The look is new, following UI/UX best practice. The user reviews visuals and asks for changes; don't imitate the TUI.
- **Keybindings**: every action is a named command (`transactions.filter.category`, `budget.edit-cap`, …) with a default key or chord, all listed in a command palette (`Ctrl+K`). A settings screen rebinds by key capture, flags conflicts, and resets to defaults. Overrides live in `keybindings.toml`, editable by hand.
- Theme follows the system light/dark setting, with a light/dark/system override saved in `[client]`.
- About shows client and server app versions and the API version. Manual refresh is always available.

### Testing and parity

- **Unit and integration tests** are written fresh in Rust for the behaviour the Python tests pin down: port the *cases*, not the test code. Sources: `tests/unit` (1152 tests), `tests/integration/conformance` (273 repository contract tests), `tests/integration/app` (243 CLI tests), `tests/integration/adapters` and `core`. The 72 TUI tests are dropped.
- Tests use fakes behind traits for Plaid, Jev, Pub/Sub, SMTP, gpg, and the clock. Live sandbox tests (Plaid sandbox, GCP, Jev) are `#[ignore]` and run only on request, like today's `sandbox` marker.
- **Differential harness** (built in phase 1, completed in phase 5): runs the same read-only command lines through the Python CLI (from the `main` checkout at `~/goldman`) and the Rust CLI against copies of the same database, and diffs the results. JSON and CSV must match byte for byte; tables are compared after normalizing whitespace. It runs against (1) a committed fixture database built from deterministic data and (2) a temporary copy of the user's real database, which is never modified and never committed. It runs in CI on the branch (fixture only) and locally (both).
- Every test pins its environment: `TZ=UTC`, fixed clock, fixed locale, no reliance on the terminal or installed tools.

### Branches, CI, builds, and releases

- **Branches**: phases 1–5 branch off `rewrite/rust` and merge back into it (per `git-workflow`). Phase 6 merges `rewrite/rust` into `main`. Phases 7–9 are normal feature branches off `main`.
- **CI on the branch** (`integration.yaml`): Rust jobs on `ubuntu-latest` and `windows-latest`: `cargo fmt --check`, `cargo clippy --all-targets --all-features -- -D warnings` (Linux; Windows without `ui` until phase 7), `cargo test --locked` with `TZ=UTC`; the differential harness on the fixture; and the existing Python and relay jobs, unchanged, until the Python they test is deleted.
- **`scripts/ci-check.sh`** mirrors CI exactly on the local machine (Linux jobs), with the pinned toolchain, `--locked`, and `TZ=UTC`. Whenever CI gains a step, `ci-check.sh` gains it in the same commit.
- **Builds**: the `ui` Cargo feature is on by default. With UI: `cargo install goldman`; headless: `cargo install goldman --no-default-features`. The UI build on Linux needs the webkit2gtk-4.1 development packages (documented).
- **Release artifacts** (from phase 6 for headless, phase 8 for UI):
  - `goldman-X.Y.Z-linux-x86_64.tar.gz` and `goldman-headless-X.Y.Z-linux-x86_64.tar.gz` (one binary each);
  - `goldman_X.Y.Z_amd64.deb` and `goldman-headless_X.Y.Z_amd64.deb` (conflicting packages; full metadata; the UI one depends on webkit2gtk and ships a desktop entry and icon; both ship `/usr/lib/systemd/user/goldman-server.service`, not enabled);
  - `goldman-X.Y.Z-windows-x86_64.zip` and `goldman-headless-X.Y.Z-windows-x86_64.zip` (one `goldman.exe` each);
  - `cargo publish -p goldman`, with a `CARGO_REGISTRY_TOKEN` repository secret the user adds once.
- **Release notes** say which components changed (server, client, UI, CLI) and whether the API version moved.
- `goldman --version` prints `goldman X.Y.Z (api v1)`.

### Reminders owed to the user

- **After phase 9**, once the user says their own checks of the Rust relay are done: remind them to replace the deployed Python relay with the Rust one, and give copy-pasteable `gcloud` commands (see [Phase 9](#phase-9-the-relay-in-rust)).

---

## Phase 1: Worktree, workspace, CI, and foundations

**Read first**: [Shared context](#shared-context); `CLAUDE.md`; `docs/developer-guide.md`; `pyproject.toml`; `.github/workflows/`; `scripts/ci-check.sh`, `scripts/claude-pre-push.sh`, `.claude/settings.json`; `src/goldman/app/config.py`, `src/goldman/app/logging.py`; `src/goldman/core/money.py`, `clock.py`, `errors.py`, `models.py`; `src/goldman/adapters/sqlite/` (connection, migrations); the matching tests.

**Steps**

1. Make sure this plan is committed on `main`. Create branch `rewrite/rust` from `main`, add a worktree at `~/goldman-rust`, push the branch. Work in the worktree from here on.
2. Create the Cargo workspace ([Workspace layout](#workspace-layout)): root `Cargo.toml` with `[workspace.package]` (version continuing from `_version.py`, edition 2024, license MIT, repository), workspace lints (clippy pedantic where it helps, `unsafe_code = "forbid"`), `rust-toolchain.toml` pinning a stable version, `crates/goldman` with a lib and a `goldman` binary. Add `.gitignore` entries for `target/`.
3. Decide and write down (in **Results**) the module layout of `crates/goldman`.
4. CI: add the Rust jobs to `integration.yaml` (Linux and Windows) and the same Linux steps to `scripts/ci-check.sh`. Keep the Python and relay jobs.
5. Foundations, test-first:
   - platform paths (XDG on Linux, matching today's resolution rules exactly; `%APPDATA%\goldman` on Windows);
   - config loading for every existing key, with the same defaults, validation, and error messages (new tables only parsed, not used yet);
   - secrets resolution (env, then `[secrets]` via gpg) behind a trait, with a fake for tests;
   - money, dates/periods, clock, the error type, logging with `tracing`;
   - the SQLite layer: open with WAL, embedded migrations (copy `001`–`009` into `crates/goldman/migrations/`), the migration runner with today's locking and refusal rules. Test it against databases created by the Python migrations at each version.
6. Differential harness skeleton: the runner (a Rust integration test that is skipped unless `GOLDMAN_DIFF_PY` points at the Python CLI, or a small `xtask`; choose and record), the fixture database builder (deterministic data written through the Python CLI or repositories, committed as a SQL text dump), and one passing case (`goldman --version` normalized, or `config show` on a fixture config).
7. Minimal `goldman` CLI skeleton with clap: `--version`, `config show` for local config, help. Bare `goldman` prints help.
8. Update `docs/developer-guide.md` on the branch with a "Rust build" section (toolchain, layout, how to run checks, the harness).

**Deliverables and checks**

- Worktree and branch exist and are pushed; CI green on Linux and Windows; `ci-check.sh` green locally.
- Paths, config, secrets, migrations covered by tests; Python-created databases at versions 1–9 open and migrate.
- The harness runs one case against the fixture DB.

**Cut line**: if time runs short, the fixture database builder can move to phase 2; the paths, config, and migration work cannot.

**Acceptance**: `cargo test` green on both OSes; `goldman config show` in Rust prints the same as Python for the user's real config (secrets redacted).

**Branch and release**: work on a feature branch off `rewrite/rust`, merge into it, push. No release.

**Results**

Done on 2026-12-06 (branch `feat/rust-foundations`, merged into `rewrite/rust`).

- **Setup**: the plan was merged to `main` and pushed, which also released v0.20.0 (the user chose to). `rewrite/rust` was branched from it with a worktree at `~/goldman-rust`. The workspace version is 0.20.0, the toolchain is pinned to 1.96.0, and lints are clippy pedantic plus `unsafe_code = "forbid"`.
- **Module layout** of `crates/goldman/src` (recorded in the developer guide's [Rust build](../../DEVELOPER_GUIDE.md) section): `cli.rs`; `config/` (`Env`, `Paths`, loading, rendering); `secrets.rs`; `domain/` (pure: `Money`, `Period`, `Clock`); `storage/` (SQLite); `logging.rs`; `error.rs`. Later phases add `services/`, `server/`, `client/`, and `ui/` beside them. `Env` is a snapshot of the environment that every function takes instead of reading the process, so tests build it by hand.
- **Crates used so far**: clap, jiff 1.x (where `Zoned` is now `ZonedDateTime`), rusqlite (bundled), thiserror, toml (with `preserve_order`, so errors list keys in file order), tracing, tracing-subscriber; tempfile for tests. There is no serde, regex, or anyhow yet. Money is `i64` cents plus `Currency`, not `rust_decimal`.
- **Decisions**:
  - One `Error` enum (`Config`, `Secret`, `InvalidAmount`, `Storage`), with messages worded as the Python build words them. Later phases add variants as they need them.
  - `[secrets]` values must be `"pass:<entry>"`; anything else there is refused as a possible secret, without echoing it. Only the first line of a pass entry is used, except for `gcp-home-key` (multi-line JSON).
  - `[server]` (`bind`, `port`) and `[client]` (`url`, `fingerprint`, `theme`) are validated, while `[schedule]` is kept as a raw table. Phase 4 sets the server port's default and the schedule keys.
  - `plaid.redirect_uri` loads with a warning and still renders, so `config show` matches Python; a localhost URI is still refused in production.
  - `config show` renders `[secrets]` and its status lines only when the file has `[secrets]`. It doesn't render `[server]`, `[client]`, or `[schedule]` yet (phase 5's `config show` split).
  - On Windows, the home directory is `%USERPROFILE%`, the password store is `%USERPROFILE%\.password-store` (or `PASSWORD_STORE_DIR`), and the time zone comes from jiff's system lookup.
  - The lock directory is `$XDG_RUNTIME_DIR/goldman` if set, else `~/.local/state/goldman`, as in Python (not `$XDG_STATE_HOME`).
- **Migrations**: `crates/goldman/migrations/` holds copies of 001–009, listed in `storage::MIGRATIONS`. A test fails if one differs from the Python copy while the Python copy exists. `scripts/make-db-fixtures.py` dumps the databases the Python migrations build at each version 1–9 (rows seeded at v1) to `tests/fixtures/python-db/`. The Rust migration of every one equals Python's v9, schema and rows.
- **Harness**: a Rust integration test (`tests/diff.rs`), chosen over an `xtask` because it needs no extra crate and `cargo test` already runs it. It runs when `GOLDMAN_DIFF_PY` names the Python CLI; CI and `ci-check.sh` set it to the locked venv's `goldman`. There are 7 cases (`--version` normalized, four `config show` variants with stdout and stderr byte-identical, and two usage errors compared by exit status), all passing.
- **Cut** (moved to phase 2, as the cut line allows): the fixture database built through the Python repositories, and harness runs against a copy of the real database. No phase 1 command reads the database, so both would have been untested plumbing. The `python-db` dumps are a starting point for the fixture.
- **Acceptance**: `goldman config show` from the Rust build prints exactly what the Python build prints for the user's real config. 99 Rust tests pass locally and `ci-check.sh` is green. CI on `rewrite/rust` (run 47716447060) passed on Linux and Windows: the Python, relay, and both Rust jobs. The first two runs failed on Windows only. The cause was an import used only by Unix-only tests, and a migration comparison that CRLF checkouts broke. Lint for Windows locally before pushing with `cargo clippy --target x86_64-pc-windows-gnu`, after `rustup target add x86_64-pc-windows-gnu`; rusqlite's C build needs a MinGW compiler or a stand-in `CC_x86_64_pc_windows_gnu`.
- **Hook gap**: the pre-push hook in `.claude/settings.json` runs `scripts/ci-check.sh` from `$CLAUDE_PROJECT_DIR`, which is the `main` checkout, not the worktree being pushed. Until the user decides otherwise, phases 2–5 run `~/goldman-rust/scripts/ci-check.sh` by hand before every push.

---

## Phase 2: Domain core and repositories

**Read first**: [Shared context](#shared-context); phase 1 **Results**; `src/goldman/core/` (models, budgets, categories, transaction_categories, classification, alerts, insights, reports, reconcile, orders, recurring, repositories, ports); `src/goldman/adapters/sqlite/` (repositories, mappers); `tests/unit/`, `tests/integration/conformance/`; `docs/user-guide.md` sections Budgets, Categorizing transactions, Reports, Alerts, Reconciliation.

**Steps**

1. List every domain behaviour the Python tests pin down, grouped by area, and record the list in **Results** as the phase's checklist. Mark which are behaviours (port them) and which are Python implementation details (skip them).
2. Design the domain types and storage interface fresh. Prefer plain data types and functions over trait objects; use a trait only where a second implementation exists (fakes, other backends).
3. Implement, test-first, area by area: categories and transaction categories, budgets and periods, classification rules and the review queue, alerts (budget and large-charge), insights and analytics data, reports (data, not rendering), reconciliation (Amazon and PayPal orders), recurring.
4. Implement the SQLite storage and port the repository conformance cases against it.
5. Extend the fixture database to cover every area.

**Deliverables and checks**: the checklist from step 1, every item ticked or recorded as cut; tests green on Linux and Windows.

**Cut line**: insights/analytics may move to phase 4 (where the API needs them) if the phase runs long; record it.

**Acceptance**: every domain behaviour on the checklist has a passing Rust test.

**Branch and release**: feature branch off `rewrite/rust`, merge into it. No release.

**Results**

Phase 2 was split into two sessions, as [Risks](#risks) allows: **2a** and **2b**, both done. The checklist from step 1 is [003-phase-2-checklist.md](#phase-2-checklist-domain-behaviours-the-python-tests-pin-down): every behaviour, ticked, skipped with a reason, or moved to a later phase.

**Session 2a**, done on 2026-12-06 (branch `feat/rust-domain-core`, merged into `rewrite/rust`): the checklist, the storage interface with both backends and every conformance contract, budget categories, transaction categories, budgets, and classification.

- **Storage design**: one trait, `storage::Tx`, an atomic transaction with a method per read or write, each documented with its contract; `Database::begin` starts one, `commit(self)` ends it, and dropping it rolls back. The user chose to keep a fake backend, so there are two implementations: `SqliteDb` (`BEGIN IMMEDIATE` on a fresh connection per transaction) and `MemoryDb` (a copy of the state under a mutex, swapped in on commit). The analytics queries (`spend_by_category`, `budget_status`, `monthly_trend`) are `Tx` methods too, rather than a separate repository.
- **Domain operations** are functions over `&mut impl Tx` in `domain::categories`, `domain::budgets`, and `domain::classify`; `classify_transactions` takes `&impl Database` because it calls the classifier between a read transaction and a write transaction. `Classifier` is a trait (Jev arrives in phase 3), synchronous for now: phase 3 decides whether the server calls it from a blocking task or makes it async.
- **Records** are plain structs in `domain::model`. Local ids are `i64` in an `id` field that `insert_*` assigns (build new ones with `id: 0`). External ids (Items, accounts, transactions) are `String`s, not newtypes. Enums are stored as their Python text values.
- **Errors**: `Error` gained `NotFound`, `Duplicate`, `Invalid` (a record breaking its own rules, Python's `ValueError`), `Budget`, and `Rule`.
- **Formats** the SQLite backend writes match the Python build's byte for byte: timestamps (`2026-11-21T12:00:00.000000+00:00`), thresholds JSON (`[0.5, 1.0]`), sent-log thresholds (`repr(float)`). A test reads every kind of row from the Python-built v9 database through `Tx`.
- **Decisions**:
  - `set_budget` takes an `Effective` (next period, current period, or a day); the "both a date and `--now`" error is `Effective::from_flags`, for the CLI to call.
  - Rule regexes use the `regex` crate (no look-around or backreferences). `validate_rule` refuses such patterns, and a stored one is skipped with a warning when classifying rather than failing the run. Text matching uses `to_lowercase` where Python used `casefold`.
  - `backup_database` moves to phase 4 with `db backup`. Lineage inheritance (sync) and `inherit_refund_categories` with the Amazon import's domain logic move to phase 3, where sync and the export parser are written.
- **Tests**: 367 Rust tests pass on Linux (`conformance.rs` 160, `budgets.rs` 58, and `classify.rs` 47, counting both backends, plus phase 1's), `ci-check.sh` is green, and clippy is clean for Windows. Three deliberate bugs (case-sensitive name order, exact matching as contains, overwriting `first_seen_at`) each failed tests before being reverted.

**Session 2b**, done on 2026-12-06 (branch `feat/rust-alerts-reports`, merged into `rewrite/rust`): notifications, alerts, report data, reconciliation, recurring streams, and the fixture database with a domain-level parity test. Every checklist item is ticked or recorded as moved.

- **Modules**: `domain::notify` (the `Notifier` trait, `send_once`, `force_send`), `domain::alerts`, `domain::reports`, `domain::reconcile`, and `domain::recurring`, each a set of functions over `Tx` or `Database` as in 2a.
- **Decisions**:
  - A failed send is a new error variant, `Error::Notifier(NotifierError)`, so `send_alerts` stops at a mail outage but still returns storage errors.
  - `evaluate_alerts` reads everything in one transaction (Python used two), and returns `Alert`, an enum of threshold and charge alerts. `AlertSettings` carries the default thresholds, the single-charge limit, per-category limits (keyed by lowercased name), and the week start.
  - Threshold crossing is exact decimal arithmetic on the threshold's shortest decimal text, as Python's `Decimal(str(t))` did.
  - `build_report` takes a `Tx`. It adds amounts as cents in dollars, as the analytics do, so a stray currency can't stop a report.
  - Reconciliation's claim sources are a closed enum (`ClaimSource::Amazon`, `ClaimSource::PayPal`) rather than Python's protocol, and `reconcile` takes the link time rather than a clock. The tests build Amazon details as the import stores them, since the export parser arrives in phase 3.
  - `RecurringStream` lives in `domain::recurring`, with `Frequency` and `StreamStatus` enums that read unknown Plaid names as `Unknown`. Phase 3's Plaid client fills it.
- **Cut** (as the cut line allows): insights move to phase 4, with the analytics endpoints. Phase 4 step 10 picks them up, with `backup_database`.
- **Fixture database and parity** (the user chose a domain-level diff, since no Rust command reads the database before phase 5): `scripts/make-fixture-db.py` builds the fixture through the Python repositories with rows in every table and writes `tests/fixtures/fixture-db/goldman.sql`. It also writes `expected.json`, the output of `scripts/domain-snapshot.py`, which records what the Python domain code computes: the review queue, budgets, analytics, the five reports (due and so far), alerts, and a reconciliation dry run. `tests/parity.rs` computes the same in Rust and compares. With `GOLDMAN_PARITY_DB` it does this on two `VACUUM INTO` copies of a real database. On the user's real database (as of 2026-12-06) both builds gave identical results, and the original was untouched. CLI harness cases that read the database come in phase 5.
- **Tests**: 635 Rust tests pass on Linux (268 new: `alerts.rs` 89, `reconcile.rs` 110, `reports.rs` 31, `notify.rs` 24, `recurring.rs` 11, `parity.rs` 3). `ci-check.sh` is green and clippy is clean for Windows. A deliberate bug in each new module failed tests before being reverted. The first float bug survived because the Python test's 0.7 × $100 is exact in floating point, so the test now uses 0.07 × $100 and 1.1 × $1. A report bug survived the first parity run, so the snapshot now covers the reports of the current periods too.
- **Still owed before the cutover**: check the user's stored rules for Python-only regex syntax.

---

## Phase 3: External services and sync

**Read first**: [Shared context](#shared-context); phase 1–2 **Results**; `src/goldman/adapters/` (plaid_gateway, token_store, jev, email, amazon_export, pubsub); `src/goldman/core/sync.py`, `webhooks.py`; `src/goldman/app/link/`; `src/goldman/templates/email/`; their tests; `docs/developer-guide.md` sections on Plaid, the token store, Jev, email, and webhooks.

**Steps**

1. **Plaid client** with `reqwest` + `serde` for the endpoints goldman uses: `/link/token/create`, `/item/public_token/exchange`, `/item/get`, `/accounts/get`, `/institutions/get_by_id`, `/item/remove`, `/item/webhook/update`, `/transactions/sync`, `/transactions/recurring/get`, `/transactions/refresh`, `/sandbox/item/reset_login`, `/sandbox/item/fire_webhook`. Typed errors that separate permanent from transient failures.
2. **Token store**: gpg read/write with the [compatibility contract](#compatibility-contract) rules; `fs4` locking; works with Gpg4win on Windows.
3. **Jev client**: `POST https://api.typesafe.ai/v1/systemone` with bearer auth; the same request content goldman sends today (merchant, name, direction, whole-dollar amount, Plaid category, account type; one `category` choice with criteria); 10 s timeout, 2 retries; auth errors permanent, rate limit/5xx/connection transient. Check the OpenAPI spec at `https://api.typesafe.ai/openapi.json`.
4. **Email**: `lettre` SMTP with STARTTLS and the configured CA file (Proton Bridge); port the five templates to `minijinja` with the `money`, `signed_money`, `percent`, `ljust`, `rjust` filters and strict undefined. Compare rendered output with the Python renderer on fixture data.
5. **Amazon export import**.
6. **Pub/Sub source** over REST: `google-cloud-auth` (service-account JSON from `GCP_HOME_KEY`, else ADC); `pull`, `acknowledge`, `modifyAckDeadline`, `testIamPermissions`. Webhook parsing and the action mapping (transactions sync, item status changes, ignore).
7. **Sync**: the sync pipeline (fetch, store, classify, alert, item status) as a library function the server and tests call.
8. Sandbox tests behind `#[ignore]`.

**Deliverables and checks**: each service has a fake and tests; email output compared with Python; sandbox tests pass when run by hand with credentials (ask the user before running them).

**Cut line**: none of steps 1–7 can be cut; sandbox tests can move to phase 5.

**Acceptance**: a sync against fakes produces the same database state as the Python sync on the same inputs.

**Branch and release**: feature branch off `rewrite/rust`, merge into it. No release.

**Results**

Phase 3 is split into two sessions, as [Risks](#risks) allows: **3a** (Plaid client, token store, sync, and this phase's acceptance check) and **3b** (Jev, email, the Amazon import, Pub/Sub and webhook parsing, sandbox tests). 3a does steps 1, 2, 7 and the acceptance; 3b does steps 3–6 and 8.

**Machine limits (every session).** The development machine has 4 cores and 3.7 GiB of RAM, with `/tmp` held in RAM; parallel Rust builds have twice made it unusable. `~/.cargo/config.toml` sets `build.jobs = 1` and `RUST_TEST_THREADS = 1`: don't raise or override them. Run the check under a memory cap, in the background: `systemd-run --user --scope -p MemoryMax=1500M -p MemorySwapMax=256M -p CPUQuota=100% -- timeout 5400 nice -n 19 scripts/ci-check.sh`, and wrap other cargo commands the same way. Don't put a `CARGO_TARGET_DIR` or other large output in `/tmp`. Never loop full rebuilds: to check that tests catch a bug, inject at most one or two, one at a time, each under `timeout`, because a mutation can make a loop infinite. Give subagents the same limits. Test files stay separate, one per area; don't merge them to save linking.

**Session 3a, done** (2026-12-07, branch `feat/rust-plaid-sync`, merged into `rewrite/rust`): steps 1, 2, and 7, and the acceptance check.

- `services::plaid`: the `Plaid` trait (all twelve endpoints) and `PlaidClient` over reqwest's blocking client, with `PlaidError { message, code, transient }`, `is_login_required()`, and messages worded as Python's (`Plaid item/get failed (CODE): detail`, redacted). Credentials go in the `PLAID-CLIENT-ID` / `PLAID-SECRET` headers with `Plaid-Version: 2020-09-14`. `raw_json` is written as Python's `json.dumps(record, sort_keys=True)` wrote it (`python_json`). `tests/plaid.rs` (39 tests) runs the client against `tests/support/mock_http.rs`, a localhost HTTP server; the recorded Plaid responses were copied to `tests/fixtures/plaid/`.
- `services::gpg`: the `Gpg` trait and `SystemGpg` (no shell, 2-minute timeout); `secrets::GpgPass` now uses it too.
- `services::tokens`: `TokenStore<B: TokenBackend>` with `PassBackend<G: Gpg>`, the version 1 document (Quickstart shape read), entries kept in document order, Python's error messages, and the lock through std's `File::lock` (no `fs4`). `tests/tokens.rs` (36 tests) includes one against real gpg with a throwaway keyring, skipped where gpg is missing.
- `sync.rs` (top level, not in `domain`, because it calls services): `LinkedItem` (from `TokenEntry`), `sync_item`, `sync_items`, `ItemOutcome::summary`, `classify_synced` (reconcile, then classify), and `check_alerts` (evaluate, unsent, send; the notifier is built only when something is due). Lineage inheritance, moved here from phase 2, is in `sync_item`. `tests/sync.rs` (104 tests, both backends, including `classify_synced` and `check_alerts`) ports `tests/unit/goldman/core/test_sync.py` and the recorded-sandbox cases of `tests/integration/core/test_sync_sqlite.py`, with `tests/support/fake_plaid.rs`.
- `Error` gained `Plaid(PlaidError)` and `TokenStore(String)`.
- Acceptance: `scripts/sync-snapshot.py` runs `tests/fixtures/sync-parity/scenario.json` through the Python sync, and `tests/sync_parity.rs` requires the Rust sync to leave every table the same.
- CI is green on Linux and Windows (`eafcc8c`). The first run failed on Windows, where the token store couldn't have written (`sync_all` on a read-only handle). To run Windows clippy locally without mingw, point `CC_x86_64_pc_windows_gnu` and `AR_x86_64_pc_windows_gnu` at stub scripts that only create their output files, with a separate `CARGO_TARGET_DIR`: clippy never links.

Decisions:

- Services are blocking (reqwest's blocking client, like the synchronous `Classifier` and `Notifier`); phase 4's server calls them on blocking threads.
- TLS is rustls with reqwest's default `aws-lc-rs` provider, because rustls 0.23.48 deprecates its `ring` provider. CI builds it on Windows.
- `serde_json` has `float_roundtrip` (Plaid amounts parse exactly; the separate dev-dependency entry is gone) and `preserve_order` (the token document keeps its Items in file order, as Python's dict did).
- `PlaidSettings` has no `redirect_uri`: OAuth redirects are dropped.
- `token.json` is written with Python's key order and `indent=2`, but non-ASCII as UTF-8 rather than `\u` escapes; both builds read either.

**Session 3b, done** (2026-12-07, branch `feat/rust-services-3b`, merged into `rewrite/rust`): steps 3–6 and 8.

- `services::jev`: `JevClient`, the `Classifier`. Retries as the Python SDK did (twice, on connection failures, 408, 429, and 5xx, honouring `Retry-After`, within 30 s).
- `services::email`: `render_report`, `render_alert`, `render_item_status`, and `SmtpNotifier` (`send` and `check`). `scripts/email-snapshot.py` and `tests/email_parity.rs` require every rendered subject, text, and HTML to equal Python's byte for byte.
- `services::amazon::read_export` and `domain::orders` (`apply_export`, `inherit_refund_categories`, and `import_orders`, the whole pipeline the server will call). `tests/amazon_parity.rs` requires the same database as the Python importer's.
- `services::pubsub`: the `MessageSource` trait and `PubSubClient` over REST. `domain::webhooks`: `parse_webhook` and `action_for`.
- `tests/sandbox.rs`: Plaid (link token; sync of a new Item), Jev, and Pub/Sub, all `#[ignore]`. **They have not been run**: ask the user first.
- `Error` gained `ExportFormat` and `MessageSource`.
- CI is green on Linux and Windows (`9750613`, [run](https://github.com/1npo/goldman/actions/runs/48006021206)).

Decisions:

- SMTP uses lettre with `native-tls` and a vendored OpenSSL on Linux, not rustls: rustls refuses a certificate marked as a CA presented as the server's, which is what Proton Bridge serves, and lettre takes no custom verifier. Building needs `perl` and `make`, but no `libssl-dev`. With `ca_file` set, only that certificate is trusted, as in Python.
- `google-cloud-auth` signs Pub/Sub calls (about 50 crates, async, run on a one-thread tokio runtime inside the client). It gives no project id, so ADC's project is read from `GOOGLE_CLOUD_PROJECT`, the credential file, or gcloud's configuration; the GCE metadata server is not asked.
- `MessageSource` has no fake yet: phase 4's listener is its first consumer and writes one.
- The `dev` profile (which `test` inherits) keeps only line tables, to make linking the test binaries cheaper.

---

## Phase 4: The server

**Read first**: [Shared context](#shared-context), especially [Server, API, and security](#server-api-and-security) and [Commands: where they run](#commands-where-they-run); phase 1–3 **Results**; `src/goldman/app/listen.py`, `listen_cli.py`, `sync_cli.py`, `report_cli.py`, `alerts_cli.py`, `db_cli.py`, `doctor.py`; `src/goldman/app/tui/service.py` (what the UI needs); `deploy/systemd/` (today's schedules and secrets).

**Steps**

1. Choose the default port; record it.
2. `goldman server` (+ hidden `listen` alias): `tokio` runtime, `axum` over `rustls` with TLS 1.3 only, cert generation and reuse, token auth middleware, mDNS advertisement, graceful shutdown (finish the current sync, start no other, return held messages unacked).
3. `server token add|list|revoke`.
4. API v1: endpoints for every read and write the CLI and UI need (the TUI's `service.py` plus every CLI command), versioning headers, consistent JSON errors. Document the API in `docs/developer-guide.md`.
5. SSE event stream and the events listed in the shared context.
6. Scheduler, configured in `[schedule]`, with today's systemd schedules as defaults: sync every 4 h at :15, refresh 06:45 followed by a sync, daily/weekly/monthly/quarterly/annual reports at today's times, backup 03:30, idle sync after 6 h. Job history kept in memory and exposed via the API.
7. Webhook loop on the scheduler: hold TRANSACTIONS messages per Item, debounce, extend deadlines, ack only after the sync commits, retry with backoff, item-status messages at once; today's constants.
8. Secrets loaded through the resolver at job time; locked store → retry.
9. `deploy/goldman-server.service` (one user unit, replacing all of today's units).
10. The work moved here from phase 2 (see the [checklist](#moved-to-phase-4)): insights, test-first from `test_insights.py`, for the analytics endpoints; `backup_database` with `db backup`. Add insights to `scripts/domain-snapshot.py` and `tests/parity.rs`, so the parity test covers them.

**Deliverables and checks**: integration tests that start the server on an ephemeral port with a temp data dir and exercise auth (missing, wrong, revoked token), version headers, every endpoint, SSE, the scheduler (fake clock), and the webhook loop (fake Pub/Sub).

**Cut line**: mDNS advertisement can move to phase 5 (with the browsing side).

**Acceptance**: a server running against a copy of the real database answers every endpoint; a fake webhook produces a sync and an SSE event.

**Branch and release**: feature branch off `rewrite/rust`, merge into it. No release.

**Results**

Phase 4 is split into three sessions, as [Risks](#risks) allows: **4a** (steps 1, 2 without mDNS, 3, and 10, plus the server's first endpoint), **4b** (steps 4 and 5: the API and the event stream), and **4c** (steps 6–9: the scheduler, the webhook loop, secrets at job time, the systemd unit; and mDNS, unless it moves to phase 5).

**Session 4a, done** (2026-12-11, branch `feat/rust-server-4a`, merged into `rewrite/rust`): steps 1, 3, 10, and the part of step 2 that doesn't need the API.

- **Port**: `[server] port` defaults to **24443**, below Linux's outgoing-connection range (32768+) and not a registered port. The default bind is `0.0.0.0`.
- **`server` module** (`crates/goldman/src/server/`): `RunningServer` runs the server on its own thread (tests start it on port 0, and `server::run` waits for SIGTERM or Ctrl-C), `api.rs` has the router, `devices.rs` the tokens, and `tls.rs` the certificate. The accept loop is hyper-util over `tokio-rustls` with axum's `Router` as the service, not `axum-server`, to keep the dependencies few. HTTP/1.1 only, which SSE needs nothing more than.
- **TLS 1.3 only**, `aws-lc-rs`, no client certificates. The certificate is ECDSA P-256 and self-signed, made on first start (names: `localhost`, the hostname, `127.0.0.1`, `::1`, every interface address), mode 0600, and never regenerated by the server because clients pin its SHA-256 fingerprint. `serve` prints the address and fingerprint on start.
- **Device tokens** live in `devices.json` in the data directory, not in the database: a new migration would make the Python build, which refuses a newer schema, unusable until phase 6. The file holds each device's SHA-256 token hash and is read on every request, so `token revoke` needs no signal. `server token add|list|revoke` are in the CLI; `listen` is a hidden alias of `server`.
- **API so far**: a bearer token on every path (an unknown path without one is a 401), `X-Goldman-Version` and `X-Goldman-Api-Version` on every response, JSON errors (`{"error": {"code", "message"}}`), and `GET /api/v1/about`. The convention is in the developer guide's new Server section.
- **Insights** (`domain::insights`, from `test_insights.py`): every function ported, with `entries()` building the `Entry` list from a `Tx`. `scripts/domain-snapshot.py` and `tests/parity.rs` now cover the insights of four periods and net worth now and over time. The parity test passes on the fixture and on a copy of the user's real database (2026-12-11), which exercises recurring charges and anomalies the fixture lacks (it has no recurring series and no year-ago data).
- **`storage::backup`** (SQLite's online backup, mode 0600, refuses an existing file, removes a failed copy) is ready for `db backup` in phase 5 and the backup job in 4c.
- **Cut and moved**: mDNS advertisement has not been started; the cut line allows moving it to phase 5.
- **Tests**: `insights.rs` 40, `backup.rs` 5, `server.rs` 18, six more in `cli.rs`.

**Session 4b, done** (2026-12-11, branch `feat/rust-server-4b`): steps 4 and 5, for everything that needs only the database. The API is documented in the developer guide's Server section; `tests/api.rs` has 33 tests that call each endpoint over HTTPS on a temporary database and a fixed clock.

- **Layout**: `server/api/` has a file per group: `budgets`, `reference` (categories, accounts, items, status), `transactions`, `links` (links, rule options, re-categorizing), `manage` (category and rule changes), `analytics` (analytics, balances, reports), `admin` (reconcile, `db`, Amazon import, sent alerts), and `events`. Handlers run the synchronous database code through `blocking`, and take bodies and queries through `Body` and `Params`, whose rejections use the API's error shape.
- **JSON**: the domain records derive `Serialize`, so a response is the record. Money is `{"amount", "currency"}` (exact text), a period is `{"kind", "start", "end"}`, and `Transaction.raw_json` is skipped. The text enums also deserialize. Derived values such as `CashFlow::net` are not sent; the UI computes them from the fields.
- **Errors**: `Error::NotFound` is 404, `Duplicate` 409, `Invalid`, `Budget`, `Rule`, `InvalidAmount`, and `ExportFormat` 422, and the rest 500 with the cause only in the log. A missing budget category is a `Budget` error, hence 422, as the CLI's exit code was.
- **Events**: `GET /events` starts with `hello`, then sends `budget_changed`, `categories_changed`, `rules_changed`, `categorized`, or `link_changed` after the matching write commits. They carry no data. The events for a finished sync or job come with the scheduler in 4c.
- **Decisions**: `ServerOptions` gained `database`, `clock`, and `week_start`. Dependencies added: axum's `query` feature (pulls in `serde_urlencoded`, already locked), `tokio-stream` (`sync` only) for the SSE stream, and jiff's `serde` feature. `storage::backup_into` writes `<name>-YYYYMMDD-HHMMSS.db` and keeps the newest N; the 4c backup job calls it. `POST /import/amazon` takes the zip as the raw body and classifies with rules only until secrets are available (4c).
- **Cut and moved to 4c**: the endpoints that call Plaid, Jev, or mail: sync, classify, `link`, `items set-webhook|fire-webhook`, `recurring`, `alerts check|test`, `email test`, sending reports, and `doctor`. They need the secrets resolved at job time, which is step 8. Also moved: `rules test`, which the CLI client can do with `rules` and `transactions`, `db backup --download`, and the read-only `db shell` (phase 5, with the client). `config show` is served by the CLI on the server machine; a client-side view comes with phase 5.
- **Tests**: `tests/api.rs` 33, `tests/backup.rs` 2 more. Clippy is clean.

**Session 4c, part 1, done** (2026-12-12, branch `feat/rust-server-4c`): steps 6, 7, 8, and 9, and some of the endpoints moved here from 4b. Documented in the developer guide's Server section.

- **Webhook loop** (`server::listener`, 26 tests): a port of the Python `Listener`, with a fake `MessageSource` and a fixed clock.
- **Scheduler** (`server::schedule`, 9 tests, plus API tests): `[schedule]` with today's timers as defaults (keys in the developer guide). Decision: a run missed while the server was down is **not** made up (the timers had `Persistent=true`); a retryable failure retries with backoff until the next regular time. `GET /jobs` and the `job_finished` event.
- **Services** (`server::services`, 28 tests): `Backend` trait (Plaid, token store, classifier, mailer, pause), `SystemBackend` resolving secrets at job time (locked store means retry), the five jobs, and the webhook handler with Item status mail. `goldman server` runs the scheduler and the webhook loop (`LazyPubSub`). A fake webhook produces a sync, an ack, and an SSE event (`a_fake_webhook_produces_a_sync_and_an_event`).
- **Endpoints done**: `POST /sync`, `/email/test`, `/reports/send`, `/alerts/check`. A new `Plaid for &P` impl lets one client serve several callers.
- **`deploy/goldman-server.service`**: one user unit. It needs write access to the token store folder and the runtime directory (the token lock), which the old units did not.
- `cargo clippy --all-targets --all-features -- -D warnings` is clean. `scripts/ci-check.sh` has **not** been run and nothing is pushed.

**Session 4c, part 2, done** (2026-12-12, same branch): the rest of the endpoints cut from 4b.

- **Endpoints**: `POST /classify`, `/link/token`, `/link/exchange`, `/items/webhook`, `/items/{id}/fire-webhook`, `/alerts/test`; `GET /recurring`, `/doctor`. Documented in the developer guide. New: `doctor.rs` (pure checks, 10 tests), `server/link.rs` (Link metadata, 5 tests), 31 more `services` tests and 12 more API tests (a fake `Operations`).
- **Decisions**: `Services` is generic over `Database` (a blanket `impl Database for Arc<D>`), and the database backup moved behind `Backend::backup_database`, so the services tests use `MemoryDb` and touch no disk. A failed token-store write after a link is a 503 that names the Item; the Python code printed the access token to the terminal, and the server must not put it in the journal. Not ported: link `remove`, `update-done`, `status`, `reset-login`, and `duplicates` (they come with the client in phase 5, as needed).
- **mDNS moves to phase 5**, as the plan allows. Nothing in 4c needed it, and the client is its only user.
- **Tests**: new tests run in the capped runs; clippy `-D warnings` is clean.
- **Known gap**: older test files (`api`, `server`, `cli`, `storage`, `tokens`, `config`, `backup`, and others) still use real disk, sockets, or subprocesses. The user will separate unit tests from integration tests in a refactor before phase 5.

Still to do before merging 4c: the pre-push hook gap noted in phase 1 (needs the user's decision), `ci-check.sh`, and the push.

---

## Before phase 5: separate unit tests from integration tests

Decided by the user on 2026-12-13. Done before phase 5 starts, on its own branch.

- **Rule**: a unit test reads and writes no disk and no network (loopback sockets and subprocesses included), and fakes every system boundary: filesystem, HTTP, SMTP, clock, randomness, the database (`MemoryDb`), and locks.
- **Unit tests** move behind traits and fakes; the router is driven in-process (`tower::ServiceExt::oneshot`) instead of over TLS. Conventions from the user's `py-unit-tests` skill apply where they fit Rust: one group per unit, `<scenario>_<result>` names, arrange/act/assert.
- **Integration tests** (real SQLite files, TLS and SSE, real SMTP, file locking, the CLI binary, the Python differential harness) live in their own test target, run by `ci-check.sh`, and are never counted as unit tests.
- **Guard**: a check that fails the build when a unit-test file imports `std::fs`, `std::net`, `std::process`, or `tempfile`.
- **Starting point**: the files that break the rule are listed in the 4c Results ("Known gap"). `tests/services.rs` and the new 4c tests in `tests/api.rs` are the models: `Services` is generic over `Database` and every effect is a `Backend` method.

**Results** (branch `refactor/rust-test-split`)

- **Targets**: `unit` (no disk, no network, no subprocess), `integration`, `parity` (the Python differential harness), `sandbox` (ignored), and `guard` (fails the build if `unit/`, `fakes/`, or `cases/` mention `std::fs`, `std::net`, `std::process`, `tempfile`, `reqwest`, `rusqlite`, `SqliteDb`, and similar). `ci-check.sh` and `integration.yaml` run them as separate steps.
- **Seams** in `goldman::system`: `Fs`, `Locks`, `Random`, `Sleeper`, `HttpTransport`, `SmtpClient`, with `Os*`/real implementations and fakes in `tests/fakes/`.
- **Decisions**: SQLite `:memory:` is not a unit test; shared backend cases run on `MemoryDb` in `unit` and on a SQLite file in `integration`; `Fs` stays narrow (read, write private, create private dir), and backup pruning is a pure function (`copies_to_delete`) instead of a directory seam. The API is generic over `Store` and its file operations go through `Maintenance`, so 48 API tests run in-process; seven stay in `integration` for TLS, tokens, SSE, the scheduler, and the database file.
- **Behaviour changes**: `POST /import/amazon` reads the upload from memory (no temporary file); a bad upload's message says "The upload" instead of a temp path.
- **Left as integration on purpose**: `server/tls.rs` and `server/mod.rs` (real certificate files), the CLI binary, storage migrations, backup copying, gpg and file-lock tests.

---

## Phase 5: The CLI as a client, and parity

**Read first**: [Shared context](#shared-context), especially [Commands: where they run](#commands-where-they-run) and [Testing and parity](#testing-and-parity); phase 1–4 **Results**; `src/goldman/app/*_cli.py`, `src/goldman/app/output.py`, `src/goldman/app/link/`; `tests/integration/app/`; `docs/user-guide.md`.

**Steps**

1. The API client module (shared later with the UI): pinned-cert `rustls` config, token, version check, SSE consumer.
2. `goldman connect [URL]`: mDNS browse, fingerprint confirmation, token prompt, saves `[client]` and `client-token`.
3. Every CLI command through the API, with identical arguments, flags, exit codes, and output. `db shell` local read-write on the server machine, read-only REPL from clients. `import amazon` uploads. `doctor` and `config show` report both sides. `link` runs its temporary localhost page.
4. Port the CLI test cases (243) as tests of the Rust CLI against an in-process server.
5. Complete the differential harness: every read-only command and its main flag combinations, against the fixture DB (CI) and a copy of the real DB (local). Fix every difference or record it in **Results** as accepted, with the user's agreement.
6. Run the Rust server and Python side by side on a copy of the real data for at least one sync cycle (ask the user how and where), and compare the resulting databases.

**Deliverables and checks**: harness green on both databases; CLI tests green on Linux and Windows; side-by-side comparison recorded.

**Cut line**: none. This phase is the gate for the cutover.

**Acceptance**: the user agrees the Rust CLI and server can replace Python in production.

**Branch and release**: feature branch off `rewrite/rust`, merge into it. No release.

**Results**

Phase 5 is split into four sessions, as [Risks](#risks) allows (the user agreed on 2026-12-14): **5a** (step 1, step 2, the CLI test seam, and the first commands through the API), **5b** (every read-only command, with its CLI tests and harness cases on the fixture database), **5c** (every write command, `db shell`, `import amazon`, `doctor`, and `link`'s localhost page), and **5d** (the harness on a copy of the real database, and step 6, the side-by-side sync).

**Test seams** (agreed with the user): CLI unit tests run `cli::run_with` in-process with captured output and a transport that hands each request to the real router over `MemoryDb`; the client's pin and version check are unit-tested over a scripted transport, with integration tests over real TLS; `connect` reads its answers from an injected stdin and writes through `Fs`; mDNS has one integration test.

**Session 5a, done** (2026-12-15, branch `feat/rust-client-5a`): steps 1 and 2, the mDNS advertisement moved here from phase 4, and `accounts`, `db path`, and `config show` as clients.

- **`client` module**: `Client` (JSON `get`/`post`/`put`/`delete`/`upload`, `events`), the `Transport` trait, `PinnedTransport` (blocking reqwest over rustls, TLS 1.3, a verifier that accepts only the pinned SHA-256 fingerprint and still checks the handshake signature), `probe` (reads the fingerprint without trusting it), and `EventStream` (SSE frames as `ServerEvent`s). An error answer is `Error::Api { status, code, message }`; no answer, a wrong pin, or an incompatible API is `Error::Client`. A different API version is refused, naming the side to upgrade; a different app version is a one-line note on stderr.
- **`mdns` module** (crate `mdns-sd`, no default features): `goldman server` advertises `_goldman._tcp.local.` unless bound to loopback (a failure is a warning); `browse` lists servers by address (IPv4 first, never link-local IPv6), because `.local` names often don't resolve.
- **`connect [URL]`**: takes `https://HOST:PORT`, `HOST:PORT`, or `HOST` (port 24443); without a URL it browses for 3 s and offers what it finds. It shows the fingerprint, asks to trust it and for a token, checks the token with `GET /about`, then writes `client-token` (0600) and `[client] url` and `fingerprint`. The config file is edited line by line (`config::client::set_server`), keeping comments; a `[client]` written as dotted keys or an inline table is refused with a message.
- **CLI**: `src/cli.rs` became `src/cli/` (`mod.rs`, `connect.rs`, `output.rs`). `run_with(args, env, &System, &mut Console)` is the seam; `run` passes the real filesystem, network, and unlocked std streams. Every command except `server` needs `[client]` and a token, else "This machine is not connected to a goldman server. Run goldman connect." `config show` prints the local file exactly as before until `[client] url` is set (so the harness's cases still match Python), then `# Server: URL`, the server's rendering (new `GET /config`, rendered at start), and the client's `[client]` and token state.
- **Bug found and fixed**: holding the stdout and stderr locks for the whole run made `goldman server` ignore SIGTERM, because its other threads blocked on stderr. `the_server_starts_from_the_config_and_stops_on_sigterm` caught it.
- **Decisions**: human tables are always the plain aligned text Python printed off a terminal (no Rich boxes on a terminal); `Account` and `Item` derive `Deserialize` (later sessions add it to the records they read). The user guide still describes the Python build, as in earlier phases; its client/server sections are owed at the cutover (phase 6).
- **Tests**: unit `client` 19, `cli` 25, `config::client` 7; integration `client` 7. One deliberate bug (the API version check) failed three tests before being reverted.

**Session 5b, done** (2026-12-15, branch `feat/rust-client-5b`): the read-only commands as clients, their CLI tests, and the harness cases on the fixture database.

- **Commands**: `budget category list`, `budget list|history|status` (`--json`), `rules list|test`, `txn-category list`, `alerts list`, `transactions`, `review --list`, `report KIND --dry-run`, and `recurring`. All in `src/cli/read.rs`. JSON is written by `python_json_indented` (Python's `json.dumps(indent=2)`).
- **API additions**: `GET /budgets/current`, `/rules/test`, `/review`, `/reports/preview` (subject, text, HTML); `/alerts` entries carry `category_name` and `subject`; `/transactions` takes `hide_superseded`. The domain records the CLI reads (`Money`, `Period`, `Category`, `TransactionCategory`, `Budget`, `BudgetStatus`, `Rule`, `Transaction`, `SentLogKey`, `SentLogEntry`) gained `Deserialize`.
- **Tests**: unit `cli::read` 37 (cases ported from the Python budget, txn-category, classify, alerts, sync, and report CLI tests; `recurring` runs against a stub `Operations`). The differential harness gained `python_and_rust_print_the_same_from_the_fixture_database`: 46 command lines, each run through Python on a copy of the fixture and through the Rust CLI connected to a real `goldman server` (loopback, TLS, pinned) over another copy. All match byte for byte, stdout and stderr. The existing `version` case fails locally only because `~/goldman/.venv` holds Python 0.18.0 while `main` is 0.20.0.
- **Not covered by the harness**: `recurring` (it asks Plaid); the real-database run is 5d.
- **Decisions**: `alerts list` prints times in the client's configured zone (Python used its own config's zone; on one machine they agree). `report --dry-run --out FILE` writes with `write_private` (owner-only, via a temporary file) rather than a plain write.
- **Owed to 5c**: `review --interactive` (and so the walk Python starts by default on a terminal; `goldman review` lists for now) and sending a report (`report` without `--dry-run`) say "not available yet".

Session 5c is split into two parts (the user agreed on 2026-12-15): **part 1**, the write commands whose server endpoints exist, and **part 2**, `review --interactive`, `doctor`, `db shell`, and `link` with its localhost page.

**Session 5c, part 1, done** (2026-12-15, branch `feat/rust-client-5c`): every write command except those of part 2, with CLI tests.

- **Commands** (`src/cli/write.rs`): `budget init|set|end`, `budget category add|rename|archive`, `txn-category add|rename|assign|describe|archive`, `rules init|add|enable|disable`, `categorize`, `reclassify`, `sync`, `alerts check|test`, `email test`, `report` (sending, with `--force` asking first on a terminal), `items set-webhook|fire-webhook`, `reconcile` (and `link`, `unlink`), `import amazon` (uploads the file), and `db migrate|backup`. Each prints what the Python command printed, with its exit status. Bad amounts, thresholds, and dates, and `--now` with `--effective`, are usage errors (exit 2) through clap's value parsers, as typer's were.
- **API changes**: the operations answer with structured data the CLI renders, instead of log-style messages: `AlertReport`, `SyncReport`, `ReportSent`, `Reclassified`, per-Item `WebhookOutcome`, and the recipients of a test mail. `POST /sync` takes `item_id`. New `POST /rules/init`. `PUT /transactions/{id}/category` takes a category by name, `suggested_rule`, and `classify` (the ids a new rule runs over). `/transaction-categories/assign` and the category endpoint send the alerts the change caused and include them in the answer, as the Python commands did; so does `/classify`. `PUT /transactions/{id}/link` checks that both transactions exist. `db migrate` and `db backup` cover every environment's database (`ServerOptions::databases`), and `backup` takes `to`. The Amazon import reports rows read and skip reasons, and classifies with Jev when the server has it (it used rules only). The developer guide's Server section lists every change.
- **Decisions**:
  - The post-write alert check runs on the server, so the UI's changes alert too. A failure to check is logged; the change stands.
  - `sync` with `--refresh` no longer waits between refreshing and syncing on request (the scheduled refresh job still waits), as the Python command did.
  - `items fire-webhook` checks `--code` on the client before asking the server, so with a wrong code and a non-sandbox server the code error comes first (Python checked the environment first).
  - Unknown Items are "No ENV Item ID (see goldman link list)", for every endpoint.
  - `import amazon` no longer logs each step on stderr (the server logs them).
  - `--to` for `db backup` is a folder on the server; `~` is not expanded there.
- **Console**: `Console` gained `interactive` (stdin is a terminal), which `report --force` uses and the `review` walk will.
- **Tests**: unit `cli::write` 67 (new), `fakes::ops::ScriptedOps` (a scripted `Operations` shared by the CLI tests), four more `server::services` cases (`sync --item`, unknown Item, nothing linked, failed refresh). `ci-check.sh` is green locally (936 unit, 408 integration, parity, the Python suites), and `scripts/windows-check.sh clippy` and `test` pass under Wine. The write commands are not in the differential harness, which covers read-only commands; the real-database run and the side-by-side sync are 5d.
- **Owed to part 2**: `review --interactive`, `doctor`, `db shell`, `link` (page, `list`, `import`, `remove`, `reset-login`), and `db backup --download`.

**Session 5c, part 2, done** (2026-12-15, branch `feat/rust-client-5c2`): the rest of step 3. Every CLI command now works through the API.

- **Commands**: `review` (`src/cli/review.rs`), `doctor`, `db shell`, and `db backup --download` (`src/cli/admin.rs`), and `link` with `list`, `import`, `remove`, and `reset-login` (`src/cli/link.rs`). Prompts, tables, and messages are the Python build's.
- **API additions** (developer guide, Server section): `GET /link/items`, `POST /link/duplicates`, `POST /link/update-done`, `GET /link/status`, `DELETE /link/items/{id}`, `POST /link/items/{id}/reset-login`, `POST /link/import?dry_run=` (the token document as the body), `POST /db/query`, and `GET /db/download`. `Operations` gained the seven link methods, `Backend` gained `all_entries`, and `Maintenance` gained `query` and `snapshot`. `storage::query_read_only` and `storage::snapshot` do the file work; `tokens::parse_document` is public.
- **New seam**: `cli::Host`, the machine the CLI runs on (`is_file`, `sqlite_shell`, `hostname`, `session_key`, `serve`, `open_browser`). `OsHost` is the real one; the unit tests use `FakeHost`, which keeps the Link page's router so tests can call the page in-process.
- **Decisions**:
  - `doctor` prints the server's checks, then the client's: `connection`, `device token`, and `versions` (a warning when the app versions differ). Without a connection, or with a refused token, only the client's checks print. It exits 1 when any check fails.
  - `review` walks the queue on a terminal and lists it otherwise, as Python did. The server sends the alerts each pick causes (as part 1 decided), and the walk prints them merged after the summary, where Python checked once at the end. A rule the server refuses is reported ("Rule not added: ...") and the pick is sent again without it, as Python kept the pick. After a rule, the walk asks the server for the queue again instead of checking each transaction.
  - `db shell` opens `sqlite3` when the configured database file is on this machine (migrating both environments' databases first, as Python did), and otherwise is a read-only SQL prompt: statements end with `;`; `.tables`, `.schema [TABLE]`, `.help`, `.quit`. The server opens the database read-only with `query_only`, refuses any statement SQLite does not call read-only, forbids `ATTACH` (rusqlite's `limits` feature; `ATTACH` counts as read-only and would let a client read other files), stops a statement after 30 seconds, and sends at most 10,000 rows.
  - `db backup --download FILE` runs the server's backup as before, then downloads a fresh copy of the active database (SQLite's online backup into a scratch file beside it, read back and removed) and writes it owner-only. An existing FILE is refused before anything is backed up.
  - The Link page runs on the client machine and holds no secret: each of its calls goes to the server as this device. It keeps Python's guards (the `Host` check, the per-run session key in the URL or an `HttpOnly` cookie, `X-Goldman-Key` on API calls, the hardening headers). OAuth redirects are gone (the `oauth` mode and `/oauth-return`), as the plan decided. Names are escaped in the HTML and in the embedded JSON (`<`, `>`, `&` as `\u` escapes).
  - `link import` reads and checks the file on the client (so errors name the file), then asks the server for a dry run (what is new, what is skipped), asks to confirm, and imports. `reset-login`'s sandbox check is the server's.
  - A linked Item's date is the day in the server's time zone (the token store keeps an instant).
- **Tests**: unit `cli::review` 12, `cli::link` 34 (subcommands and the page), `cli::doctor` 7, `cli::db` 11 more, `server::services` 14 more (`linked_items`), `server::api` 4 more; integration `query` 7 (real SQLite: reads, refused writes, no `ATTACH`, mistakes, the timeout, the snapshot). A deliberate bug (the page's `Host` check) failed `another_host_is_refused` before being reverted.
- **Not checked by hand**: the page in a real browser with Plaid's sandbox. That needs the Plaid secrets and a token store; ask the user before doing it (5d, or the user).
- **Still owed** (5d): the harness on a copy of the real database and the side-by-side sync (step 6). The user guide still describes the Python build; its client/server sections are owed at the cutover.

**Session 5d, done** (2026-12-16, branch `feat/rust-parity-5d`): step 5 on the real database, step 6, and the Link page checked by hand. Phase 5 is complete.

- **Harness on a copy of the real database** (step 5): `python_and_rust_print_the_same_from_a_copy_of_a_real_database` in `tests/parity/diff.rs`, opt-in through `GOLDMAN_PARITY_DB` (developer guide, Differential harness). It builds its command lines from the copy's own data, so no real name is committed, and copies only the output-affecting keys of the real config (`GOLDMAN_PARITY_CONFIG`; `GOLDMAN_PARITY_TZ` when the file leaves the zone to the machine, as the user's does). On the user's database (as of 2026-12-06: 2,459 transactions over two years, 9 accounts, 14 budget categories, 641 order links, no budgets, rules, or sent alerts), 157 command lines, 111 of which print something, gave **0 differences** in both UTC and America/New_York. The fixture cases share the same code.
- **Side-by-side sync** (step 6; the user chose this machine, production Plaid): two `VACUUM INTO` copies of the real database, the Python `goldman sync` on one and the Rust server's `sync` (through the CLI client, loopback) on the other, back to back from the same Plaid cursors. Jev and mail were off on both (no `TYPESAFE_API_KEY`, no `SMTP_PASSWORD`), and the Rust server named a Pub/Sub subscription that doesn't exist, because it does find Google credentials through gcloud's ADC and would otherwise pull production webhooks. Result: the same output (+73 ~0 −6 over four Items), and every table equal except the columns that record when each run wrote (`first_seen_at`, `updated_at`, `removed_at`, `taken_at`, `last_synced_at`, `created_at`, local ids). The first run found one difference, fixed below. The copies were deleted afterwards.
- **Link page in a real browser** (Plaid sandbox, from the user's laptop over `ssh -L 8765:127.0.0.1:8765`): linked a bank, synced it (393 transactions), broke its login with `link reset-login`, and removed it. Sandbox sends no one-time codes: the code is `123456`. A throwaway token entry was used, and deleted afterwards.
- **Bugs found and fixed**:
  - `raw_json` differed for new transactions: the Python SDK typed some fields before goldman wrote the record, so whole numbers in `float` fields became `5.0` and datetimes went through `isoformat()` (`Z` as `+00:00`). `services::plaid` now writes the six fields the SDK types (`amount`, `running_balance`, `location.lat`/`lon`, `datetime`, `authorized_datetime`) as Python did. The sync-parity check had missed it because `scripts/sync-snapshot.py` gave the Python gateway plain dicts; it now types each transaction field through the SDK as a real response is, and `expected.json` was regenerated (two whole amounts became `7.0` and `-500.0`).
  - The server ignored `token_entry` (and `GOLDMAN_TOKEN_ENTRY`) and always used `goldman/token.json`. `TokenStore::open` now takes the entry.
  - `goldman server` took up to a minute to stop on SIGTERM while the webhook loop waited out a pull backoff. The backoff now wakes when the server stops (`listener::sleep_unless_stopped`).
- **Link page design** (asked for by the user): each card has the status as a subtitle under the bank's name (`Linked DAY · badge`), a coloured badge with a one-line hint (Connected; Needs your login; Bank unavailable; Not at Plaid or Problem, with the code), and the accounts in a bordered table with Account, Type, and Number columns. `GET /link/items` accounts gained `subtype` and `kind` (absent from older servers' answers, read as none).
- **Tests**: unit `services::plaid` 1, `cli::link` 3, `server::listener` 2; integration `tokens` 1.
- **Acceptance**: the user has seen these results; the cutover (phase 6) asks for their agreement before merging to `main`.


---

## Phase 6: Cutover

**Read first**: [Shared context](#shared-context); phase 1–5 **Results**; `.github/workflows/release.yaml`; `README.md`; `docs/user-guide.md`; `docs/developer-guide.md`; `CLAUDE.md`; the `git-release` skill.

Note for the user: between this phase and phase 7 there is no TUI and no UI yet; all data is available through the CLI.

**Steps**

1. Merge `main` into `rewrite/rust` one last time; port any fixes.
2. Delete the Python application, its tests, `pyproject.toml`, `uv.lock`, `_version.py`, and the old systemd units. Keep `relay/` (Python) until phase 9, with its CI job.
3. Release workflow: read the version from `Cargo.toml`; on a new version, tag, then build the headless artifacts (Linux `.tar.gz` and `.deb` via `cargo-deb` or equivalent; Windows `.zip`), create the GitHub Release with component-tagged notes, and `cargo publish -p goldman`. Ask the user to add `CARGO_REGISTRY_TOKEN`.
4. `ci-check.sh` and `integration.yaml`: Rust jobs only, plus the relay's Python job; drop the differential harness job (keep the harness code only if the user wants it).
5. Update `CLAUDE.md`'s rules for the Rust checks (same intent, new commands).
6. Rewrite `README.md`, `docs/user-guide.md` (install via cargo/.deb/GitHub, connect, server setup with the systemd unit, Windows guidance without service support, every command), and `docs/developer-guide.md`.
7. Add a Rust section to the user's `git-release` skill (`cargo set-version --workspace --bump <part>`, the release flow). Ask the user whether to also write a `rust-projects` skill.
8. Bump the version (ask the user: next minor or 1.0.0), merge `rewrite/rust` into `main`, push, and watch the release run.
9. Deploy on the user's server machine with them: stop and disable the old units, install the release, run `goldman server token add`, `goldman connect`, enable `goldman-server.service`, check `goldman doctor`.

**Deliverables and checks**: green release run with all headless artifacts attached; crate published; the user's server running the Rust build; docs updated.

**Cut line**: `cargo publish` may wait if the token isn't ready; record it.

**Acceptance**: production runs on Rust; the first scheduled sync and report succeed.

**Branch and release**: `rewrite/rust` → `main`; release per `git-release`. Remove the `~/goldman-rust` worktree afterwards (ask first).

**Results**

Phase 6 is split into two sessions (the user agreed on 2026-12-16): **6a** (steps 1–7 on a branch off `rewrite/rust`; nothing reaches `main`) and **6b** (steps 8 and 9: the bump, the merge to `main`, the release, and the deployment). The user chose **0.21.0** for the cutover release, to delete the differential harness, and to have a `rust-projects` skill written.

**Session 6a, done** (2026-12-16, branch `chore/rust-cutover-6a`):

- **Step 1**: `main` was already merged into `rewrite/rust`; nothing to port.
- **Step 2**: deleted `src/`, `tests/` (Python), `pyproject.toml`, `uv.lock`, `_version.py`, `deploy/systemd/`, and the Python snapshot scripts. `relay/` stays, with its CI job; its ruff config, which extended the root `pyproject.toml`, is now its own, and ruff is in its dev group, so CI lints the relay too.
- **Harness**: `tests/parity/diff.rs`, its fixtures, the real-database parity test, and the Python-migration comparison are gone. The tests that compare with committed Python output and need no Python to run are kept as the `golden` target (`domain.rs`, `sync.rs`, `email.rs`, `amazon_import.rs`), their `expected.json` files frozen.
- **Step 3**: `release.yaml` reads the version from `Cargo.toml`, builds the headless `.tar.gz`, `.deb` (cargo-deb, variant `headless` in `crates/goldman/Cargo.toml`, package `goldman-headless`, conflicts with `goldman`), and Windows `.zip`, and only then tags, creates the Release with `scripts/release-notes.sh` notes (components changed, API version), and publishes to crates.io when `CARGO_REGISTRY_TOKEN` is set (skipped with a notice otherwise; the user adds the secret). The crate excludes `tests/` from the package. The `.deb` was built locally from a debug binary and inspected.
- **Unit**: `deploy/goldman-server.service` runs `/usr/bin/goldman server` (the `.deb` path); other installs override `ExecStart` with a drop-in (user guide).
- **Step 4**: `integration.yaml` and `ci-check.sh` run the Rust job and the relay job only.
- **Step 5**: `CLAUDE.md` names the Rust checks and `scripts/windows-check.sh`.
- **Step 6**: `README.md`, `docs/user-guide.md` (installation, a new Server and clients section, one systemd unit, `[schedule]`, Windows suggestions, every command), and `docs/developer-guide.md` (now Rust only; behaviour sections rewritten against the Rust code) are rewritten. `docs/images/tui.svg` is deleted.
- **Step 7**: `rust-projects` written and `git-release` points to it (skills repo, merged locally, not pushed: its remote is HTTPS, not the `github-1npo` identity). `cargo-edit` is not installed on this machine yet; 6b installs it for the bump.
- **Found while documenting** (not fixed; for the user to decide before or after the cutover): the server logs at WARNING by default, where `listen` logged at INFO; scheduled jobs log nothing on success and no command reads `GET /jobs`; the scheduled backup copies only the active environment's database (the old timer ran `db backup`, both); the weekly report runs on Monday whatever `week_start` is; `connect` echoes the device token as it is typed; a permanent Pub/Sub error stops the webhook loop for good while the server keeps running; a login-required email from a webhook-driven sync is not retried when it fails; the notifier (and so `SMTP_PASSWORD`) is resolved on every alert check; a locked token store is logged on every retry. A schema change (migration 010) needs `LATEST` raised in `tests/integration/storage.rs` and a v10 dump made by hand.
- **Checks**: `ci-check.sh` is green locally (1024 unit, 415 integration, 5 golden, the relay).

**Session 6a, part 2** (2026-12-16, branch `feat/server-ops-6a2`): the user reviewed the list above and asked for fixes before 6b.

- **Log level**: `goldman server` logs at `INFO` by default (other commands `WARNING`); `--log-level` and `GOLDMAN_LOG_LEVEL` still set it.
- **Job logs and history**: each job is logged as it starts and ends. The history keeps 500 runs in `jobs.json`. A `Capture` layer keeps the log in `logs/server.jsonl`, rotated at 4 MiB. New: `GET /jobs?limit=`, `GET /logs`, `goldman jobs`, `goldman logs`.
- **Weekly report day**: `report-weekly` takes `"DAY HH:MM"` (a bare time means Monday). The schedule can be changed from a client: `GET`/`PUT /schedule`, `goldman schedule [set|reset]`, and the `schedule_changed` event. The server edits its `config.toml` line by line (`config::edit::set_key`) and applies the change without a restart.
- **Connect token**: masked on a terminal; Tab shows or hides it (`Host::read_secret`, crossterm). From a pipe it is still read as a line.
- **Pub/Sub failures**: the loop's state is kept in `runtime::Health` and reported in three places: `GET /status` `webhooks`, the `X-Goldman-Warning` header (after 3 failed pulls in a row, or once stopped), which every client prints, and a `webhook loop` doctor check.
- **Status email retries**: a failed status email no longer leaves the webhook unacked. It is queued and sent again from the scheduler's tick after 1, 2, 4, 8, 16, and 32 minutes (7 tries), then dropped with an error.
- **Left as is**, by the user's decision: the backup of the active database only.
- **Not addressed yet**: the notifier is resolved on every alert check, and a migration 010 needs a v10 dump.
- **OAuth wording**: the user guide now says that OAuth banks link in a desktop pop-up, and that only redirect-based flows are missing.
- **cargo-edit**: 0.13.13 is installed; 0.13.14 needs rustc 1.97.

**Session 6b, done** (2026-12-16): `rewrite/rust` was bumped to 0.21.0 and merged to `main` (the user approved), which released v0.21.0.

- **0.21.1**: the user unit's `ProtectSystem=strict` blocked the server's writes to `config.toml` (`goldman schedule set`); `ReadWritePaths` now includes `~/.config/goldman`. The push hook now runs `ci-check.sh` under the 2000M memory cap, and skips it when `target/ci-check-passed` records the tree being pushed. Released as v0.21.1 (`.deb`, Linux `.tar.gz`, Windows `.zip`); crates.io publishing stays off until the user has done QA.
- **Cleanup**: the Python virtualenvs and caches in `~/goldman` were removed (`.venv-ci-relay` kept, for the relay). The `~/goldman-rust` worktree and the `rewrite/rust` branch were deleted, locally and on the remote.
- **Deployment**: the server is globule, running 0.21.1 from the `.deb` (`/usr/lib/systemd/user/goldman-server.service`, `[server] bind = "0.0.0.0"`, `ufw` lets the LAN reach port 24443). From the client portal, `goldman doctor` passes every check, and `goldman schedule set` and `reset` work through the unit (`~/.config/goldman` is a symlink into the user's dotfiles repo, and `ReadWritePaths` follows it).
- **crates.io**: by the user's decision, nothing is published until every phase of this plan is complete. Don't ask for `CARGO_REGISTRY_TOKEN` before then.
- **Email**: reports are off on purpose (no `[email]` in `config.toml`) until much later, so `SKIP smtp` in `goldman doctor` is expected. Don't raise it.


---

## Phase 7: Tauri UI foundation

**Read first**: [Shared context](#shared-context), especially [The UI](#the-ui); phase 6 **Results**; the API section of `docs/developer-guide.md`; Basecoat docs (`https://basecoatui.com/llms.txt`, installation, customization, components used); Tauri v2 docs (prerequisites, commands, events, embedding assets); `docs/user-guide.md` "Using the TUI" for the functionality list.

**Steps**

1. The `ui` feature (default on): Tauri v2 inside the `goldman` binary; `goldman ui` and bare-`goldman` behaviour; the headless build's message. Windows uses WebView2.
2. Vendor `basecoat-nova` CSS, Basecoat JS, and Chart.js into `crates/goldman/ui/` with their licences and pinned versions recorded; strict CSP (no remote origins except what Plaid Link needs in phase 8).
3. Tauri commands that wrap the API client; SSE forwarded as Tauri events.
4. App shell: navigation, connect screen (mDNS list, manual URL, fingerprint, token), theme (system/light/dark), About, version notice, manual refresh, loading and error states.
5. Command registry, command palette (`Ctrl+K`), keybinding engine with defaults for nearly every action, keybindings settings screen (key capture, conflicts, reset), `keybindings.toml`.
6. Budgets view (with edit and add cap) and Transactions view (search, filters, review-only, sort, re-categorize, link/unlink/show linked).
7. Build and smoke-test on Linux and Windows; show the user screenshots or the running app for review.

**Deliverables and checks**: Rust tests for the command layer and keybinding config; a manual checklist run on both OSes, recorded; user review.

**Cut line**: re-categorize and order linking may move to phase 8.

**Acceptance**: the user can connect, browse budgets and transactions, edit a budget, and rebind a key; live updates arrive after a sync.

**Branch and release**: feature branch off `main`. No release (the UI artifacts start in phase 8), unless the user asks.

**Results**

Phase 7 is split into two sessions (the user agreed on 2026-12-16): **7a** (steps 1–5: the `ui` feature, vendored assets and CSP, the command layer and live events, the app shell and Connect, the command palette and keybindings) and **7b** (step 6, the Budgets and Transactions views; step 7, smoke tests on Linux and Windows and the user's review). Each merges to `main`; neither releases.

**Before 7a**: this session ran on stargate (16 cores, 61 GiB), not globule. With the user's agreement the build cap is now per machine: `scripts/capped.sh` reads `GOLDMAN_BUILD_MEM_MAX`, else a gitignored `.build-mem-max`, else 2000M (globule's); stargate's is 16000M. `CLAUDE.md` lists each machine.

**Session 7a, done** (2026-12-16, branch `feat/tauri-ui-7a`):

- **Step 1**: feature `ui` (default) adds `tauri` 2.13 (`custom-protocol`) and, in `build.rs`, `tauri-build` 2.8. `goldman ui` and bare `goldman` with a display (`DISPLAY`/`WAYLAND_DISPLAY`; always on Windows) call `Host::open_ui`; a headless build answers `goldman ui` with the planned message. The window starts hidden and the page shows it once its theme is set, so it doesn't flash. `tauri.conf.json`, `capabilities/main.json` (event listen/unlisten only; the app's own commands are allowed by default), `icons/` (a new icon: gold bars on a dark tile, `scripts/draw-icon.py`).
- **Step 2**: `ui/vendor/`: Basecoat 1.4.6 (`basecoat-nova.cdn.min.css`, `all.min.js`, `chart.min.js`), Chart.js 4.6.1, Geist and Geist Mono 5.3.1 (Nova names them but doesn't ship them), a few Lucide 1.93.0 icons copied into `js/icons.js`; versions, sources, licences, and SHA-256 in `ui/vendor/README.md`. CSP: `default-src 'none'`, scripts, styles, and fonts from `'self'` only, `img-src 'self' data:` (Basecoat's chevrons), `connect-src ipc: http://ipc.localhost`. The vendored files make no network calls.
- **Step 3**: `ui::bridge::Bridge` is the command layer, without Tauri, so it is unit-tested: `state`, `browse`, `probe`, `connect` (shares `client::server_url` and `config::client::save_connection` with `goldman connect`), `call` (one API call through an allow-list, `ALLOWED`, with the server's notices), `set_theme` (`[client] theme`), keybindings. Rather than a Tauri command per endpoint, the page names a method and path and the bridge refuses anything the UI doesn't use (`db/*`, `link/*`, …). `ui::app` runs each method on a blocking thread and follows `GET /events` on a thread of its own, emitting `server-event` and `connection` (`live`, `lost` with retries from 1 s to 30 s, `none`); the latest state is also a command, since the stream's `hello` can come before the page listens. JavaScript errors go to the log (`log` command).
- **Step 4**: the shell (`ui/index.html`, `app.css`, `js/`): Basecoat sidebar (Budgets, Transactions with the review count, Settings, About; the connection's state and the server at the bottom), a top bar (Refresh, Sync), banners (a dropped connection, a bank that needs a login, the server's `X-Goldman-Warning`, a version difference; dismissed by kind until the problem clears), loading and error states with Try again, toasts. Connect: LAN servers, or an address; the fingerprint to confirm; the token. Settings: theme (system/light/dark, follows the desktop live), the server, keyboard shortcuts. About: versions, device, last syncs, webhook loop, latest jobs (updates on `job_finished`). Budgets and Transactions are placeholders that say 7b builds them.
- **Step 5**: `ui::keys`: `COMMANDS` (12 global commands, all with default keys; view-scoped ones come with 7b's views), `parse_keys` (one written form, shared with `js/keys.js`'s `strokeOf`), `Keymap` (`keybindings.toml` as quoted dotted names or tables; unusable entries become warnings), conflicts (same keys or a chord prefix, in overlapping scopes). Chords wait 1.5 s; a stroke that is both a command and a chord's start runs after the wait. The palette (Ctrl+K) filters by every word typed. Settings rebinds by key capture (one stroke, or two for a chord; Escape cancels), removes keys, resets one or all, and flags conflicts.
- **Docs**: user guide (a new "The desktop app" section, `goldman ui` reference, `keybindings.toml`, `client.theme`, installing with cargo from the repository with the webview packages: the guide said goldman was on crates.io, which it isn't yet), developer guide ("Desktop app", layout, prerequisites, CI), README.
- **CI**: the Linux Rust job installs `libwebkit2gtk-4.1-dev` and `libxdo-dev`; Windows now builds the `ui` feature too (WebView2). `ci-check.sh` is unchanged (the same commands; the packages are on stargate).
- **Tests**: `tests/unit/ui/` (bridge over `RouterRemote` and `MemFs`; keys) and `tests/unit/cli/ui.rs`, 41 in all. The bridge's event stream isn't unit-tested: `RouterTransport` reads a whole body, and a stream never ends (the stream is covered by `tests/integration/client.rs`).
- **Checked by hand on Linux** (stargate, a headless sway, a throwaway server on 127.0.0.1): Connect found globule over mDNS; connected, the footer goes Live; About, Settings, the palette, light and dark render with no JavaScript errors. No pointer or key input could be injected there (no `wtype`, no WebDriver), so clicks and shortcuts are for 7b's review with the user.
- **Not done in 7a**: `scripts/windows-check.sh` (mingw and Wine aren't installed on stargate; the Windows CI job builds and tests instead); smoke tests and the user's review (7b). Before `cargo publish` (after phase 9), check that `tauri-build` writing `crates/goldman/gen/` (gitignored) doesn't trip the publish verification.

**Session 7b** (2026-12-17, branch `feat/tauri-ui-7b`, on stargate):

- **Step 6, Budgets**: the budgets of one kind against a period's spending (cap, spent, left, a bar amber at 80% and red at 100%, a line for how much of the current period is gone), the period's totals, period navigation (`[`, `]`, `.`, `K`), edit cap and add a budget (from the shown period's start or the next one's, `effective` as a day), and the category's transactions for the period (`T`, Enter). Nothing cut.
- **Step 6, Transactions**: search, filters by budget category, account, dates (text `YYYY-MM-DD` and quick ranges: WebKitGTK's date inputs show today's date when empty), review-only, chips with clear; sort by any column; re-categorize with the rule choice `goldman review` offers; link a detail to a charge (candidates within 10 days), unlink, show linked; a row's **…** lists its actions. Nothing cut (the cut line allowed moving re-categorize and linking to phase 8).
- **API**: `GET /period?kind=&date=` (new, additive; API stays v1), because a week depends on the server's `week_start` and `/budgets` answers a bare array the CLI reads. Allowed in `bridge::ALLOWED`.
- **Keys**: 21 view-scoped commands (`budgets.*`, `transactions.*`) with default keys; views may share keys (`S`, `E`, `A`); the palette lists a view's commands only in that view, and only those that apply to the selected row (`can(id)`).
- **Frontend**: `js/table.js` (sort, selected row, arrow keys), `js/picker.js` (filterable list in a command dialog), `js/form.js` (dialog forms that show the server's refusal in place), more formatting in `js/format.js` (exact money from the decimal text, days and periods in UTC), seven more Lucide icons. The CSP refuses `style` attributes, so `render` sets `data-width`/`data-left`. Fixed from 7a: the "bank needs attention" banner broke its `<code>` onto its own line.
- **Tests**: `/period` (server API), the allow-list, views sharing keys; 1122 unit tests in all.
- **Checked by hand on Linux** (stargate, a headless sway, a throwaway sandbox server over the fixture database): every Budgets and Transactions command above, by keyboard (`wtype` works once given a pause to register its keyboard), light and dark, a refused cap shown in the dialog, and a budget changed by another client appearing live. No JavaScript errors in the log. Pointer clicks still can't be injected there.
- **Not done in 7b**: the Windows smoke test (no Windows machine or VM here; the Windows CI job builds and tests the `ui` feature); live updates after a real bank sync (the test server has no Plaid secrets; the same event path was checked with a budget change); the user's review, which the user moved to after every phase of this plan is done (2026-12-17).

---

## Phase 8: Tauri UI complete, and UI releases

**Read first**: [Shared context](#shared-context); phase 7 **Results** and the user's review notes; Basecoat chart docs; Plaid Link web docs.

**Steps**

1. Analytics: Overview, Trends, Spending, Recurring, Anomalies (Chart.js through Basecoat's chart helper).
2. Balances.
3. Anything cut from phase 7; alerts and review queue screens if the TUI or CLI exposes them.
4. Plaid Link inside the webview (Link JS; link token and exchange through the API; update mode for fixing logins). No OAuth redirect.
5. Apply the user's review notes from phase 7.
6. Release: add the UI artifacts (Linux `.tar.gz` and `.deb` with desktop entry, icon, webkit2gtk dependency; Windows `.zip`) to the release workflow; document all three install methods for both variants.
7. Bump, release, and watch the run.

**Deliverables and checks**: every TUI capability present (tick the list in [The UI](#the-ui)); six artifacts on the release; the user installs from the `.deb` and from GitHub on their machines.

**Cut line**: none for functionality; design polish can continue in later feature branches.

**Acceptance**: the user uses the UI instead of the CLI for daily review.

**Branch and release**: feature branch off `main`; release per `git-release`.

**Results**

Phase 8 is split into three sessions, as phase 7 was: **8a** (steps 1–3: Analytics, Balances, and what step 3 adds), **8b** (step 4: Plaid Link in the webview), **8c** (steps 6–7: the UI artifacts, the install docs, the release). Step 5 has nothing to do yet: the user moved their review to after every phase of this plan (2026-12-17, in 7b). Each session merges to `main`; only 8c releases.

**Session 8a, done** (2026-12-17, branch `feat/tauri-ui-8a`, on stargate):

- **Step 1, Analytics**: a headline strip (spent, budget left, savings rate, projected) over five tabs (`V`, `Shift+V`): Overview (each budget's pace against the calendar, the projection in the current period), Trends (twelve months as a Chart.js chart and a table, categories with change and a six-month sparkline, the fixed/variable/discretionary split, year over year), Spending (by category with shares, top merchants, by weekday and day of month as charts), Recurring (cadence, latest, last, next, a year, rises flagged), Anomalies (flagged rows marked). `T` or Enter opens Transactions filtered to the selected row; a month bar in the Trends chart opens that month. Budgets and Analytics share one period (`js/period.js`), as the TUI's tabs did.
- **Step 2, Balances**: assets, liabilities, net worth and its change, net worth over time on a day-scaled axis (no Chart.js date adapter is vendored, so `chart({timeline})` uses a linear axis of day numbers), the accounts table (`T` for an account's transactions).
- **Step 3**: nothing was cut from phase 7. The CLI's `goldman alerts list` became an **Alerts** view (`GET /alerts`, now allowed). The review queue needs no screen of its own: it is Transactions' "Needs a category" filter with re-categorize and its rule choice.
- **API (additive, stays v1)**: `/analytics` carries the figures its Rust methods derive (`pace[].gap`, `projection.total`, `trends[].delta`, `recurring[].annual`/`.increase`, `anomalies[].merchant`/`.flagged`/`.flag`, `merchants[].average`/`.change`, `year_over_year.change`/`.ytd_change`); `/balances` gives `net` in each net worth and `liability` on each row. The JavaScript never redoes money arithmetic beyond adding cents.
- **Keys**: `view.analytics` (3, `G N`), `view.balances` (4, `G W`), `view.alerts` (5, `G L`), and 14 view-scoped commands.
- **Frontend**: `js/chart.js` (Basecoat's chart helper over the vendored Chart.js, now loaded by `index.html`; charts destroyed before each redraw so their tooltips don't linger), `js/period.js`, `views/analytics.js`, `views/balances.js`, `views/alerts.js`, the `bell` and `landmark` Lucide icons; negative percents use "−" as money does. User guide: the app's view sections are now "The … view", because `### Budgets` had been taking the `#budgets` anchor from `## Budgets`.
- **Tests**: the derived fields of `/analytics` and `/balances`, the allow-list, the new keys' conflicts; 1123 unit tests in all.
- **Checked by hand on Linux** (stargate, headless sway, a throwaway sandbox server over the fixture database plus a few recurring and December transactions added to its copy): every tab in the past and current month, light and dark, Recurring with a rise, drill-down from an anomaly, Balances, Alerts, the palette. No JavaScript errors in the log. Not checked: Windows (no machine here; CI builds and tests the `ui` feature), pointer clicks on charts (headless sway has no pointer).

**Session 8b, done** (2026-12-17, branch `feat/tauri-ui-8b`, on stargate):

- **Step 4, Plaid Link**: a **Banks** view (`6`, `G I`; `A` link, `F` fix login, `Delete` remove, sort) lists the Items with their accounts, link date, and Plaid status (`GET /link/status`), and the server's environment. Linking and update mode run in a separate **Link window** (`link.html`, `js/link.js`), driven from Rust by `ui::link::LinkFlow`: `open_link` gets the token, Plaid's `onSuccess`/`onExit` go to `link_succeeded`/`link_exited`, and the duplicate question (fix, replace, cancel) is the page's `link_choose`. The result reaches the main window as a `link-finished` event, toasted, and Banks reloads. The attention banner gained **Fix login**, which opens Banks. No OAuth redirect: an OAuth bank's login opens as a pop-up window (`on_new_window`), as in a desktop browser.
- **Decisions**: (1) Link runs in its own window rather than in the main one, because Plaid's script must load from Plaid's CDN: the main window keeps its strict policy (a `<meta>` CSP in `index.html` on top of the global one, which is loosened for Plaid's script, frame, API, and inline styles), and the Link window's capability allows only the four Link commands and `log`, so third-party script can't `call` the API or read the token. (2) Commands are per window: `build.rs` lists them (`AppManifest::commands`), `capabilities/main.json` and `link.json` grant them. (3) Tauri's `freezePrototype` broke Plaid's script ("Script error.", a cross-origin error the CDN gives no CORS to inspect); it is off, and `index.html` freezes `Object.prototype` itself (`js/freeze.js`). (4) The bridge allow-list adds only `GET /link/items`, `GET /link/status`, `DELETE /link/items/{}`; token, exchange, duplicates, update-done, reset-login, and import stay out of the main window. The CLI's `goldman link` page is unchanged; `reset-login`'s hint names the app's Banks too.
- **Tests**: `tests/unit/ui/link.rs` (the flow over the real router and a fake Plaid: link, duplicates and each choice, update mode, exit with and without an error, one session at a time, warnings), the allow-list, the new keys' conflicts.
- **Checked by hand on Linux** (stargate, headless sway, a throwaway sandbox server with the sandbox keys from globule's `pass`, never written to disk past start-up, and a throwaway token store): Plaid Link loads in the Link window; a First Platypus Bank login reached the duplicate question (the fixture's Items share masks), **Replace it** exchanged and showed the new Item; after `goldman link reset-login`, the status read **Needs your login**, **Fix login** ran update mode and toasted "The login is fixed."; **Remove** deleted it at Plaid; closing the window or Plaid's exit toasted "Nothing was linked or changed."; an OAuth bank's login opened as its own window and its sign-in page worked. Not checked: finishing an OAuth login (its Continue button needs a pointer, which headless sway lacks), Windows (CI builds and tests the `ui` feature).

**Session 8c, done** (2026-12-17, branch `feat/tauri-ui-8c`, on stargate):

- **Step 6, artifacts**: `release.yaml` builds each OS twice (headless, then with the app), packaging each before the next build overwrites `target/release/goldman`: six artifacts. The app's `.deb` (cargo-deb's default metadata) adds `deploy/goldman.desktop` (`Exec=goldman ui`, `StartupWMClass=goldman`, checked against the window's app id in sway) and the icon in `hicolor` (512 px PNG, SVG); its `Depends` comes from the binary (`$auto`: WebKitGTK 4.1, GTK 3, libsoup 3, …), and the workflow fails unless it names `libwebkit2gtk-4.1`. It and `goldman-headless` conflict and replace each other. The Linux app archive carries the desktop entry and icon too. Release notes gain a table of which file to download, and the UI component now counts the Tauri config, capabilities, icons, and desktop entry. Both `.deb`s were built and inspected locally (`dpkg-deb -f`, `-c`).
- **Windows console**: `goldman.exe` stays one console program (it is the CLI). Started from Explorer, `ui::console` frees the console window when goldman is its only process. The user chose this over a launcher or a second build (2026-12-17); it is goldman's only `unsafe` code, so the workspace lint went from `forbid` to `deny`, with an `allow` on that function. Checked with clippy for `x86_64-pc-windows-gnu` (stub C compiler and `windres`) and by CI's Windows job; not run on Windows.
- **Docs**: Installation covers both builds for each method (`.deb`, archive with the menu entry by hand, Windows zip, cargo); README; the developer guide's artifacts table. The README's `cargo install goldman` (not on crates.io) became the `--git` form.
- **Step 7, release**: 0.22.0 (minor: the desktop app and Plaid linking), run 50212416209: every job green, `v0.22.0` tagged, the six artifacts on the release (the app's `.deb` passed its WebKitGTK `Depends` check). crates.io publishing is still skipped (no `CARGO_REGISTRY_TOKEN`).
- **Open for the user (phase 8's acceptance)**: install from the `.deb` and from GitHub on their machines; finish an OAuth bank login with a pointer; start the Windows app from Explorer and confirm the console window closes.

---

## Phase 9: The relay in Rust

**Read first**: [Shared context](#shared-context); `relay/main.py` and `relay/tests/`; `docs/developer-guide.md` sections "Webhook relay" and the GCP setup (project `goldman-1npo`, region `us-east1`, service `goldman-relay`, topic `goldman-plaid`).

**Steps**

1. `crates/goldman-relay` (`publish = false`): a small HTTP server on `$PORT` that accepts only `POST` with a body up to 64 KiB, verifies the `Plaid-Verification` JWT (ES256 only, key from Plaid's `/webhook_verification_key/get` for the configured environment with the same caching rules, at most five minutes old, body SHA-256 matches), and publishes the body to Pub/Sub over REST using the Cloud Run service account. Same env vars (`PLAID_ENV`, `PLAID_CLIENT_ID`, `PLAID_SECRET`, `PUBSUB_TOPIC`), same status codes and log lines.
2. Port the relay's test cases (59) as Rust tests with a generated ES256 key and fakes.
3. `relay/Dockerfile` (or `crates/goldman-relay/Dockerfile`): a Rust build stage producing a static binary, then a minimal distroless base. Built remotely by Cloud Build via `gcloud run deploy --source`; never run Docker locally or in CI.
4. Delete the Python relay and its CI job; update `ci-check.sh`, `integration.yaml`, and the developer guide.
5. Release as usual (relay-only changes need no app release unless shared code changed).

**Deliverables and checks**: relay tests green; the Dockerfile builds in Cloud Build (deploy to a *separate* test service name first, with the user's agreement, and fire a sandbox webhook at it).

**Acceptance**: the user's own checks pass.

**Then**, once the user confirms their checks: remind them to switch production to the Rust relay and give them copy-pasteable commands: `gcloud run deploy goldman-relay --source <dir> --region us-east1 --project goldman-1npo` with the same service account, env vars, secrets, `--allow-unauthenticated`, and `--max-instances 2` as today (read the developer guide for the exact current flags); a `curl` check that an unsigned request gets 401; `goldman items fire-webhook` in sandbox or a wait for the next real webhook; and the rollback command (redeploy the previous revision with `gcloud run services update-traffic`). Deleting the test service last.

**Branch and release**: feature branch off `main`.

**Results**

Dropped (recorded 2026-12-30, health check H-25): the relay stays in Python (`relay/`), so there is nothing to switch and the reminder below no longer applies. To redeploy the relay after changing it, run the `gcloud run deploy` command in the developer guide's GCP setup again; env vars and secrets stay as they were unless the flags change them ([Day-to-day operations](../../DEVELOPER_GUIDE.md#day-to-day-operations)).

---

## Risks

- **Scope**: about 15k lines of Python and 1800 tests. Phases 2–5 are the bulk; split a phase into numbered sessions and record the split if one can't finish in a session.
- **Output parity**: small formatting differences (rounding, date formats, column widths) are easy to miss. The differential harness is the guard; don't merge phase 5 with unexplained diffs.
- **Pub/Sub semantics**: the hold-until-committed behaviour depends on correct deadline extension. Test with a fake that enforces deadlines.
- **gpg on Windows**: Gpg4win paths and agent behaviour differ; test early in phase 3.
- **Tauri + webkit2gtk on `cargo install`**: needs system packages; the docs must say so before the user hits a build error.
- **Plaid Link in a webview**: Plaid supports webview integrations, but check the current guidance in phase 8 before building on it.
- **The gap between phases 6 and 8**: no graphical UI. The CLI covers all data.

---

## Phase 2 checklist: domain behaviours the Python tests pin down

Step 1 of [phase 2](#phase-2-domain-core-and-repositories). Each line is a behaviour to port, or a Python detail skipped with the reason. `[x]` has a passing Rust test (file in brackets); `[ ]` is open.

Sources: `tests/unit/goldman/core/`, `tests/unit/goldman/adapters/sqlite/`, `tests/integration/conformance/`.

### Skipped everywhere (Python implementation details)

- Frozen dataclasses, `Protocol` shapes, `dataclasses.replace`, docstrings.
- Naive-datetime checks (`X.field must be timezone-aware`, `Refusing to store a naive datetime`): `jiff::Timestamp` is always an instant.
- The conformance conftest's parametrization over backends (replaced by `both_backends!`) and `translate_errors` message wording (only the error kinds are kept).
- Use after commit, use after exit, and commit twice raising `RepositoryError`: `Tx::commit(self)` consumes the transaction, so the compiler refuses these.
- Logging formats and test-spy plumbing.
- Migration-file name parsing (`TestParseMigrationNames`): migrations are listed in `MIGRATIONS` at compile time, and phase 1's tests check the list against the files.

### Storage contracts ([conformance.rs], both backends)

- [x] Items: upsert replaces every field; list by id, removed ones included; `set_item_status` sets status, error code, `updated_at`; missing Item → `No Item {id}`; `source` round-trips, default plaid.
- [x] Accounts: round-trip with nulls; missing Item → not found; list by Item, ordered by id; `retire_accounts` counts (2, then 0), keeps the first `retired_at`, hides retired unless asked.
- [x] Balances: all three round-trip; missing stay missing; currency kept; latest is newest `taken_at`, last added wins a tie (in `latest` and `latest_all`); `latest_all` one per account by id; history oldest first with account and inclusive `since` filters; uncommitted discarded; unknown account → not found.
- [x] Transactions: round-trip every field; upsert idempotent; second upsert keeps `first_seen_at`; unknown account → not found; `mark_removed` sets `removed_at = updated_at = at`, true then false (no change), missing → `No transaction {id}`; lineage oldest `first_seen_at` first, ties by id, removed included; list newest `period_date` first, ties by id, `since` inclusive, `until` exclusive, account filter, limit, limit 0 → empty.
- [x] Links: round-trip; a detail's new link replaces the old; `for_settlement` ordered by detail; `settlements_with_links` once each; `remove` true/false; missing end → not found; link to itself → `A transaction cannot be linked to itself`.
- [x] Superseded settlements: hidden from the list unless `include_superseded`; unlinking restores; a removed detail doesn't hide; hidden while any detail is live; `is_superseded` false for the detail.
- [x] Rejections: idempotent; union over details; others unaffected; unknown transaction → not found; a manual link clears the pair's rejection, an auto link doesn't.
- [x] Categories: id assigned, round-trip; names unique ignoring ASCII case; `by_name` ignores case and finds archived; list by name (NOCASE, then id) without archived unless asked; update renames, archives, changes counting; rename onto another → duplicate; changing only case allowed; missing → `No category {id}`; blank name → `Category name must not be empty`.
- [x] Transaction categories: the same rules (`No transaction category {id}`, `Transaction category name must not be empty`); missing budget category → not found; `list_for_budget` only its unarchived members by name.
- [x] Budgets: id assigned, thresholds round-trip; unknown category → not found; `in_effect` none without versions, a version effective on the period start applies, mid-period applies next period, ended → none, later id wins a tie, another kind is returned; history by date then id, only that category; cap ≤ 0 → `A budget cap must be positive (use None to end it)`; threshold ≤ 0 → `Budget thresholds must be positive fractions`.
- [x] Classifications: first becomes current; a new one replaces it, history ordered by id; `is_current: false` on input ignored; rule id stored; missing transaction, category or rule → not found and nothing changes; queued (no category, model set) round-trips; unclassified → none and empty history.
- [x] Rules: round-trip every field (bounds' currency from the bound); list by priority then id, disabled hidden unless asked; `set_enabled` toggles, missing → `No rule {id}`; unknown transaction category → not found.
- [x] Sync cursors: set, get, replace; missing → none; unknown Item → not found.
- [x] Sent log: first claim wins, later claim loses, claim after sent loses; keys differing in one part independent; empty subject = none and 250 = 250.0; entry round-trips (bare and full keys); `mark_sent` sets status and time, keeps `claimed_at`, unclaimed → `Sent-log key was never claimed: …`; `reclaim` only a claimed entry older than the cutoff (strict), false for fresh, sent, unknown; `stale_claims` strict, oldest first; `list(since)` inclusive; empty kind → `SentLogKey.kind must not be empty`.
- [x] Transactions of the database: commit makes changes visible later; visible inside at once; drop without commit rolls back; an error rolls back and reaches the caller; committed data survives a later rollback.
- [x] Analytics `spend_by_category`: largest first, ties by name ignoring case; archived categories still appear; removed don't count; current classification wins; authorized date decides the period; refunds reduce; non-counting categories left out; unclassified under `unclassified`; empty period → none.
- [x] Analytics `budget_status`: budgets of the period's kind in effect at its start; mid-month version applies next month; weekly period shows only weekly budgets; archived categories left out; spent, remaining (can be negative), fraction.
- [x] Analytics `monthly_trend`: months oldest first, zero-filled; 0 months → `months must be at least 1, got 0`.
- [x] Spend rolls up from transaction categories to their budget category, and moves when one is reassigned (spend and budget status).
- [x] A superseded settlement is left out of spend and budget status; unlinking restores the double count.
- [x] Row formats: timestamps `2026-11-21T12:00:00.000000+00:00` from any zone and read back; dates `YYYY-MM-DD`; money as cents plus currency; flags 0/1; thresholds `[0.5, 1.0]`; sent-log key parts as text with `''` for none and `repr(float)` thresholds; an empty `pending_transaction_id` reads as none; ended budget stores USD. (`storage::sqlite` unit tests, [storage.rs] for rows written by the Python build.)
- `backup_database` (refuses an existing destination, 0600 copy): moved to phase 4 with `db backup`.

### Budget categories and budgets ([budgets.rs], both backends)

- [x] `init_categories`: the 14 defaults in order; only income, transfers, credit-card-payments don't count; second run creates nothing; an existing default name is kept as it is; no transaction categories unless asked, then one per category of its name.
- [x] `add_category`: trims, keeps counting, returns the stored row; duplicate ignoring case; optional transaction category of the same name, unless one exists (it stays where it is).
- [x] `rename_category`: finds ignoring case, trims, keeps the id; unknown → `No category named "Nope"`; taken name → duplicate.
- [x] `archive_category`: archives one without a budget; refused while a budget exists (`… has a budget; end it first or use --force`); `force` ends it at max(current period start, newest version's date) then archives; already archived → `Category "{name}" is already archived`; refused while it has unarchived transaction categories (`… still has transaction categories ({names}); assign them to another category or archive them first`); allowed once they're reassigned.
- [x] `set_budget`: default from the next period's start; `--now` from the current period's start; an explicit date kept; thresholds stored, default none; weekly follows the week start; unknown category, archived category (`Category "{name}" is archived`), cap ≤ 0 (`A budget cap must be positive`) refused. Both a date and `--now` → `Give either an effective date or --now, not both` (now `Effective::from_flags`, called by the CLI before anything else).
- [x] `end_budget`: default at the next period's start of the budget's kind, keeping kind and thresholds; explicit date kept; never had one or already ended → `Category "{name}" has no budget`.
- [x] `current_budgets`: the version in effect on the exact day, by category name; future-only and ended budgets left out.
- [x] `budget_history`: oldest first; unknown category → budget error.
- [x] `budget_status`: the period of the kind holding the day; zero spend leaves the whole cap; a version effective on the 15th applies next month; other kinds not shown.

### Transaction categories ([budgets.rs], both backends)

- [x] `init_transaction_categories`: one per budget category of its name, by name; second run none; an existing one of that name stays where it is.
- [x] `add`: trims name and hint (blank hint → none); missing budget category → `No budget category named "{name}"`; archived → `Budget category "{name}" is archived`; duplicate ignoring case, whatever the budget category.
- [x] `rename`: finds ignoring case, trims, keeps id and budget category; unknown → `No transaction category named "{name}"` (not found); taken → duplicate.
- [x] `describe`: trims; blank clears.
- [x] `assign`: moves past spend; missing or archived budget category refused (checked first); unknown transaction category → not found.
- [x] `archive`: sets `archived_at`, drops out of the list, still found by name; refused while an enabled rule uses it (`… is used by rule {ids}; disable the rule first`), allowed once disabled; twice → `… is already archived`; archived ones aren't offered to the classifier ([classify.rs]).
- [x] `find_active`: missing or archived → not found.
- [x] `budget_categories_by_transaction_category`: every transaction category, archived ones too, to its budget category, archived ones too.

### Classification ([classify.rs])

- [x] Matching: disabled never matches; exact ignores case, not longer text; contains is a case-insensitive substring; regex is case-insensitive and searches; merchant falls back to the name (also when empty); on the Amazon account a merchant rule reads only the product name, while a card charge from Amazon still matches; name reads the raw name; PFC tries primary and detailed, none → no match; account matches the account name; spend bounds inclusive (9.99/10.00/50.00/50.01); refunds have negative spend; bounds in another currency never match; `check_spend: false` ignores bounds.
- [x] Validation: blank pattern → `A rule needs a pattern`; bad regex → `'{pattern}' is not a valid regular expression: …` (only regex patterns compiled); min > max → `A rule's minimum spend is above its maximum`, min = max allowed; mixed currencies → `A rule's minimum and maximum must use one currency`; `add_rule` refuses an invalid rule and stores nothing.
- [x] `rule_for_correction`: merchant/exact/priority 100/manual_correction, else the name.
- [x] `init_rules` and `DEFAULT_PFC_SEEDS` (detailed 900, primary 1000): only for existing transaction categories, missing names once each in order; idempotent, disabled rules included; with the defaults a grocery beats the dining primary and a PayPal top-up goes to transfers with one classification.
- [x] `classify`: first rule in order wins (rule source, confidence 1.0, rule id, now) without asking the classifier; no rule, no classifier → none; the answer is kept however unsure (jev, its confidence and model); a classifier error queues (no category, jev, no confidence or model).
- [x] `classify_transactions`: rules, then classifier, then queue, with counts and the summary text (`Classified 3: 1 rule, 1 jev, 1 queued for review`, `…, 2 left for lack of a classifier`); the classifier asked in input order for unmatched ones only; removed, unknown, and repeated ids skipped; superseded settlements not classified, their details are; already classified left alone unless redone; `redo` replaces only the chosen sources; manual never replaced, even with every source; the classifier offered unarchived transaction categories by name; fine categories roll up into one budget category.
- [x] Not in Python: a stored rule whose regex the `regex` crate can't compile is skipped with a warning instead of failing the run.
- [x] A manual classification made between the read and the write is not overwritten, and no transaction is open while the classifier runs (no Python test for the first).
- [x] `correct`: manual, confidence 1.0, given time, current; unknown transaction → `No transaction {id}`.
- [x] `review_queue`: unclassified and queued current transactions, oldest first (period date, id), with account names (retired accounts included, else the id) and the queued classification.

### Moved to phase 3 (they live in sync and import)

- Done in phase 3a (`sync.rs`, `tests/sync.rs`): lineage inheritance on sync (posted inherits the pending's category and confidence; a queued pending passes nothing; lineage id rules), from `core/sync.py`.
- Done in phase 3b (`domain/orders.rs`, `tests/orders.rs`): `inherit_refund_categories` and the Amazon import's domain logic (line and refund ids, the Amazon Item and account, idempotent re-import, `default_since`), from `core/orders.py`.

### Notifications ([notify.rs], both backends)

- [x] `send_once`: claim, send with no transaction open, mark sent; `already sent`; `in progress` while a claim is younger than 30 minutes; a claim older than that is taken over and sent again; a failed send leaves the key claimed and is retried once the claim is stale.
- [x] Covered keys are marked sent with the message (an absent one claimed first, a sent one keeps its time) and left unlogged when the send fails.
- [x] `force_send` sends whatever the log says, then marks the key and its covers sent; a failed one logs nothing.
- [x] A failed send is `Error::Notifier`, apart from storage errors.

### Alerts ([alerts.rs], both backends)

- [x] `crossed_thresholds`: thresholds reached, lowest first, deduped and sorted; compared as exact decimals (0.07 of $100 at $7, 1.1 of $1 at $1.10, where floating point overshoots); refunds reach nothing.
- [x] `is_large_charge`: strictly over the limit; refunds, other currencies, removed charges, and categories that don't count never are.
- [x] `limit_for`: the category's own limit by lowercased name, else the default; uncategorized uses the default.
- [x] `recent_periods`: the periods overlapping the last 7 days and today.
- [x] `evaluate_alerts` thresholds: one alert per budget and period naming the highest crossed and covering the rest; budget thresholds replace the defaults; the version in effect at the period start; previous month checked early in the month, older periods not; weekly budgets for their week; pending spend counts, unclassified doesn't; transaction categories roll up; the trigger is the newest charge in the category.
- [x] Links: a linked charge alerts once, not also for its detail; an unlinked detail alerts; a superseded charge doesn't count toward a threshold.
- [x] Sequences against the sent log: sent stays quiet; pending then posted higher alerts only the new threshold, lower sends nothing; a refund doesn't repeat a covered threshold; recategorizing away clears, into a budget alerts.
- [x] Charges: keyed by lineage (the posted version shares the pending's key and names the newest member, in the first member's place); unclassified alert; transfers don't; the 7-day window, edge included; category limits lower or raise the limit without changing the key; thresholds come first, then charges oldest first.
- [x] `unsent`: drops sent keys and fresh claims, keeps stale claims.
- [x] `send_alerts`: sends each once and logs every key and cover; a second run sends nothing; the first failure stops the run and counts the rest; storage errors are returned.

### Reports ([reports.rs], both backends)

- [x] `REPORT_KINDS` and `due_report` (yesterday, last full week with the week start, last month, quarter, year).
- [x] `build_report`: money in (deposits and income, gross), money out (purchases, gross), net spend, previous period and change, leaving out transfers; a linked charge counts once; transaction categories roll up into one line; category lines largest first with budget lines; budgeted categories without spend appended; monthly budgets month to date for a day or week, summed months otherwise; top 5 merchants (ties by name ignoring case) and largest 5 transactions; review count; Items needing attention (`Bank: login_required`, the id when unnamed, removed ones left out); an empty period.
- [x] Not in Python: amounts are added as cents in dollars, as the analytics are, so a transaction in another currency can't stop a report.

### Reconciliation ([reconcile.rs], both backends)

- [x] Claims: Amazon lines by (order, ship day) on the card they name, else unique-only; refunds unique-only with the refund window; free shipments, unshipped lines, pending and zero-amount details make none; PayPal payments on any card.
- [x] Matching: exact amount, window edges inclusive (the authorized date decides), the claim's card; pending charges, retired accounts, detail accounts, and linked charges are never settlements; nearest date, then a merchant or PayPal marker (also the payment processor) breaks a tie; an unbroken tie is reported and its charges held from other claims; one charge per claim; confidence 1.0 unique, 0.9 ranked.
- [x] One order's shipments charged as one lump link together; one shipment's lines sum to the charge.
- [x] Stale links: auto ones dropped when the charge changes or goes, then re-evaluated in the same run; manual ones kept and reported; a link whose details were all removed is left alone.
- [x] Rejections skip the pair, not other charges; dry run writes nothing; `since`; a second run changes nothing; a charge both sources could explain links once; spend, budget status, and trend count a purchase once, and unlinking restores the double count.
- [x] Python's pluggable `ClaimSource` protocol is a closed enum (Amazon, PayPal); nothing else implemented it.

### Recurring streams ([recurring.rs])

- [x] Monthly amount per frequency, rounded half to even, currency kept; unknown frequency none; unknown Plaid names parse as unknown; the name is the merchant, else the description; `is_current`; `select` (largest monthly first, unknown last, ties by name; outflows or inflows; ended only when asked); `monthly_total` in one currency.

### The fixture database and parity ([parity.rs])

- [x] The fixture database is built through the Python repositories with rows in every table (`scripts/make-fixture-db.py`), committed as a SQL dump.
- [x] The Python domain results on it (`scripts/domain-snapshot.py`) are committed as `expected.json`, and the Rust domain code gives the same: review queue, current budgets, spend, budget status, trend, the five reports due and so far, alerts, and a reconciliation dry run.
- [x] The same comparison on a copy of the real database (opt-in, `GOLDMAN_PARITY_DB`) matched on 2026-12-06.
- The CLI harness (`tests/diff.rs`) gains database cases in phase 5, when the CLI reads the database.

### Moved to phase 4

- Insights (`test_insights.py`), as the cut line allows: `Entry`; totals, savings rate, elapsed fraction, pace levels; cash flow and running net; category trends (Python's half-even `round`); spend split buckets; recurring detection (cadences, steady amounts, month-end clamping, stopped series); anomalies; weekday and day-of-month spend; merchant stats; projection; year over year; worth, net worth, net-worth series; trend anchor and history start; `build_insights`.
