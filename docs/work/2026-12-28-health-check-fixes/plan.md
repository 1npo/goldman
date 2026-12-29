# Health check fixes: plan

Status: Done
Date: 2026-12-28
Design: [design.md](design.md)
Work branch: fix/health-check-h01-h06

## Notes

### Define progress

- Level: Light. Requirements and design approved 2026-12-28; understanding check waived.
- No Plan stage: one build session.
- You asked not to be brought further review questions on the health check: take the recommended
  option, and keep any question you must ask short, with its context.

### Survey (2026-12-28, at b570f9a, on portal)

`C` = `crates/goldman`, `UG`/`DG` = the user and developer guides.

**H-01** `C/src/server/tls.rs:56-91` `load_or_create`

- Only caller: `RunningServer::start` (`server/mod.rs:163`), so `goldman server`; tests call it too.
  `server fingerprint` uses `existing_fingerprint` (reads the cert only, never creates).
- Errors print as `error: <msg>`, exit 1. The systemd unit restarts forever with backoff; the
  message is only in the journal.
- `write_private` (`system/mod.rs:134-148`) is atomic per file, not per pair; key is written first.
- Today: cert path a directory → the good key is overwritten on every start. Corrupt cert or key,
  and a mismatched pair, fail without naming a file.
- Missing needs `symlink_metadata`, not just `NotFound` from a read.
- Uses `std::fs`, not the `Fs` trait, and `tests/guard.rs` bans `std::fs` in unit tests: tests go
  in `C/tests/integration/server.rs` (existing ones about :259-305). Avoid chmod-000 tests (root
  ignores it); use a directory, non-UTF-8 bytes, or a removed file. Symlink tests need `cfg(unix)`.
- Docs: `architecture/modules/server.md:36`, `:199-201` (SERVER-B003); `DG:662`, `:702`;
  `UG:332`, `:1866`, `:2042`, `:2788`, `:2840` (Known issue, remove).

**H-02** `relay/main.py`

- Every key-fetch failure returns 401 today (`:257-263`); 4xx → unknown and cached 5 min
  (`:106-110`, `:146-158`), also on the hourly refetch of a good key.
- Plaid: unknown key = 400 `INVALID_INPUT`/`INVALID_WEBHOOK_VERIFICATION_KEY_ID`; bad credentials
  = 400 `INVALID_API_KEYS`; rate limit = 429, 500 per minute for this endpoint.
  <https://plaid.com/docs/errors/invalid-input/>, <https://plaid.com/docs/errors/rate-limit-exceeded/>
- Plaid retries non-2xx for up to 24 h, but not 4xx other than 408, 425, 429.
  <https://plaid.com/docs/api/webhooks/>
- Fetch (5 s) plus publish (10 s) timeouts can exceed Plaid's 10 s.
- Tests: `relay/tests/unit/test_main.py:187,200,238,306` (pins 4xx → missing),`:404` (pins 401
  on 503); `relay/tests/helpers.py:90`.
- Docs: `architecture/modules/relay.md:26-32` (RELAY-B001/B002), `:39`, `:45`, `:58`;
  `KeyFetchError` docstring (`main.py:60-62`). `UG:1648-1653` stays true.

**H-03** `C/src/server/services.rs:1845-1852`

- Remove the `create_dir_all`; `storage::backup_into` → `backup` creates the folder 0700
  (`storage/mod.rs:85`, `:252-258`). The folder error message changes to "Cannot back up …".
- `db backup` already does this. Data folder is 0700 by default; unit sets no `UMask=`.
- No test covers `SystemBackend::backup_database`; `integration/tokens.rs:436-453` shows how to
  build a `SystemBackend` with `Env::from_pairs`.
- Docs: `architecture/modules/server.md:225` (remove Known gap); add `chmod 700` to the user guide
  (near `UG:1858` or `:2041`).

**H-04** `.github/workflows/release.yaml`

- Decides "new" by tag only (`:25-31`); `git ls-remote` errors count as new. Plain `git tag` fails
  if the tag exists (`:134-139`). No `concurrency:` group.
- Public repo. 27 releases, all published; v0.1.0–v0.20.0 have tags and no release (predate the
  flow), so only the current version may be judged.
- `softprops/action-gh-release@v2` creates a draft, uploads, then publishes; a rerun reuses the
  draft but does not refresh its body (read from source, not tested). Unauthenticated get-by-tag
  returns published releases only.
- `scripts/release-notes.sh:14`: with the version's tag present, `git describe` picks it and the
  notes come out empty; `--exclude "v$version"` fixes it.
- A fix commit after a failed release can't work if the failed run already pushed the tag. An
  option for Design: let publishing the release create the tag.
- Docs: `release.yaml:3-8` comment; `DG:155`, `:503`, `:509`, `:526`; agent rules.
- A `crates.io` publish failure after a published release is retried only by "re-run failed jobs"
  (unchanged; no token is set today).

**H-04, design notes** (source and docs read, nothing run)

- `gh release create` drafts, uploads, publishes and deletes its own draft on failure; it never
  touches an older draft. Use `--verify-tag`, `GH_TOKEN`. The tag stays annotated, pushed first.
- `softprops` with a leftover draft publishes the old draft with its old notes.
- GitHub refuses `GITHUB_TOKEN` for a commit whose workflow files differ from `main`'s once it is
  no longer a head, which only a superseded run can hit; the newer push's run releases instead.
  No hand-over between runs (dropped: nothing needs an old run re-run).
