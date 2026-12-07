# goldman: rules for Claude

## Push with git over the `github-1npo` SSH identity. Never use `gh`.

- `origin` is `git@github-1npo:1npo/goldman.git`. `git push` goes through the `github-1npo`
  host in `~/.ssh/config`, whose key is in the SSH agent. That is how this repository is
  pushed, in every checkout and worktree (`~/goldman`, `~/goldman-rust`).
- Before pushing, check that the key is loaded: `ssh-add -l` lists `github_1npo`. If it
  doesn't, stop and ask the user to load the key into the agent. Don't try another key,
  remote, or URL.
- `gh` is not logged in on this machine and won't be. Don't use it, and don't tell the
  user you can't push or watch CI because of it. Watch CI with `scripts/ci-watch.sh`.

## Never push to main without a green `scripts/ci-check.sh`

CI has failed repeatedly after pushes that passed local checks, because the local run
did not match CI (a different Python, a non-UTC clock, an unlocked environment).

- Before any `git push`, run `scripts/ci-check.sh`. It runs what `.github/workflows/integration.yaml`
  runs (ruff check, ruff format --check, both pytest suites) on Python 3.14 with `TZ=UTC`
  and locked dependencies. A hook in `.claude/settings.json` blocks `git push` until it passes.
  Don't work around the hook.
- If the repo's CI workflow gains a step (a type checker, for example), add it to
  `scripts/ci-check.sh` in the same change.
- After the push, watch the run with `scripts/ci-watch.sh` (run it with the Monitor tool,
  or in the background). It polls GitHub's public API with curl and exits 0 only if the
  run succeeded. Report the result. Never say "CI should pass" or "CI will tag" without
  having looked.
- A test that depends on the machine (time zone, locale, terminal size, installed tools,
  file ordering) is a bug in the test. Pin the dependency in the test, as
  `tests/integration/tui/conftest.py` does for the time zone.
- If a test fails only sometimes or only in the full suite, find the cause before pushing.
  Don't regenerate a snapshot to make it pass.
