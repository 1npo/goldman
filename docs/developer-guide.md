# goldman developer guide

## Contents

- [Overview](#overview)
- [Getting started](#getting-started)
- [Repository layout](#repository-layout)
- [Architecture](#architecture)
- [Testing](#testing)
- [Code conventions](#code-conventions)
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
  core/          pure domain code: money, periods, clock, errors
  adapters/      Plaid, SQLite, email, Pub/Sub wrappers (empty so far)
  app/           entry points and wiring; cli.py is the typer app
tests/
  unit/          mirrors src/ (src/goldman/app/cli.py -> tests/unit/goldman/app/test_cli.py)
  fakes/         shared test doubles (clock.py: FixedClock)
  conftest.py    shared fixtures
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
| [`core/errors.py`](../src/goldman/core/errors.py) | `GoldmanError` and its subclasses. `PlaidError` carries `code` and `transient`. |

Only `core/` and `app/cli.py` exist today. Later phases fill in the other layers; see the plan for the design decisions and their reasons.

## Testing

- Run everything: `uv run pytest`.
- Unit tests live in `tests/unit/` and mirror `src/`. Each unit gets a `Test<Unit>` class; methods are named `test_<scenario>_<expected result>`.
- Shared scaffolding (fixtures, fakes) lives at the `tests/` root.
- Unit tests never touch the network: `pytest-socket` enforces this through `--disable-socket`.
- Tests that call Plaid sandbox or GCP carry `@pytest.mark.sandbox` and are skipped by default. Run them with `uv run pytest -m sandbox`.
- Coverage: `uv run coverage run -m pytest && uv run coverage report`.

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
