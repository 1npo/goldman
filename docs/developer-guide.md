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
  core/          pure domain code: money, periods, clock, errors, secrets
  adapters/      Plaid, SQLite, email, Pub/Sub wrappers (empty so far)
  app/           entry points and wiring: cli.py (typer app), config.py, logging.py
tests/
  unit/          mirrors src/ (src/goldman/app/cli.py -> tests/unit/goldman/app/test_cli.py)
  fakes/         shared test doubles (clock.py: FixedClock)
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
| [`core/secrets.py`](../src/goldman/core/secrets.py) | `Secret`: `repr`/`str` are `Secret('***')`, `.reveal()` returns the value, equality by value in constant time, unhashable. Every `Secret` registers its value on creation; `redact(text)` replaces registered values (6+ characters) with `***`. |

### `app/`

| Module | What it holds |
|---|---|
| [`app/config.py`](../src/goldman/app/config.py) | `load_config(path, environ)` reads TOML into frozen dataclasses (`Config`, `PlaidConfig`, `LinkConfig`, `ClassificationConfig`, `AlertsConfig`, `EmailConfig`, `PubSubConfig`, `SecretFilesConfig`). `require(config, 'plaid.client_id', ...)` raises `ConfigError` for unset keys. `find_secret` / `resolve_secret` implement env, then file, then `$CREDENTIALS_DIRECTORY`. `render_config` produces the TOML for `goldman config show`. |
| [`app/logging.py`](../src/goldman/app/logging.py) | `configure_logging(level)`: one stderr handler with `RedactingFilter`, which renders each record's message, traceback, and stack and runs them through `redact()`. |
| [`app/cli.py`](../src/goldman/app/cli.py) | The typer app. The root callback takes `--config` and `--log-level`, configures logging, and stores a `State` in `ctx.obj`; commands load config with `_load(ctx)`, which turns a `GoldmanError` into `error: ...` on stderr and exit 1. |

Why secrets register themselves: adapters (for example the token store) build `Secret`s but must not import `app`. Putting the registry in `core/secrets.py` means any `Secret`, created in any layer, is redacted from logs without extra wiring.

Only `core/` and `app/` exist today. Later phases fill in the other layers; see the plan for the design decisions and their reasons.

## How to make changes

**Add a config key**

1. Add the field with its default to the right dataclass in `src/goldman/app/config.py`.
2. Read it in `load_config` with `t.get('<key>', <default>, <converter>)`; write a converter next to the others if none fits (raise `_Invalid` with a message that completes "`<key>` ...").
3. Add it to the matching list in `render_config`, so `config show` prints it and the output still loads back.
4. Test in `tests/unit/goldman/app/test_config.py`: the default, a loaded value, and an invalid value (add a row to `test_invalid_value_raises_naming_key_and_file`).
5. Document it in the user guide: the example `config.toml` and the [Config keys](user-guide.md#config-keys) table.

**Add a secret**

1. Add a `SecretSpec(name, env, filename, config_key)` to `SECRETS` and a matching `<name>_file` field to `SecretFilesConfig` in `src/goldman/app/config.py`.
2. Get the value with `resolve_secret('<name>', config, os.environ)`; pass the `Secret` along and call `.reveal()` only at the library call that needs the plain value.
3. Add the row to the user guide's [Secrets](user-guide.md#secrets) table.

**Add a CLI command**

1. Add a function decorated with `@app.command()` (or on a sub-app such as `config_app`) in `src/goldman/app/cli.py`, taking `ctx: typer.Context` and calling `_load(ctx)` for config.
2. Use `typing.Annotated[..., typer.Option(...)]` for options (ruff's B008 rejects `typer.Option` as a plain default).
3. Test with `typer.testing.CliRunner` and the `env` fixture in `tests/unit/goldman/app/test_cli.py`, which points `HOME` at `tmp_path` and clears goldman's environment variables.
4. Document it under [Reference](user-guide.md#reference) in the user guide.

## Testing

- Run everything: `uv run pytest`.
- Unit tests live in `tests/unit/` and mirror `src/`. Each unit gets a `Test<Unit>` class; methods are named `test_<scenario>_<expected result>`.
- Shared scaffolding (fixtures, fakes) lives at the `tests/` root.
- Unit tests never touch the network: `pytest-socket` enforces this through `--disable-socket`.
- Tests that call Plaid sandbox or GCP carry `@pytest.mark.sandbox` and are skipped by default. Run them with `uv run pytest -m sandbox`.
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

For development, keep a sandbox config outside the repo (or in an ignored path) and put the Plaid sandbox secret in `~/.config/goldman/secrets/plaid-secret` (mode `0600`) or `PLAID_SECRET`. `.gitignore` already excludes `token.json`, `*.db`, `secrets/`, `.env`, `*.pem`, and `*-key.json`.

## Build, release, and deploy

- The version lives only in `_version.py`. Bump it with `uvx hatch version <major|minor|patch>`, then `uv lock`.
- Work happens on `<type>/<short-kebab-description>` branches, merged to `main` with `git merge --no-ff`. There are no pull requests.
- CI (`.github/workflows/`):
  - `integration.yaml` runs `uv sync --locked`, `ruff check`, `ruff format --check`, and `pytest` on every non-`main` branch and is reusable.
  - `release.yaml` runs on push to `main`: it calls integration, then tags `vX.Y.Z` if that tag does not exist. Publishing is a no-op for now.
- Release: branch `chore/release-X.Y.Z` from `main`, bump, commit `Bump version to X.Y.Z`, merge `--no-ff`, push. Never create tags by hand; CI does.
- Deployment to the home server is manual (`uv tool install`, `systemctl --user`).

## Gotchas

- Typer colours its help output when `GITHUB_ACTIONS` is set, so CLI tests that assert on help text must strip ANSI codes (see `plain()` in `tests/unit/goldman/app/test_cli.py`). Reproduce CI locally with `GITHUB_ACTIONS=true uv run pytest`.
- `uv sync` builds the project, so `README.md` and `src/goldman/` must exist.
- Typer help text is Rich markup: square brackets such as `[default: x]` disappear. Use parentheses.
- `configure_logging` writes to whatever `sys.stderr` is at write time, not at setup, because `CliRunner` and pytest swap `sys.stderr`. It only replaces its own handler, so pytest's capture handlers survive.
- `redact()` skips values under 6 characters (`MIN_REDACT_CHARS`), so very short strings in logs are not mangled. Real secrets are much longer.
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
