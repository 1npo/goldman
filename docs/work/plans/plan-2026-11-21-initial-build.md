---
Status: Done
Date: 2026-11-21
Request: "../../requests/2026-11-21-initial-request.md"
---

# goldman: implementation plan

goldman is a personal finance tool for a home Linux server. It links bank and card accounts through Plaid, captures transactions in near-real time (Plaid webhook → Cloud Run relay → Pub/Sub → `goldman listen`), classifies them into budget categories (rules → Jev → review queue), stores them in SQLite, emails reports and budget alerts, and shows everything in a Textual TUI.

This plan was written from [`00-initial-request.md`](../../requests/2026-11-21-initial-request.md). Each phase below is self-contained: a session told "Start phase N as outlined in docs/work/2026-11-21-initial-build/plan.md" reads [Shared context](#shared-context) and then its own phase section, and nothing else is needed.

## Contents

- [Shared context](#shared-context)
  - [Skills every phase loads](#skills-every-phase-loads)
  - [Working rules](#working-rules)
  - [Decisions](#decisions)
  - [Architecture and package layout](#architecture-and-package-layout)
  - [Core interfaces](#core-interfaces)
  - [Data model](#data-model)
  - [Files, config, and secrets](#files-config-and-secrets)
  - [Testing conventions](#testing-conventions)
  - [Git, CI, and releases](#git-ci-and-releases)
  - [Reference material outside the repo](#reference-material-outside-the-repo)
  - [Glossary](#glossary)
- [Release map](#release-map)
  - [Session models](#session-models)
- [Phase 0: Repository, tooling, CI, and docs skeleton](#phase-0-repository-tooling-ci-and-docs-skeleton)
- [Phase 1: Core types, periods, config, and secrets](#phase-1-core-types-periods-config-and-secrets)
- [Phase 2: Plaid Link server and token.json](#phase-2-plaid-link-server-and-tokenjson)
- [Phase 3: Repository abstraction and SQLite backend](#phase-3-repository-abstraction-and-sqlite-backend)
- [Phase 4: Budgets and the CLI](#phase-4-budgets-and-the-cli)
- [Phase 5: Plaid client and goldman sync](#phase-5-plaid-client-and-goldman-sync)
- [Phase 6: Classification and goldman review](#phase-6-classification-and-goldman-review)
- [Phase 7: Reports, email, and systemd deployment](#phase-7-reports-email-and-systemd-deployment)
- [Phase 8: Budget and transaction alerts](#phase-8-budget-and-transaction-alerts)
- [Phase 9: Webhook relay and GCP infrastructure](#phase-9-webhook-relay-and-gcp-infrastructure)
- [Phase 10: goldman listen](#phase-10-goldman-listen)
- [Phase 11: TUI](#phase-11-tui)
- [Phase 12: Polish and stretch goals](#phase-12-polish-and-stretch-goals)
- [Risks](#risks)
- [Open decisions](#open-decisions)

---

## Shared context

Every phase reads this whole section before starting.

### Skills every phase loads

Load these at the start of every phase and follow them: `py-projects`, `py-unit-tests`, `git-workflow`, `git-commit`, `docs-project` (and through it `docs-readme`, `docs-user-guide`, `docs-dev-guide`), `claude-planning-docs`. Phases that release also load `git-release`. Phases name any extra skills they need.

### Working rules

- **Claude writes the code; the user reviews.** Work test-first where it fits (`mattpocock-skills:tdd`): write a failing test, make it pass, refactor. Pure logic (money, periods, classification, alerts, sync merging) is always test-first.
- **Ask before outward-facing actions.** Confirm with the user before: creating or pushing to a GitHub remote, creating or changing any GCP resource, calling Plaid production, sending real email, installing systemd units, or `/item/remove` on a real Item. Steps only the user can do (dashboards, logins, entering secrets) go through the `mattpocock-skills:wizard` skill.
- **Secrets never leave their stores.** API keys and Plaid access tokens live only in the user's `pass` store (access tokens in the one entry `goldman/token.json`). Never print, log, commit, or paste into this plan an access token, Plaid secret, SMTP password, TypeSafe key, or GCP key. Never `cat` `token.json` or the Quickstart's `tokens.json`; inspect them only through code that redacts. If a test needs a token, use an obviously fake one (`access-sandbox-00000000-test`).
- **Keep `main` green and releasable.** Every phase ends with `uv run ruff check .`, `uv run ruff format --check .`, and `uv run pytest` passing, docs updated, and the branch merged.
- **Docs move with the code.** Each phase updates `README.md`, `docs/user-guide.md`, and `docs/developer-guide.md` for whatever it changed, in the same branch. A feature isn't done until the user guide documents it.
- **Record results.** At the end of a phase, fill in that phase's "Results" subsection: what shipped, decisions made, deviations from the plan, what was cut and which phase it moved to (also add it to that phase's step 1 list). Commit the plan update on the phase branch.
- **Hand off to the next session.** The last thing a phase's final reply contains is the exact line to start the next phase and the model to run it on, taken from [Session models](#session-models), for example:

  ```
  Next: Start phase 3 as outlined in docs/work/2026-11-21-initial-build/plan.md
  Model: Opus 5.5 (/model opus)
  ```

  If the phase's Results changed what the next phase involves (work moved into it, a harder problem than planned), adjust the recommendation, say why in one line, and update the [Session models](#session-models) table to match.
- **Python style:** Python 3.13+, type hints everywhere, `ruff` config from the template (single quotes, line length 90). Frozen dataclasses with `slots=True` for domain types. No `float` for money, ever.

### Decisions

These answer the "Open decisions" of the request. Each has a one-line reason. Phases treat them as settled unless the user changes one.

| Decision | Choice | Reason |
|---|---|---|
| Concurrency model | **Synchronous everywhere.** `listen` is a single-threaded loop: `pull(timeout)` → debounce → sync → commit → ack. Threads only where a library forces them. | Volume is a few webhooks a day; a single loop makes ack-after-commit trivially correct, and stdlib `sqlite3` stays usable without cross-thread connection rules. |
| CLI library | **`typer`** | Type-hinted commands, nested sub-apps (`budget …`), good help output, and `invoke_without_command` gives the "no subcommand → TUI" behavior for free. |
| Link web server | **Flask**, served with `werkzeug.serving.make_server` on `127.0.0.1` | Matches the Quickstart, has a test client for integration tests, and is already a dependency of the reference code; a lighter server saves nothing that matters. |
| Link front end | **One static HTML page** (Jinja template) loading `https://cdn.plaid.com/link/v2/stable/link-initialize.js` | No Node build in a Python project; the React app's extra products aren't needed. |
| `token.json` location | **The `pass` entry `goldman/token.json`** (config `token_entry`), one JSON object holding every Item. | Every secret lives in one store the user already manages (`pass`, set up by `encamp secrets`); CLI and services read it the same way. Replaces the Phase 2 file at `~/.config/goldman/token.json` (see [Phase 2 Results](#phase-2-results)). |
| `token.json` shape | Keep the Quickstart's `items` map keyed by `item_id`, add `version`, `accounts`, and timestamps (see [Files, config, and secrets](#files-config-and-secrets)) | Lets `goldman link import` read the Quickstart's existing `tokens.json`, so already-linked Items aren't relinked against the Item cap. |
| OAuth institutions | **No `redirect_uri` by default.** Plaid's OAuth guide says OAuth works on desktop web without one (Link opens the bank in a pop-up). Optional fallback: an HTTPS redirect URI from `tailscale serve`, registered in the Plaid dashboard. | Production redirect URIs must be HTTPS and allowlisted; `http://localhost` is sandbox-only. The pop-up flow avoids needing any HTTPS endpoint. Details in [Phase 2](#phase-2-plaid-link-server-and-tokenjson). |
| First database backend | **Stdlib `sqlite3`, hand-written SQL** | Small schema, full control of pragmas and views, no ORM in the domain; SQLAlchemy Core would only pay off for a second backend. |
| Second backend (Postgres) | **Not built.** The conformance suite is written backend-agnostic so one could be added; a Postgres backend is a Phase 12 stretch goal. | No real need; the fake repository already proves the core is backend-independent. |
| TUI | **`textual`** | Needs interactive filtering and re-categorizing, not just a dashboard; `rich` alone is read-only. |
| Config | **`tomllib` + frozen dataclass loader** (no pydantic-settings) | A dozen keys; hand validation gives clear errors without a dependency. |
| Relay location | **`relay/` in this repo, its own `uv` project** (`relay/pyproject.toml`, own lock), deployed with `gcloud run deploy --source relay` | Keeps the relay's tiny dependency set out of goldman's and vice versa; one repo, one CI. |
| CI deploys to home server | **No. Deployment is manual** (`uv tool install`, `systemctl --user`). | The home server isn't reachable from GitHub, and secrets stay off CI. |
| Issuer-email fast path | **Not built now.** Phase 12 stretch, IMAP polling of a mailbox other than the one `jev-gmail-labeler` watches; decide the mailbox before starting. | Gmail allows one `users.watch` per mailbox; IMAP avoids the conflict. |
| `/transactions/refresh` | **Off.** `goldman sync --refresh` exists behind config `plaid.refresh_enabled = false`. | It's a separately billed add-on; webhooks plus a 4-hourly sync are enough to start. |
| Money sign | goldman stores **signed cents, positive = money in**, converted once from Plaid (`-plaid_amount`). Views expose `spend_cents` (positive outflow). | Matches bank statements; the flip happens in exactly one function. |
| Period date | A transaction belongs to the period containing **`authorized_date` if present, else `date`**. | Pending and posted versions then land in the same period, so alerts don't flip. |
| Database per environment | **Two SQLite files side by side:** `database` (production) and the same name with `-sandbox` before the suffix. Commands use the one for `plaid.environment`, and the first command to touch either creates and migrates both. | The user's rule: there is always a sandbox database alongside the production one, so sandbox data can never mix with real data. (Set after Phase 5.) |
| Item status | A DB `items` table holds non-secret Item state (institution, status, error code); secrets stay in `token.json`. | `listen` must record `ITEM_LOGIN_REQUIRED` etc. without writing the secret file. |
| Plaid amounts | Parse with `Decimal(str(amount)).quantize(Decimal('0.01'))` at the Plaid adapter boundary. | The SDK deserializes amounts as `float`; `str()` of a 2-decimal float round-trips exactly. |
| Time | An injected `Clock` protocol, not `freezegun`. | Explicit, works across threads, no monkeypatching. |
| Secret sources | **Environment variables only** (`PLAID_SECRET`, `PLAID_CLIENT_ID`, …). goldman never runs a command to get a secret and has no `[secrets]` config table; the caller fills the variables (for example `PLAID_SECRET="$(pass show plaid/secret)"`). No secret values or IDs in config.toml. Plaid access tokens live only in the `pass` entry `goldman/token.json`. | Keeps every API key in the user's own secret store (`pass`); config.toml holds no secrets or account identifiers. |
| systemd | **User units** (`systemctl --user`, `loginctl enable-linger`). No `LoadCredential=`: each unit's `ExecStart` fills goldman's secret env vars from `pass` (for example `/bin/sh -c 'PLAID_SECRET="$(pass show plaid/secret)" exec %h/.local/bin/goldman sync'`; confirm the exact wrapper with the user in Phase 7) with the user's GnuPG key, using the passphrase gpg-agent caches (up to 400 days, from encamp's stowed `gpg-agent.conf`) after the user runs `encamp secrets unlock` once per boot. Every unit sets `Environment="PASSWORD_STORE_GPG_OPTS=--pinentry-mode=error"`, so a locked store fails at once with `No pinentry` instead of waiting on a pinentry. | No root needed, `%h` resolves to the user's home. One key and one store for every secret; verified on diatom (2026-11-22): a user unit reads `pass` while unlocked and fails in under 0.1 s while locked. |

### Architecture and package layout

```
Plaid ──HTTPS webhook──▶ relay/ (Cloud Run; verifies Plaid-Verification JWT) ──▶ Pub/Sub goldman-plaid
                                                                                     │ pull (explicit)
home server (systemd --user)                                                         ▼
  goldman listen  ── pull → debounce per Item → sync Item → classify → alerts → commit → ack
  goldman sync    ── timer every 4h: sync all Items (safety net)
  goldman report  ── timers: daily / weekly / monthly / quarterly / annual
  goldman link    ── on demand: Flask on 127.0.0.1 → pass entry goldman/token.json
  goldman (TUI) / sqlite3 / DuckDB / Datasette ──▶ SQLite (WAL) views
  email ── smtplib → Proton Bridge SMTP (LAN)
```

Layers (imports only point downward; `core` imports nothing from `adapters` or `app`):

```
src/goldman/
  __init__.py, __main__.py
  core/                     # pure domain: no SQL, HTTP, Plaid, SMTP, or Textual types
    money.py                # Money
    periods.py              # PeriodKind, Period, period_containing, previous_period
    clock.py                # Clock protocol, SystemClock
    errors.py               # GoldmanError hierarchy
    models.py               # Account, Transaction, Category, Budget, Classification, Rule, ...
    repositories.py         # repository Protocols + UnitOfWork Protocol
    secrets.py              # Secret wrapper (redacting repr)
    sync.py                 # apply a Plaid sync page to repositories (pending→posted, removals)
    classification.py       # rules engine + pipeline (rules → classifier → review)
    alerts.py               # threshold evaluation, single-charge alerts
    reports.py              # report data assembly (no HTML)
    ports.py                # Protocols for external services: PlaidGateway, Classifier, Notifier, MessageSource
  adapters/
    sqlite/                 # backend: connection, migrations/NNN_*.sql, repositories, views
    plaid_gateway.py        # plaid-python behind PlaidGateway
    token_store.py          # goldman/token.json in pass: read/write through `pass`, locked
    jev.py                  # typesafe-sdk behind Classifier
    email.py                # SMTP + Jinja2 behind Notifier
    pubsub.py               # google-cloud-pubsub explicit pull behind MessageSource
  app/                      # wiring and entry points: thin
    config.py               # load config.toml + env overrides → Config
    container.py            # builds adapters from Config
    cli.py                  # typer app and subcommands
    link/                   # Flask app, templates/link.html
    listen.py               # listen loop
    tui/                    # Textual app
  templates/email/          # Jinja2 report and alert templates
relay/                      # separate uv project: Cloud Run webhook relay
deploy/systemd/             # unit and timer files
tests/                      # conftest.py, fakes/, fixtures/ (Plaid JSON), unit/, integration/
```

Phases may refine file names, but must keep the layer rule. Record refinements in the phase's Results.

### Core interfaces

Sketches; Phase 1 and Phase 3 fix the exact signatures.

```python
@dataclass(frozen=True, slots=True)
class Money:
    cents: int
    currency: str = 'USD'

    @classmethod
    def parse(
        cls, text: str, currency: str = 'USD'
    ) -> 'Money': ...  # Decimal-based, rejects >2 places
    def __add__(self, other: 'Money') -> 'Money': ...  # mismatched currency raises
    def format(self) -> str: ...  # '$1,234.56', '-$3.00'


class PeriodKind(StrEnum):
    DAY, WEEK, MONTH, QUARTER, YEAR


@dataclass(frozen=True, slots=True)
class Period:
    kind: PeriodKind
    start: date  # inclusive
    end: date  # exclusive


def period_containing(kind: PeriodKind, day: date, week_start: int = 0) -> Period: ...
def previous_period(period: Period) -> Period: ...


class Clock(Protocol):
    def now(self) -> datetime: ...  # tz-aware, in the configured zone
    def today(self) -> date: ...


class UnitOfWork(Protocol):  # one DB transaction
    accounts: AccountRepository
    items: ItemRepository
    transactions: TransactionRepository
    categories: CategoryRepository
    budgets: BudgetRepository
    classifications: ClassificationRepository
    rules: RuleRepository
    sync_cursors: SyncCursorRepository
    sent_log: SentLogRepository

    def __enter__(self) -> Self: ...
    def __exit__(self, *exc) -> None: ...  # rolls back unless commit() was called
    def commit(self) -> None: ...


UnitOfWorkFactory = Callable[[], UnitOfWork]


class AnalyticsRepository(Protocol):  # read-only, backed by views
    def spend_by_category(self, period: Period) -> list[CategorySpend]: ...
    def budget_status(self, period: Period) -> list[BudgetStatus]: ...
    def monthly_trend(self, months: int, today: date) -> list[MonthSpend]: ...


class PlaidGateway(Protocol):  # implemented by adapters/plaid_gateway.py and tests/fakes
    def create_link_token(
        self, *, user_id: str, access_token: Secret | None = None
    ) -> str: ...
    def exchange_public_token(
        self, public_token: str
    ) -> tuple[str, Secret]: ...  # item_id, access token
    def get_item(self, access_token: Secret) -> ItemInfo: ...
    def get_accounts(self, access_token: Secret) -> list[AccountInfo]: ...
    def get_institution_name(self, institution_id: str) -> str | None: ...
    def remove_item(self, access_token: Secret) -> None: ...
    def sync_transactions(self, access_token: Secret, cursor: str | None) -> SyncPage: ...
    def update_webhook(self, access_token: Secret, url: str) -> None: ...
    def refresh_transactions(self, access_token: Secret) -> None: ...


class Classifier(Protocol):  # Jev, or a fake
    def classify(
        self, txn: Transaction, categories: Sequence[Category]
    ) -> ClassifierResult: ...


class Notifier(Protocol):
    def send(self, message: Notification) -> None: ...


class MessageSource(Protocol):  # Pub/Sub, or a fake
    def pull(self, max_messages: int, timeout_s: float) -> list[InboundMessage]: ...
    def ack(self, ack_ids: Sequence[str]) -> None: ...
    def extend(self, ack_ids: Sequence[str], seconds: int) -> None: ...
```

Domain types in, domain types out: repositories never return rows, `sqlite3.Row`, or Plaid model objects. `SyncPage` is a goldman dataclass built by the Plaid adapter.

### Data model

SQLite, WAL mode, `busy_timeout = 5000`, `foreign_keys = ON`, migrations tracked by `PRAGMA user_version` (one `.sql` file per version under `adapters/sqlite/migrations/`). Money columns are `INTEGER` cents; dates are ISO `TEXT`. Tables (Phase 3 creates them all; later phases add columns through new migrations):

| Table | Purpose and key columns |
|---|---|
| `items` | `item_id` PK, `institution_id`, `institution_name`, `status` (`ok`/`login_required`/`pending_disconnect`/`removed`), `error_code`, `updated_at`. No secrets. |
| `accounts` | `account_id` PK, `item_id` FK, `name`, `official_name`, `mask`, `type`, `subtype`, `retired_at` (set when its Item is removed or replaced). |
| `transactions` | `transaction_id` PK, `account_id` FK, `lineage_id` (the root pending id, or own id), `pending_transaction_id`, `amount_cents` (positive = in), `currency`, `date`, `authorized_date`, `period_date` (authorized or date), `name`, `merchant_name`, `plaid_pfc_primary`, `plaid_pfc_detailed`, `pending`, `raw_json`, `first_seen_at`, `updated_at`, `removed_at` (soft delete). Classifications are never written here. |
| `categories` | `category_id` PK, `name` UNIQUE, `counts_toward_spend` (false for transfers, card payments, income), `archived_at`. |
| `budgets` | `budget_id` PK, `category_id` FK, `period_kind`, `cap_cents` (NULL = budget ended), `effective_from`, `thresholds_json` (NULL = global default). A budget's history is its rows; the row in effect at a period's start applies to the whole period. |
| `classifications` | `id` PK, `transaction_id` FK, `category_id` FK (NULL = needs review), `source` (`rule`/`jev`/`manual`/`inherited`), `confidence`, `rule_id`, `model`, `created_at`, `is_current`. History kept; one current row per transaction. |
| `rules` | `rule_id` PK, `priority`, `field` (`merchant`/`name`/`plaid_pfc`/`account`), `pattern`, `match_kind` (`exact`/`contains`/`regex`), `min_cents`/`max_cents`, `category_id` FK, `created_from` (`manual_correction`/`user`), `enabled`. |
| `sync_cursors` | `item_id` PK, `cursor`, `last_synced_at`. |
| `sent_log` | `id` PK, `kind`, `period_start`, `category_id`, `threshold`, `subject_id` (transaction lineage or report id), `status` (`claimed`/`sent`), `claimed_at`, `sent_at`; UNIQUE(`kind`, `period_start`, `category_id`, `threshold`, `subject_id`) with NULLs coalesced to `''` in the key. |

Views (the names and column shapes are the contract every backend must provide): `v_transactions` (current, not removed, with current category), `v_spend_by_category_month`, `v_spend_by_category_period` (or a parameterized repository query where SQLite views can't take parameters), `v_budget_status`, `v_review_queue`.

### Files, config, and secrets

| What | Default path | Notes |
|---|---|---|
| Config | `~/.config/goldman/config.toml` | Override with `--config` or `GOLDMAN_CONFIG`. |
| Tokens | `pass` entry `goldman/token.json` | Read with `pass show`, written with `pass insert --multiline --force`, read-modify-write under `fcntl.flock` on `$XDG_RUNTIME_DIR/goldman/token.lock`. Config `token_entry`, env `GOLDMAN_TOKEN_ENTRY`. |
| Database | `~/.local/share/goldman/goldman.db` (production) and `goldman-sandbox.db` beside it | `$XDG_DATA_HOME`. One file per Plaid environment; the first command to use either creates both. |
| Secrets | None on disk | Each comes only from its env var. |

Secret resolution, for every secret (`plaid-client-id`, `plaid-secret`, `smtp-password`, `typesafe-api-key`, `gcp-home-key`): its env var (`PLAID_SECRET`, …), nothing else. Secrets are loaded into `Secret` (repr `Secret('***')`) and registered with the redaction filter. Never put a secret value or an ID in config.toml; the loader rejects keys named like secrets.

Annotated config (Phase 1 writes the real example into the user guide):

```toml
timezone = "America/New_York"     # default: system zone
week_start = "monday"
database = "~/.local/share/goldman/goldman.db"   # production; sandbox: goldman-sandbox.db beside it
token_entry = "goldman/token.json"      # pass entry; holds no secret itself

[plaid]
environment = "sandbox"           # or "production"; env PLAID_ENV overrides
country_codes = ["US"]
days_requested = 730              # fixed at link time, can't change later
webhook_url = ""                  # set in Phase 9
redirect_uri = ""                 # optional HTTPS OAuth redirect (Phase 2)
refresh_enabled = false

[link]
port = 8765

[classification]
min_confidence = 0.7

[alerts]
thresholds = [0.5, 0.8, 1.0]
single_charge_over = "250.00"

[email]
host = "192.168.1.10"; port = 1025; starttls = true
ca_file = "~/.config/goldman/bridge-cert.pem"
username = "..."; from = "..."; to = ["..."]

[pubsub]
project = "..."; subscription = "goldman-plaid"
debounce_seconds = 15; max_wait_seconds = 60
```

`token.json` shape (version 1):

```json
{
  "version": 1,
  "items": {
    "<item_id>": {
      "access_token": "<secret>",
      "environment": "sandbox",
      "institution_id": "ins_109508",
      "institution_name": "First Platypus Bank",
      "accounts": [{"account_id": "...", "name": "Plaid Checking", "mask": "0000", "type": "depository", "subtype": "checking"}],
      "linked_at": "2026-11-22T15:04:05+00:00",
      "updated_at": "2026-11-22T15:04:05+00:00"
    }
  }
}
```

goldman uses only entries whose `environment` matches the configured Plaid environment, so sandbox and production Items can share the file safely.

### Testing conventions

- Follow `py-unit-tests`: `tests/unit/` mirrors `src/` (`src/goldman/core/money.py` → `tests/unit/goldman/core/test_money.py`), one `Test<Unit>` class per function or method, `test_<scenario>_<expected result>`, Arrange/Act/Assert separated by blank lines, imports at module top.
- Shared scaffolding lives at the `tests/` root: `tests/conftest.py`, `tests/fakes/` (`FakePlaidGateway`, `InMemoryUnitOfWork`, `FakeClassifier`, `FakeNotifier`, `FakeMessageSource`, `FixedClock`), `tests/fixtures/plaid/*.json` (sandbox responses, scrubbed of tokens).
- Unit tests never touch the network, a real database file, the real clock, or the filesystem outside `tmp_path`. `pytest-socket` (`--disable-socket`) enforces the network rule.
- Integration tests in `tests/integration/`: real SQLite in `tmp_path`, the repository conformance suite, the Flask test client, the Textual pilot.
- Anything that calls Plaid sandbox or GCP is marked `@pytest.mark.sandbox`, deselected by default (`addopts = "-m 'not sandbox'"`), and never run in CI. Run it with `uv run pytest -m sandbox`.
- Data-driven tests use `pytest.mark.parametrize` with `ids`. Report HTML uses `syrupy` snapshots.
- Coverage: `uv run coverage run -m pytest && uv run coverage report`. Target: `core/` ≥ 95%, overall ≥ 85%. Not enforced in CI.

### Git, CI, and releases

- Repo: `/home/nick/dev/projects/goldman`, default branch `main`, remote `github.com/1npo/goldman` (created in Phase 0 after the user confirms, private by default).
- Every change goes on a `<type>/<short-kebab-description>` branch from an up-to-date `main`; finish with `git switch main && git merge --no-ff <branch> && git push origin main && git branch -d <branch>`. No PRs. Large phases use more than one branch, merged in order.
- Commits use the identity in `git-commit`: `git -c user.name="Claude Opus 5.5" -c user.email="noreply@anthropic.com" commit ...` (use the actual model name), with the session's `Co-Authored-By:` trailer. Check with `git log -1 --format='%an <%ae> | %cn <%ce>'`.
- `uv.lock` is always committed; `uv sync --locked` must pass.
- CI (GitHub Actions, from the `py-projects` templates): `integration.yaml` runs `uv sync --locked`, `ruff check`, `ruff format --check`, `pytest` on non-`main` branches, PRs, and `workflow_call`; `release.yaml` on push to `main` runs integration, then tags `vX.Y.Z` if untagged, then the no-op publish. Phase 9 adds a `relay` job to `integration.yaml`.
- **Claude never creates tags.** A release is: `git switch -c chore/release-X.Y.Z main`, `uvx hatch version minor` (or `patch`), `uv lock`, commit `Bump version to X.Y.Z`, merge `--no-ff` to `main`, push. Then `gh run watch` and `git ls-remote --tags origin vX.Y.Z`.
- After pushing `main`, check CI with `gh run list --branch main --limit 1`; a phase isn't done until it's green.

### Reference material outside the repo

Read-only references. Never copy secrets out of them; never copy them wholesale.

| Path | What's useful |
|---|---|
| `~/dev/sandbox/quickstart/python/server.py` | `/api/create_link_token` (`LinkTokenCreateRequest` with `products`, `country_codes`, `user.client_user_id`, optional `redirect_uri`), `/api/set_access_token` (`ItemPublicTokenExchangeRequest`), the local `save_item_token` (persist first, print as last resort, best-effort institution lookup with `ItemGetRequest` + `InstitutionsGetByIdRequest`), the `PLAID_ENV` → `plaid.Environment` mapping, the `/transactions/sync` loop. Its local changes are also in `quickstart-save-tokens-update.patch`. Its `tokens.json` holds real tokens: never read it directly. |
| `~/dev/sandbox/quickstart/frontend/src/Components/Link/index.tsx` | How `receivedRedirectUri` is set when the page URL has `oauth_state_id` (only needed for the optional redirect flow). |
| `~/dev/projects/encamp/docs/guides/secrets.md` | How the user's secrets work: one `pass` store encrypted to their GnuPG key, `encamp secrets init` / `unlock` / `status`, gpg-agent caching, and the unit settings (`PASSWORD_STORE_GPG_OPTS=--pinentry-mode=error`). goldman's docs link to it instead of repeating it. |
| `~/dev/sandbox/vibecoded/plaid-test/link_account.py` | A minimal single-page Link flow with `Plaid.create({token, onSuccess, onExit})`: the closest model for goldman's page. Its habit of printing the token to the browser is exactly what goldman must not do. |
| `~/dev/sandbox/vibecoded/plaid-test/client.py`, `storage.py`, `transactions.py` | Client construction; a SQLite upsert. It uses `/transactions/get` and `REAL` amounts; goldman uses neither. |
| `~/dev/projects/jev-gmail-labeler/src/jev_gmail_labeler/typesafe_api/classifier.py` | How Jev is called: `typesafe_sdk.TypeSafeClient(api_key, model='jev-latest', timeout, retry=RetryPolicy(...))`, `client.system_one(state=..., questions={'category': Choice(instructions=..., criteria={...})})`, `response.choices['category'].choice/.confidence/.probabilities`, error mapping into auth/transient/permanent. Reuse the pattern, not the code or its API key. |
| `~/dev/projects/jev-gmail-labeler/src/jev_gmail_labeler/logging_setup.py`, `config.py` | `register_secret` redaction: same pattern goldman uses. |

Versions current when this plan was written (2026-11-21): `plaid-python` 47.0.0 (the Quickstart pins 45.0.0), Flask 3.1.3, `typer` 0.29.2, `textual` 8.2.8, `google-cloud-pubsub` 2.44.0, `PyJWT` 2.15.1, `jinja2` 3.1.6, `syrupy` 7.0.3. Add dependencies with `uv add` so the lock picks current versions; check the SDK changelog if a model class name differs from this plan.

### Glossary

| Term | Meaning |
|---|---|
| Item | One login at one institution in Plaid; has an `item_id` and an access token, covers one or more accounts. |
| Access token | Permanent per-Item secret from `/item/public_token/exchange`. Lives only in the `pass` entry `goldman/token.json`. |
| Link token | Short-lived token from `/link/token/create` that opens Link. With an `access_token` it opens update mode. |
| Public token | Short-lived token Link returns on success; exchanged once for the access token. |
| Update mode | Link opened with an existing Item's access token to repair login or renew consent; the access token doesn't change. |
| Cursor | `/transactions/sync` position for one Item, stored in `sync_cursors`. |
| Lineage | The chain from a pending transaction to its posted replacement; `lineage_id` is the root id. Classifications and alerts follow the lineage. |
| Period | A half-open date range `[start, end)` of kind day/week/month/quarter/year. |
| Budget version | One `budgets` row: a cap for a category and period kind, effective from a date. |
| Threshold | A fraction of a budget cap (0.8 = 80%) that triggers an alert once per period. |
| Sent log | Table that makes reports and alerts idempotent. |
| Unit of work (UoW) | One atomic database transaction spanning several repositories. |
| Relay | The Cloud Run service that verifies Plaid webhooks and publishes them to Pub/Sub. |
| DLQ | Dead-letter topic `goldman-plaid-dlq` for messages that failed 5 deliveries. |
| Jev | TypeSafe's classifier, called through `typesafe-sdk`. |
| PFC | Plaid's `personal_finance_category` (`primary`, `detailed`). |

---

## Release map

| Phase | Ends in | Version |
|---|---|---|
| 0 | First push of `main`; CI tags the template's starting version | 0.1.0 |
| 1 | No release (internal only) | — |
| 2 | Release: `goldman link` | 0.2.0 |
| 3 | No release (internal only) | — |
| 4 | Release: budgets CLI | 0.3.0 |
| 5 | Release: `goldman sync` | 0.4.0 |
| 6 | Release: classification and `goldman review` | 0.5.0 |
| 7 | Release: reports, email, systemd | 0.6.0 |
| 8 | Release: alerts | 0.7.0 |
| 9 | Release (patch): relay and infra, plus `goldman items set-webhook` | 0.7.1 |
| 10 | Release: `goldman listen` | 0.8.0 |
| 11 | Release: TUI | 0.9.0 |
| 12 | Release: polish; 1.0.0 only if the user agrees it's ready, else 0.10.0 | 1.0.0 / 0.10.0 |

If a phase is cut short, bump only what actually shipped (still a minor bump if a user-visible feature shipped).

### Session models

The model each phase's session should run on. Switch with `/model <name>` before typing the start line. Opus goes to phases where subtle mistakes are costly (date logic, secrets, data integrity, security, ack ordering). Sonnet goes to phases that mostly follow patterns already set.

| Phase | Model | Why |
|---|---|---|
| 0 | Sonnet 5.5 (`/model sonnet`) | Template copying and scaffolding. |
| 1 | Opus 5.5 (`/model opus`) | Period and time-zone logic is the riskiest code in the project; secret redaction. |
| 2 | Opus 5.5 (`/model opus`) | Token persistence, local web-server security, OAuth and update-mode details. |
| 3 | Opus 5.5 (`/model opus`) | Unit-of-work and repository design that every later phase depends on. |
| 4 | Sonnet 5.5 (`/model sonnet`) | CLI commands over the repositories Phase 3 built. |
| 5 | Opus 5.5 (`/model opus`) | Cursor atomicity, pagination restarts, pending-to-posted lineage. |
| 6 | Sonnet 5.5 (`/model sonnet`) | Rules engine and an SDK adapter following the `jev-gmail-labeler` pattern. |
| 7 | Sonnet 5.5 (`/model sonnet`) | Templates, SMTP, and systemd files; the sent-log protocol is small and well specified. |
| 8 | Opus 5.5 (`/model opus`) | Threshold and lineage edge cases where errors mean duplicate or missed alerts. |
| 9 | Opus 5.5 (`/model opus`) | JWT verification on a public endpoint, and least-privilege IAM. |
| 10 | Opus 5.5 (`/model opus`) | Ack-after-commit, debounce, and deadline handling in a long-running service. |
| 11 | Sonnet 5.5 (`/model sonnet`) | UI work over existing core functions. |
| 12 | Sonnet 5.5 (`/model sonnet`) | Backlog and polish; switch to Opus for the issuer-email or Postgres stretch goals. |

---

## Phase 0: Repository, tooling, CI, and docs skeleton

**Goal:** a git repo with the template tooling, a `goldman` entry point that prints its version and help, the four required docs, and CI green on the first push.

### Read first and skills

- [Shared context](#shared-context), all of it.
- `~/.claude/skills/py-projects/templates/` (`pyproject.toml`, `_version.py`, `.github/workflows/integration.yaml`, `release.yaml`).
- `~/.claude/skills/docs-project/templates/LICENSE`.
- Skills: the shared list, plus `git-release` (to understand the tag CI will create).

### Steps

1. Check for earlier work: `ls -a`, `git status` (expected: not a repo yet), and this plan's Phase 0 Results. If a repo exists, pick up from where its log stops instead of re-initializing.
2. `git init -b main`. Create `.gitignore` before anything else: Python/uv defaults (`.venv/`, `__pycache__/`, `*.egg-info/`, `dist/`, `.coverage`, `htmlcov/`, `.pytest_cache/`, `.ruff_cache/`), plus secrets and data defensively even though defaults live outside the repo: `token.json`, `token.json.*`, `tokens.json`, `*.db`, `*.db-wal`, `*.db-shm`, `.env`, `*.pem`, `*-key.json`.
3. Copy the templates in: `pyproject.toml`, `_version.py` (at the repo root, `0.1.0`), `.github/workflows/integration.yaml`, `.github/workflows/release.yaml`. Replace placeholders: `project_name` = `goldman`, `package_name` = `goldman`, `description` = "Personal finance: Plaid transactions, budgets, alerts, and reports on a home server". Add `[project.scripts] goldman = "goldman.app.cli:main"`.
4. Add `[tool.pytest.ini_options]`: `testpaths = ["tests"]`, `addopts = "-ra --import-mode=importlib --disable-socket -m 'not sandbox'"`, `markers = ["sandbox: calls Plaid sandbox or GCP; opt-in"]`. Add dev dependencies with `uv add --dev pytest-socket syrupy` (the template's `coverage`, `pytest`, `ruff` are already there). Runtime: `uv add typer`.
5. Create the package skeleton from [Architecture and package layout](#architecture-and-package-layout): `src/goldman/__init__.py`, `__main__.py` (calls `main()`), empty `core/`, `adapters/`, `app/` packages, and `app/cli.py`. Test-first: `tests/unit/goldman/app/test_cli.py` with `TestMain` cases using `typer.testing.CliRunner`:
   - `--version` prints `goldman 0.1.0` (version from `importlib.metadata.version('goldman')`);
   - no subcommand with a non-TTY stdout prints help and exits 0 (the TUI branch comes in Phase 11; until then a TTY also prints help, with a line that the TUI isn't built yet);
   - `--help` lists the commands registered so far.
   Make `main()` a typer app with `invoke_without_command=True` and a callback that checks `ctx.invoked_subcommand` and `sys.stdout.isatty()`.
6. `tests/conftest.py` and an empty `tests/fakes/__init__.py`, so later phases have a home for scaffolding.
7. `uv lock`, `uv sync`, then `uv run ruff check .`, `uv run ruff format --check .`, `uv run pytest`: all clean.
8. Docs, following `docs-readme`, `docs-user-guide`, `docs-dev-guide`:
   - `LICENSE`: MIT from the template, year 2026.
   - `README.md`: title, one-line description, status note "Experimental: under active development", usage limited to what exists (`goldman --version`), install from a checkout (`uv tool install .`), goals and status, documentation links to sections that exist, license.
   - `docs/user-guide.md`: Overview (concepts: Items, budgets, categories, reports, alerts), Installation, and Reference for `--version` and `--help`. Say in one line that other commands are not yet written; no TODO placeholders.
   - `docs/developer-guide.md`: Overview, Getting started (clone, `uv sync`, run tests: verified commands), Repository layout, Architecture (the diagram and layer rule from this plan, written as current-state docs), Testing, Code conventions, Build/release/deploy (the release procedure from Shared context), LLM prompts (a starter set; extend as phases land).
9. Commit on a branch: `git switch -c chore/project-skeleton`, commit everything, merge to `main` with `--no-ff` (an unborn `main` can't be merged into, so first make one empty commit on `main` with `git commit --allow-empty -m "Initial commit"`; this is the only commit ever made directly on `main`).
10. **Ask the user** to confirm creating the remote: `gh repo create 1npo/goldman --private --source . --remote origin` (ask: private or public?). Then `git push -u origin main`.
11. Watch CI: `gh run watch` (or `gh run list --limit 2`). Expect Release to pass and create tag `v0.1.0`. Fix anything red on a `fix/` branch before continuing.
12. Fill in [Phase 0 Results](#phase-0-results).

### Deliverables and checks

| Deliverable | Check |
|---|---|
| Repo, `.gitignore`, templates | `git log --oneline` shows the merge; `git check-ignore token.json goldman.db` prints both. |
| `goldman` entry point | `uv run goldman --version` → `goldman 0.1.0`. |
| Tests and lint | `uv run pytest` green; ruff clean. |
| Docs and LICENSE | Files exist, links resolve, no template placeholders (`grep -rn '{{' README.md docs LICENSE pyproject.toml` prints nothing). |
| CI green and tag | `gh run list --branch main --limit 1` shows success; `git ls-remote --tags origin v0.1.0` prints a ref. |

### Cut line

Nothing in this phase can be cut except the LLM prompts section of the developer guide (move to Phase 1). CI green on the first push is mandatory.

### Acceptance criteria

```sh
uv run goldman --version          # goldman 0.1.0
uv run goldman | head -3          # Usage: goldman [OPTIONS] COMMAND [ARGS]...
uv run pytest -q                  # N passed
uv run ruff check . && uv run ruff format --check .   # All checks passed! / N files already formatted
gh run list --branch main --limit 1                    # completed  success  ...  Release
git ls-remote --tags origin v0.1.0                     # <sha>  refs/tags/v0.1.0
```

### Branch, docs, release

- Branch: `chore/project-skeleton`.
- Docs: create all four.
- Release: the first push of `main` releases `0.1.0` (the template's starting version); no bump.

- Handoff: end the final reply with `Start phase 1 as outlined in docs/work/2026-11-21-initial-build/plan.md` and the Phase 1 model from [Session models](#session-models).

### Phase 0 Results

Shipped (2026-11-22): git repo on `main`, private remote `github.com/1npo/goldman`, `.gitignore`, template `pyproject.toml`/`_version.py`/workflows/`LICENSE`, package skeleton, `goldman --version` and help-on-no-subcommand (3 unit tests), `tests/conftest.py` and `tests/fakes/`, and the README, user guide, and developer guide. All four docs and the LLM prompts section are in; nothing was cut.

Decisions and deviations:

- `uv add` needs `README.md` and `src/goldman/` to exist (hatchling builds the project), so the stub README and package `__init__.py` files were created before adding dependencies.
- Typer forces ANSI colour when `GITHUB_ACTIONS` is set, which broke plain-text assertions on the first CI run (Release failed, no tag). The CLI tests now strip ANSI (`plain()` in `test_cli.py`); fixed on `fix/ci-ansi-help-tests`. Phase 1+ CLI tests should reuse that pattern or move `plain()` into `tests/conftest.py` once a second test file needs it.
- Commits use `Claude Sonnet 5.5 <noreply@anthropic.com>`.
- Remote is private (user's choice).

---

## Phase 1: Core types, periods, config, and secrets

**Goal:** the pure domain foundations every later phase uses: `Money`, `Period`, `Clock`, errors, `Secret` and log redaction, and the config loader.

### Read first and skills

- [Shared context](#shared-context), especially [Decisions](#decisions), [Core interfaces](#core-interfaces), and [Files, config, and secrets](#files-config-and-secrets).
- `~/dev/projects/jev-gmail-labeler/src/jev_gmail_labeler/logging_setup.py` and `config.py` for the redaction pattern.
- Skills: the shared list.

### Steps

1. Check what earlier phases recorded: `git log --oneline -15`, Phase 0 Results, and any work moved into Phase 1 (list it here: _none yet_). Do moved work first.
2. Branch `feat/core-money-periods`.
3. `core/money.py`, test-first. Cases: parse `'12.34'`, `'-0.01'`, `'1,234.56'`, `'$5'`; reject `'1.234'`, `'abc'`, `float` inputs (type error); addition, subtraction, negation, comparison; mismatched currency raises `CurrencyMismatchError`; `format()` for positive, negative, zero, large values; `from_plaid(amount: float | Decimal | str)` that flips the sign (positive Plaid amount = money out → negative goldman cents) and quantizes via `Decimal(str(x))`. Parametrize with ids.
4. `core/periods.py`, test-first and data-driven; this is the riskiest logic in the project. `PeriodKind` (`day`, `week`, `month`, `quarter`, `year`), `Period(kind, start, end)` half-open, `period_containing(kind, day, week_start)`, `previous_period`, `next_period`, `Period.contains(day)`, `Period.days`, `Period.label` (`'2026-11'`, `'2026-Q4'`, `'2026-W47'`, `'2026'`). Cases must include: Monday vs Sunday week start, weeks spanning month and year boundaries, ISO week 53 years (2026 has 53 ISO weeks), quarter edges (Mar 31/Apr 1, Dec 31/Jan 1), leap day 2028-02-29, previous of January's month = December of the prior year.
5. `core/clock.py`: `Clock` protocol, `SystemClock(zone: ZoneInfo)`. `tests/fakes/clock.py`: `FixedClock` with `advance()`. Tests for "today" around DST changes (America/New_York 2026-03-08 and 2026-11-01) and around midnight UTC vs local: `today()` must follow the configured zone, not UTC.
6. `core/errors.py`: `GoldmanError` base; `ConfigError`, `SecretError`, `CurrencyMismatchError`, `TokenStoreError`, `PlaidError` (with `transient: bool` and `code`), `ItemLoginRequiredError`, `ClassificationError`, `NotifierError`. Error messages never include secrets.
7. `core/secrets.py`: `Secret` (holds a `str`, `repr`/`str` = `Secret('***')`, `.reveal()` to get the value, equality by value, unhashable-safe), and `app/logging.py`: `configure_logging(level)` writing to stderr in a journal-friendly format (no timestamps when `JOURNAL_STREAM` is set), with a `RedactingFilter` that replaces every registered secret value in messages and args. Tests: a secret registered then logged via `%s`, f-string, and inside an exception message all come out `***`.
8. `app/config.py`: load TOML (`tomllib`) into frozen dataclasses (`Config`, `PlaidConfig`, `LinkConfig`, `EmailConfig`, `AlertsConfig`, `ClassificationConfig`, `PubSubConfig`) with defaults from [Files, config, and secrets](#files-config-and-secrets). Expand `~`; resolve paths via `$XDG_CONFIG_HOME`/`$XDG_DATA_HOME` (write a 10-line helper; don't add `platformdirs` for Linux-only paths). Env overrides for non-secrets: `GOLDMAN_CONFIG`, `GOLDMAN_DATABASE`, `GOLDMAN_TOKEN_FILE`, `PLAID_ENV`. `resolve_secret(name, environ)` reads the secret's env var (see [Files, config, and secrets](#files-config-and-secrets)), and the loader rejects secret values written directly in config. A missing config file is fine (all defaults) except where a command needs a key, which raises `ConfigError` naming the key and the file. Tests cover every precedence branch with `tmp_path` and injected `environ`.
9. Wire a global `--config PATH` and `--log-level` option on the typer callback. Add `goldman config show` that prints the effective config as TOML with secrets shown as `***` (or `unset`) and the env var each comes from. Test it.
10. Docs: user guide Configuration section (file location, precedence, annotated example, every key in a reference table, secret handling); developer guide architecture section for `core/` and the layer rule; README unchanged except docs links.
11. Lint, test, commit, merge, push, check CI. Fill in Results.

### Deliverables and checks

| Deliverable | Check |
|---|---|
| `Money`, `Period`, `Clock`, errors, `Secret` | Unit tests; `uv run coverage run -m pytest && uv run coverage report --include='src/goldman/core/*'` ≥ 95%. |
| Redacting logging | Unit test asserts no secret value appears in captured log output. |
| Config loader and `goldman config show` | Unit tests for precedence; manual run below. |
| Layer rule | `grep -rnE '^(from|import) (goldman\.(adapters|app)|sqlite3|plaid|flask|textual)' src/goldman/core` prints nothing. |

### Cut line

Keep `Money`, `Period`, `Clock`, `Secret`, and the config loader: everything depends on them. `goldman config show` and `Period.label` for ISO weeks can move to Phase 4.

### Acceptance criteria

```sh
uv run pytest -q tests/unit/goldman/core          # N passed, 0 failed
PLAID_SECRET=hunter2 uv run goldman config show   # ... secret = "***" (env) ...; 'hunter2' never appears
uv run goldman --config /nonexistent.toml config show   # prints defaults, exit 0
```

### Branch, docs, release

- Branch: `feat/core-money-periods` (split into `feat/core-money-periods` and `feat/config-secrets` if the first grows large).
- Docs: user guide Configuration; developer guide Architecture (core) and Code conventions (money and dates rules).
- Release: none.

- Handoff: end the final reply with `Start phase 2 as outlined in docs/work/2026-11-21-initial-build/plan.md` and the Phase 2 model from [Session models](#session-models).

### Phase 1 Results

Shipped (2026-11-21), on two branches merged in order (`feat/core-money-periods`, `feat/config-secrets`): `core/money.py`, `core/periods.py`, `core/clock.py`, `core/errors.py`, `core/secrets.py`, `app/logging.py`, `app/config.py`, global `--config`/`--log-level`, and `goldman config show`. 300 tests; `core/` coverage 99% (100% money/errors/secrets, 98% periods, 95% clock), overall 99%. Nothing was cut; no work moved to later phases.

Decisions and refinements (later phases rely on these):

- **Errors:** added `InvalidAmountError(GoldmanError, ValueError)` for unparseable amounts. `ItemLoginRequiredError(message)` fixes `code='ITEM_LOGIN_REQUIRED'`, `transient=False`.
- **Money:** beyond the plan, it has `Money.zero()`, `Money.sum(iterable, currency)`, `abs()`, and `to_decimal()`. `parse` also accepts `+`, `.99`, and `$-3.00`. `from_plaid` rounds half-even when given more than two places (the decision table's `.quantize`) rather than rejecting them. It rejects NaN, infinity, and `bool`. Comparing or combining different currencies raises `CurrencyMismatchError`; `==` across currencies is just `False`.
- **Periods:** `week_start` is an `int` in `date.weekday()` numbering (`MONDAY = 0`, `SUNDAY = 6`, exported from `core/periods.py`). `previous_period`/`next_period` keep the week start by reading `period.start.weekday()`. A week's `label` is the ISO week containing its Thursday: exact ISO for Monday-start weeks, and still unique for other week starts. For example, the Sunday-start week 2026-12-27..2027-01-02 is `2026-W53`.
- **Clock:** `SystemClock(zone, source=...)`. `source` returns an aware UTC `datetime` and is injected in tests, so no test reads the real clock. `tests/fakes/clock.py` `FixedClock(at)` requires an aware `datetime` and has `advance()`.
- **Secret registry lives in `core/secrets.py`, not `app/logging.py`.** Every `Secret` registers its value when created, so adapters get log redaction without importing `app` (which would break the layer rule). `redact(text)` skips values under 6 characters (`MIN_REDACT_CHARS`). `Secret` is unhashable and compares in constant time. `RedactingFilter` renders the message, the traceback (`exc_text`), and `stack_info`, then redacts them. `configure_logging(level, environ=, stream=)` writes to the current `sys.stderr` when `stream` is omitted, and replaces only its own handler.
- **Secrets:** `SECRETS` maps each secret (`plaid-client-id`, `plaid-secret`, `smtp-password`, `typesafe-api-key`, `gcp-home-key`) to its env var. `secret_is_set(name, environ)` checks it; `resolve_secret(name, environ)` returns a `Secret` or raises `SecretError` naming the variable. Env vars only: secret commands (`*_COMMAND`, `[secrets]`) were removed on 2026-11-22 at the user's request.
- **Config loader:** `load_config(path=None, environ=os.environ, *, localtime=Path('/etc/localtime'))`. Relative paths in the file resolve against the file's directory, and env paths against the cwd. `~` expands from `environ['HOME']`. Unknown keys and tables are errors, and all errors are reported together. `email.from` is `EmailConfig.sender`. `alerts.single_charge_over` must be a TOML string and becomes `Money`; `alerts.thresholds` is stored sorted and deduplicated. `plaid.webhook_url` must be `https://`. `plaid.redirect_uri` must be `https://`, except `http://localhost`/`127.0.0.1` in sandbox only. The default `timezone` comes from `$TZ`, then the `/etc/localtime` symlink, then `UTC`. `Config.zone` returns the `ZoneInfo`. Any key that looks like a secret (`secret|password|api_key|token|private_key|credential`, not ending `_file`) raises `SecretError` without echoing the value.
- **`require(config, 'email.host', ...)`** takes dotted file keys. It raises one `ConfigError` listing every unset key (`None`, `''`, or `()`), naming the config file and the env override if there is one.
- **CLI:** `--config PATH` (typer also reads `GOLDMAN_CONFIG`) and `--log-level` (default `WARNING`, env `GOLDMAN_LOG_LEVEL`, any case) go on the root callback, which stores `State(config_path)` in `ctx.obj`. Commands call `_load(ctx)`, which turns any `GoldmanError` into `error: ...` on stderr and exit 1. Typer options use `Annotated` (ruff B008). `config show` prints valid TOML: unset values and secret status are comments (`# plaid-secret: *** (env PLAID_SECRET)`), so the output loads back as a config file (tested).
- **Tooling:** `[tool.ruff.lint.isort] known-first-party = ["goldman", "tests"]` so `from tests.fakes...` sorts correctly. `tests/conftest.py` has an autouse `restore_root_logger` fixture. `plain()` stays in `test_cli.py`, since it is still the only CLI test file.
- Commits and merges are made as `Claude Opus 5.5 <noreply@anthropic.com>`.

---

## Phase 2: Plaid Link server and token.json

**Goal:** `goldman link` starts a local web page where the user links every account, repairs Items in update mode, and removes Items; tokens persist safely in `token.json`. Existing Quickstart tokens can be imported.

### Read first and skills

- [Shared context](#shared-context), especially [Decisions](#decisions) (Link front end, `token.json`, OAuth) and [Files, config, and secrets](#files-config-and-secrets).
- `~/dev/sandbox/quickstart/python/server.py`: `create_link_token`, `get_access_token` (`/api/set_access_token`), `save_item_token`, and `git -C ~/dev/sandbox/quickstart diff` for the local token-saving changes. Do not open `python/tokens.json`.
- `~/dev/sandbox/vibecoded/plaid-test/link_account.py` for the single-page Link flow.
- Plaid docs, re-check before coding: <https://plaid.com/docs/api/link/#linktokencreate>, <https://plaid.com/docs/link/web/>, <https://plaid.com/docs/link/oauth/>, <https://plaid.com/docs/link/update-mode/>, <https://plaid.com/docs/api/items/#itemremove>.
- Skills: the shared list, plus `git-release`, and `mattpocock-skills:wizard` if the user needs dashboard steps.

### Background: OAuth institutions from a home server

Many US banks (Chase, Capital One, Wells Fargo, …) use OAuth in Link. Facts from Plaid's OAuth guide (checked 2026-11-21):

- A `redirect_uri` must be HTTPS and listed under "Allowed redirect URIs" in the Plaid dashboard. `http://localhost` is allowed only in sandbox. No query parameters, no `#` routes, no wildcards in the `/link/token/create` call.
- On **desktop web, OAuth works without a `redirect_uri`**: Link opens the bank in a pop-up and returns to the same page. Re-initializing Link after the redirect is not required on desktop.
- A `redirect_uri` matters for mobile web views and some mobile browsers. Update mode should pass the same `redirect_uri` if one is used.
- Production OAuth needs production access approved, and some institutions add requirements (Chase: Plaid's security questionnaire; PNC: current MSA). Those are dashboard tasks for the user.

So goldman's default is: no `redirect_uri`; the user opens the page in a desktop browser. Because the server binds to `127.0.0.1` on the home server, the user reaches it with an SSH tunnel (`ssh -L 8765:127.0.0.1:8765 <server>`, then open `http://127.0.0.1:8765/...`). The pop-up flow works over the tunnel because the bank redirects back into Plaid's pop-up, not to goldman.

Fallback, only if an institution fails in pop-up mode: set `plaid.redirect_uri` to an HTTPS URL that reaches the link server from the user's browser (it need not be public). The cheapest option is `tailscale serve --https=443 http://127.0.0.1:8765` on the server, which gives `https://<host>.<tailnet>.ts.net/` with a valid certificate, reachable only from the user's tailnet devices. Register `https://<host>.<tailnet>.ts.net/oauth-return` in the dashboard. The page at `/oauth-return` re-creates the Link handler with the same `link_token` (kept server-side, keyed by the page session) and `receivedRedirectUri: window.location.href`, then continues as normal. Build the `/oauth-return` route and the config key in this phase (it's small), but test it end to end only if the user has Tailscale and needs it; record the outcome.

### Steps

1. Check what earlier phases recorded: `git log --oneline -20`, Phase 0–1 Results, and work moved into Phase 2: the [remaining work](#phase-2-remaining-work) in Phase 2 Results (move `token.json` into `pass`). Do moved work first.
2. Branch `feat/link-token-store`.
3. `adapters/token_store.py`, test-first (unit tests in `tmp_path`):
   - `TokenStore(path)`, `load() -> TokenFile`, `upsert(entry)`, `remove(item_id)`, `items(environment) -> list[TokenEntry]`. `TokenEntry.access_token` is a `Secret`; `TokenEntry.__repr__` never shows it.
   - Writes: take `fcntl.flock` on `<path>.lock`, read, modify, write `<path>.tmp` created with `os.open(..., O_WRONLY|O_CREAT|O_TRUNC, 0o600)`, `fsync`, `os.replace`, `fsync` the directory. Create the parent directory with `0700` if missing. If the existing file is group/world readable, `chmod 0600` and log a warning.
   - Reads: if `$CREDENTIALS_DIRECTORY/token.json` exists, read it instead (read-only; writes raise `TokenStoreError` explaining that `goldman link` must run outside the service).
   - Parse the Quickstart shape too (`items` map with `access_token`, `institution_id`, `institution_name`, `environment`, `linked_at`; no `version`, no `accounts`) and upgrade it to version 1 on the next write.
   - Tests: round-trip; mode is `0600` after write; a failed write (simulate by making `os.replace` raise) leaves the old file intact; concurrent `upsert`s from two processes (use `multiprocessing` in an integration test) both land; repr/str/log output never contains the token.
4. `core/ports.py` `PlaidGateway` protocol (Link subset: `create_link_token`, `exchange_public_token`, `get_item`, `get_accounts`, `get_institution_name`, `remove_item`) and `tests/fakes/plaid.py` `FakePlaidGateway` that records calls and returns canned responses.
5. `adapters/plaid_gateway.py` (Link subset), wrapping `plaid-python` (`uv add plaid-python flask jinja2`):
   - Build `plaid.Configuration(host=plaid.Environment.Sandbox|Production, api_key={'clientId', 'secret'})`; both come from `resolve_secret('plaid-client-id' / 'plaid-secret', ...)`.
   - `create_link_token`: `LinkTokenCreateRequest(products=[Products('transactions')], client_name='goldman', country_codes=[...], language='en', user=LinkTokenCreateRequestUser(client_user_id='goldman-local'), transactions=LinkTokenTransactions(days_requested=config.days_requested))`, plus `webhook` when `plaid.webhook_url` is set and `redirect_uri` when set. For update mode, pass `access_token` and **no** `products` or `transactions` options (Plaid's update-mode rule).
   - Map `plaid.ApiException` into `PlaidError(code=error_code, transient=...)` by parsing its JSON body; `ITEM_LOGIN_REQUIRED` becomes `ItemLoginRequiredError`. Never include the request body (it contains secrets) in the error.
   - One `@pytest.mark.sandbox` test that creates a link token against sandbox.
6. `app/link/`: Flask app factory `create_app(gateway, store, config, clock)`:
   - Startup: generate a random `session_key` (`secrets.token_urlsafe(16)`); the printed URL is `http://127.0.0.1:<port>/?k=<session_key>`. Every `/api/*` call must send it as an `X-Goldman-Key` header, and every request's `Host` must be `127.0.0.1:<port>`, `localhost:<port>`, or the configured redirect host. This blocks cross-site requests and DNS rebinding against the local server.
   - `GET /`: the page (Jinja template `link.html`): list of Items for the current environment from `token.json` (institution, account names and masks, link date, status; never the token), a "Link an account" button, and per-Item "Fix login" (update mode) and "Remove" buttons. Loads `https://cdn.plaid.com/link/v2/stable/link-initialize.js`. Show the environment prominently (`SANDBOX` banner).
   - `POST /api/link_token` body `{item_id?}`: new link token, or update mode for that Item.
   - `POST /api/exchange` body `{public_token, metadata}`: exchange; **persist first** (`store.upsert` with institution from `metadata.institution` and accounts from `metadata.accounts`); if the write fails, log at ERROR to stderr only the `item_id` and print the access token **once to the terminal** (never to the page or the log file), as the Quickstart does, so the Item is never lost against the Item cap. Then best effort: `get_item` + `get_accounts` + `get_institution_name` to fill official names and subtypes, upsert again.
   - Duplicates: before the exchange call, the page checks `metadata.institution.institution_id` against existing entries and, if one matches with overlapping account masks, asks "Replace the existing <institution> link?" (Plaid recommends update mode instead; the dialog offers "Fix the existing link" as the first choice). On "Replace": exchange, persist the new entry, then `remove_item` on the old one and delete its entry. Record the replaced `item_id` in the new entry (`replaces: [...]`) so Phase 5 can retire old accounts.
   - `POST /api/remove` body `{item_id}`: confirm in the page, call `/item/remove`, then delete the entry (if `/item/remove` fails with `ITEM_NOT_FOUND`, delete the entry anyway).
   - `POST /api/update_done` body `{item_id}`: after a successful update-mode Link, mark the entry `updated_at` (the access token is unchanged; no exchange).
   - `GET /oauth-return`: the redirect page for the optional `redirect_uri` flow (see Background).
   - JSON errors carry a code and a safe message; tokens never appear in responses.
7. Integration tests with the Flask test client and `FakePlaidGateway`, `tmp_path` token file: missing or wrong `X-Goldman-Key` → 403; wrong `Host` → 403; exchange persists before the institution lookup (fake makes `get_item` raise; entry still saved); write failure path prints the token to captured stdout and not to the response; duplicate replace removes the old Item; remove; update mode sends `access_token` and no products; the rendered page never contains `access-`.
8. `goldman link` command: load config, build gateway and store, start `make_server('127.0.0.1', port, app)`, print the URL and the SSH tunnel hint (`ssh -L <port>:127.0.0.1:<port> <hostname>`), `--open` to call `webbrowser.open`, Ctrl-C to stop. Subcommands: `goldman link list` (Items, no tokens), `goldman link import PATH` (read a Quickstart `tokens.json`, show what would be imported, confirm, upsert; never print tokens), `goldman link remove ITEM_ID` (CLI equivalent of the page button, with confirmation).
9. Manual sandbox run, with the user: put sandbox credentials in place (`mattpocock-skills:wizard` if useful), `PLAID_ENV=sandbox uv run goldman link --open`, link "First Platypus Bank" with `user_good` / `pass_good`, see it listed, link a second institution, try update mode on one (use `/sandbox/item/reset_login` via a small `goldman link` debug helper or the `plaid-python` REPL), remove one. Check `stat -c '%a' ~/.config/goldman/token.json` → `600`. Record results.
10. Ask the user whether to import their existing Quickstart tokens now (`goldman link import ~/dev/sandbox/quickstart/python/tokens.json`); do it only on a yes, and only through the command.
11. Docs: user guide "Linking accounts" (tunnel, sandbox vs production, OAuth notes, update mode, removing, importing, what `token.json` holds and how to protect it, the Item cap); reference for `goldman link` and subcommands; developer guide: Link architecture, the security checks, how to run the sandbox test. README usage example shows `goldman link`.
12. Lint, test, merge to `main`, push, CI green. Release `0.2.0` (`chore/release-0.2.0`). Fill in Results.

### Deliverables and checks

| Deliverable | Check |
|---|---|
| `TokenStore` | Unit and integration tests; backed by the `pass` entry `goldman/token.json`; locked read-modify-write; Quickstart import. |
| `PlaidGateway` Link subset + fake | Unit tests with the fake; one sandbox test. |
| Flask app | Integration tests listed in step 7. |
| `goldman link` and subcommands | Manual sandbox run in step 9. |
| No token leaks | `grep -rn "access-" tests/ src/` shows only the fake token constant; page-render test passes. |

### Cut line

Must ship: token store, link + exchange + persist-first, listing Items, update mode, remove. Can move to Phase 12: the `/oauth-return` route (keep the `redirect_uri` config key), `goldman link import` (only if the user says they don't need it now), and the `--open` flag.

### Acceptance criteria

```sh
PLAID_ENV=sandbox uv run goldman link
# goldman link (SANDBOX) on http://127.0.0.1:8765/?k=...
# From another machine: ssh -L 8765:127.0.0.1:8765 <host>
# (link First Platypus Bank with user_good / pass_good in the browser)
uv run goldman link list
# ITEM            INSTITUTION           ACCOUNTS                    LINKED
# 8Rq...          First Platypus Bank   Plaid Checking (0000), ...  2026-11-22
pass show goldman/token.json > /dev/null && echo ok   # ok (never print it)
test ! -e ~/.config/goldman/token.json && echo gone # gone
uv run pytest -q                                    # N passed
```

### Branch, docs, release

- Branches: `feat/link-token-store`, then `feat/link-server` (merge the first before starting the second if the session splits).
- Docs: user guide Linking accounts and command reference; developer guide Link section; README usage.
- Release: `0.2.0` (minor: first user-visible feature).

- Handoff: end the final reply with `Start phase 3 as outlined in docs/work/2026-11-21-initial-build/plan.md` and the Phase 3 model from [Session models](#session-models).

### Phase 2 Results

Shipped (2026-11-21), on two branches merged in order (`feat/link-token-store`, `feat/link-server`): `adapters/token_store.py`, `core/ports.py` (`PlaidGateway` Link subset, `ItemInfo`, `AccountInfo`), `adapters/plaid_gateway.py`, `app/container.py`, `app/link/` (`service.py`, `server.py`, `cli.py`, `templates/link.html`), `goldman link` with `list`, `import`, `remove`, and `reset-login`, `tests/fakes/plaid.py` (`FakePlaidGateway`), and the user guide "Linking accounts" section, command reference, and developer guide Link section. 418 tests; overall coverage 95% of `src/` (the untested lines are mostly the `serve_forever` loop in `app/link/cli.py`). Nothing from the cut line was cut: `/oauth-return`, `import`, and `--open` all shipped.

#### Phase 2 remaining work

Do these in order on a new branch (`feat/token-store-pass`), then finish the phase:

1. **Store tokens in `pass`.** Replace the file-backed `TokenStore` with one backed by the `pass` entry `goldman/token.json` (same version-1 JSON object):
   - Config: replace `token_file` (and `GOLDMAN_TOKEN_FILE`) with `token_entry` (default `goldman/token.json`, env `GOLDMAN_TOKEN_ENTRY`); update `config show`.
   - Read: `pass show <entry>`; a missing entry is an empty store. Write: under `fcntl.flock` on `$XDG_RUNTIME_DIR/goldman/token.lock`, read, modify, then `pass insert --multiline --force <entry>` with the JSON on stdin (never on the command line). Check first whether `pass insert` replaces the file atomically; if it doesn't, write the ciphertext beside it with `gpg --encrypt` to the store's `.gpg-id` recipients and rename.
   - Errors: a locked store (gpg `No pinentry`, or any `pass` failure) raises `TokenStoreError` saying to run `encamp secrets unlock`; never include `pass` output.
   - Remove the file-specific code: `credentials_dir` / `$CREDENTIALS_DIRECTORY`, `0600`/`0700` handling, `O_NOFOLLOW` temp files, directory fsync.
   - Keep everything else: persist-first exchange, the one-time terminal print if the write fails, `parse_token_file` (Quickstart and version 1), `goldman link import`.
   - Tests: inject the `pass` runner (like `resolve_secret(run=)`), keep the multi-process locking test against a fake `pass`, and one integration test against a real throwaway store (temp `GNUPGHOME`, passphrase-less key).
2. **Move the existing Item.** `goldman link import ~/.config/goldman/token.json` into the new entry (the imported production Ally Item), check `goldman link list` with `PLAID_ENV=production`, then `shred -u ~/.config/goldman/token.json` and remove `~/.config/goldman/token.json.lock`. Ask the user before shredding.
3. **Secrets for the runs below:** Claude exports `PLAID_CLIENT_ID` and `PLAID_SECRET` from the user's `pass` entries in the shell (`plaid/client_id`, `plaid/secret_sandbox`; production `plaid/secret`). Nothing goes in config.toml.
4. **Docs:** user guide "What token.json holds" becomes "Where tokens are stored" (the `pass` entry, `encamp secrets unlock`, link to the encamp secrets guide); `token_entry` in the config reference; developer guide token store section.
5. Then the steps still outstanding from the original list: step 9's manual sandbox run (`encamp secrets unlock` first), the one `@pytest.mark.sandbox` test, and the `0.2.0` release (step 12).

**Remaining work, results (2026-11-22):**

- Items 1–4 done on `refactor/secrets-env-only` (secret commands removed: env vars only, at the user's request) and `feat/token-store-pass`.
- `pass insert` is not atomic (`gpg -e -o` straight onto the entry; the user's store is not a git repo), so `PassBackend` runs `gpg` itself: decrypt `<store>/<entry>.gpg`; encrypt to the nearest `.gpg-id` (or `PASSWORD_STORE_KEY`) into `<entry>.gpg.tmp`, `fchmod 0600`, fsync, `os.replace`. It honours `PASSWORD_STORE_DIR` and `PASSWORD_STORE_GPG_OPTS`, runs gpg in the given `environ`, and never puts gpg output in errors.
- Deviation: tests inject a `TokenBackend` (`FakeTokenBackend`, plain files) rather than a fake `pass` runner; `PassBackend` unit tests inject a fake gpg via `run=`. The multi-process lock test runs over the fake backend; `tests/integration/adapters/test_token_store_pass.py` uses a real throwaway keyring and checks `pass show` reads what goldman wrote.
- Lock: `$XDG_RUNTIME_DIR/goldman/token.lock`, else `~/.local/state/goldman/token.lock`.
- `token_entry` is validated as a pass name (no empty, `.` or `..` parts); config keys ending `_entry` are exempt from the secret-name check.
- The Ally production Item was moved into `goldman/token.json` with `goldman link import` (run with `PLAID_ENV=sandbox`, so no production calls); its entry, token included, matched the old file exactly. `PLAID_ENV=production goldman link list` shows it.
- Released `0.2.0` (2026-11-22). The `@pytest.mark.sandbox` test passed against Plaid sandbox. Step 9's manual browser run was not done (the user declined it). The old `~/.config/goldman/token.json` is left for the user to shred (auto mode blocked `shred -u`).

**Quickstart import (step 10, done 2026-11-22):** The file was `~/dev/sandbox/quickstart/node/tokens.json` (the Node server's, same shape), not `python/tokens.json`. One production Item (Ally Bank, linked 2026-11-20) was imported with `goldman link import --yes`; its accounts are not recorded yet (lookups only run for the configured environment, sandbox). `~/.config/goldman/` is `700`, `token.json` is `600`.

**Secrets:**

- The Plaid client ID is a secret named `plaid-client-id`, resolved like `plaid-secret`. `build_plaid_api` takes it as a `Secret`.
- `config show` reports each secret as `*** (env VAR)` or `unset (env VAR)`.
- The user's `pass` entries: `plaid/client_id`, `plaid/secret` (production), `plaid/secret_sandbox`.

The OAuth redirect fallback was not tested end to end. A smoke run of the real server with dummy credentials confirmed: no key → 403, key → 200 with the `SANDBOX` banner, wrong `Host` → 403, `/api/*` without the header → 403.

Decisions and refinements (later phases rely on these):

- **token.json:** `TokenEntry(item_id, access_token: Secret, environment, institution_id, institution_name, accounts: tuple[TokenAccount, ...], linked_at, updated_at, replaces: tuple[str, ...])`. `TokenAccount(account_id, name, mask, type, subtype, official_name)`. Version 1 always writes every key (`null` when unknown). `parse_token_file(text, where)` is public (used by `link import`). Malformed files raise `TokenStoreError` naming the file and Item but never echoing content. A loosened file mode is fixed (and warned about) on any load, not only on writes. `O_NOFOLLOW` on the tmp and lock files; `fchmod 0600` on the tmp in case a stale one exists. The parent directory is created `0700` only if missing; an existing directory's mode is left alone.
- **`TokenStore(entry, backend, lock_path=)`** over `PassBackend` (built by `container.build_token_store`); `store.location` names it in messages. Phase 5's sync should use `TokenStore.items(config.plaid.environment)` and `TokenEntry.replaces` to retire old accounts.
- **`PlaidGateway`** gained `sandbox_reset_login(access_token)` (for `goldman link reset-login`; the adapter refuses outside sandbox). Phase 5 adds `sync_transactions`, `update_webhook`, `refresh_transactions` to the protocol, the adapter, and the fake.
- **Update mode** sends `update.account_selection_enabled = true`, so Fix login also lets the user add new accounts; `/api/update_done` re-reads accounts with `/accounts/get`.
- **Plaid errors:** `_call` maps `ApiException` by the body's `error_code`/`error_type`; transient = HTTP 429, any 5xx, `RATE_LIMIT_EXCEEDED`, `API_ERROR`, `INSTITUTION_ERROR`, or a `urllib3` network error. Raised `from None` so the SDK request (which holds secrets) is never chained.
- **Link server security:** besides the plan's Host check and `X-Goldman-Key` header, the page itself needs `?k=` or an HttpOnly `goldman_link` cookie (SameSite=Lax so it survives the OAuth redirect), the session key is wrapped in a `Secret` so it is redacted from logs, and every response sets `Referrer-Policy: no-referrer` (the URL carries the key), `Cache-Control: no-store`, `X-Frame-Options: DENY`, and `nosniff`. The server is threaded; `flock` per open file description keeps threads safe.
- **Duplicates:** detected server-side (`POST /api/duplicates`): same `institution_id` and a shared account mask, or no masks recorded on either side. The page offers Fix existing (first), Replace, or Cancel. Replace keeps the old entry if `/item/remove` fails with anything but `ITEM_NOT_FOUND`, and returns a warning.
- **Item status** on the page comes from `/item/get` per Item (`POST /api/status`), since the DB `items` table arrives in Phase 3.
- **CLI:** `_load` in `app/cli.py` is now public as `load_or_exit`. Link subcommands live in `app/link/cli.py`; they reach adapters through `app.container` so tests can monkeypatch `build_plaid_gateway`. The Plaid SDK (about 1 s to import) is imported lazily, so `goldman --version` stays at about 0.2 s. `plain()` and `CLEARED_ENV` moved to `tests/helpers.py`.
- **Recovery path** for a failed `token.json` write (token printed once to the terminal): write a Quickstart-shape JSON with that `item_id` and token and `goldman link import` it (documented in the user guide).
- Dependencies added: `plaid-python` 47.0.0, `flask` 3.1.3, `jinja2` 3.1.6.

---

## Phase 3: Repository abstraction and SQLite backend

**Goal:** the persistence layer: repository protocols and a unit of work in `core`, an in-memory fake, a SQLite backend with migrations and views, and one conformance suite run against both.

### Read first and skills

- [Shared context](#shared-context), especially [Core interfaces](#core-interfaces) and [Data model](#data-model).
- `src/goldman/core/` as built in Phase 1.
- SQLite docs on WAL and `busy_timeout`: <https://www.sqlite.org/wal.html>, <https://www.sqlite.org/pragma.html#pragma_busy_timeout>.
- Skills: the shared list, plus `mattpocock-skills:codebase-design` (deep modules: keep the repository interfaces small and domain-shaped).

### Steps

1. Check what earlier phases recorded: `git log --oneline -20`, Phase 0–2 Results, moved work (_none yet_). Do moved work first.
2. Branch `feat/repositories`.
3. `core/models.py`: frozen dataclasses for `Item`, `Account`, `Transaction`, `Category`, `Budget`, `Classification`, `Rule`, `SyncCursor`, `SentLogEntry`, and the analytics result types (`CategorySpend`, `BudgetStatus`, `MonthSpend`). Use `Money` and `date`; ids are `str` newtypes (`ItemId`, `AccountId`, `TransactionId`) or ints for local ids.
4. `core/repositories.py`: the protocols from [Core interfaces](#core-interfaces). Keep each small and use-case shaped, for example `TransactionRepository.upsert(txn)`, `.get(id)`, `.mark_removed(id, at)`, `.by_lineage(lineage_id)`, `.list(filter: TransactionFilter)`; `ClassificationRepository.current(txn_id)`, `.add(classification)` (marks the previous one not current); `SentLogRepository.claim(key) -> bool`, `.mark_sent(key)`, `.stale_claims(older_than)`; `BudgetRepository.in_effect(category_id, period) -> Budget | None`, `.history(category_id)`, `.add_version(budget)`. Write the docstring contract for each method; the conformance suite tests exactly those contracts.
5. `tests/fakes/repositories.py`: `InMemoryUnitOfWork` and `InMemoryStore` (shared dicts, copy-on-begin so rollback discards changes), plus an in-memory `AnalyticsRepository` that computes the same results in Python.
6. `tests/integration/conformance/`: one suite parametrized over a `uow_factory` fixture with params `memory` and `sqlite`. Cover: commit persists, exit without commit rolls back, exception rolls back; upsert idempotence; soft-removed transactions hidden from `list` and views; one current classification per transaction; budget in effect at period start (version effective mid-period doesn't apply until the next period); sent-log claim is exclusive (second claim returns `False`); analytics results for a fixed data set (spend by category for a month, budget status with caps and percentages, excluding `counts_toward_spend = false` categories). New backends must pass this suite unchanged.
7. `adapters/sqlite/`:
   - `connect(path)`: `sqlite3.connect(path, isolation_level=None, detect_types=0)`, then `PRAGMA journal_mode=WAL`, `busy_timeout=5000`, `foreign_keys=ON`, `synchronous=NORMAL`. Explicit `BEGIN IMMEDIATE` / `COMMIT` / `ROLLBACK` in the unit of work, so writers take the lock up front and `busy_timeout` applies.
   - `migrations/001_initial.sql` with every table and index from [Data model](#data-model), and `migrations/002_views.sql` with the views. `migrate(conn)` reads `PRAGMA user_version`, applies newer files in order, each in its own transaction, then sets `user_version`. `goldman db migrate` runs it; every command that opens the DB calls it too.
   - Repository implementations mapping rows ↔ domain types; upserts with `INSERT ... ON CONFLICT DO UPDATE`.
   - `SqliteAnalyticsRepository` querying the views; period-parameterized queries filter `period_date` in SQL.
8. Unit tests for the row mappers and the migration runner (in-memory `:memory:` databases are allowed in integration tests only; keep mapper unit tests pure).
9. An integration test that opens two connections, holds a write in one, and checks the other waits (busy timeout) rather than failing, and that readers aren't blocked under WAL.
10. CLI: `goldman db migrate`, `goldman db path`, `goldman db shell` (execs `sqlite3 <path>` if installed).
11. Docs: developer guide "Database" (schema table, views as the analytics contract, how to add a migration, how to add a backend: implement the protocols, pass the conformance suite); user guide "Querying your data" (`sqlite3`, DuckDB `ATTACH '...' (TYPE sqlite)`, Datasette examples against the views, read-only advice).
12. Lint, test, merge, push, CI green. Fill in Results.

### Deliverables and checks

| Deliverable | Check |
|---|---|
| Protocols and models in `core` | Layer-rule grep from Phase 1 still clean. |
| In-memory fake and SQLite backend | Conformance suite green for both params. |
| Migrations and views | `goldman db migrate` on a fresh path, then `sqlite3 <db> 'PRAGMA user_version'` prints the latest number. |
| WAL and busy timeout | Integration test in step 9; `sqlite3 <db> 'PRAGMA journal_mode'` → `wal`. |

### Cut line

Must ship: unit of work, all repositories needed by Phases 4–5 (items, accounts, transactions, categories, budgets, sync cursors), migrations, the conformance suite. Can move to Phase 6: `ClassificationRepository` and `RuleRepository` implementations (tables still created here). Can move to Phase 7: the analytics views beyond `v_transactions` and `v_budget_status`. Record any moves.

### Acceptance criteria

```sh
uv run pytest -q tests/integration/conformance      # N passed (each test runs for memory and sqlite)
GOLDMAN_DATABASE=/tmp/g.db uv run goldman db migrate   # Migrated /tmp/g.db to version 2
sqlite3 /tmp/g.db 'PRAGMA journal_mode' 'PRAGMA user_version' '.tables'
# wal
# 2
# accounts budgets categories classifications items rules sent_log sync_cursors transactions ...
```

### Branch, docs, release

- Branch: `feat/repositories` (optionally `feat/sqlite-backend` second).
- Docs: developer guide Database; user guide Querying your data.
- Release: none.

- Handoff: end the final reply with `Start phase 4 as outlined in docs/work/2026-11-21-initial-build/plan.md` and the Phase 4 model from [Session models](#session-models).

### Phase 3 Results

Shipped (2026-11-22) on `feat/repositories`: `core/models.py`, `core/repositories.py` (protocols with docstring contracts), `tests/fakes/repositories.py` (`InMemoryDatabase`), `adapters/sqlite/` (`connection.py`, `mappers.py`, `repositories.py`, `analytics.py`, `migrations/001_initial.sql`, `002_views.sql`), `goldman db migrate|path|shell` (`app/db_cli.py`), the conformance suite (`tests/integration/conformance/`, 89 tests × 2 backends), and the docs (user guide "Querying your data" and `db` reference; developer guide "Database" and recipes). 683 tests; `core/` and `adapters/sqlite/` 99% covered, overall 98%. Nothing was cut: all repositories, including classifications and rules, and all four views shipped. No work moved to later phases. Six hand mutations of the SQLite code (`<=`→`<` in the budget rule, dropping `is_current`/`removed_at` filters from `v_transactions`, not keeping `first_seen_at`, a claim that overwrites) each failed the suite.

Decisions and refinements (later phases rely on these):

- **`Database` protocol** (`unit_of_work()`, `analytics()`) is what callers hold; `UnitOfWorkFactory` is `db.unit_of_work`. `container.build_database(config)` opens and migrates the SQLite file.
- **Unit of work:** `commit()` ends it; any use afterwards raises `RepositoryError`. Multi-step protocols (Phase 7 `send_once`) use one unit of work per step. Every `SqliteUnitOfWork` opens its own connection and runs `BEGIN IMMEDIATE`; the in-memory one takes a lock (5 s timeout). Analytics reads committed data on separate short connections.
- **Ids:** domain objects carry `category_id`/`budget_id`/`rule_id`/`classification_id = None` until `add`/`add_version` returns the stored copy. Plaid ids are `ItemId`/`AccountId`/`TransactionId` newtypes.
- **Errors:** new `RepositoryError`, `NotFoundError` (also a `LookupError`) for missing parent or target records, and `DuplicateError` for unique keys. SQLite `IntegrityError`s are translated in `translate_errors`.
- **Repository shapes that differ from the plan sketch:** `CategoryRepository.update(category)` replaces `rename`/`archive` (Phase 4 builds those on it; names are unique ignoring ASCII case). `ItemRepository.set_status(item_id, status, error_code, at)`. `AccountRepository.retire(item_id, at) -> int` (for Phase 5's `replaces`). `TransactionRepository.list(TransactionFilter(since, until, account_id, include_removed, limit))` filters on `period_date`, newest first. `SentLogRepository` adds `reclaim(key, at, stale_before)` for Phase 7's stale-claim retry, plus `get` and `list(since)`.
- **Budget rule:** `BudgetRepository.in_effect(category_id, period)` returns the latest version with `effective_from <= period.start` (later `budget_id` wins a tie), of **any** period kind, or None if the latest one ended the budget. One budget per category at a time. `budget_status(period)` shows only versions whose kind is `period.kind`. Phase 4's `budget end CATEGORY` therefore needs no `--period`. Phase 7's quarterly roll-up reads monthly versions per month.
- **Analytics rules:** removed transactions are excluded; the category is the current classification's; spend = `-amount`; `counts_toward_spend = 0` categories are excluded; unclassified transactions count under `category_id = None`, name `UNCLASSIFIED` (`'Unclassified'`). Archived categories still show in `spend_by_category` but not in `budget_status`. Aggregates assume one currency (USD).
- **Schema additions beyond the data-model table:** `currency` columns on `budgets` and `rules` (so caps and rule bounds round-trip as `Money`); all tables `STRICT`; `classifications_one_current` partial unique index. `sent_log` key columns are `TEXT NOT NULL DEFAULT ''`, with thresholds stored as `repr(float)`. `SentLogKey` turns `subject_id=''` into `None` and int thresholds into floats.
- **Timestamps** are stored as UTC ISO text with microseconds and come back in UTC; naive datetimes raise `ValueError` in the models and the mappers.
- **Views:** `v_transactions`, `v_spend_by_category_month`, `v_budget_status` (the host's current local month, monthly budgets only), `v_review_queue`. There is no `v_spend_by_category_period`: `SqliteAnalytics` runs parameterized queries instead.
- **SQLite connections** use `autocommit=True` (not `isolation_level=None`), so `executescript` doesn't commit the migration's `BEGIN IMMEDIATE`. Migrations re-read `user_version` under the lock, so concurrent `migrate` calls are safe. A database newer than the code raises `RepositoryError`.
- **For Phase 5:** `v_transactions` doesn't yet exclude retired accounts' transactions after the replacement Item's first transaction; add that with a migration if Phase 5 implements replacement retirement.
- **For Phase 6:** `classifications` has no column for the classifier's suggestion on queued (`category_id = NULL`) rows; add `suggested_category_id` in migration `003` (update `v_review_queue` too).
- **Docs:** the DuckDB example in the user guide follows DuckDB's documented `sqlite` extension syntax but was not run: DuckDB's Python wheel dies with an illegal instruction (exit 132) on this machine. The `sqlite3 -readonly` and Datasette examples were run. The acceptance criterion's `sqlite3` line was changed to pass each command as its own argument, because sqlite3 3.46 rejects `.tables` inside an SQL string.
- Stale editable-install metadata made `uv run goldman --version` print 0.1.0 after the 0.2.0 bump; `uv sync --reinstall-package goldman` fixes it (in the developer guide's Gotchas).

---

## Phase 4: Budgets and the CLI

**Goal:** manage categories and budgets from the command line, with effective-dated versions, and see budget status (with zero spend until sync exists).

### Read first and skills

- [Shared context](#shared-context), especially the data model rows for `categories` and `budgets`.
- `src/goldman/core/periods.py`, `core/repositories.py`, `app/cli.py`.
- Typer docs for sub-apps and `CliRunner`: <https://typer.tiangolo.com/tutorial/subcommands/>.
- Skills: the shared list, plus `git-release`.

### Steps

1. Check what earlier phases recorded: `git log --oneline -20`, Phase 0–3 Results, moved work (_e.g. `goldman config show` from Phase 1, if moved_). Do moved work first.
2. Branch `feat/budgets-cli`.
3. `core/budgets.py`, test-first, using the in-memory UoW: `add_category`, `rename_category`, `archive_category` (refuses if a current budget exists, unless `--force` ends it), `set_budget(category, kind, cap, effective_from)` (adds a version; effective date defaults to the start of the next period of that kind, `--now` makes it the current period's start), `end_budget(category, effective_from)`, `budget_status(period_kind, day)` → list of `BudgetStatus(category, cap, spent, remaining, fraction)` via the analytics repository.
4. Seed categories: `goldman budget init` creates a default set (Groceries, Dining, Transport, Shopping, Utilities, Housing, Health, Entertainment, Travel, Subscriptions, Income, Transfers, Credit card payments, Uncategorized) with `counts_toward_spend = false` for Income, Transfers, Credit card payments. Idempotent.
5. CLI (`goldman budget …`), each tested with `CliRunner` and a temp DB:
   - `budget categories [--all]`, `budget category add NAME [--no-spend]`, `budget category rename OLD NEW`, `budget category archive NAME`;
   - `budget set CATEGORY AMOUNT --period month|week|quarter|year [--effective YYYY-MM-DD | --now] [--thresholds 0.5,0.8,1]`;
   - `budget end CATEGORY [--effective ...]`;
   - `budget list` (current versions), `budget history CATEGORY`;
   - `budget status [--period month] [--date YYYY-MM-DD]` as a table: category, cap, spent, remaining, % used.
   - `--json` on list/status for scripting.
   Amounts parse with `Money.parse`; bad input exits 2 with a clear message.
6. Output formatting: use `rich` tables (comes with typer) and plain text when stdout isn't a TTY.
7. Docs: user guide "Budgets" (concepts: categories, periods, effective dates, thresholds; tasks with example output), command reference; README usage gets a `budget status` example.
8. Lint, test, merge, push, CI green. Release `0.3.0`. Fill in Results.

### Deliverables and checks

| Deliverable | Check |
|---|---|
| Budget logic | Unit tests with the in-memory UoW, including effective-date edge cases (version effective on the 15th applies from the next month). |
| CLI | `CliRunner` tests for every command and error path. |
| Docs | User guide Budgets section examples match real output. |

### Cut line

Must ship: categories add/list, `budget set`, `budget list`, `budget status`. Can move to Phase 12: `rename`, `archive`, `history`, `--json`.

### Acceptance criteria

```sh
export GOLDMAN_DATABASE=/tmp/g.db
uv run goldman budget init                       # Created 14 categories
uv run goldman budget set Groceries 600 --period month --now
uv run goldman budget status
# CATEGORY    CAP      SPENT   REMAINING  USED
# Groceries   $600.00  $0.00   $600.00    0%
uv run goldman budget set Groceries 650 --period month --effective 2026-12-01
uv run goldman budget history Groceries          # two versions, 2026-11-01 $600.00 / 2026-12-01 $650.00
```

### Branch, docs, release

- Branch: `feat/budgets-cli`.
- Docs: user guide Budgets and reference; README usage.
- Release: `0.3.0`.

- Handoff: end the final reply with `Start phase 5 as outlined in docs/work/2026-11-21-initial-build/plan.md` and the Phase 5 model from [Session models](#session-models).

### Phase 4 Results

Shipped (2026-11-22) on `feat/budgets-cli`: `core/budgets.py` (`init_categories`, `add_category`, `rename_category`, `archive_category`, `set_budget`, `end_budget`, `current_budgets`, `budget_history`, `budget_status`), `BudgetError` in `core/errors.py`, `app/budget_cli.py` (`goldman budget init|categories|category add|rename|archive|set|end|list|history|status`), 67 new tests (35 unit over `InMemoryDatabase`, 32 `CliRunner` integration tests on a real temp SQLite file with a `FixedClock`), and the docs (user guide "Budgets" and command reference, README example, developer guide). 750 tests; `core/budgets.py` 100% covered, overall 98%. Nothing was cut: `rename`, `archive`, `history`, and `--json` all shipped. The acceptance script ran as written and printed the expected output.

Decisions and refinements (later phases rely on these):

- **Function shapes:** every `core/budgets.py` function takes the unit of work (or the analytics repository) plus the dates it needs (`today`, `week_start`); nothing reads the clock. `budget_status` returns the existing `BudgetStatus` model (category, budget, spent, remaining, fraction), not a new type.
- **Defaults:** a new version starts with the next period of its kind; `--now` starts it with the current one; `--effective` and `--now` together exit 2. `budget end` defaults to the start of the next period of the budget's kind, and exits 1 if the category has no live budget.
- **`archive --force`** ends the budget from `max(current period start, newest version's effective_from)`. Ending at the period start alone left a future-dated version in force (found by a test).
- **Ties:** ending a budget on the same date as the newest version ends that version (later `budget_id` wins), as `BudgetRepository.in_effect` specifies.
- **`--period`** accepts week, month, quarter, and year (not day). `status` shows only budgets of the chosen kind, so `budget status` with no monthly budgets prints `No monthly budgets in effect for that period`.
- **Exit codes:** bad amount, date, period, threshold list, or conflicting options exit 2 (`typer.BadParameter`); domain refusals (unknown or archived category, duplicate name, zero cap) exit 1 with `error: ...`. `app/cli.py`'s `_fail` is now public as `fail`, for sub-app modules.
- **Output:** a rich table on a TTY, aligned plain text otherwise (numeric columns right-aligned, headers included). `--json` on `list`, `history`, and `status` gives amounts as integer cents.
- **Not covered:** the rich-table TTY branch in `app/budget_cli.py` (the 5% uncovered); it was checked by eye only through the plain path, not on a terminal.
- **For Phase 7/8:** `current_budgets(uow, today)` and `BudgetStatus.budget.thresholds` (None = `alerts.thresholds`) are what report and alert code should read.

---

## Phase 5: Plaid client and goldman sync

**Goal:** `goldman sync` pulls transactions for every linked Item with `/transactions/sync`, stores them, handles pending → posted and removals, and keeps one cursor per Item, atomically.

### Read first and skills

- [Shared context](#shared-context), especially the money-sign, period-date, and Plaid-amount decisions, and the `transactions`, `accounts`, `items`, `sync_cursors` tables.
- `src/goldman/adapters/plaid_gateway.py`, `adapters/token_store.py` (Phase 2), `core/repositories.py` (Phase 3).
- `~/dev/sandbox/quickstart/python/server.py` `get_transactions` for the sync loop shape.
- Plaid docs: <https://plaid.com/docs/api/products/transactions/#transactionssync>, <https://plaid.com/docs/transactions/transactions-data/> (pending and posted), <https://plaid.com/docs/errors/transactions/#transactions_sync_mutation_during_pagination>.
- Skills: the shared list, plus `git-release`.

### Steps

1. Check what earlier phases recorded: `git log --oneline -20`, Phase 0–4 Results, moved work (_none yet_). Do moved work first.
2. Branch `feat/plaid-sync`.
3. Record fixtures: with the user's go-ahead, run a one-off `@pytest.mark.sandbox` recorder that links a sandbox Item via `/sandbox/public_token/create` (institution `ins_109508`, `transactions` product), calls `/transactions/sync` until `has_more` is false, and writes the responses to `tests/fixtures/plaid/sync_*.json` with tokens and ids scrubbed. Also hand-write small fixtures for: a pending transaction, the same purchase posted with `pending_transaction_id` and a different amount, a `modified` entry, a `removed` entry. Use `/sandbox/transactions/create` (custom transactions on an Item created with `user_transactions_dynamic`) if it helps produce real pending/posted pairs.
4. Extend `PlaidGateway` with `sync_transactions(access_token, cursor) -> SyncPage` (`added`, `modified`, `removed`, `next_cursor`, `has_more`, `accounts`), `get_accounts`, and `refresh_transactions`. The adapter converts SDK models to goldman types: `Money.from_plaid(amount)` (sign flip), `authorized_date`, `personal_finance_category`, `pending_transaction_id`, `raw_json` (the transaction's `to_dict()` serialized with dates as ISO strings). `count=500`.
5. `core/sync.py`, test-first with the in-memory UoW and JSON fixtures:
   - `sync_item(uow_factory, gateway, item, clock, on_new=...)`: read the cursor; loop pages until `has_more` is false, accumulating; on `TRANSACTIONS_SYNC_MUTATION_DURING_PAGINATION`, restart the loop from the cursor read at the start (not the last page's cursor), up to 3 times. Only after the loop completes, apply everything in **one unit of work**: upsert accounts, apply added/modified/removed, store `next_cursor`, commit. A crash before commit leaves the old cursor, so a re-run is safe.
   - Added with `pending_transaction_id`: set `lineage_id` from the pending transaction's lineage; carry over its current classification as `source='inherited'` (Phase 6 plugs in; here keep a hook) and mark the pending one removed if Plaid hasn't already.
   - Removed: soft delete (`removed_at`).
   - Modified: update the row; don't touch classifications.
   - Return a `SyncResult(item_id, added, modified, removed, new_transaction_ids)` so later phases can classify and alert on exactly the new and changed transactions.
   - Item replacement: for entries with `replaces`, mark the old Item `removed` and its accounts `retired_at`; `v_transactions` includes a retired account's transactions only before the replacement Item's earliest transaction date, so history isn't double-counted.
6. Errors: `ItemLoginRequiredError` sets `items.status='login_required'` (in its own small UoW) and moves on to the next Item; transient errors retry with backoff (3 tries); other errors are logged and the command exits non-zero after trying all Items.
7. CLI `goldman sync [--item ITEM_ID] [--refresh]`: for each Item in `token.json` for the current environment, ensure an `items` row, run `sync_item`, print a summary line per Item (`First Platypus Bank: +12 ~1 -0`). `--refresh` calls `/transactions/refresh` first only if `plaid.refresh_enabled`; otherwise it exits with a message explaining the cost and the config key. `goldman transactions [--since DATE] [--account NAME] [--limit N]` lists stored transactions (needed to see results until the TUI exists).
8. Integration test: SQLite UoW + `FakePlaidGateway` fed the recorded fixtures, run sync twice, assert counts and idempotence; run with a fake that raises the mutation error on page 2, assert restart from the original cursor.
9. Manual sandbox run: `PLAID_ENV=sandbox uv run goldman sync` against the Items linked in Phase 2; then `sqlite3 <db> 'select count(*) from v_transactions'`.
10. Docs: user guide "Syncing transactions" (what sync does, how often Plaid updates — typically 1–4 times a day — the refresh add-on, Item errors and how to fix them with `goldman link`), `goldman transactions` reference; developer guide: sync algorithm, sign convention, lineage, fixtures and how to re-record them.
11. Lint, test, merge, push, CI green. Release `0.4.0`. Fill in Results.

### Deliverables and checks

| Deliverable | Check |
|---|---|
| Plaid sync adapter | Unit tests converting fixture JSON → domain types (sign, dates, PFC). |
| `core/sync.py` | Unit tests: pagination, mutation restart, pending→posted lineage, removal, modify, atomic cursor. |
| `goldman sync`, `goldman transactions` | Integration test + manual sandbox run. |

### Cut line

Must ship: sync with cursor and atomic commit, pending→posted lineage, removals, `goldman sync`. Can move to Phase 12: `--refresh`, Item replacement retirement logic (keep the `replaces` field written by Phase 2), `goldman transactions` filters beyond `--limit`.

### Acceptance criteria

```sh
PLAID_ENV=sandbox uv run goldman sync
# First Platypus Bank: +48 ~0 -0
PLAID_ENV=sandbox uv run goldman sync
# First Platypus Bank: +0 ~0 -0         (idempotent)
uv run goldman transactions --limit 3   # three rows, amounts negative for purchases
uv run goldman budget status            # spent is non-zero only for categorized spend (all Uncategorized until Phase 6)
```

### Branch, docs, release

- Branch: `feat/plaid-sync`.
- Docs: user guide Syncing transactions; developer guide sync section.
- Release: `0.4.0`.

- Handoff: end the final reply with `Start phase 6 as outlined in docs/work/2026-11-21-initial-build/plan.md` and the Phase 6 model from [Session models](#session-models).

### Phase 5 Results

Shipped (2026-11-22) on `feat/plaid-sync`: `PlaidTransaction` and `SyncPage` in `core/ports.py`; `sync_transactions` and `refresh_transactions` on `PlaidGateway`, `PlaidSdkGateway`, and `FakePlaidGateway` (`script_pages`/`script_sync`); `adapters/plaid_gateway.sync_page(response)`; `core/sync.py` (`LinkedItem`, `SyncResult`, `ItemOutcome`, `SyncError`, `sync_item`, `sync_items`); `app/sync_cli.py` (`goldman sync [--item] [--refresh]`, `goldman transactions [--since] [--account] [--limit]`); `app/output.py` (the table printer, moved out of `budget_cli.py`); fixtures (14 recorded sandbox pages, `sync_pending_page.json`, `sync_mixed_page.json`); the sandbox recorder test; docs (user guide "Syncing transactions" and reference, README, developer guide "Sync" and fixtures). 822 tests (2 of them `sandbox`); `core/sync.py` 100% covered, overall 97%. Nothing was cut: `--refresh`, Item replacement retirement, and all `goldman transactions` filters shipped. No work moved to later phases.

Acceptance, run for real: `PLAID_ENV=sandbox goldman sync` printed `First Platypus Bank: +48 ~0 -0`, then `+0 ~0 -0`, against a scratch database (`GOLDMAN_DATABASE`). One sandbox Item (`user_good`, 14 accounts) was added to `goldman/token.json` for this, with the user's go-ahead. At the user's request, one production sync of the Ally Item ran into the default database: `Ally Bank: +169 ~0 -0` (2026-08-24 to 2026-11-21, 3 accounts), then `+0 ~0 -0`.

Decisions and refinements (later phases rely on these):

- **Gateway shape:** the adapter returns `PlaidTransaction` (Plaid's fields in goldman's sign, `raw_json` = the SDK record's `to_dict()` with ISO dates, sorted keys), not `Transaction`; `core/sync.py` builds `Transaction`s, because `lineage_id`, `first_seen_at`, and `removed_at` depend on what is stored. Currency is `iso_currency_code`, else USD with a warning. `get_accounts` already existed from Phase 2.
- **Atomicity:** cursor read (short UoW) → fetch all pages with no UoW open → one UoW that applies every page and the cursor. Before applying, the stored cursor is compared with the start cursor; if another sync moved it, the fetch restarts from the new one (optimistic concurrency, so `listen` and the timer can't apply the same pages twice). Mutation restarts and these races share the 3-restart budget; then `SyncError` (`transient=True`). An empty `next_cursor` (no data yet) is not stored.
- **Retries:** transient errors retry the same page, 3 tries, 2 s then 4 s (`sleep=` is injected). `sync_items` catches `PlaidError` per Item; database errors propagate. `ItemLoginRequiredError` sets `login_required` (creating the `items` row if needed); a later good sync sets it back to `ok`. `pending_disconnect` is left alone by sync.
- **Lineage:** a posted transaction's `lineage_id` is the stored pending one's `lineage_id`, else the `pending_transaction_id` itself. Existing rows keep `lineage_id`, `first_seen_at`, and `removed_at` (a removed transaction never comes back, even if Plaid modifies it). An added-then-modified id in one sync counts once, as new. Unknown removed ids are ignored and not counted; `-N` counts removals of stored transactions, including pending ones goldman already removed on posting.
- **Inheritance, not a hook:** sync itself copies the pending transaction's current category to the posted one (`source='inherited'`, same confidence, `rule_id`/`model` None), skipping "needs review" classifications. There is no `on_new` callback; later phases use `SyncResult.new_transaction_ids` / `modified_transaction_ids`.
- **Replacement:** for `TokenEntry.replaces`, the old Item becomes `removed`, its accounts `retired_at`, and its transactions dated (`date`, not `period_date`) on or after the new Item's earliest transaction are soft-removed (`removed_at`), on every sync. This replaced the planned `v_transactions` change: no migration was needed.
- **CLI:** `sync` with no Items exits 0 with a hint (so a timer doesn't fail before anything is linked); any failed Item or refresh → exit 1 after trying all. `--refresh` without `plaid.refresh_enabled` exits 1 before any Plaid call. `transactions` shows `period_date` as DATE, merchant name else name, the current category, and `--limit` defaults to 20; `--account` matches an id or a case-insensitive name.
- **Sandbox facts found:** sandbox raises `TRANSACTIONS_SYNC_MUTATION_DURING_PAGINATION` for real while loading history, and can report `HISTORICAL_UPDATE_COMPLETE` before any transactions exist (the recorder waits for both). `/transactions/refresh` on a `user_transactions_dynamic` Item produced no changes within 90 s, so no real pending→posted pair was recorded; the hand-written fixtures cover it.
- **Follow-up (`feat/sandbox-database`, same day):** at the user's request there is now one database per Plaid environment, side by side (see [Decisions](#decisions)): `Config.database_for(env)`, `Config.active_database`, `container.database_paths`. `build_database` and `goldman db migrate` create and migrate both; `db path` and `db shell` use the active one; `config show` names the sandbox path in a comment. The user's existing `goldman.db` held only the production Ally data (169 transactions, no categories), so it stayed as the production database; `PLAID_ENV=sandbox goldman sync` then created `goldman-sandbox.db` and filled it (`+48`), leaving production at 169.
- **For Phase 6:** classify `SyncResult.new_transaction_ids` (and decide whether `modified_transaction_ids` are reclassified), skipping transactions that already have a current classification, such as inherited ones. `sync_items` returns `ItemOutcome.result` for that.
- **For Phase 8/10:** alerts should key on `lineage_id` so a pending and its posted transaction alert once. `listen` can call `sync_item` directly; the cursor check makes overlapping syncs safe.

---

## Phase 6: Classification and goldman review

**Goal:** every new transaction gets a category through rules, then Jev, then a review queue; manual corrections can become rules.

### Read first and skills

- [Shared context](#shared-context), especially the `classifications` and `rules` tables.
- `src/goldman/core/sync.py` (`SyncResult`; sync already copies a pending transaction's category to its posted one, see [Phase 5 Results](#phase-5-results)).
- `~/dev/projects/jev-gmail-labeler/src/jev_gmail_labeler/typesafe_api/classifier.py` for the `typesafe-sdk` call pattern and error mapping.
- Skills: the shared list, plus `git-release`.

### Steps

1. Check what earlier phases recorded: `git log --oneline -20`, Phase 0–5 Results, moved work (_e.g. `ClassificationRepository`/`RuleRepository` from Phase 3, if moved_). Do moved work first.
2. Branch `feat/classification`.
3. `core/classification.py`, test-first:
   - `Rule.matches(txn)`: fields `merchant` (falls back to `name`), `name`, `plaid_pfc` (primary or detailed), `account`; `exact` (case-insensitive), `contains`, `regex` (compiled once, validated on save); optional amount range on spend.
   - `classify(txn, rules, classifier, categories, min_confidence) -> Classification`: first enabled rule by priority wins (`source='rule'`, confidence 1.0); else ask the classifier; confidence ≥ `min_confidence` → `source='jev'`; below, or classifier error → `category_id=None` (review queue) with the classifier's best guess stored as a suggestion. A transaction with a current `manual` classification is never reclassified.
   - Seed rules from PFC primaries to the default categories (`FOOD_AND_DRINK` → Dining, `TRANSFER_IN`/`TRANSFER_OUT` → Transfers, `LOAN_PAYMENTS` → Credit card payments, `INCOME` → Income, …) via `goldman rules init`. Keep the PFC table in one module; check its values against <https://plaid.com/docs/api/products/transactions/#transactions-sync-response-added-personal-finance-category>.
4. `adapters/jev.py`: `JevClassifier` implementing `Classifier` with `typesafe-sdk` (`uv add typesafe-sdk`): one `Choice` question whose criteria are the non-archived category names with short descriptions (store an optional `description` on categories via a migration); `state` built from merchant, name, amount, PFC, account type. No personal data beyond the transaction fields; amounts rounded to dollars. Map SDK errors to `ClassificationError(transient=...)` as in jev-gmail-labeler. The API key comes from `resolve_secret('typesafe-api-key')`. If no key is configured, the pipeline runs rules only and queues the rest. A `@pytest.mark.sandbox` test classifies one fixture transaction.
5. Wire into sync: after the sync UoW commits, classify `new_transaction_ids` (and modified ones without a manual classification) in a second UoW. Jev calls happen outside any open DB transaction. Pending→posted inherits the pending's classification without calling Jev.
6. `goldman review`: interactive loop over `v_review_queue` (oldest first): show the transaction and Jev's suggestion; keys: Enter accept suggestion, a number to pick a category, `s` skip, `q` quit. After a manual choice, offer "Create a rule? merchant = 'TRADER JOE'S' → Groceries [y/N/e(dit)]". Non-interactive (`stdin` not a TTY) prints the queue and exits.
7. `goldman categorize TRANSACTION_ID CATEGORY [--rule]` for scripted corrections; `goldman rules list|add|disable|test TEXT` (`test` shows which rule would match a merchant string); `goldman reclassify [--since DATE] [--source jev]` re-runs the pipeline on non-manual classifications (useful after adding rules).
8. Tests: pipeline order; rule priority; manual sticks; inherited on posting; review loop with scripted input via `CliRunner(input=...)`; correction → rule.
9. Docs: user guide "Categorizing transactions" (pipeline, rules, review, corrections to rules, what is sent to Jev), reference for new commands; developer guide classification design and how to add a rule field.
10. Lint, test, merge, push, CI green. Release `0.5.0`. Fill in Results.

### Deliverables and checks

| Deliverable | Check |
|---|---|
| Rules engine and pipeline | Unit tests with `FakeClassifier`. |
| Jev adapter | Unit tests with a fake `TypeSafeClient`; opt-in sandbox test. |
| `goldman review`, `categorize`, `rules`, `reclassify` | `CliRunner` tests; manual review session on sandbox data. |

### Cut line

Must ship: rules, pipeline, review queue, `goldman review` with correction → rule. Can move to Phase 12: `goldman rules test`, `reclassify`, category descriptions for Jev (use names only).

### Acceptance criteria

```sh
uv run goldman rules init                 # Created N rules from Plaid categories
PLAID_ENV=sandbox uv run goldman sync     # ... then: Classified 48: 40 rule, 5 jev, 3 queued for review
uv run goldman review                     # walks the 3 queued transactions; offers a rule after each pick
uv run goldman budget status              # spend now spread across categories
```

### Branch, docs, release

- Branch: `feat/classification`.
- Docs: user guide Categorizing transactions; developer guide classification.
- Release: `0.5.0`.

- Handoff: end the final reply with `Start phase 7 as outlined in docs/work/2026-11-21-initial-build/plan.md` and the Phase 7 model from [Session models](#session-models).

### Phase 6 Results

Shipped (2026-11-22) on `feat/classification`: `core/classification.py` (`rule_matches`, `validate_rule`, `add_rule`, `classify`, `classify_transactions`, `correct`, `rule_for_correction`, `init_rules`, `review_queue`, `ClassifySummary`), `core/pfc.py` (the PFC seed table), the `Classifier` port and `ClassifierResult` in `core/ports.py`, `RuleError`, `ClassificationError(transient=)`, `adapters/jev.py` (`JevClassifier`, `build_state`), `container.build_classifier`, `app/classify_cli.py` (`goldman rules init|list|add|disable|enable|test`, `categorize`, `review`, `reclassify`), classification wired into `goldman sync`, migration `003_classification.sql`, `tests/fakes/classifier.py`, and the docs (user guide "Categorizing transactions" and reference, README, developer guide "Classification" and "Add a rule field"). 927 tests (3 `sandbox`, deselected); `core/classification.py` 98% covered, overall 98%. Nothing was cut: `rules test`, `reclassify`, and category descriptions for Jev all shipped. No work moved to later phases.

Acceptance, run for real against the existing sandbox database (the user's `goldman-sandbox.db`, 48 transactions, no `TYPESAFE_API_KEY` set): `goldman budget init`, `goldman rules init` (`Created 14 rules from Plaid categories`), `goldman reclassify` (`Classified 42: 42 rule, 0 jev, 0 queued for review, 6 left for lack of a classifier`). The six left are the sandbox's credit-card payments and climbing-gym charges, which no PFC rule covers. Not exercised for real: Jev (no key in the environment; the opt-in test in `tests/integration/adapters/test_jev_sandbox.py` skips without `TYPESAFE_API_KEY`) and the interactive `goldman review` walk (covered by scripted `CliRunner` tests and a run against a scratch database). `budget status` printed no monthly budgets because none are set. Opening the databases applied migration 003 to the production database too (version 3, 169 transactions intact; a backup was taken first).

Decisions and refinements (later phases rely on these):

- **Migration 003:** `categories.description` (nullable) and `classifications.suggested_category_id` (FK to `categories`); `v_review_queue` is recreated with `suggested_category_id` and `suggested_category_name` appended. `Category.description` and `Classification.suggested_category_id` are the last dataclass fields, so positional construction elsewhere is unchanged.
- **`Classifier.classify(txn, categories, account)`** takes the `Account` too (Jev's state includes the account type); the plan sketch had no `account`. `ClassifierResult(category_id, confidence, model)`.
- **What "queued" means:** a classification with `category_id = NULL`, `source = 'jev'`. A classifier error stores one with no confidence or suggestion, so Jev isn't asked again on every sync (`reclassify` retries). With no classifier configured, nothing is stored: the transaction stays unclassified and shows in the review queue, and `ClassifySummary.unclassified` counts it.
- **Redoing:** `classify_transactions(..., redo=sources)`; a transaction is eligible when it has no current classification or its source is in `redo`; `manual` is never eligible. `reclassify` redoes `rule` and `jev` (queued ones included), never `manual` or `inherited`.
- **`goldman sync`** classifies `new_transaction_ids` and `modified_transaction_ids` that have no current classification; a modified one that already has one keeps it. It prints `Classified N: ...` only when something was classified.
- **Review queue** is computed by `review_queue(uow)` in core (backend-independent); `v_review_queue` is for outside tools. `goldman review` walks it with `typer.prompt`; `--interactive/--list` overrides the TTY check so tests and scripts can drive it. After a rule is accepted, the rest of the queue is re-run through the rules (no Jev call).
- **PFC seeds** differ slightly from the plan: `LOAN_PAYMENTS` is not mapped as a whole (only `LOAN_PAYMENTS_CREDIT_CARD_PAYMENT` to Credit card payments), because it also covers mortgages and car loans; detailed seeds use priority 900, primaries 1000, hand-made and correction rules 100. Names were checked against Plaid's taxonomy CSV (`https://plaid.com/documents/transactions-personal-finance-category-taxonomy.csv`).
- **Jev adapter:** criteria are category names (descriptions as the criteria text); there is no "no match" option, since low confidence already queues. The key is a `Secret` from `resolve_secret('typesafe-api-key')`; `container.build_classifier` returns None when it is unset.
- **For Phase 8:** alerts should read a transaction's category through the current classification; a queued transaction has none, so decide whether single-charge alerts fire before classification (they should: they need only the amount).
- **For Phase 11:** the TUI can reuse `review_queue`, `correct`, `rule_for_correction`, `add_rule`, and `classify_transactions`; `app/classify_cli.py` holds only prompting.


---

## Phase 7: Reports, email, and systemd deployment

**Goal:** `goldman report daily|weekly|monthly|quarterly|annual` emails an HTML report through Proton Bridge exactly once per period, and the home server runs sync and reports from systemd timers.

### Read first and skills

- [Shared context](#shared-context), especially `sent_log`, the email config, the systemd decision, and secret resolution.
- `src/goldman/core/periods.py`, the analytics repository.
- Python docs: `smtplib`, `email.message.EmailMessage`, `ssl.create_default_context(cafile=...)`. systemd docs: `systemd.exec` (`Environment=`), `systemd.timer` (`OnCalendar=`, `Persistent=`).
- Proton Bridge SMTP notes: the Bridge serves STARTTLS with a self-signed certificate; the user exports it from the Bridge app for `email.ca_file`.
- Skills: the shared list, plus `git-release`, and `mattpocock-skills:wizard` for the server install steps.

### Steps

1. Check what earlier phases recorded: `git log --oneline -20`, Phase 0–6 Results, moved work (_e.g. analytics views from Phase 3, if moved_). Do moved work first. Services get secrets as env vars filled from `pass` in each unit's `ExecStart` (see the systemd row in [Decisions](#decisions)); agree the wrapper with the user first.
2. Branch `feat/reports-email`.
3. `core/reports.py`, test-first: `build_report(kind, period, analytics, budgets) -> ReportData`: totals in/out, spend by category with budget, remaining, and % (for budgets whose period kind matches or rolls up: a monthly report shows monthly budgets; a quarterly report sums its months' caps), top merchants, largest transactions, change vs the previous period, review-queue count, Items needing attention. `due_report(kind, today)` returns the period that just ended (daily → yesterday; weekly → last full week; …).
4. `core/notifications.py`: `Notification(subject, text, html, kind, key)`; `send_once(uow_factory, notifier, notification, clock)` implements the sent-log protocol: claim the key (commit), send, mark sent (commit). If the claim exists and is `sent`, skip. If it's `claimed` and older than 30 minutes, retry (at-least-once; a rare duplicate beats a lost alert). Unit tests with `FakeNotifier`, including a crash between send and mark.
5. `adapters/email.py`: `SmtpNotifier` with `EmailMessage` (`text/plain` + `text/html` alternatives), STARTTLS with `ssl.create_default_context(cafile=email.ca_file)`, login with `resolve_secret('smtp-password')`, timeout 30s. Templates in `src/goldman/templates/email/` (`report.html.j2`, `report.txt.j2`, `base.html.j2` with inline CSS for mail clients). `syrupy` snapshot tests of rendered HTML and text for a fixed `ReportData`.
6. CLI: `goldman report KIND [--period-of DATE] [--dry-run] [--force]`. `--dry-run` writes the HTML to stdout (or `--out file.html`) without sending or touching the sent log; `--force` sends even if already sent (asks for confirmation on a TTY). Default: send the due report once.
7. `goldman email test` sends a one-line test email (ask the user before running it against the real Bridge).
8. Deployment files in `deploy/systemd/` (user units):
   - `goldman-sync.service` (`Type=oneshot`, `ExecStart=%h/.local/bin/goldman sync`, `Environment="PASSWORD_STORE_GPG_OPTS=--pinentry-mode=error"`, secret env vars filled from `pass` in `ExecStart`, hardening that works in user units: `NoNewPrivileges=yes`, `PrivateTmp=yes`, `ProtectSystem=strict`, `ReadWritePaths=%h/.local/share/goldman`) and `goldman-sync.timer` (`OnCalendar=*-*-* 00/4:15:00`, `Persistent=true`, `RandomizedDelaySec=5m`).
   - `goldman-report@.service` (`ExecStart=%h/.local/bin/goldman report %i`) and five timers: `goldman-report-daily.timer` (`OnCalendar=*-*-* 07:00`, `Unit=goldman-report@daily.service`), weekly (`Mon *-*-* 07:05`), monthly (`*-*-01 07:10`), quarterly (`*-01,04,07,10-01 07:15`), annual (`*-01-01 07:20`), all `Persistent=true`. Check every `OnCalendar` with `systemd-analyze calendar`.
   - Verify on the server first: with the store unlocked, a throwaway user unit with the same `Environment=` reads a test entry with `pass show`; after `gpgconf --reload gpg-agent` it fails at once with `No pinentry`. Record both in Results.
9. Deployment docs and dry run: the user guide "Running on a server" section: `uv tool install --from <checkout> goldman` (or `uv tool install git+https://github.com/1npo/goldman@vX.Y.Z` if the repo is reachable), place config.toml (no secrets), run `encamp secrets init` (then `encamp secrets unlock` after each reboot), copy units to `~/.config/systemd/user/`, `systemctl --user daemon-reload`, `systemctl --user enable --now goldman-sync.timer goldman-report-*.timer`, `loginctl enable-linger $USER`, logs with `journalctl --user -u goldman-sync`. Note that `goldman link` runs interactively, outside systemd, and writes the `goldman/token.json` entry; services see new Items on their next run. **Ask the user before installing anything on the server**; walk them through it with the wizard skill if they prefer to run it themselves.
10. Tests for the unit files: a unit test that parses each `.service`/`.timer` with `configparser` (strict=False) and checks required keys, so typos fail CI. `systemd-analyze verify` runs locally only (CI may not have systemd).
11. Docs: user guide Reports (what each contains, sample screenshot or text output, `--dry-run`), Running on a server, Email configuration (Bridge cert export); developer guide: notifications and sent log, templates and snapshots, deploy files.
12. Lint, test, merge, push, CI green. Release `0.6.0`. Fill in Results.

### Deliverables and checks

| Deliverable | Check |
|---|---|
| Report builder | Unit tests per kind with fixed data and `FixedClock`. |
| Sent-log protocol | Unit tests incl. crash between send and mark; conformance suite covers `claim`. |
| SMTP notifier and templates | Snapshot tests; one real test email (with permission). |
| systemd files | Config-parse test in CI; `systemd-analyze verify` and `calendar` locally; timers listed on the server. |

### Cut line

Must ship: daily, weekly, monthly reports; email; sent log; sync and report timers with install docs. Can move to Phase 12: quarterly and annual reports (keep their timers out until then), top merchants and previous-period comparison.

### Acceptance criteria

```sh
uv run goldman report monthly --dry-run --out /tmp/m.html && xdg-open /tmp/m.html   # renders
uv run goldman report daily        # Sent daily report for 2026-11-21
uv run goldman report daily        # Daily report for 2026-11-21 already sent; skipping
systemctl --user list-timers 'goldman-*'   # sync every 4h and five report timers, next run times shown
journalctl --user -u goldman-sync -n 20     # a summary line per Item, no secrets
```

### Branch, docs, release

- Branches: `feat/reports-email`, then `feat/systemd-deploy`.
- Docs: user guide Reports, Running on a server, Email; developer guide notifications, deploy.
- Release: `0.6.0`.

- Handoff: end the final reply with `Start phase 8 as outlined in docs/work/2026-11-21-initial-build/plan.md` and the Phase 8 model from [Session models](#session-models).

### Phase 7 Results

Shipped (2026-11-22) on `feat/reports-email` and `feat/systemd-deploy`: `core/reports.py` (`build_report`, `due_report`, `ReportData`, `REPORT_KINDS`), `core/notifications.py` (`send_once`, `force_send`, `SendOutcome`, `CLAIM_TTL`), the `Notifier` port and `Notification` in `core/ports.py`, `adapters/email.py` (`render_report`, `SmtpNotifier`), templates in `src/goldman/templates/email/`, `app/report_cli.py` (`goldman report`, `goldman email test`), `container.build_notifier`, `tests/fakes/notifier.py`, and `deploy/systemd/` (sync service and timer, `goldman-report@.service`, five report timers). All five report kinds shipped; nothing was cut. Docs: user guide Reports, Running on a server, reference entries; developer guide Reports and email, deploy; README.

Decisions and deviations (later phases rely on these):

- **`build_report(period, database)`** takes the `Database`, not the analytics and budgets repositories: it also needs transactions, classifications, items, and the review queue. The report kind is derived from the period's kind (`ReportData.name`).
- **Money in and out** are gross sums from transactions, leaving out categories that don't count toward spend, except `Income`, which counts toward money in (`INCOME_CATEGORY`). The analytics `spend` is net of refunds and, as before, counts unclassified income as negative spend until it is categorized.
- **Budgets in reports:** monthly caps and spend are summed over the report's months; daily and weekly reports show month to date and say so. A budgeted category with no spend still shows.
- **`Notification.key` is a `SentLogKey`**, so `kind` is derived from it. Report keys are `SentLogKey('report-<name>', period.start)`. `send_once` returns `SendOutcome` (`SENT`, `ALREADY_SENT`, `IN_PROGRESS`); a `NotifierError` leaves the claim in place. `--force` uses `force_send` (send, then claim if missing and mark sent).
- **Unit secrets:** `ExecStart` is `/bin/sh -c 'set -e; X="$$(pass show ENTRY)"; ...; export ...; exec goldman ...'`. The entry names match the user's store: `plaid/client_id`, `plaid/secret`, `typesafe-api`, `proton-bridge-smtp`. The user wasn't asked to confirm the wrapper (they declined the question); it is the plan's example. The wrapper assumes single-line entries and production Plaid (`plaid/secret_sandbox` would be needed for a sandbox server).
- **Skills:** the user dropped `mattpocock-skills:tdd` for this project, so it was removed from the shared skills list and no test seams were confirmed. Tests still follow `py-unit-tests`.
- **Unlocked `pass` check:** on diatom, a transient user unit (`systemd-run --user`) with `Environment=PASSWORD_STORE_GPG_OPTS=--pinentry-mode=error` read the `test` entry with `pass show` and exited 0 while the store was unlocked.
- **Not done, left for the user:** the locked check (`gpgconf --reload gpg-agent`, which would drop the cached passphrase and need `encamp secrets unlock` afterward), installing the units on the server, `systemctl --user list-timers`, and a real `goldman email test` through Bridge. Each needs the user's go-ahead. `systemd-analyze verify --user` passed on every unit and `systemd-analyze calendar` accepted every `OnCalendar`.

---

## Phase 8: Budget and transaction alerts

**Goal:** an email goes out as soon as a transaction pushes a category over a threshold, or a single charge exceeds a limit, exactly once, including for pending transactions.

### Read first and skills

- [Shared context](#shared-context), especially `sent_log`, the alerts config, and the lineage glossary entry.
- `src/goldman/core/notifications.py` (`send_once`), `core/sync.py` (`SyncResult`), `core/classification.py`.
- Skills: the shared list, plus `git-release`.

### Steps

1. Check what earlier phases recorded: `git log --oneline -20`, Phase 0–7 Results, moved work (_none yet_). Do moved work first.
2. Branch `feat/alerts`.
3. `core/alerts.py`, test-first, data-driven:
   - `threshold_alerts(changed_categories, period_kind, today, analytics, budgets, thresholds) -> list[Alert]`: for each affected category's budget in effect, compute `fraction = spent / cap` for the current period (pending included); every threshold `t ≤ fraction` yields an alert keyed `('budget_threshold', period.start, category_id, t, '')`. The sent log makes repeats no-ops, so a pending → posted change only alerts if the posted amount crosses a threshold the pending didn't.
   - `single_charge_alerts(transactions, limit, per_category_limits) -> list[Alert]` keyed `('single_charge', '', category_id, limit, lineage_id)`: the lineage key means the posted version of an already-alerted pending charge doesn't alert again, unless the posted amount crosses a higher configured limit (a different key).
   - Refunds (positive amounts) reduce spend; they never trigger alerts.
   - Cases: exactly at a threshold, crossing two thresholds at once (send one alert naming the highest, but log both keys), pending then posted higher, pending then posted lower, budget changed mid-period (in-effect version from period start), category recategorized manually (re-evaluate both old and new category).
4. Templates `alert.html.j2` / `alert.txt.j2`: short subject (`Groceries at 82% of $600 (Nov)`), body with the triggering transaction and the period's status.
5. Wire into sync (and therefore into `listen` later): after classification, evaluate alerts for affected categories and `send_once` each. Alerts run after the data is committed; a failure to send is logged and retried by the next sync (stale claim rule), never rolls back data.
6. CLI `goldman alerts check` (evaluate now for the current period and send any missing; safe to run any time), `goldman alerts list [--since DATE]` (from `sent_log`), `goldman alerts test` (sends a sample alert, with permission). `goldman categorize` from Phase 6 triggers `alerts check` for the affected categories.
7. Docs: user guide "Alerts" (thresholds, per-budget overrides, single-charge limits, pending behavior, latency expectations: alerts arrive after Plaid sees the transaction, typically hours after the swipe until webhooks land in Phase 10 and even then bounded by Plaid's bank polling); reference; developer guide alert keys and idempotency.
8. Lint, test, merge, push, CI green. Release `0.7.0`. Fill in Results.

### Deliverables and checks

| Deliverable | Check |
|---|---|
| Alert logic | Data-driven unit tests for every case in step 3. |
| Integration with sync | Integration test: sync fixture → one alert in `FakeNotifier`; second sync → none. |
| CLI | `CliRunner` tests. |

### Cut line

Must ship: threshold alerts and single-charge alerts through sync, idempotent. Can move to Phase 12: per-category single-charge limits, `alerts list`.

### Acceptance criteria

```sh
uv run goldman budget set Dining 50 --period month --now
PLAID_ENV=sandbox uv run goldman sync          # ... Sent 2 alerts
PLAID_ENV=sandbox uv run goldman alerts check  # No new alerts
uv run goldman alerts list                     # budget_threshold Dining 0.8, 1.0 ...
```

### Branch, docs, release

- Branch: `feat/alerts`.
- Docs: user guide Alerts; developer guide alerts.
- Release: `0.7.0`.

- Handoff: end the final reply with `Start phase 9 as outlined in docs/work/2026-11-21-initial-build/plan.md` and the Phase 9 model from [Session models](#session-models).

### Phase 8 Results

Shipped (2026-11-22) on `feat/alerts`: `core/alerts.py` (`ThresholdAlert`, `ChargeAlert`, `crossed_thresholds`, `is_large_charge`, `recent_periods`, `evaluate_alerts`, `unsent`, `send_alerts`, `AlertRun`, `RECENT_DAYS`), `Notification.covers` and its handling in `send_once`/`force_send`, `adapters/email.render_alert` with `alert.txt.j2`/`alert.html.j2`, `app/alerts_cli.py` (`goldman alerts check [--dry-run]|list [--since]|test`, `check_alerts`, `AlertCheck`), alert checks after `sync`, `categorize`, `review`, and `reclassify`, `SMTP_PASSWORD` added to `goldman-sync.service`, and the docs (user guide Alerts and reference, README, developer guide Alerts). 1072 tests (3 `sandbox`, deselected); `core/alerts.py` 100% covered. `alerts list` shipped. **Cut to Phase 12:** per-category single-charge limits (no config shape for them yet; one global `alerts.single_charge_over`).

Acceptance, run on a scratch copy of the user's `goldman-sandbox.db` (the real one was not touched, and no real email was sent): `alerts check --dry-run` listed 4 large charges; after `budget set Dining 50 --period month --now` it listed 5 (`Dining at 1033% of $50 (2026-11)` plus the 4). A run with a recording notifier in place of SMTP sent 5, a second run printed `No new alerts`, and `alerts list` showed the three Dining threshold rows and four charge rows. `goldman sync` itself wasn't run against Plaid sandbox; sync wiring is covered by `TestSyncAlerts`. Not done, left for the user: `goldman alerts test` through the real Bridge, and recopying `goldman-sync.service` to the server if the units are installed.

Decisions and deviations (later phases rely on these):

- **Evaluation is stateless and covers all budgets**, not just the categories a sync touched: `evaluate_alerts(db, today, thresholds=, single_charge_over=, week_start=)` returns everything that applies now and the sent log filters. So an alert that failed to send is found again by the next check with no retry bookkeeping, and a budget changed with `--now` alerts at once. The plan's `threshold_alerts(changed_categories, ...)` and `single_charge_alerts(transactions, ...)` signatures were not used.
- **Recent only:** `RECENT_DAYS = 7`. Charges alert only when `period_date` is within 7 days of today; budgets are checked for every period (any kind) that overlaps that window, so the previous month is checked during a month's first week. This stops a new Item's two years of history from flooding the inbox.
- **Two thresholds at once:** one email names the highest; the lower keys are logged as sent through `Notification.covers`. The rule that follows: once a threshold (or a higher one) was sent in a period, it never re-sends that period, even after a refund dips below it.
- **Charge key is `('single_charge', None, None, None, lineage_id)`**, without the limit or category (the plan had both). With a single global limit, keying on it would re-alert recent charges whenever the config changed, and keying on category would re-alert on reclassification. Per-category limits (Phase 12) will need to revisit this.
- **Which charges alert:** spend strictly over the limit, same currency, current, in a category that counts toward spend or not categorized yet (the Phase 6 note: unclassified charges alert). Sync checks alerts after classification, so rule-categorized transfers and card payments stay quiet. The sandbox's `AUTOMATIC PAYMENT - THANK` ($2,078.50) does alert, because no PFC rule covers it.
- **Failure handling:** `send_alerts` stops at the first `NotifierError`. `check_alerts` returns `OK`, `NOT_CONFIGURED` (notifier couldn't be built: a warning), or `FAILED` (a send failed: an error). `sync` exits 1 only for `FAILED`, so a server without email doesn't fail every sync; `alerts check` exits 1 for both; `categorize`/`review`/`reclassify` only print.
- **For Phase 10:** `listen` should call `check_alerts(config, db, clock, quiet=True)` after classifying, as `sync_cli.sync` does, and treat `AlertCheck.FAILED` as non-fatal for acking: the data is committed and the next check resends.


---

## Phase 9: Webhook relay and GCP infrastructure

**Goal:** a verified Plaid webhook relay on Cloud Run publishing to a dedicated Pub/Sub topic, with least-privilege service accounts, and existing Items pointed at it.

### Read first and skills

- [Shared context](#shared-context), especially the relay decision and secret rules.
- Plaid docs: <https://plaid.com/docs/api/webhooks/webhook-verification/>, <https://plaid.com/docs/api/items/#itemwebhookupdate>, <https://plaid.com/docs/api/sandbox/#sandboxitemfire_webhook>, the `SYNC_UPDATES_AVAILABLE` and Item webhooks.
- Google docs: Cloud Run deploy from source (`gcloud run deploy --source`), Secret Manager with Cloud Run (`--set-secrets`), Pub/Sub dead-letter topics and the service-agent permissions they need.
- Skills: the shared list, plus `git-release` and `mattpocock-skills:wizard` (the user runs or approves every `gcloud` command).

### Webhook verification facts (from Plaid's docs, checked 2026-11-21)

- Header `Plaid-Verification` holds a JWT. Reject unless the header's `alg` is `ES256`.
- Read `kid` from the unverified header; fetch the JWK with `/webhook_verification_key/get` (`key_id=kid`, needs the Plaid client id and secret). Cache keys by `kid`; fetch again on an unknown `kid`; respect `expired_at`.
- Verify the signature, then require `iat` no more than 5 minutes old, and `request_body_sha256` equal to the SHA-256 hex of the **raw** request body, compared with `hmac.compare_digest`.

### Steps

1. Check what earlier phases recorded: `git log --oneline -20`, Phase 0–8 Results, moved work (_none yet_). Do moved work first.
2. Branch `feat/webhook-relay`.
3. `relay/` as its own uv project (`relay/pyproject.toml`, `relay/uv.lock`, Python 3.13, deps `functions-framework`, `PyJWT[crypto]`, `google-cloud-pubsub`, `requests` or `httpx` for the key fetch; not `plaid-python`, to keep the image small). `relay/main.py`:
   - `handle_webhook(request)`: read raw bytes; verify as above; on failure return 401 with no detail and log the reason (no body). On success publish the raw body to `goldman-plaid` with attributes `item_id`, `webhook_type`, `webhook_code`, `environment` (parsed from the verified JSON), wait for the publish future (timeout 10s), return 200. Publish failure → 500 so Plaid retries.
   - Config from env: `PLAID_ENV`, `PLAID_CLIENT_ID`, `PLAID_SECRET` (from Secret Manager via `--set-secrets`), `PUBSUB_TOPIC`.
   - `relay/tests/`: unit tests that generate an ES256 key pair, sign test JWTs, and cover: valid; wrong `alg`; bad signature; stale `iat`; body hash mismatch (including a whitespace change); unknown `kid` triggers one fetch; key fetch failure → 401 without crashing. Pub/Sub publisher is a fake.
4. CI: add a `relay` job to `.github/workflows/integration.yaml` running `uv sync --locked --directory relay` and `uv run --directory relay pytest`. Root `ruff check .` already covers `relay/`; exclude `relay/` from the root pytest `testpaths`.
5. Infrastructure commands: put them in the developer guide "GCP infrastructure" section as an ordered, copy-pasteable list, and walk the user through them with the wizard skill. **Ask before each command that creates or changes a resource.** The list:
   - Project and APIs: `gcloud services enable run.googleapis.com pubsub.googleapis.com secretmanager.googleapis.com cloudbuild.googleapis.com artifactregistry.googleapis.com`.
   - Topics: `goldman-plaid`, `goldman-plaid-dlq`; subscription `goldman-plaid` (pull, `--ack-deadline=60`, `--dead-letter-topic=goldman-plaid-dlq`, `--max-delivery-attempts=5`, `--message-retention-duration=7d`); a `goldman-plaid-dlq` subscription so dead letters can be inspected.
   - Pub/Sub service agent (`service-<project-number>@gcp-sa-pubsub.iam.gserviceaccount.com`): `roles/pubsub.publisher` on `goldman-plaid-dlq`, `roles/pubsub.subscriber` on subscription `goldman-plaid`.
   - Service accounts: `goldman-relay` with `roles/pubsub.publisher` on topic `goldman-plaid` only, and `roles/secretmanager.secretAccessor` on secrets `goldman-plaid-client-id` and `goldman-plaid-secret` only (the relay needs them to fetch verification keys); `goldman-home` with `roles/pubsub.subscriber` on subscription `goldman-plaid` only.
   - Secrets: create `goldman-plaid-client-id` and `goldman-plaid-secret`; the user enters values (`gcloud secrets versions add ... --data-file=-`), never Claude.
   - Deploy: `gcloud run deploy goldman-relay --source relay --function handle_webhook --region <region> --service-account goldman-relay@... --allow-unauthenticated --max-instances=2 --set-env-vars PLAID_ENV=sandbox,PUBSUB_TOPIC=projects/<p>/topics/goldman-plaid --set-secrets PLAID_CLIENT_ID=goldman-plaid-client-id:latest,PLAID_SECRET=goldman-plaid-secret:latest`. Check the current flags with `gcloud run deploy --help` before running (the `--function` source-deploy flow is newer; fall back to a tiny Flask app + `Procfile` if needed).
   - Home key: the user creates a key for `goldman-home@...` and stores it in `pass` (`pass insert -m gcp/home-key.json`), and goldman's units pass it as `GCP_HOME_KEY="$(pass show gcp/home-key.json)"`. Never leave the key file on disk: if `gcloud iam service-accounts keys create` can't write to stdout, write it to a `0700` tmpfs path and delete it right after inserting it. Run by the user.
   One relay serves one Plaid environment (the verification key comes from that environment); test with `PLAID_ENV=sandbox`, then redeploy with `production`.
6. `goldman items set-webhook [--item ID | --all]`: calls `/item/webhook/update` with `plaid.webhook_url` for Items in the current environment. New Items already get the webhook from `/link/token/create` (Phase 2 passes `webhook` when configured).
7. `goldman items fire-webhook ITEM_ID` (sandbox only; refuses otherwise): calls `/sandbox/item/fire_webhook` with `SYNC_UPDATES_AVAILABLE`.
8. End-to-end sandbox check with the user: deploy, set `plaid.webhook_url`, `goldman items set-webhook --all`, `goldman items fire-webhook <id>`, then `gcloud pubsub subscriptions pull goldman-plaid --auto-ack --limit 5` shows the message with its attributes. Also `curl -X POST <relay-url> -d '{}'` → 401.
9. Docs: developer guide GCP infrastructure (resources table, IAM, the command list, redeploying the relay, rotating keys), relay architecture and tests; user guide "Real-time updates" setup steps (pointing to the developer guide for the GCP commands) and `goldman items` reference.
10. Lint, test, merge, push, CI green (both jobs). Release `0.7.1` (patch: infra plus small commands). Fill in Results, including the project id, region, and relay URL (not secrets).

### Deliverables and checks

| Deliverable | Check |
|---|---|
| Relay with JWT verification | `relay/tests` green in CI; `curl` with no JWT → 401. |
| GCP resources and IAM | `gcloud pubsub subscriptions describe goldman-plaid` shows the DLQ policy; `gcloud run services describe goldman-relay` shows the service account and max instances 2. |
| `goldman items set-webhook`, `fire-webhook` | `CliRunner` tests with the fake gateway; sandbox end-to-end in step 8. |

### Cut line

Must ship: relay with full verification and tests, topics, subscription with DLQ, service accounts, sandbox end-to-end. Can move to Phase 10: `goldman items fire-webhook` (use the Plaid API directly instead). Production redeploy can wait for Phase 10.

### Acceptance criteria

```sh
uv run --directory relay pytest -q                  # N passed
curl -s -o /dev/null -w '%{http_code}\n' -X POST "$RELAY_URL" -d '{}'   # 401
PLAID_ENV=sandbox uv run goldman items set-webhook --all   # Updated webhook for 2 Items
PLAID_ENV=sandbox uv run goldman items fire-webhook <item_id>
gcloud pubsub subscriptions pull goldman-plaid --auto-ack --limit 5
# ... webhook_code=SYNC_UPDATES_AVAILABLE item_id=<item_id> ...
```

### Branch, docs, release

- Branches: `feat/webhook-relay`, then `feat/items-webhook-commands`.
- Docs: developer guide GCP infrastructure and relay; user guide Real-time updates.
- Release: `0.7.1`.

- Handoff: end the final reply with `Start phase 10 as outlined in docs/work/2026-11-21-initial-build/plan.md` and the Phase 10 model from [Session models](#session-models).

### Phase 9 Results

Shipped (2026-11-22) on `feat/webhook-relay` and `feat/items-webhook-commands`: `relay/` (own uv project: `main.py` with `handle_webhook`, `respond`, `Relay`, `verify`, `KeyCache`, `PlaidKeyFetcher`, `PubSubPublisher`, `attributes_of`, `build_relay`; `tests/helpers.py` and `tests/unit/test_main.py`, 59 tests), the CI `relay` job, `PlaidGateway.update_webhook` and `sandbox_fire_webhook` (port, adapter, fake), `app/items_cli.py` (`goldman items set-webhook --all|--item ID...`, `goldman items fire-webhook ITEM_ID [--code]`), and the docs (developer guide Webhook relay and GCP infrastructure, user guide Real-time updates and reference, README). 1090 goldman tests (3 `sandbox`, deselected) plus 59 relay tests. Nothing was cut; `fire-webhook` shipped.

GCP (not secrets): project **`goldman-1npo`** (display name `goldman`, number 532034962511; the ID `goldman` is taken globally and project IDs can't change, so the user chose to keep this one), region **`us-east1`**, relay URL **`https://goldman-relay-532034962511.us-east1.run.app`**, topic `projects/goldman-1npo/topics/goldman-plaid`, subscription `projects/goldman-1npo/subscriptions/goldman-plaid`, DLQ topic and subscription `goldman-plaid-dlq`, service accounts `goldman-relay@goldman-1npo.iam.gserviceaccount.com` and `goldman-home@goldman-1npo.iam.gserviceaccount.com`. The home key is in `pass` at `gcp/home-key.json`. The relay runs with `PLAID_ENV=sandbox` and the sandbox secret; the production redeploy is left for Phase 10.

Acceptance, run for real: `uv run --directory relay pytest` 59 passed; `curl -X POST <relay> -d '{}'` → 401 (GET → 405, a junk JWT → 401, each with its reason in the log). The user's config had no file, so `~/.config/goldman/config.toml` was created with only `plaid.webhook_url`. `goldman items set-webhook --all` updated the one sandbox Item (`nzV9VmlMMEfERonqeKzgSGDNgXvvn7U8ZK6wJ`, First Platypus Bank); `goldman items fire-webhook` fired `SYNC_UPDATES_AVAILABLE`; `gcloud pubsub subscriptions pull goldman-plaid --auto-ack` returned both it and `ITEM/WEBHOOK_UPDATE_ACKNOWLEDGED` with all four attributes, so real Plaid JWTs verify. `subscriptions describe` shows the DLQ policy (5 attempts, 60 s, 7 d); `services describe` shows `goldman-relay` and max scale 2.

Decisions and deviations (later phases rely on these):

- **`pubsub.project` goes away (user's decision on the open "IDs in config" question):** Phase 10 takes the project from the `project_id` in `GCP_HOME_KEY`'s JSON (else from Application Default Credentials) and removes the `pubsub.project` config key. Added to Phase 10 step 1.
- **Relay verification details** beyond the plan: `iat` may be at most 60 s in the future; a key is fetched again after an hour so a newly set `expired_at` is seen; a key with `expired_at` in the past is rejected (Plaid's docs only define the field); a `kid` Plaid answers 4xx for is refused for 5 minutes without asking again (bounded at 1000 entries), so forged `kid`s can't turn the relay into a Plaid request amplifier; the JWK must have the same `kid` and `alg: ES256`. Bodies over 64 KiB → 413, non-POST → 405, a verified non-object body → 400. Pub/Sub attributes are only those of the four fields that are non-empty strings.
- **Key fetch uses stdlib `urllib.request`**, not `requests`/`httpx`: one dependency fewer.
- **Deploy:** `gcloud run deploy --source relay --function handle_webhook --base-image python313 --quiet` worked first try with the project's default build service account. The buildpack installs from `relay/uv.lock` (no `requirements.txt`, which would take precedence). `relay/.gcloudignore` keeps `.venv/` and tests out of the upload. Secrets replicate in `us-east1` only.
- **`fire-webhook`** sends `webhook_type=TRANSACTIONS` and accepts `--code SYNC_UPDATES_AVAILABLE|DEFAULT_UPDATE`. `set-webhook` checks every `--item` exists before calling Plaid, continues past per-Item Plaid failures, and exits 1 if any failed.
- **For Phase 10:** Plaid sends `ITEM/WEBHOOK_UPDATE_ACKNOWLEDGED` after every `set-webhook`; `listen` should log and ack it. Both test messages were acked during the check, so the subscription starts empty. Switching the relay to production is in the developer guide (GCP infrastructure, Day-to-day operations); a production relay rejects sandbox webhooks (401), since one relay serves one environment.

---

## Phase 10: goldman listen

**Goal:** a long-running `goldman listen` service that pulls Plaid webhooks from Pub/Sub, debounces per Item, syncs, classifies, alerts, commits, and only then acks.

### Read first and skills

- [Shared context](#shared-context), especially the concurrency decision, `items` status, and secret resolution.
- `src/goldman/core/sync.py`, `core/alerts.py`, `deploy/systemd/` (Phase 7), Phase 9 Results (subscription path).
- `google-cloud-pubsub` docs for `SubscriberClient.pull`, `acknowledge`, `modify_ack_deadline` (synchronous explicit pull).
- Skills: the shared list, plus `git-release`.

### Steps

1. Check what earlier phases recorded: `git log --oneline -20`, Phase 0–9 Results, moved work. Do moved work first:
   - From Phase 9 (user's decision): remove the `pubsub.project` config key (loader, `render_config`, tests, user guide example and Config keys table). `adapters/pubsub.py` takes the project from `project_id` in the `GCP_HOME_KEY` JSON, else from Application Default Credentials (`google.auth.default()`), and fails with a clear error if neither gives one. The subscription path is `projects/<project>/subscriptions/<pubsub.subscription>`.
2. Branch `feat/listen`.
3. `core/ports.py` `MessageSource` and `tests/fakes/messages.py` `FakeMessageSource` (scripted batches, records acks and deadline extensions).
4. `app/listen.py`, test-first with `FixedClock`, `FakeMessageSource`, `FakePlaidGateway`, in-memory UoW. A single-threaded loop:
   - `pull(max_messages=50, timeout_s=10)`; parse each message (attributes first, body as fallback).
   - `TRANSACTIONS/SYNC_UPDATES_AVAILABLE` (and `DEFAULT_UPDATE`, `INITIAL_UPDATE`, `HISTORICAL_UPDATE` for older Items) → add to `pending[item_id]` (ack ids, first_seen, last_seen).
   - `ITEM/ERROR` with `ITEM_LOGIN_REQUIRED`, `ITEM/PENDING_DISCONNECT`, `ITEM/PENDING_EXPIRATION` → set `items.status`, send a once-per-Item-per-status email ("Run `goldman link` and choose Fix login"), ack. `ITEM/LOGIN_REPAIRED` → status `ok`, ack. `ITEM/WEBHOOK_UPDATE_ACKNOWLEDGED` → log, ack. Unknown → log type and code, ack.
   - Unknown `item_id` (not in `token.json` for this environment) → log and ack.
   - An Item is due when `now - last_seen ≥ debounce_seconds` or `now - first_seen ≥ max_wait_seconds`. For each due Item: `sync_item` → classify → alerts (all through the Phase 5–8 functions), and **after the sync commit**, ack all its held ack ids. On failure: don't ack; the messages redeliver (after 5 attempts they go to the DLQ). `ItemLoginRequiredError` → status update and ack (resyncing won't help).
   - Held messages: extend their ack deadline to 60s whenever they'd expire within 20s.
   - Graceful shutdown on SIGTERM/SIGINT: stop pulling, finish the current sync, don't ack anything uncommitted, exit 0.
   - Tests: burst of 5 messages for one Item → one sync, 5 acks after commit; sync failure → no acks; two Items → independent; deadline extension; shutdown mid-wait leaves messages unacked.
5. `adapters/pubsub.py`: `PubSubMessageSource` wrapping `pubsub_v1.SubscriberClient` (`pull(request={'subscription', 'max_messages'}, timeout=...)`, `acknowledge`, `modify_ack_deadline`). Credentials: if the `gcp-home-key` secret resolves (env `GCP_HOME_KEY`), use `service_account.Credentials.from_service_account_info(json.loads(key.reveal()))`; else Application Default Credentials. Treat `DeadlineExceeded` on pull as an empty batch. A `@pytest.mark.sandbox` test pulls from the real subscription.
6. A safety net in `listen`: if no message arrives for 6 hours, run a full sync anyway (the timer also covers this; this keeps `listen` useful if timers are off).
7. `deploy/systemd/goldman-listen.service`: `Type=simple`, `ExecStart=%h/.local/bin/goldman listen`, `Restart=on-failure`, `RestartSec=30`, the same `Environment=` and `pass` setup as sync, plus `gcp-home-key`, hardening as in Phase 7. It reads `goldman/token.json` on every sync, so new Items from `goldman link` need no restart. While the store is locked each sync fails fast and the messages stay unacked; log one clear line (`pass store locked: run encamp secrets unlock`) rather than one per message.
8. Production cutover, with the user: redeploy the relay with `PLAID_ENV=production`, `goldman items set-webhook --all` in production, start `goldman-listen`, make a small real purchase or wait for the next Plaid update, watch `journalctl --user -u goldman-listen -f`. Record observed latency (webhook received vs transaction date/time) in Results.
9. Docs: user guide Real-time updates (how it works end to end, expected latency, Item status emails, restarting after link), Running on a server (listen unit), Troubleshooting (DLQ inspection with `gcloud pubsub subscriptions pull goldman-plaid-dlq`, permission errors); developer guide listen loop and its ack rules.
10. Lint, test, merge, push, CI green. Release `0.8.0`. Fill in Results.

### Deliverables and checks

| Deliverable | Check |
|---|---|
| Listen loop | Unit tests in step 4. |
| Pub/Sub adapter | Opt-in test against the real subscription. |
| systemd unit | Config-parse test; running on the server. |
| End to end | Sandbox: `fire-webhook` → journal shows sync → acked; production: one real transaction observed. |

### Cut line

Must ship: the loop with debounce and ack-after-commit, Pub/Sub adapter, systemd unit, sandbox end to end. Can move to Phase 12: Item status emails (log only), the 6-hour safety-net sync, production cutover (if the user isn't ready).

### Acceptance criteria

```sh
PLAID_ENV=sandbox uv run goldman listen &
PLAID_ENV=sandbox uv run goldman items fire-webhook <item_id>
# listen log: received SYNC_UPDATES_AVAILABLE item=<id>; synced First Platypus Bank +0 ~0 -0; acked 1
kill %1                                          # exits cleanly
systemctl --user status goldman-listen           # active (running)
gcloud pubsub subscriptions pull goldman-plaid-dlq --limit 5   # Listed 0 items.
```

### Branch, docs, release

- Branch: `feat/listen`.
- Docs: user guide Real-time updates, Running on a server, Troubleshooting; developer guide listen.
- Release: `0.8.0`.

- Handoff: end the final reply with `Start phase 11 as outlined in docs/work/2026-11-21-initial-build/plan.md` and the Phase 11 model from [Session models](#session-models).

### Phase 10 Results

Shipped (2026-11-22) on `feat/listen`: `core/webhooks.py` (`Webhook`, `parse_webhook`, `action_for` → `SyncItem` / `SetItemStatus` / `Ignore`), `MessageSource` and `InboundMessage` in `core/ports.py`, `MessageSourceError` and `InvalidWebhookError`, `app/listen.py` (`Listener`, `ListenHandler`, `SyncAttempt`, `SyncOutcome`), `app/listen_cli.py` (`GoldmanListenHandler`, the `listen` command), `adapters/pubsub.py` (`PubSubMessageSource`, `resolve_credentials`, `build_message_source`), `container.build_message_source`, `email.render_item_status` and `item_status_key`, `sync_cli.classify_synced` and `linked_item` (made reusable), `deploy/systemd/goldman-listen.service`, `tests/fakes/messages.py` (`FakeMessageSource`, `webhook_message`) and `tests/fakes/listen.py` (`FakeListenHandler`), and the docs (user guide Real-time updates, Running on a server, `goldman listen` reference, Troubleshooting; developer guide Listen loop). Moved work done: `pubsub.project` is gone (config, `render_config`, tests, docs); the project comes from `GCP_HOME_KEY`'s `project_id`, else ADC. 1210 tests (4 `sandbox`, deselected); the new `sandbox` test pulled the real subscription and passed. Nothing was cut: Item status emails and the 6-hour idle sync shipped.

Acceptance, run for real. Sandbox: `goldman listen` plus `goldman items fire-webhook` logged `received TRANSACTIONS/SYNC_UPDATES_AVAILABLE`, `synced First Platypus Bank +0 ~0 -0`, `acked 1`; SIGTERM logged `stopping after the current sync`, then `stopped`, exit 0; `gcloud pubsub subscriptions pull goldman-plaid-dlq` → `Listed 0 items.` Production cutover (user approved): the production Plaid secret was added as `goldman-plaid-secret` version 2 (by the user, since the permission classifier blocked Claude's pipe), the relay was switched to `PLAID_ENV=production` (revision `goldman-relay-00002-7kn`), `PLAID_ENV=production goldman items set-webhook --all` updated Ally Bank (`nwqb6qoJA4UqmqmnE3x0sjO0YwbXX6HQ7apja`), `~/.config/goldman/config.toml` got `plaid.environment = "production"`, goldman was installed with `uv tool install`, and `goldman-listen.service` was installed, enabled, and is `active (running)` on diatom under the hardened unit. Plaid's production `ITEM/WEBHOOK_UPDATE_ACKNOWLEDGED` verified at the relay 4 s after `set-webhook` and was received and acked by the service.

Latency observed: sandbox webhook fired → received by `listen` ≈1 s, → synced and acked 16 s later (the 15 s debounce); production webhook relay → `listen` ≈2 s. **Not yet observed:** a real production transaction (no purchase happened during the session); check `journalctl --user -u goldman-listen` after the next `SYNC_UPDATES_AVAILABLE` and compare with the transaction's date. Left for the user: `sudo loginctl enable-linger nick` (Claude's attempt got `Access denied`; without it the service stops at logout and doesn't start at boot), and installing the sync and report timers (Phase 7), which this session didn't do.

Decisions and deviations (later phases rely on these):

- **Failed syncs hold their messages** instead of letting them redeliver. The plan said "don't ack; the messages redeliver (after 5 attempts they go to the DLQ)". With a 60 s ack deadline that dead-letters after about 5 minutes, shorter than a locked store or a Plaid outage usually lasts. Now a failed Item keeps its ack ids (extended before expiry) and retries after 60 s, doubling to 30 min, until a sync works. The DLQ only collects messages from a `listen` that crashed repeatedly. Still never acked before commit.
- **Acks right after the sync commit, before classify and alerts** (`after_sync`, once per step for all Items synced in it). Classification and alert failures are logged and never block acking, as Phase 8 asked; `check_alerts` is called with `quiet=True` and its `FAILED` is non-fatal.
- **Lease before sync:** before each sync, every held message is extended to 300 s, so a slow sync (first download, a lot of Jev work) can't let other Items' messages redeliver.
- **Every `TRANSACTIONS/*` webhook syncs** (including `TRANSACTIONS_REMOVED` and any future code), not just the four the plan named. `ITEM/PENDING_EXPIRATION` maps to `pending_disconnect` (error code `PENDING_EXPIRATION`); other `ITEM` webhooks (other errors, `USER_PERMISSION_REVOKED`, `NEW_ACCOUNTS_AVAILABLE`) log a warning and ack. Webhooks of the other environment are acked and dropped; a webhook without `environment` is used.
- **Unknown Items are found at sync time:** the token store is read when an Item is due (not per message), so a burst costs one `pass` read. A locked store logs `Cannot read the linked Items: …` once, then nothing more until reads work (`… readable again`).
- **Item status emails:** sent before the status is stored, keyed `('item_status', today, None, None, '<item_id>:<status>')`, and only on a change. A failed send leaves the message unacked (retry on redelivery); missing email config logs a warning and stores the status. `ItemLoginRequiredError` from a webhook-triggered sync goes through the same path. The emails reuse `alert.*.j2`.
- **Shutdown releases held messages** with `modify_ack_deadline(0)`, so the next run gets them at once instead of after the deadline.
- **Logging:** `--log-level` now defaults to unset; `listen` logs at INFO unless it is given (`State.log_level_set`, `cli.log_level_is_default`). Other commands still default to WARNING.
- **Unit:** `RestartSteps=5`, `RestartMaxDelaySec=15min` (systemd 257) so a store locked at boot doesn't retry every 30 s all day; `TimeoutStopSec=2min`; `WantedBy=default.target`. Same hardening as sync, which `pass`/gpg works under.
- **For Phase 11:** the TUI must not hold a write transaction while waiting on input: `listen` now writes at any time. `items.status` (`login_required`, `pending_disconnect`) is worth showing. Interactive commands on diatom now default to production (config); use `PLAID_ENV=sandbox` for sandbox work.

---

## Phase 11: TUI

**Goal:** running `goldman` with no subcommand on a terminal opens a Textual app with budgets, transactions (filter and re-categorize), and analytics.

### Read first and skills

- [Shared context](#shared-context).
- `src/goldman/app/cli.py` (the no-subcommand branch), `core/budgets.py`, `core/classification.py` (manual correction → rule), the analytics repository.
- Textual docs: <https://textual.textualize.io/guide/testing/> (`App.run_test()`, `Pilot`), `DataTable`, `TabbedContent`, `ModalScreen`. `pytest-textual-snapshot` for screenshots.
- `~/dev/projects/textual-testing/` if it holds the user's earlier Textual experiments; skim for preferred patterns.
- Skills: the shared list, plus `git-release`.

### Steps

1. Check what earlier phases recorded: `git log --oneline -20`, Phase 0–10 Results, moved work (_none yet_). Do moved work first.
2. Branch `feat/tui`.
3. `uv add textual`, `uv add --dev pytest-textual-snapshot`. `app/tui/app.py`: `GoldmanApp(uow_factory, analytics, clock, classifier_pipeline)`; all DB access through the repositories (short UoWs per action; reads use the analytics repository). The TUI never holds a write transaction open while waiting for input.
4. Screens (tabs):
   - **Budgets:** period selector (month default, `[`/`]` previous/next period), table of category, cap, spent, remaining, % with a bar; `e` edit cap (new version, effective-date prompt), `a` add budget.
   - **Transactions:** `DataTable` (date, account, merchant, amount, category, source, pending), filter bar (`/` text, `c` category, `a` account, `d` date range, `r` review queue only), `Enter` re-categorize in a modal → offers "make this a rule" (same logic as `goldman review`), and triggers alert re-evaluation for the affected categories.
   - **Analytics:** spend by category for the selected period, 12-month trend per category (text bars or a sparkline widget), top merchants.
   - Status bar: environment, last sync time per Item, Items needing attention, review-queue count.
   - `R` refresh data; `q` quit; `?` key help.
5. `goldman` with no subcommand: if stdin and stdout are TTYs, run the TUI; else print help (existing test from Phase 0 stays green). `goldman tui` is an explicit alias.
6. Tests: Pilot tests for navigation, filtering, re-categorize (assert a manual classification and a rule exist in the in-memory UoW), period switching; snapshot tests for each tab at 120×40 with fixed data and `FixedClock`.
7. Docs: user guide "Using the TUI" with a screenshot (`textual run --screenshot` or the snapshot SVG exported to `docs/images/tui.svg`) and a keybinding table; README visual: the TUI screenshot right under the description; developer guide TUI structure and snapshot update command (`uv run pytest --snapshot-update`).
8. Lint, test, merge, push, CI green. Release `0.9.0`. Fill in Results.

### Deliverables and checks

| Deliverable | Check |
|---|---|
| TUI app and screens | Pilot and snapshot tests. |
| Default command behavior | `CliRunner` test (non-TTY prints help); manual check on a terminal opens the TUI. |
| Docs and screenshot | Screenshot matches the current version. |

### Cut line

Must ship: Budgets and Transactions tabs with filter and re-categorize. Can move to Phase 12: Analytics tab trend chart, budget editing from the TUI, status-bar Item health.

### Acceptance criteria

```sh
uv run goldman                  # on a terminal: TUI opens on Budgets; Tab to Transactions; / to filter; Enter re-categorizes
uv run goldman | cat            # not a TTY: prints help
uv run pytest -q tests/integration/tui   # N passed (snapshots match)
```

### Branch, docs, release

- Branch: `feat/tui`.
- Docs: user guide Using the TUI; README visual; developer guide TUI.
- Release: `0.9.0`.

- Handoff: end the final reply with `Start phase 12 as outlined in docs/work/2026-11-21-initial-build/plan.md` and the Phase 12 model from [Session models](#session-models).

### Phase 11 Results

Shipped (2026-11-22) on `feat/tui`: `app/tui/` (`service.py`: `TuiService`, `TransactionQuery`, `TransactionRow`, `AnalyticsView`, `StatusInfo`; `app.py`: `GoldmanApp`; `screens.py`: `PickScreen`, `PromptScreen`, `HelpScreen`; `launch.py`: `build_app`, `launch`), `goldman` on a TTY and `goldman tui` open it, `tests/fakes/tui.py`, 7 service-test classes plus Pilot and snapshot tests (`tests/integration/tui`, 25 tests), and the docs (user guide Using the TUI and `goldman tui` reference, README screenshot, developer guide TUI, `docs/images/tui.svg`). Acceptance: `goldman | cat` prints help; the TUI was driven under `run_test` with seeded data. Not run by hand on a real terminal against the production database in this session.

Decisions and deviations (later phases rely on these):

- **`GoldmanApp(service)`**, not `(uow_factory, analytics, clock, classifier_pipeline)`: `TuiService` takes `Database` and `Clock` and holds the logic, so the widgets stay thin. The Jev classifier isn't used (re-categorizing re-runs the rules only, as `goldman review` does).
- **Alerts:** after a re-categorize the app calls `on_categorized`, which `launch.build_app` binds to `check_alerts` with stdout and stderr captured and failures logged.
- **Cut to Phase 12:** budget editing from the TUI (`e`, `a`), a period-kind selector (month only; `[` and `]` step months), and a rule-editing step (the TUI offers the proposed exact merchant rule only; `goldman rules add` covers the rest). The Analytics tab shows the 12-month trend as a one-line sparkline of total spend, not per category. Status bar and Item health shipped.
- **Dev dependencies:** `pytest-textual-snapshot` and `pytest-asyncio` (`asyncio_mode = "auto"`); `--allow-unix-socket` added to pytest `addopts` because asyncio's event loop needs a socketpair (network sockets stay blocked).
- **Textual gotchas hit:** an app attribute named `query` replaces `DOMNode.query` and hangs the app; focusing a widget inside a `TabActivated` handler loops. Both are in the developer guide.
- Snapshots use a `FixedClock` and seeded data; the README screenshot is exported from the same data.

---

## Phase 12: Polish and stretch goals

**Goal:** pick up everything cut from earlier phases, harden operations, and optionally build stretch features the user chooses.

### Read first and skills

- [Shared context](#shared-context).
- Every earlier phase's Results section: the cut lists are this phase's backlog.
- `docs/user-guide.md` and `docs/developer-guide.md` in full, to find gaps.
- Skills: the shared list, plus `git-release`; `mattpocock-skills:grilling` if the user wants to stress-test the stretch choices.

### Steps

1. Collect the backlog: read every phase's Results and the "moved to Phase 12" items (so far: per-category single-charge limits, from Phase 8; from Phase 11: editing budget caps in the TUI, a period-kind selector in the TUI, per-category single-charge limits in the TUI); `git log --oneline` since `v0.9.0`. List them in this phase's Results and **ask the user** which stretch goals to include and whether this phase should end at `1.0.0`.
2. Moved work first, one `feat/` or `fix/` branch per item, each merged when green.
3. Hardening (always): `goldman doctor` (checks config, secrets present and `0600`, token file readable, DB migrated and in WAL, Items' status, SMTP reachable, Pub/Sub permission), log review for any secret leakage (`journalctl --user -u 'goldman-*' | grep -E 'access-(sandbox|production)'` prints nothing), backup docs (`sqlite3 goldman.db ".backup ..."` on a timer, optional unit `goldman-backup.timer`), a DLQ check in the daily report.
4. Stretch goals, each only if the user picks it:
   - **ntfy or Pebble notifier:** a second `Notifier` implementation; alerts route by config (`alerts.channels = ["email", "ntfy"]`).
   - **Issuer-email fast path:** decide the mailbox first (not the one `jev-gmail-labeler` watches; Gmail allows one `users.watch` per mailbox). Poll it over IMAP (`imapclient`), parse issuer alert emails into **provisional** transactions (new `provisional_transactions` table), alert immediately, then merge when the Plaid transaction arrives (same account mask, amount within $1 or 20% for tips/gas, date within 3 days), carrying the alert lineage so nothing re-alerts.
   - **Postgres backend:** implement the protocols with `psycopg`, its own migrations, run the conformance suite against a throwaway Postgres in CI (service container). Mainly a test of the abstraction.
   - **`/transactions/refresh`:** enable if the user decides the add-on cost is worth it; schedule refresh before the daily report.
   - **Recurring transactions / subscriptions view** using Plaid's `/transactions/recurring/get` (needs `days_requested ≥ 180`, already 730).
5. Docs pass: re-read README, user guide, developer guide top to bottom; verify every command; refresh the screenshot; complete the LLM prompts section; remove anything stale.
6. Release: `1.0.0` (`uvx hatch version major`) if the user agrees, else `0.10.0`. Fill in Results.

### Deliverables and checks

| Deliverable | Check |
|---|---|
| Cut-work backlog | Each item merged with tests; listed as done in Results. |
| `goldman doctor` | Unit tests per check; clean run on the server. |
| Stretch goals | Per goal, its own tests and docs. |
| Docs | Every command in the docs runs as written. |

### Cut line

Hardening and moved work are the core; any stretch goal can be dropped or become its own follow-up plan (`docs/plans/00N-…`).

### Acceptance criteria

```sh
uv run goldman doctor          # every check OK (or a specific, actionable failure)
uv run pytest -q && uv run ruff check . && uv run ruff format --check .
gh run list --branch main --limit 1                  # success
git ls-remote --tags origin v1.0.0                   # (or v0.10.0) present
```

### Branch, docs, release

- Branches: one per item (`feat/doctor`, `feat/ntfy-notifier`, `feat/issuer-email`, …).
- Docs: everything, final pass.
- Release: `1.0.0` or `0.10.0`.

- Handoff: this is the last phase; end with a summary of what shipped and, if any stretch goals were dropped, the suggested follow-up plan and the model for it.

### Phase 12 Results

Shipped (2026-11-22) on five branches merged in order, then `chore/release-0.10.0`. The user chose, at step 1: stretch goals **recurring view** and **`/transactions/refresh`**; **no** Postgres backend; **no** ntfy or issuer-email; end at **0.10.0**, not 1.0.0.

**Backlog (step 1) and what became of each:**

| Item | Outcome |
|---|---|
| Per-category single-charge limits (Phase 8) | Done: `[alerts.category_limits]` (category name → amount, case-insensitive); `limit_for`; charge key unchanged, so a limit change or reclassification never re-alerts. |
| TUI: edit budget caps (Phase 11) | Done: `e` edits, `a` adds a budget, from the start of the shown period. |
| TUI: period-kind selector | Done: `k` cycles week, month, quarter, year. |
| TUI: rule-editing step | Done: after picking a category, a picker offers no rule, exact, contains, or exact name. Regex and spend-range rules stay with `goldman rules add`. |
| TUI: per-category single-charge limits | Dropped: limits live in `config.toml` like all alert settings; the TUI edits only data in the database. |
| TUI: per-category trend chart | Not done (the sparkline of total spend stays). Not worth the screen space. |
| Hardening: `goldman doctor` | Done (checks below). |
| Hardening: log leak check | Done as documentation (the `journalctl … grep access-` command in "Day to day") and ran clean on this machine. |
| Hardening: backups | Done: `goldman db backup [--to] [--keep]` (SQLite online backup, `0600` copies, keeps 14) and `goldman-backup.timer` (03:30). |
| Hardening: DLQ check in the daily report | **Not done.** Reading `goldman-plaid-dlq` needs an IAM grant for `goldman-home` that doesn't exist (it is subscriber on `goldman-plaid` only). Changing GCP IAM needs the user's go-ahead; dead letters remain a manual `gcloud pubsub subscriptions pull` (documented). |
| Stretch: `/transactions/refresh` schedule | Done: `goldman-refresh.timer` (06:45: `sync --refresh`, wait 120 s, `sync`). Not enabled by default; needs `plaid.refresh_enabled`. |
| Stretch: recurring view | Done: `goldman recurring [--inflows] [--all] [--json]`; asks Plaid each run, stores nothing. |
| Stretch: ntfy/Pebble notifier, issuer-email fast path, Postgres | Not chosen; candidates for a follow-up plan. |

**`goldman doctor` checks:** config file, each secret's environment variable (Plaid's required, the rest warn), the token-store entry, the database (exists, newest schema, WAL, opened read-only), Items' status, SMTP (connect, STARTTLS, login; sends nothing), Pub/Sub (`get_subscription` and `test_iam_permissions` for consume; pulls nothing). Exits 1 on any FAIL.

**Decisions and deviations:**

- "Secrets present and `0600`" became "secret environment variables set": secrets live in `pass`, never in files, so there is no file mode to check. Doctor reads the environment, so it must run with the same variables the units fill (the user guide shows the command).
- Recurring streams are not stored: they are cheap to fetch, change under Plaid's control, and a table would need its own sync logic. A later phase can add one if history matters.
- Budget edits from the TUI use `now=True` (effective from the start of the shown period) rather than the CLI's default of the next period, because the user is editing what the screen shows.
- Not verified against the real Plaid API: `goldman recurring` is tested against a fixture shaped like the documented response, not a live sandbox call (no Plaid credentials in this session). Run it once against the sandbox or production Items before relying on it.

1364 tests (4 `sandbox`, deselected); ruff clean.

---

## Risks

| Risk | Impact | Mitigation |
|---|---|---|
| Period and time-zone bugs (week starts, quarters, DST, local vs UTC "today") | Wrong budget status, missed or duplicate reports | Phase 1 builds `periods.py` first with data-driven tests; injected `Clock`; `period_date` rule fixed in Shared context. |
| Leaking an access token or secret (logs, exceptions, page, git) | Account data exposure | `Secret` type, redacting log filter, page-render and log tests, `.gitignore` from day one, tokens only in the `pass` entry `goldman/token.json`, encrypted to the user's key. |
| Losing a token after exchange (write fails) | Item counts against the cap with no token | Persist-first and terminal-only fallback print, as in the Quickstart; tested. |
| OAuth institutions failing in pop-up mode | Can't link some banks | `tailscale serve` HTTPS redirect fallback, built in Phase 2; production OAuth prerequisites (Chase questionnaire etc.) flagged to the user early. |
| Plaid latency (bank polling 1–4×/day) disappoints "real-time" expectations | Alerts arrive hours after the swipe | Documented; `/transactions/refresh` and the issuer-email path are the levers (Phase 12). |
| Relinking the same institution creates new transaction ids | Double-counted history | Page prefers update mode; replacement retires old accounts with a date cut-over (Phase 5). |
| `/transactions/sync` mutation during pagination | Partial or inconsistent data | Restart from the original cursor; cursor committed with the data in one UoW. |
| SQLite contention between `listen`, timers, and the TUI | `database is locked` errors | WAL, `busy_timeout=5000`, `BEGIN IMMEDIATE`, short write transactions, no transactions held across network calls or user input. |
| Store locked after a reboot | Services can't read secrets until the user runs `encamp secrets unlock`; syncs and alerts stop meanwhile | Accepted (user's choice). Units fail fast (`--pinentry-mode=error`); `listen` keeps messages unacked so nothing is lost; the user guide's "Running on a server" says to unlock after each reboot. |
| Relay is unauthenticated on the internet | Forged webhooks, cost | Full JWT verification, 401 on failure, `--max-instances=2`; forged messages at worst trigger a harmless sync. |
| Jev cost or downtime | Classification stalls | Rules first, review queue fallback, rules grow from corrections. |
| Plaid SDK model names change between versions | Adapter breaks on upgrade | SDK confined to `adapters/plaid_gateway.py`; fixtures test conversion; lock file pins the version. |

## Open decisions

Defaults are in force; the user can change any of them, and the affected phase records the change.

| Decision | Default | Revisit when |
|---|---|---|
| Sync vs threads vs `asyncio` | Synchronous; single-threaded `listen` loop | Webhook volume or sync time grows enough that pulling blocks noticeably. |
| CLI library | `typer` | — |
| Link server and `token.json` location | Flask on `127.0.0.1`; the `pass` entry `goldman/token.json` | — |
| Other IDs in config.toml | `email.username`/`from`/`to` are still config keys. `pubsub.project` is removed in Phase 10: the project comes from the `GCP_HOME_KEY` JSON (user's decision, Phase 9). | Ask the user if email addresses should move out of config. |
| OAuth institutions | No `redirect_uri` (desktop pop-up); `tailscale serve` HTTPS fallback | An institution fails in pop-up mode (Phase 2 or later linking). |
| SQLite driver | Stdlib `sqlite3` | A second backend is built. |
| TUI library | `textual` | — |
| Second backend | Not built; Phase 12 stretch | User wants to exercise the abstraction. |
| Relay location and deploy | `relay/` uv project in this repo; `gcloud run deploy --source` | — |
| CI deploys to home server | No; manual | — |
| Issuer-email fast path and mailbox | Not built; Phase 12 stretch via IMAP on a separate mailbox | User picks a mailbox. |
| `/transactions/refresh` | Off (`plaid.refresh_enabled = false`) | User decides the add-on is worth its fee. |
| GitHub repo visibility | Private | Phase 0 asks. |
| 1.0.0 timing | End of Phase 12, if the user agrees | Phase 12 step 1. |
