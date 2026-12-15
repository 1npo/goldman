#!/usr/bin/env bash
# Runs what CI runs (.github/workflows/integration.yaml), in the way CI runs it:
# a UTC clock, the newest Python uv finds (CI has no .python-version, so it gets the
# latest), the Rust toolchain pinned in rust-toolchain.toml, and the locked
# dependencies, in a separate environment so .venv is untouched. It runs the Linux
# jobs; the Windows Rust job runs only in CI. Run it before every push; the Claude
# Code hook in .claude/settings.json does this for `git push`.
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

echo "== ci-check: Rust $(rustc --version)"
cargo fmt --all --check
cargo clippy --all-targets --all-features --locked -- -D warnings
# Unit tests first (no disk, no network), then integration, then the rest. The parity
# target runs the Python CLI from the locked environment above.
cargo test --locked --test guard --test unit
cargo test --locked --test integration
GOLDMAN_DIFF_PY="$UV_PROJECT_ENVIRONMENT/bin/goldman" cargo test --locked --test parity --test sandbox --lib --bins
echo "== ci-check: all checks passed"
