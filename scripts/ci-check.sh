#!/usr/bin/env bash
# Runs what CI runs (.github/workflows/integration.yaml), in the way CI runs it:
# a UTC clock, the newest Python uv finds (CI has no .python-version, so it gets the
# latest), and the locked dependencies, in a separate environment so .venv is
# untouched. Run it before every push to main; the Claude Code hook in
# .claude/settings.json does this for `git push`.
set -euo pipefail
cd "$(dirname "$0")/.."

export TZ=UTC
export UV_PROJECT_ENVIRONMENT="$PWD/.venv-ci"
python_version="${CI_PYTHON:-3.14}"

echo "== ci-check: Python $python_version, TZ=$TZ"
uv sync --locked --python "$python_version"
uv run --locked --python "$python_version" ruff check .
uv run --locked --python "$python_version" ruff format --check .
uv run --locked --python "$python_version" pytest
# The relay pins its own Python (relay/.python-version), so it gets its own environment.
UV_PROJECT_ENVIRONMENT="$PWD/.venv-ci-relay" uv run --locked --directory relay pytest
echo "== ci-check: all checks passed"