- Job-level `concurrency:` on `release`, `cancel-in-progress: false`; gate `publish` on the
  release script's output.
- Delete a tag only on a definite 404 from get-release-by-tag *and* a 200 for the repository
  itself (a wrong repository or a private one without a token answers 404 for everything).
  Re-check before deleting after a failed `gh release create`: publishing may have succeeded.
- Only a real release can confirm the token rule and tag deletion.

**Design review (step 3.11, 2026-12-28)**, folded into design.md except where noted:

- `relay/main.py` `KeyCache._load`: an unusable key from Plaid (`{"key": {}}`, wrong kid or alg,
  bad JWK) must raise `KeyFetchError`, not `VerificationError`. Catch `http.client.HTTPException`,
  also around reading the error body. Test `{"key": {}}`.
- Release job: `GH_TOKEN` for `gh`; `git tag -f` or delete the local tag first (`fetch-depth: 0`
  brings the old one); cleanup asks again before deleting, and keeps the tag on "can't tell".
- `concurrency: queue: max` (check the docs when building). `cargo publish` must accept an
  already-uploaded version.
- Its findings about the hand-over are moot (removed before the review returned).
- At Build, try to confirm whether Plaid re-signs retries; it doesn't change what is built.

**H-05**

- `cargo clippy -p goldman --all-targets --no-default-features --locked -- -D warnings` passes
  today on Linux and for `x86_64-pc-windows-gnu`. No code changes needed.
- Add to `integration.yaml` (rust job matrix) and `scripts/ci-check.sh`. Docs: `DG:363`, `:504`,
  `:510`; agent rules' list of CI steps.
- `ui` unit tests are gated (`tests/unit/main.rs:25`); a clippy run executes none.

**H-06** (remove the hook)

- Delete `.claude/settings.json` (holds only the hook), `scripts/claude-pre-push.sh`, and
  `scripts/ci-check.sh:28-32` (`target/ci-check-passed`); fix its header (`:5-7`).
- Keep `scripts/version-is-new.sh` (asked for at approval). Only the hook calls it today;
  `release.yaml:26` has its own inline copy. Under FR-005 it holds the new rule and the workflow
  calls it.
- Docs: `CLAUDE.md:23-39`; `DG:116`, `:155-156`, `:494`.
- Until the change is built, the hook is still active.

**H-34**: `AGENTS.md` does not exist yet. Also update whatever names `CLAUDE.md`.

### For Build

- No tests or shellcheck exist for any script. New test targets go into `ci-check.sh` and
  `integration.yaml`.
- `windows-check.sh` looks usable on portal (target, mingw and wine present; not run), though
  H-07 says otherwise. Running it also covers phase 1 of plan 010.
- Set H-01 to H-06 and H-34 in the health check's status column when done.
- A relay change takes effect only after a manual redeploy (`DG`, day-to-day operations).

## Progress

One session, 2026-12-28, on portal.

- [x] H-01, H-03: committed (`5daca06`).
- [x] H-02: committed (`afc6749`).
- [x] H-04, H-05, H-06, H-34: committed (`9e45b95`), docs updated, health check status set.
- [x] `ci-check.sh` and `windows-check.sh clippy`/`test` pass on the finished tree. The Windows tests
  need `WINEPATH=$PWD/target/x86_64-pc-windows-gnu/debug`: the test binaries in `deps/` don't find
  `WebView2Loader.dll` otherwise. The script isn't changed (see H-07).
- [x] Branch pushed; Integration run 52446114797 passed on `9e45b95`.

## Deviations

- `scripts/github-releases.sh` is new: the three release scripts share it. The design names
  only `version-is-new.sh` and `publish-release.sh`.
- `publish-release.sh` also refuses, touching nothing, when GitHub lists the version's Release
  but get-by-tag doesn't return it, and when an asset file is missing.
- `windows-check.sh clippy` lints the headless build too, to stay in step with CI.
- Three existing relay tests expected the old answers (401 for a 503 from Plaid, any 4xx as
  unknown, `VerificationError` for a broken key). They now expect what FR-003 says.

## Review (2026-12-28, on portal)

- Spec, standards, architecture and bug reviews of `b570f9a..05f1152`, then one re-review of the
  fixes. Nothing blocking. Approved fixes committed in `7d44f1f`.
- `ci-check.sh`, `windows-check.sh clippy` and `test` (without `WINEPATH` set by hand) pass. 26
  release script tests; deliberately broken copies of the scripts now fail them.
- Left, as minor: the relay test helper `relay_asking` sits in the unit test folder; small
  duplication in the relay tests and `integration/server.rs`; the release listing has no paging.
- Not fixed, older than this branch: a cached relay key is dropped when its hourly refetch fails.

## Next phase

Release. Read first: design.md, `AGENTS.md`. The branch includes `docs/health-check-2026-12-28`
and local `main`'s unpushed commits (plan 010, phase 1), so a release carries them too.
Open issues: the first real release is the only test of the workflow with GitHub's token; no
signed webhook has been checked through the redeployed relay.

Priming prompt:

Model: Sonnet 5.6, Medium (a routine release; watch the workflow's first run closely).

```text
/sdlc-release fix/health-check-h01-h06
```
