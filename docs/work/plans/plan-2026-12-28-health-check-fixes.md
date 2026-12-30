---
Status: Done
Level: Light
Plan: Not needed, one session
Date: 2026-12-28
Work branch: fix/health-check-h01-h06
Request: "Fix findings H-01 to H-06 in the 2026-12-28 health check (../health-checks/health-check-2026-12-28.md), branching from `docs/health-check-2026-12-28`, without merging or pushing to `main` yet."
---

# Health check fixes: H-01 to H-06

## Summary

Six fixes to the server, the relay, the release workflow and the agent rules. The two that matter most can lose things for good: the server can replace its own certificate, which breaks every client, and the relay can turn away webhooks that Plaid then never sends again.

## Outcome

All of FR-001 to FR-009 is built on `fix/health-check-h01-h06`, with docs, and reviewed. `ci-check.sh` and the Windows lint and tests under Wine pass on the reviewed code. [Integration on the pushed branch](https://github.com/1npo/goldman/actions/runs/52446114797) (Linux and Windows) passed before review; the review's fixes aren't pushed. Nothing is merged or released. You redeployed the relay from this branch on 2026-12-28 (revision `goldman-relay-00003-cl7`); it answers an unsigned request with 401, and the review changed no relay code.

- **Not proven until the first real release:** tagging and releasing with the workflow's token, deleting a tag, and the release job's queue. The scripts are tested with stand-ins for GitHub; `release.yaml` itself only runs on `main`.
- **Still unverified:** whether Plaid signs a retried webhook afresh, and a signed webhook through the redeployed relay.
- **Departures from the build:** the release scripts share a new `scripts/github-releases.sh`. `publish-release.sh` also refuses when an asset is missing, or GitHub contradicts itself about a Release. `windows-check.sh` lints the headless build too.
- **Departures from review (approved 2026-12-28):** `ci-check.sh` is required before any push of an unreleased version, not only a version bump (FR-008). The certificate error says neither file was changed, because the server may already have migrated the database. A commit left out of a release gets a workflow warning. `windows-check.sh test` sets `WINEPATH` itself, which settles H-07.
- **Accepted as they are:** if writing the certificate fails on the very first start (a full disk), you delete the key by hand. The test of the backup folder's permissions can't catch the old bug under a umask of 077; it does in CI.

## High-impact changes

### The server never replaces its certificate

Every client pins the certificate, so a new one locks them all out. Before, the server made a new pair whenever it couldn't read either file, and wrote over the old one. Now it makes one only when nothing is at either path. Look at which of the four cases writes:

```rust
        match (
            exists(&cert_path).map_err(unusable)?,
            exists(&key_path).map_err(unusable)?,
        ) {
            (false, false) => Self::create(&cert_path, &key_path),
            (true, true) => Self::load(&cert_path, &key_path).map_err(unusable),
            (false, true) => Err(unusable(format!("{cert} is missing, but {key} exists"))),
            (true, false) => Err(unusable(format!("{key} is missing, but {cert} exists"))),
        }
```

The risk is in deciding that nothing is there. Only "not found" counts, and a symlink is looked at itself, not followed:

```rust
    match std::fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("cannot look at {}: {e}", path.display())),
    }
```

Any other error stops the server. Tests in [`integration/server.rs`](../../../crates/goldman/tests/integration/server.rs) cover a missing, damaged, mismatched, directory and broken-symlink file.

Source: [`tls.rs`](../../../crates/goldman/src/server/tls.rs)

### The release deletes a tag left without a Release

Before, a tag alone meant "released", so a failed release was never retried. Now only a published GitHub Release does, and the job deletes a leftover tag. A mistake here could remove the tag of a real release, or release an old version. Look at how "not published" (`result=1`) is reached:

```bash
        404)
            # A wrong or unreadable repository answers 404 to everything.
            status=$(github_get "" "$body")
            [ "$status" != 200 ] || result=1
            ;;
```

It takes a 404 for the Release and a 200 for the repository. Anything else is "can't tell", which stops the job. Before deleting, two more checks refuse a version that isn't the newest:

```bash
[ "$newest" != "$version" ] ||
    fail "GitHub lists $tag's Release but doesn't return it, so nothing was changed. Check the repository's releases, then re-run this job."
if [ -n "$newest" ] && [ "$(printf '%s\n' "$version" "$newest" | sort -V | head -n1)" = "$version" ]; then
```

Only then is the tag deleted, and only the tag of the version being released. The other deletion follows a failed `gh release create`, after asking GitHub again, because publishing may have succeeded:

```bash
    1)
        delete_tag ||
```

[`test-release.sh`](../../../scripts/test-release.sh) covers these with stand-ins that fail one GitHub call at a time. No test reaches the real GitHub. Release jobs run one at a time, which only GitHub enforces. The listing reads the newest 100 releases.

Source: [`publish-release.sh`](../../../scripts/publish-release.sh), [`github-releases.sh`](../../../scripts/github-releases.sh)

### crates.io gets a version only after its GitHub Release

A crates.io upload can't be taken back. The `publish` job now runs only when the release job says this commit's Release is published:

```yaml
    if: needs.release.outputs.released == 'true'
```

An upload that an earlier attempt finished counts as success, recognized by cargo's message:

```bash
          if ! cargo publish --locked -p goldman 2>&1 | tee "$log"; then
            grep -Eq "goldman@$VERSION already exists on|crate version .$VERSION. is already uploaded" "$log"
```

Neither line is tested, and the job is skipped while no crates.io token is set.

Source: [`release.yaml`](../../../.github/workflows/release.yaml)

### The relay asks Plaid to retry when it can't check a webhook

Before, the relay answered 401 when it couldn't get Plaid's key, and Plaid never sends such a webhook again. Now it answers 503. The risk runs both ways: a lost webhook, or an unverified one accepted. Look at what counts as an unknown key:

```python
            code = _error_code(e)
            raise KeyFetchError(
                f'key fetch failed: HTTP {e.code}' + (f' {code}' if code else ''),
                missing=code == UNKNOWN_KEY_CODE,
            ) from None
```

Only that answer becomes a 401 and is remembered. Everything else is a 503:

```python
        except VerificationError as e:
            log.warning('rejected webhook: %s', e)
            return 401
        except KeyFetchError as e:
            log.error('could not check webhook: %s; Plaid will retry', e)
            return 503
```

Both paths return before anything is published. [`test_main.py`](../../../relay/tests/unit/test_main.py) covers each kind of answer with a fake Plaid. A key fetched over an hour ago is not used when fetching it again fails, as before.

Source: [`main.py`](../../../relay/main.py)

### The GitHub token stays off the command line

The release scripts send the token to `curl` on stdin, because other users of a machine can read a program's arguments:

```bash
    if [ -n "$token" ]; then printf 'Authorization: Bearer %s\n' "$token"; fi |
```

`printf` is built into the shell, so it starts no process that would show the token.

Source: [`github-releases.sh`](../../../scripts/github-releases.sh)

### The scheduled backup creates a private folder

The database copies hold your financial data. The scheduled backup used to create `backups/` itself with default permissions; now only the backup code creates it, with mode 0700 on Unix:

```rust
        create_private_dir(dir).map_err(|e| fail(&e))?;
```

An existing folder keeps its permissions; the user guide says how to tighten it.

Source: [`storage/mod.rs`](../../../crates/goldman/src/storage/mod.rs)

## Scope

H-01 to H-06, plus H-34 (move the agent rules to `AGENTS.md`), since the rules are being rewritten anyway.

## Out of scope

- The other health check findings, and the remaining phases of plan 010.
- Redeploying the relay. You do that by hand.
- Limiting how often forged key ids make the relay call Plaid. You accepted that risk for now.
- Tightening the permissions of backup folders that already exist.
- Merging into or pushing to `main`, and releasing.

## Requirements

| ID | Requirement | Verified by |
|---|---|---|
| FR-001 (H-01) | The server makes a new certificate and key only when nothing exists at either path. A directory or a broken symlink counts as existing. | Integration tests |
| FR-002 (H-01) | In every other state where it can't use the pair (one file missing, unreadable, corrupt, or a mismatch), the server doesn't start and writes nothing. The error names the file or files and says that deleting both makes a new identity, after which every client must reconnect. | Integration tests, one per state |
| FR-003 (H-02) | When the relay can't get a key from Plaid it answers 503, so Plaid retries. Only Plaid's unknown-key-id answer (`INVALID_WEBHOOK_VERIFICATION_KEY_ID`) is remembered as unknown and answered 401. A rejected webhook still gets 401. The log says which happened. | Relay unit tests with a fake Plaid: unknown key, bad credentials, 429, 5xx, timeout, malformed answer |
| FR-004 (H-03) | The scheduled backup creates `backups/` readable by you only (mode 0700 on Unix). Existing folders are left alone, and the user guide says how to tighten one. | Integration test of the scheduled backup; reading the guide |
| FR-005 (H-04) | A version is released only when its GitHub Release is published. The workflow tags, then creates the Release, and deletes the tag if that fails. A tag left with no published Release (a dead runner) is deleted and applied again by the next run or re-run. So a fix push or a re-run releases the version without a bump, with correct notes. A published Release and its tag are never touched. A version older than the newest published Release is refused. | Tests of the release scripts; reading the workflow; the first real release after merge |
| FR-006 (H-04) | If the workflow can't tell whether the version's Release is published, it fails, says what to do and touches nothing. | Tests of the release scripts |
| FR-007 (H-05) | CI (Linux and Windows) and `ci-check.sh` lint the headless build, with warnings as errors. | Running `ci-check.sh`; running Integration on the pushed branch |
| FR-008 (H-06) | There is no push hook. Its script, settings file and passing-tree record are deleted. `scripts/version-is-new.sh` stays, as the one place that decides whether a version is released. The agent rules say to run `ci-check.sh` before pushing a version bump. | Search finds no reference to the hook; reading the rules |
| FR-009 (H-34) | `AGENTS.md` holds the agent rules and `CLAUDE.md` contains only `@AGENTS.md`. | Reading both |

## Constraints

- Nothing may need manual setup in GitHub, and no personal access token is stored.
- Work on `fix/health-check-h01-h06`, branched from `docs/health-check-2026-12-28`. The branch may be pushed to run CI; `main` is not touched.
- Every build and test goes through `scripts/capped.sh`. The certificate and backup changes touch files, so `scripts/windows-check.sh` runs too.

## Quality attribute priorities

1. Never lose the server's identity or data.
2. Failures are visible and can be retried.
3. The smallest change that does both.

## Design

### Modules and interfaces

No module dependency or data ownership changes.

| Where | What changes for a caller |
|---|---|
| `server::Identity::load_or_create` (H-01) | Same signature. It generates only when neither path exists. Otherwise it loads, checks that certificate and key parse and match, and on any failure returns an error naming the files and the way out. It writes nothing in that case. |
| Relay (H-02) | 503 instead of 401 when no usable key could be had, including a malformed or truncated answer from Plaid. It reads Plaid's `error_code` to recognize an unknown key id. |
| Scheduled backup (H-03) | `storage::backup_into` alone creates the folder. |
| `scripts/version-is-new.sh` (H-04) | Asks for a published Release, not a tag, with the workflow's token when there is one. Exit 0: not released. 1: released. 2: can't tell. |
| `scripts/publish-release.sh` (H-04, new) | Everything the release job does after the notes: tag, create the Release with `gh`, clean up. Reports released, which lets crates.io publish, also when this commit's Release is already out. |
| `release.yaml` (H-04) | Uses those two scripts and gives them the token. Release jobs run one at a time, and waiting ones are queued, not cancelled. A crates.io upload that already happened counts as success. |
| `release-notes.sh` (H-04) | Takes the previous version from the newest published Release, not the newest tag. |
| `integration.yaml`, `ci-check.sh` (H-05) | A headless clippy step and a release-script test step. |
| Agent rules (H-06, H-34) | `AGENTS.md` holds them. No push hook; running `ci-check.sh` before a version bump is a rule. |

### Data and state

What a release run does with the version's tag:

| Published Release | Tag | The run |
|---|---|---|
| Yes | any | Does nothing |
| No | none | Tags and releases |
| No | present, version not older than the newest Release | Deletes it, tags and releases |
| No | any, version older than the newest Release | Fails and touches nothing |
| Can't tell | any | Fails and touches nothing |

### Failures and trust

- **Two runs at once** could delete each other's tag, so only one release job runs at a time.
- **Deleting a tag** happens only after GitHub has answered that there's no published Release, asked again after a failed creation, and only for the version being released. A version older than the newest Release is refused, so the old tags without a Release (up to v0.20.0) are safe.
- **Known limit:** if a second version bump that also changes a workflow file is pushed while the first is still building, GitHub refuses the first and its run fails.
- **Unverified:** whether Plaid signs a retried webhook afresh. If not, retries stop helping once the signature is 5 minutes old, and the 4-hourly sync is the backstop.

### Testing

- H-01, H-03: integration tests in the existing server and backup tests.
- H-02: relay unit tests with a fake Plaid.
- H-04: `scripts/test-release.sh`, with a throwaway git remote and stand-ins for `gh` and `curl`, run on Linux by CI and `ci-check.sh`. It covers a published Release after a `gh` error, a re-run after publishing, and a checkout that already has the tag. The logic lives in the scripts so the workflow has little left to check by reading.
- H-05: the new step itself.

## Alternatives considered

- **Let publishing the Release create the tag.** You chose tag first, with cleanup.
- **A temporary branch so an old commit stays releasable.** Rests on a GitHub exemption its current docs don't mention.

## Decisions

- **Create releases with `gh`, not `softprops/action-gh-release` (H-04).** With a draft left by a failed run, the action publishes it with its old notes.
- **Tag first and clean up, rather than keep a failed release's tag (H-04).** A version bump must not be wasted on a failure before publishing.
- **Remove the push hook instead of fixing it (H-06).** You don't think there should be one; an instruction is enough. Nothing will then stop a release push that skipped the checks. CI still tests and builds before releasing.
- **Accept the forged-key-id risk (H-02).** Plaid retries for up to 24 hours and the server syncs every 4 hours.
- **A crash during the first start needs a manual delete (H-01).** Strictness is worth more than self-healing there.

## Approvals

| What | Approved on |
|---|---|
| Scope and requirements | 2026-12-28 (FR-005 and FR-006 revised the same day) |
| Module responsibilities and seams, interfaces, dependencies and data ownership | 2026-12-28 |

The understanding check was waived on 2026-12-28.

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

Released as 0.38.0. No further prompt.
