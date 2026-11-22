# goldman: planning prompt

This file primes Claude Opus to **write the implementation plan** for goldman. It is not the plan itself. Opus reads it, explores the environment, asks any blocking questions, and writes the plan to `docs/plans/001-plan.md`. Later sessions implement the plan phase by phase.

---

## Your task

You are planning goldman, a personal finance tool written in **Python**. Write a phased implementation plan that Claude sessions will follow to build it. **Do not write implementation code in this session.** Write only the plan (code sketches of interfaces or schemas inside the plan are fine).

Before writing the plan:

1. Load these skills and follow them: `claude-planning-docs` (where the plan goes and its required format), `py-projects`, `py-unit-tests`, `git-workflow`, `git-commit`, `git-release`, `docs-project` (and the `docs-readme`, `docs-user-guide`, `docs-dev-guide` skills it points to).
2. Read the CI/CD templates under `~/.claude/skills/py-projects/templates/` (`pyproject.toml`, `_version.py`, `.github/workflows/integration.yaml`, `release.yaml`) so the plan builds on them rather than inventing a pipeline.
3. Read my local Quickstart checkout at `~/dev/sandbox/quickstart` (a clone of `plaid/quickstart`), the example for the Link feature. Focus on `python/server.py` (Flask backend: `/api/create_link_token`, `/api/set_access_token`, and my local `save_item_token`), `python/requirements.txt` (`plaid_python`, Flask, python-dotenv), and `frontend/` (React/Vite app that drives Link, proxying `/api` to the backend). It has uncommitted local changes, also saved as `quickstart-save-tokens-update.patch`, that persist every linked Item to a git-ignored, `0600`, atomically written tokens file. Also skim `~/dev/sandbox/vibecoded/plaid-test` (`link_account.py`, `client.py`, `storage.py`, `transactions.py`). Note what is reusable. Never copy tokens or secrets into the plan or the repo.
4. Look up the current Plaid Quickstart (`github.com/plaid/quickstart`, its Python/Flask backend and Link front end) and the current `plaid-python` SDK, so the Link phase matches the real API.
5. If a decision in "Open decisions" blocks the plan, ask me. Otherwise pick a default, state it, and give a one-line reason.

## What goldman is

A personal finance tool that runs on a home Linux server under systemd. It pulls bank and credit card transactions from Plaid in near-real time, sorts them into budget categories, stores them in SQLite for analytics, emails periodic reports, alerts when spending crosses budget thresholds, and shows everything in a terminal UI.

## Context

- I'm a staff engineer who writes Python professionally. **Claude writes the code in this project**, test-first where it fits (`mattpocock-skills:tdd`). I review. This replaces the earlier plan to learn C# with this project; there is no learning plan and no C# anywhere.
- I've used Gmail, Google Pub/Sub, and Jev (TypeSafe's classifier) in another project, `jev-gmail-labeler`. goldman is a **separate project** and shares no infrastructure with it.
- I send email through Proton Bridge SMTP on my LAN.
- The project directory (`/home/nick/dev/projects/goldman`) is not yet a git repository. The plan's first phase creates it (see CI/CD).

## Features

1. **Plaid Link web server** (`goldman link`). See the dedicated section below. This is the first thing built, because nothing else works without access tokens.
2. **CLI with subcommands**, run from the terminal and by systemd: `goldman link`, `goldman budget …`, `goldman sync`, `goldman listen`, `goldman report`, `goldman alerts`, `goldman review`. **Running `goldman` with no subcommand opens the TUI.** If stdout isn't a terminal (for example under systemd), it prints help instead.
3. **Budgets.** Define and manage budgets: category, period, cap, and an effective date.
4. **Transaction capture from Plaid** in near-real time, through webhooks relayed via GCP Pub/Sub, with a polling sync as a safety net.
5. **Classification** into budget categories: user rules first, then Jev, then a manual review queue for low-confidence results.
6. **Database behind a repository abstraction.** SQLite first, so it stays available for analytics (`sqlite3`, DuckDB, Datasette). Adding another database (for example Postgres) should be straightforward.
7. **Emailed reports** daily, weekly, monthly, quarterly, and annually, including spending by category.
8. **Budget alerts** sent as soon as a transaction pushes a category over a threshold, plus per-transaction alerts ("any single charge over $X").
9. **TUI** (the default command) for budgets, transactions (filter and re-categorize), and analytics.

