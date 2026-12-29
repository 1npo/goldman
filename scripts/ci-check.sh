#!/usr/bin/env bash
# Runs what CI runs (.github/workflows/integration.yaml), in the way CI runs it: a UTC
# clock, the Rust toolchain pinned in rust-toolchain.toml, locked dependencies, and, for
# the relay, the Python pinned in relay/.python-version, in a separate environment. It
# runs the Linux jobs; the Windows Rust job runs only in CI (scripts/windows-check.sh
# comes close). Run it before a push that carries a version bump; the Claude Code hook in
# .claude/settings.json does this for `git push`.
set -euo pipefail
cd "$(dirname "$0")/.."

export TZ=UTC

echo "== ci-check: relay (Python), TZ=$TZ"
# The relay pins its own Python (relay/.python-version).
export UV_PROJECT_ENVIRONMENT="$PWD/.venv-ci-relay"
uv sync --locked --directory relay
uv run --locked --directory relay ruff check .
uv run --locked --directory relay ruff format --check .
uv run --locked --directory relay pytest

echo "== ci-check: Rust $(rustc --version)"
cargo fmt --all --check
cargo clippy --all-targets --all-features --locked -- -D warnings
# Unit tests first (no disk, no network), then integration, then the rest.
cargo test --locked --test guard --test unit
cargo test --locked --test integration
cargo test --locked --test golden --test sandbox --lib --bins
# Record the tree that passed, so the push hook needn't run all of this again. Only a
# clean tree counts: uncommitted changes aren't what gets pushed.
if [ -z "$(git status --porcelain)" ]; then
    git rev-parse 'HEAD^{tree}' >target/ci-check-passed
fi
echo "== ci-check: all checks passed"
