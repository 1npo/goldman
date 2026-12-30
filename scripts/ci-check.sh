#!/usr/bin/env bash
# Runs what CI runs (.github/workflows/integration.yaml), in the way CI runs it: a UTC
# clock, the Rust toolchain pinned in rust-toolchain.toml, locked dependencies, and, for
# the relay, the Python pinned in relay/.python-version, in a separate environment. It
# runs the Linux jobs; the Windows Rust job runs only in CI (scripts/windows-check.sh
# comes close). Run it before any push of a version that isn't released.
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

echo "== ci-check: release scripts"
scripts/test-release.sh

echo "== ci-check: the app's JavaScript, node $(node --version)"
node --test crates/goldman/tests/js/*.test.mjs

echo "== ci-check: Rust $(rustc --version)"
cargo fmt --all --check
cargo clippy --all-targets --all-features --locked -- -D warnings
cargo clippy -p goldman --all-targets --no-default-features --locked -- -D warnings
# Unit tests first (no disk, no network), then integration, then the rest.
cargo test --locked --test guard --test unit
cargo test --locked --test integration
# The tests that need gpg and a network interface.
cargo test --locked --test integration -- --ignored
cargo test --locked --test golden --test sandbox --lib --bins
echo "== ci-check: all checks passed"
