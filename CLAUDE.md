# goldman: rules for Claude

## Push with git over the `github-1npo` SSH identity. Never use `gh`.

- `origin` is `git@github-1npo:1npo/goldman.git`. `git push` goes through the `github-1npo`
  host in `~/.ssh/config`, whose key is in the SSH agent. That is how this repository is
  pushed, in every checkout and worktree.
- Before pushing, check that the key is loaded: `ssh-add -l` lists `github_1npo`. If it
  doesn't, stop and ask the user to load the key into the agent. Don't try another key,
  remote, or URL.
- `gh` is not logged in on this machine and won't be. Don't use it, and don't tell the
  user you can't push or watch CI because of it. Watch CI with `scripts/ci-watch.sh`.

## Never push to main without a green `scripts/ci-check.sh`

CI has failed repeatedly after pushes that passed local checks, because the local run
did not match CI (a different toolchain, a non-UTC clock, unlocked dependencies, another OS).

- Before any `git push`, run `scripts/ci-check.sh`. It runs what `.github/workflows/integration.yaml`
  runs on Linux: `cargo fmt --check`, `cargo clippy --all-targets --all-features -- -D warnings`,
  and the `guard`, `unit`, `integration`, and `golden` test targets, on the toolchain pinned in
  `rust-toolchain.toml` with `--locked` and `TZ=UTC`; then the relay's ruff and pytest.
  A hook in `.claude/settings.json` blocks `git push` until it passes. Don't work around the hook.
  A passing run on a clean tree records that tree in `target/ci-check-passed`, and the hook
  accepts it; otherwise the hook runs the checks itself under the machine's build cap
  (`scripts/capped.sh`). Run it by hand the same way before pushing (a fresh build outlasts
  the hook's 15 minutes): `scripts/capped.sh scripts/ci-check.sh`.
- CI also runs the Rust job on Windows. When a change touches paths, files, locks, processes,
  or `cfg(unix)`/`cfg(windows)` code, run `scripts/windows-check.sh clippy` (and `test`) first.
- If the repo's CI workflow gains a step (a new test target, for example), add it to
  `scripts/ci-check.sh` in the same change.
- After the push, watch the run with `scripts/ci-watch.sh` (run it with the Monitor tool,
  or in the background). It polls GitHub's public API with curl and exits 0 only if the
  run succeeded. Report the result. Never say "CI should pass" or "CI will tag" without
  having looked.
- A test that depends on the machine (time zone, locale, terminal size, installed tools,
  file ordering) is a bug in the test. Pin the dependency in the test: build an `Env` by
  hand and use `FixedClock`, as the unit tests do, rather than reading the process.
- If a test fails only sometimes or only in the full suite, find the cause before pushing.
  Don't edit a golden `expected.json` (or any fixture) to make it pass.

## Size build limits to the machine

Every build and test run goes through `scripts/capped.sh`, which runs it in a systemd user
scope with `MemoryMax=<cap>`, `MemorySwapMax=0`, and `nice -n 19`. The cap is
`GOLDMAN_BUILD_MEM_MAX`, else the first line of `.build-mem-max` at the repository root
(gitignored: one per machine), else 2000M.

| Machine | Hardware | Cap | Also |
|---|---|---|---|
| globule (the server; first dev machine) | Celeron J3455, 4 cores, 3.7 GiB RAM, `/tmp` on tmpfs | 2000M (the default; no `.build-mem-max`) | `jobs = 1` and `RUST_TEST_THREADS = "1"` in its `~/.cargo/config.toml` |
| stargate | 16 cores, 61 GiB RAM | 16000M in `.build-mem-max` (agreed 2026-12-16) | no `~/.cargo/config.toml` |

globule's desktop uses about 1.6 GiB, and uncapped `cargo test` runs froze it, once for an
hour; that is why the default is low. On a machine not in the table, check `hostname`,
`free -h`, `nproc`, and `~/.cargo/config.toml`, size the cap from what is free (leave the
machine room for its own work; keep `MemorySwapMax=0`), agree it with the user, write it to
`.build-mem-max`, and add a row here.