## Plaid Link web server (`goldman link`)

Modeled on Plaid's Quickstart: a very basic local web server that prompts me to Link all my accounts, and saves the resulting tokens for reuse.

- Starts a small web server (Flask, as in the Quickstart, unless the plan justifies something lighter) bound to `127.0.0.1`, and prints (and optionally opens) the URL.
- **Use `~/dev/sandbox/quickstart` as the reference, but don't copy it wholesale.** It carries many products (auth, identity, transfer, CRA, …) and a React/Vite front end that goldman doesn't need. goldman needs only the `transactions` product and the two Link endpoints. The plan should say how the front end is served: a single static HTML page with Plaid's Link JS (the default, since it avoids a Node build step in a Python project), or a trimmed copy of the React app. The Quickstart's local `save_item_token` (persist the token *before* any other call, and fall back to printing it if the write fails so it never counts against the Item cap unrecoverably; best-effort institution lookup afterward) is the model for token persistence. Its file is named `tokens.json` with an `items` map; goldman's is `token.json`, and the plan decides whether to keep that shape.
- The page loads Plaid Link (the official JS from Plaid's CDN). A "Link an account" button calls a backend endpoint that creates a **link token** (`/link/token/create`), opens Link, and on success posts the `public_token` back. The backend exchanges it (`/item/public_token/exchange`) for a permanent `access_token` and `item_id`.
- **Tokens are saved to `token.json`** so future sessions (`sync`, `listen`, etc.) reuse them without relinking. One entry per Item, keyed by `item_id`, with at least: access token, institution id and name, the account names/masks seen at link time, and link date. Linking the same institution again adds or replaces its entry rather than silently duplicating it.
- The page shows the Items already in `token.json` (institution name, accounts, link date; never the access token) and lets me link another, so I can link all my accounts in one sitting. The plan should also cover **update mode** (relinking an Item that needs re-authentication, using its existing access token), and removing an Item (`/item/remove`, then delete its entry).
- `token.json` is a secret: file mode `0600`, written atomically (temp file plus rename), under a configurable path (the plan picks the default location; it must never sit inside a tracked directory without a `.gitignore` entry). Tokens never appear in logs, exceptions, `repr()`s, or the web page. `LoadCredential=` support for the systemd services that only read it is a plus.
- Plaid client id, secret, and environment come from config/secrets, not code. The same code runs against sandbox and production (the `PLAID_ENV` pattern from the Quickstart).
- **Redirect URIs / OAuth institutions:** some institutions require an OAuth redirect URI that Plaid production only accepts over HTTPS. Research what's needed to Link those from a home server (for example a registered HTTPS redirect, or a tunnel) and put the answer in the plan. Don't assume `http://localhost` is enough.
- Testable without the network: the Plaid client sits behind a small interface, so unit tests use a fake. A manual sandbox run (user `user_good`/`pass_good`) is part of the acceptance criteria.

## Architecture

```
Plaid ──HTTPS webhook──▶ Cloud Run relay (verifies JWT) ──▶ Pub/Sub topic goldman-plaid
                                                                   │ pull subscription
                                                                   ▼
            ┌──────────── home server (systemd) ────────────────────────────┐
            │ goldman listen   (long-running: pull → sync item → classify → alerts) │
            │ goldman sync     (timer, every few hours: safety net)          │
            │ goldman report   (timers: daily/weekly/monthly/quarterly/annual)│
            │ goldman link     (on demand: local web server → token.json)     │
            │                         │                                       │
            │                    SQLite (WAL) ◀── goldman (TUI) / sqlite3 / DuckDB │
            │                         │                                       │
            │                  smtplib → Proton Bridge SMTP                   │
            └─────────────────────────────────────────────────────────────────┘
```

One installable package with a single `goldman` entry point and subcommands, in a `src/goldman/` layout managed with `uv`. Suggested internal split (the plan may refine it): a core domain layer (money, periods, models, repository interfaces, classification, alert logic) that never imports SQL, HTTP, or Plaid types; adapters (SQLite backend, Plaid client, Pub/Sub, SMTP, Jev); and thin CLI/TUI/web layers that wire things together. Scheduled jobs are oneshot runs triggered by systemd timers. Only `goldman listen` (and `goldman link`, briefly) is long-running.

## Key design decisions

### Money and dates
- Store money as **integer cents** in a small immutable `Money` type (frozen dataclass or similar). Never use `float`. Parse and format with `decimal.Decimal`, not floats.
- **Plaid's sign convention:** positive means money out. Normalize once, at ingestion.
- **Period boundaries** (week start, quarter edges, time zones, DST) are the riskiest logic. Use `datetime.date` and `zoneinfo`. Build and test this module early, with data-driven tests (`pytest.mark.parametrize`).

### Plaid
- Use the official **`plaid-python`** SDK. Wrap it behind an interface so the rest of the code and the tests never touch it directly.
- Use **`/transactions/sync`** (cursor-based: `added`/`modified`/`removed`), not `/transactions/get`. Store one cursor per Item.
- **Pending to posted:** Plaid removes the pending transaction and adds a posted one that links back via `pending_transaction_id`. Carry over its category and alert history.
- **Latency limit:** Plaid polls banks on its own schedule, typically a few times a day. Webhooks arrive seconds after *Plaid* has data, not seconds after the card swipe. `/transactions/refresh` forces an immediate check, but it's a separately billed add-on.
- **Alert on pending transactions**, since that's what exists at the card terminal. Pending amounts can change (tips, gas pre-authorizations): re-alert only if the posted amount crosses a new threshold.
- **Access tokens** live in `token.json` (see the Link section), never in environment variables or the database.

### Classification
- Pipeline: **rules → Jev (choice over categories) → review queue** when confidence is below the threshold.
- Store classifications in their own table, with `source` (`rule`/`jev`/`manual`) and `confidence`. Raw transactions are never modified.
- When I correct a category manually, offer to turn the correction into a rule, so fewer transactions need Jev over time.

### Database
- **Repository pattern.** Core logic depends only on repository interfaces (`typing.Protocol` or ABCs) defined in the core layer, for example budgets, transactions, classifications, rules, sync state, sent log, and a read-only analytics repository for report and dashboard queries. Core code never sees SQL or a driver type.
  - **Unit of work.** The sync flow must commit its writes atomically and *then* ack the Pub/Sub message. So the abstraction needs a transaction concept (a context manager), not just per-call methods. Design this at the start; retrofitting it is painful.
  - **Domain types in, domain types out.** Repositories take and return domain types (`Money`, `Period`, `Transaction`), never rows or driver types.
  - **Dialect differences stay in the backend:** migrations (one set per backend), upsert syntax, date handling, and the analytics views. The view *names* and result shapes are the contract.
  - **Test with a fake.** An in-memory repository implementation lets alert and classification logic be tested without a database. One shared conformance test suite runs against every backend.
- **Sync vs async:** decide once, up front, and justify it. The stdlib `sqlite3` driver is synchronous; `listen` needs concurrency between a Pub/Sub puller and a worker. The plan must pick a model (threads, `asyncio`, or a mix) and apply it consistently.
- SQLite backend: **WAL mode and `busy_timeout`**, because `listen`, the timers, and the TUI all run at once.
- **Tables:** `accounts`, `transactions` (keep the raw JSON too), `categories`, `budgets`, `classifications`, `rules`, `sync_cursors`, `sent_log`.
- **Analytics through SQL views** (for example `v_spend_by_category_month`, `v_budget_status`). The TUI, reports, and external tools all query the same views.
- SQLite migrations use `PRAGMA user_version`.

### Idempotency
- **`sent_log`** records every report and alert sent, keyed by kind, period start, category, and threshold. Re-runs never send duplicates, so timers can safely use `Persistent=true`.
- **Pub/Sub messages are acked only after the sync commits.** A crash mid-sync means the message comes back, and the cursor-based sync safely runs again.
- **Debounce bursts** of webhooks per Item before syncing.

### Notifications
- A notifier interface with an email implementation first (HTML via Jinja2, sent with `smtplib`/`email` through Proton Bridge).
- Later: ntfy, or a buzz on my Pebble, for alerts that need to arrive instantly.

## GCP infrastructure (new, dedicated to goldman)

- **Topics:** `goldman-plaid` and `goldman-plaid-dlq` (dead letter).
- **Subscription:** `goldman-plaid` (pull, ack deadline 60s, max 5 delivery attempts → DLQ). The Pub/Sub service agent needs publisher rights on the DLQ topic and subscriber rights on the subscription.
- **Service accounts**, each with the minimum it needs:
  - `goldman-relay`: `pubsub.publisher` on `goldman-plaid` only.
  - `goldman-home`: `pubsub.subscriber` on the `goldman-plaid` subscription only. Its key is loaded at home via `LoadCredential=`.
- **Relay:** a Python Cloud Run function (or small service) in this repo, with its own deploy steps.
  - Deployed with `--allow-unauthenticated` (Plaid can't send a Google identity token) and `--max-instances=2`.
  - **Must verify the `Plaid-Verification` JWT:** ES256, key from `/webhook_verification_key/get`, body SHA-256 matches the claim, `iat` is recent. Reject anything that fails.
  - Publishes the body to the topic and returns 200.
- **Wiring Plaid:** point existing Items at the relay URL with `/item/webhook/update`. Test with `/sandbox/item/fire_webhook` and `gcloud pubsub subscriptions pull goldman-plaid --auto-ack`. (Creating GCP resources is an outward-facing action: the plan should have the session confirm with me before running anything that creates or changes cloud resources, and may use the `mattpocock-skills:wizard` skill for the steps only I can do.)
- **Pub/Sub from Python:** `google-cloud-pubsub`, using the synchronous `SubscriberClient.pull`/`acknowledge` (explicit pull) rather than the streaming callback API, which fits the ack-after-commit pattern. Authenticate with Application Default Credentials pointed at the `LoadCredential=` key file.

### Optional later: card issuer email alerts as a faster signal
Card issuers can email within seconds of a swipe.
- **How it would work:** goldman parses the email into a **provisional** transaction, alerts right away, then matches and merges it when the Plaid transaction arrives (same card, amount within a tolerance, nearby date).
- **Constraint:** Gmail allows **one `users.watch` per mailbox**, and a new watch replaces the old one. If `jev-gmail-labeler` watches the same mailbox, goldman can't add its own watch without breaking it. Use a different mailbox, or poll over IMAP (`imaplib`/`imapclient`). Decide before building this part.

## Libraries (starting suggestions; the plan confirms or replaces each with a reason)

| Concern | Suggestion |
|---|---|
| Project/deps | `uv`, `hatchling`, `src/` layout (see `py-projects`) |
| CLI | `typer` or `click` (argparse is fine if it stays small) |
| Config | `tomllib` + `pydantic-settings` or a small frozen dataclass loader; env vars for non-secret overrides |
| Plaid | `plaid-python` behind an interface |
| Link web server | `flask` |
| Models/validation | `dataclasses` for core types; `pydantic` at the API/config edges if useful |
| Database | stdlib `sqlite3` with hand-written SQL (SQLAlchemy Core only if the plan justifies it for a second backend) |
| Email | `smtplib` + `email.message`, `jinja2` for HTML |
| TUI | `textual` (or `rich` for a read-only dashboard) |
| GCP | `google-cloud-pubsub`, `google-auth` |
| JWT (relay) | `PyJWT[crypto]` |
| Logging | stdlib `logging` to the journal; redact secrets |
| Testing | `pytest`, `coverage`, `syrupy` or similar for snapshot reports, JSON fixtures recorded from Plaid sandbox, `freezegun`/an injected clock for time |
| Lint/format | `ruff` (config comes from the template) |

## Engineering conventions the plan must bake in

### Project setup
- Start from the `py-projects` templates: `pyproject.toml` (hatchling, dynamic version from `_version.py`, ruff, pytest, uv dev group), `_version.py` at `0.1.0`, and both workflow files. Replace the placeholders (`project_name` = `goldman`, `package_name` = `goldman`).
- Python 3.13+, type hints throughout, `ruff check` and `ruff format --check` clean from day one.
- Required docs from `docs-project`, created at project start and kept in sync with every change: `README.md`, `docs/user-guide.md`, `docs/developer-guide.md`, and an MIT `LICENSE`.
- Planning files follow `claude-planning-docs`: everything Claude writes for itself lives in `docs/plans/` with a 3-digit prefix.

### Tests
- Follow `py-unit-tests`: tests under `tests/unit/` mirroring `src/`, fixtures and fakes in `tests/` root, one `Test<Unit>` class per unit, `test_<scenario>_<expected result>` names, Arrange/Act/Assert. Unit tests never touch the network, real database, real clock, or real filesystem outside a temp dir.
- Integration tests (real SQLite, the conformance suite, the Flask test client) live in `tests/integration/`. Anything that hits the Plaid sandbox is opt-in, never run by CI.

### Git and CI/CD
- Create the repo with `git init`, make `main` the default branch, and add a GitHub remote under the `1npo` account (confirm with me before creating or pushing to a remote). The plan must say which phase does this.
- Follow `git-workflow`: never commit to `main`; each phase (and each sizeable piece within it) is on a `<type>/<short-kebab-description>` branch, merged locally with `git merge --no-ff`, then `main` is pushed. No PRs. Commits follow `git-commit`.
- CI is GitHub Actions, from the templates:
  - `integration.yaml`: `uv sync --locked`, `ruff check`, `ruff format --check`, `pytest`. Runs on non-`main` branches, PRs, and when called by the release workflow.
  - `release.yaml`: on push to `main`, runs integration, then tags `vX.Y.Z` if that tag doesn't exist yet, then publishes. Publishing is a no-op echo for now. **Claude never creates tags**; CI does.
- Releases follow `git-release` and the `py-projects` bump procedure: a `chore/release-X.Y.Z` branch, `uvx hatch version <major|minor|patch>`, `uv lock`, commit `Bump version to X.Y.Z`, merge to `main`, push. The plan marks which phases end in a release, and what version each one bumps to (a milestone that adds a user-visible feature is a minor bump).
- The plan includes keeping `uv.lock` committed, and the CI workflow passing on the first push before any feature work builds on it.
- Deployment to the home server (installing the package, systemd units and timers, `LoadCredential=`) is part of the plan, as files in the repo (a `deploy/` or `systemd/` directory) plus documented steps. Whether CI should ever deploy automatically is an open decision; default to manual.

## Required plan format

Write the plan to **`docs/plans/001-plan.md`** (`000` is reserved for this priming prompt's slot; check `docs/plans/` and use the next free number). It must follow `claude-planning-docs`:

- A short section near the top for everything all phases share (conventions, constraints, decisions made, the skills to load, the glossary). Each phase says to read it.
- Each phase has its own heading, `## Phase <n>: <title>`, and is **self-contained** for a fresh session that is told only "Start phase N as outlined in docs/plans/001-plan.md". Each phase holds:
  - what to read first, and the skills to load;
  - a first step that checks what earlier phases recorded or cut (git log, CHANGELOG, the plan itself) and picks up any work moved to it;
  - numbered steps, with the order that matters;
  - deliverables, and how each is checked;
  - the cut line (what can be dropped if the phase runs long, and where it moves to);
  - acceptance criteria, as commands I can run and the output expected;
  - the branch name(s), docs to update, and the release step (or "no release");
  - a place to record results, decisions, and cuts, which the session fills in afterward.
- Write it as normal plan text, not as paste-in prompt blocks, and no separate prompt files or helper scripts.
- Phases should be small enough for one session each, and each should leave `main` green and releasable. Suggested order (the plan may change it, with reasons): 0 repo, tooling, CI, and docs skeleton; 1 core types (`Money`, `Period`, errors, config); 2 **Plaid Link server and `token.json`**; 3 repository abstraction, SQLite backend, migrations, fake, conformance suite; 4 budgets and the CLI; 5 Plaid client and `goldman sync`; 6 classification and `goldman review`; 7 reports, email, and systemd timers; 8 alerts; 9 relay, Pub/Sub, and `goldman listen`; 10 TUI; 11 polish and stretch goals. Because Link produces the tokens everything else needs, it comes before `sync`.
- Include a short **risks** section and an **open decisions** section (with the default chosen for each).
- End your reply with the exact one-line instruction I can type to start Phase 0, for example `Start phase 0 as outlined in docs/plans/001-plan.md`.

## Open decisions
- Sync threads, `asyncio`, or a mix (affects the repository interfaces and `listen`).
- CLI library: `typer`, `click`, or `argparse`.
- Flask vs a lighter server for `goldman link`, and the default location of `token.json`.
- How to Link OAuth institutions from a home server (redirect URI over HTTPS).
- Stdlib `sqlite3` vs SQLAlchemy Core for the first backend.
- `textual` vs `rich` for the TUI.
- Whether the second backend (Postgres?) is worth building, mainly as a test of the abstraction.
- Where the relay code lives and how it deploys (same repo, separate `relay/` directory with its own deps).
- Whether CI ever deploys to the home server, or deployment stays manual.
- Whether to build the issuer-email fast path, and which mailbox it would use.
- Whether `/transactions/refresh` is worth its cost.
