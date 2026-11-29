# goldman: rules for Claude

## Never push to main without a green `scripts/ci-check.sh`

CI has failed repeatedly after pushes that passed local checks, because the local run
did not match CI (a different Python, a non-UTC clock, an unlocked environment).

- Before any `git push`, run `scripts/ci-check.sh`. It runs what `.github/workflows/integration.yaml`
  runs (ruff check, ruff format --check, both pytest suites) on Python 3.14 with `TZ=UTC`
  and locked dependencies. A hook in `.claude/settings.json` blocks `git push` until it passes.
  Don't work around the hook.
- If the repo's CI workflow gains a step (a type checker, for example), add it to
  `scripts/ci-check.sh` in the same change.
- After the push, watch the run: `gh run watch $(gh run list --limit 1 --json databaseId -q '.[0].databaseId') --exit-status`.
  Report the result. Never say "CI should pass" or "CI will tag" without having looked.
- A test that depends on the machine (time zone, locale, terminal size, installed tools,
  file ordering) is a bug in the test. Pin the dependency in the test, as
  `tests/integration/tui/conftest.py` does for the time zone.
- If a test fails only sometimes or only in the full suite, find the cause before pushing.
  Don't regenerate a snapshot to make it pass.
