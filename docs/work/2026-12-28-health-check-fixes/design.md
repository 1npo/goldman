---
Status: Done
Level: Light
Date: 2026-12-28
Plan: Not needed, one session
Request: "Fix findings H-01 to H-06 in the 2026-12-28 health check (../../health-checks/2026-12-28.md), branching from `docs/health-check-2026-12-28`, without merging or pushing to `main` yet."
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
