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
- [Gotchas](#gotchas)
- [LLM prompts](#llm-prompts)

## Overview

goldman is a personal finance tool for a home Linux server. It captures transactions through Plaid, classifies them into budget categories, stores them in SQLite, and emails reports and alerts. The stack is Python 3.13+, `uv`, `typer`, and `pytest`; it targets Linux. The implementation plan is in [docs/plans/001-plan.md](plans/001-plan.md).

## Getting started

Prerequisites: Python 3.13+, [uv](https://docs.astral.sh/uv/), git.

```sh
git clone https://github.com/1npo/goldman.git
cd goldman
uv sync
uv run pytest -q          # N passed
uv run goldman --version  # goldman 0.1.0
```

## Repository layout

```text
src/goldman/
  core/          pure domain code: money, periods, clock, errors, secrets, ports
  adapters/      token_store.py (token.json), plaid_gateway.py (plaid-python)
  app/           entry points and wiring: cli.py, config.py, logging.py, container.py
    link/        goldman link: service.py, server.py (Flask), cli.py, templates/link.html
tests/
  unit/          mirrors src/ (src/goldman/app/cli.py -> tests/unit/goldman/app/test_cli.py)
  integration/   Flask test client, multi-process token store, opt-in Plaid sandbox tests
  fakes/         shared test doubles (clock.py: FixedClock; plaid.py: FakePlaidGateway)
  helpers.py     plain() (strip ANSI) and CLEARED_ENV for CLI tests
  conftest.py    shared fixtures (autouse: restores root logging after each test)
docs/            user guide, developer guide, plans/
_version.py      the single source of the version
.github/workflows/  integration.yaml and release.yaml
```

## Architecture

Planned data flow:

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
| [`core/ports.py`](../src/goldman/core/ports.py) | Protocols for external services and the dataclasses that cross them. So far `PlaidGateway` (Link and Item calls) with `ItemInfo` and `AccountInfo`. |
| [`core/secrets.py`](../src/goldman/core/secrets.py) | `Secret`: `repr`/`str` are `Secret('***')`, `.reveal()` returns the value, equality by value in constant time, unhashable. Every `Secret` registers its value on creation; `redact(text)` replaces registered values (6+ characters) with `***`. |

### `adapters/`

| Module | What it holds |
|---|---|
| [`adapters/token_store.py`](../src/goldman/adapters/token_store.py) | `TokenStore(path, credentials_dir=)` with `load`, `items(environment)`, `get`, `upsert`, `remove`; `TokenEntry` (access token as a `Secret`), `TokenAccount`, `parse_token_file`. Every write takes `fcntl.flock` on `token.json.lock`, re-reads, writes `token.json.tmp` (`0600`, fsync), `os.replace`s, and fsyncs the directory. If `credentials_dir/token.json` exists it is read instead and writes raise `TokenStoreError`. Reads the Quickstart shape (no `version`, no `accounts`) and writes version 1. |
| [`adapters/plaid_gateway.py`](../src/goldman/adapters/plaid_gateway.py) | `PlaidSdkGateway` implements `PlaidGateway` over `plaid-python`; `build_plaid_api(environment, client_id: Secret, secret: Secret)`. Every call goes through `_call`, which maps `ApiException` (by the JSON body's `error_code`/`error_type`) to `PlaidError` or `ItemLoginRequiredError`, marks 429/5xx/`RATE_LIMIT_EXCEEDED`/`API_ERROR`/`INSTITUTION_ERROR` and network errors `transient`, redacts secrets, and raises `from None` so the request (which holds secrets) is not chained. Update-mode link tokens send `access_token` and `update.account_selection_enabled`, never `products` or `transactions`. |

### `app/`

| Module | What it holds |
|---|---|
| [`app/config.py`](../src/goldman/app/config.py) | `load_config(path, environ)` reads TOML into frozen dataclasses (`Config`, `PlaidConfig`, `LinkConfig`, `ClassificationConfig`, `AlertsConfig`, `EmailConfig`, `PubSubConfig`, `SecretCommandsConfig`). `require(config, 'email.host', ...)` raises `ConfigError` for unset keys. Secrets come only from the environment: `locate_secret` says where one would come from without running anything (env var, then `<ENV>_COMMAND`, then `[secrets] <key>_command`); `resolve_secret(name, config, environ, run=)` returns the value, running the command through `run` (default `run_command`: no shell, `shlex.split`, stdin and stderr inherited, 120 s timeout, first line of stdout unless the spec is `multiline`). Removed keys (`secrets_dir`, `plaid.client_id`, `[secrets] *_file`) are errors that say what to use instead (`_Table.removed`). `render_config` produces the TOML for `goldman config show` and never runs commands. | |
| [`app/logging.py`](../src/goldman/app/logging.py) | `configure_logging(level)`: one stderr handler with `RedactingFilter`, which renders each record's message, traceback, and stack and runs them through `redact()`. |
| [`app/cli.py`](../src/goldman/app/cli.py) | The typer app. The root callback takes `--config` and `--log-level`, configures logging, and stores a `State` in `ctx.obj`; commands load config with `load_or_exit(ctx)`, which turns a `GoldmanError` into `error: ...` on stderr and exit 1. |
| [`app/container.py`](../src/goldman/app/container.py) | Builds adapters from `Config`: `build_token_store`, `build_plaid_gateway` (calls `require` and `resolve_secret`; imports the Plaid SDK lazily because it takes about a second), `build_clock`. |
| [`app/link/`](../src/goldman/app/link/) | `goldman link`; see [Link server](#link-server). |

Why secrets register themselves: adapters (for example the token store) build `Secret`s but must not import `app`. Putting the registry in `core/secrets.py` means any `Secret`, created in any layer, is redacted from logs without extra wiring.

Later phases add the SQLite backend, sync, classification, and the rest; see the plan for the design decisions and their reasons.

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

## How to make changes

**Add a config key**

1. Add the field with its default to the right dataclass in `src/goldman/app/config.py`.
2. Read it in `load_config` with `t.get('<key>', <default>, <converter>)`; write a converter next to the others if none fits (raise `_Invalid` with a message that completes "`<key>` ...").
3. Add it to the matching list in `render_config`, so `config show` prints it and the output still loads back.
4. Test in `tests/unit/goldman/app/test_config.py`: the default, a loaded value, and an invalid value (add a row to `test_invalid_value_raises_naming_key_and_file`).
5. Document it in the user guide: the example `config.toml` and the [Config keys](user-guide.md#config-keys) table.

**Add a secret**

1. Add a `SecretSpec(name, env, config_key)` (`config_key` ends in `_command`; pass `multiline=True` if the value spans lines) to `SECRETS` and a matching field to `SecretCommandsConfig` in `src/goldman/app/config.py`.
2. Get the value with `resolve_secret('<name>', config, os.environ)` in `app/container.py`; pass the `Secret` along and call `.reveal()` only at the library call that needs the plain value.
3. Add the row to the user guide's [Secrets](user-guide.md#secrets) table.

**Add a CLI command**

1. Add a function decorated with `@app.command()` (or on a sub-app such as `config_app`) in `src/goldman/app/cli.py`, taking `ctx: typer.Context` and calling `load_or_exit(ctx)` for config. A command group with several subcommands gets its own module (like `app/link/cli.py`) and is registered with `app.add_typer`. Build adapters through `app/container.py`, so tests can swap them with `monkeypatch.setattr(container, 'build_plaid_gateway', ...)`.
2. Use `typing.Annotated[..., typer.Option(...)]` for options (ruff's B008 rejects `typer.Option` as a plain default).
3. Test with `typer.testing.CliRunner` and an `env` dict that points `HOME` at `tmp_path` and sets every name in `tests/helpers.py` `CLEARED_ENV` to `None` (see `tests/unit/goldman/app/test_cli.py`). Strip colour with `plain()` before asserting on help text.
4. Document it under [Reference](user-guide.md#reference) in the user guide.

## Testing

- Run everything: `uv run pytest`.
- Unit tests live in `tests/unit/` and mirror `src/`. Each unit gets a `Test<Unit>` class; methods are named `test_<scenario>_<expected result>`.
- Shared scaffolding (fixtures, fakes) lives at the `tests/` root.
- Unit tests never touch the network: `pytest-socket` enforces this through `--disable-socket`.
- Tests that call Plaid sandbox or GCP carry `@pytest.mark.sandbox` (and `@pytest.mark.enable_socket`) and are skipped by default. Run them with `uv run pytest -m sandbox`. They read credentials like goldman does (`PLAID_CLIENT_ID` and `PLAID_SECRET`, or their `*_COMMAND` variables or `[secrets]` commands) and skip when none are set:

  ```sh
  PLAID_CLIENT_ID=... PLAID_SECRET=... uv run pytest -m sandbox
  ```

- Integration tests (`tests/integration/`) use real files in `tmp_path`, the Flask test client with `FakePlaidGateway`, and `multiprocessing` for token-store locking.
- `FakePlaidGateway` (`tests/fakes/plaid.py`) records every call in `calls` (with `Secret`s revealed, so tests can assert which token was sent), serves Items added with `add_item`, and raises whatever is in `failures[method]`. Fake tokens come from `FAKE_ACCESS_TOKEN` / `fake_access_token(n)`, so `grep -rn "access-" src tests` finds only that constant, the `access-token` config-key test, and `access-` assertions.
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

For development, keep a sandbox config outside the repo (or in an ignored path) and get the Plaid client ID and sandbox secret from `pass` through `PLAID_CLIENT_ID_COMMAND` / `PLAID_SECRET_COMMAND` (or `[secrets]` commands), or export `PLAID_CLIENT_ID` / `PLAID_SECRET`. goldman never reads secrets from files. `.gitignore` already excludes `token.json`, `*.db`, `secrets/`, `.env`, `*.pem`, and `*-key.json`.

## Build, release, and deploy

- The version lives only in `_version.py`. Bump it with `uvx hatch version <major|minor|patch>`, then `uv lock`.
- Work happens on `<type>/<short-kebab-description>` branches, merged to `main` with `git merge --no-ff`. There are no pull requests.
- CI (`.github/workflows/`):
  - `integration.yaml` runs `uv sync --locked`, `ruff check`, `ruff format --check`, and `pytest` on every non-`main` branch and is reusable.
  - `release.yaml` runs on push to `main`: it calls integration, then tags `vX.Y.Z` if that tag does not exist. Publishing is a no-op for now.
- Release: branch `chore/release-X.Y.Z` from `main`, bump, commit `Bump version to X.Y.Z`, merge `--no-ff`, push. Never create tags by hand; CI does.
- Deployment to the home server is manual (`uv tool install`, `systemctl --user`).

## Gotchas

- Typer colours its help output when `GITHUB_ACTIONS` is set, so CLI tests that assert on help text must strip ANSI codes (use `plain()` from `tests/helpers.py`). Reproduce CI locally with `GITHUB_ACTIONS=true uv run pytest`.
- `uv sync` builds the project, so `README.md` and `src/goldman/` must exist.
- Typer help text is Rich markup: square brackets such as `[default: x]` disappear. Use parentheses.
- `configure_logging` writes to whatever `sys.stderr` is at write time, not at setup, because `CliRunner` and pytest swap `sys.stderr`. It only replaces its own handler, so pytest's capture handlers survive.
- `redact()` skips values under 6 characters (`MIN_REDACT_CHARS`), so very short strings in logs are not mangled. Real secrets are much longer.
- Flask's `request.host` includes the port, and the Link page's host check compares it exactly. An SSH tunnel must use the same port on both ends.
- `import plaid` takes about a second. Keep it out of module-level imports on the CLI path (`app/container.py` imports it inside `build_plaid_gateway`), so `goldman --version` stays fast.
- `flock` locks belong to the open file description, so two threads that each open `token.json.lock` exclude each other as well as two processes. The Link server is threaded and relies on this.
- Secret-command tests inject `run=` (see `FakeRunner` in `tests/unit/goldman/app/test_config.py`), so unit tests never start a process. `tests/integration/app/test_secret_commands.py` runs real commands (`printf`, `false`).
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
