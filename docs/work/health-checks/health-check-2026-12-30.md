---
Commit: 23e2734 (`main`, same as `origin/main`)
---

# Health check: 2026-12-30

Every check ran: each area or standard had changed since [2026-12-28](health-check-2026-12-28.md).

Paths are relative to the repository root. `C` is `crates/goldman`, `UG` is `docs/USER_GUIDE.md`, `DG` is `docs/DEVELOPER_GUIDE.md`, `A` is `docs/architecture`. Line numbers are at the commit above. Rust findings come from reading the code; none was reproduced.

## Findings

H-36, H-37, H-08 to H-11, H-31, H-50, H-51, and the rest of H-45 and H-48 were fixed on `fix/health-check-findings`. The others were fixed on `docs/health-check-2026-12-30`; line numbers and paths name the files as they were at the commit above. `docs/requests/2026-12-27-animations.md` (H-49) was built in 0.36.0 without a plan file, so none links it.

H-08 to H-33 keep their IDs from the last report; their fixes were decided there on 2026-12-28.

### Bugs and safety

| ID | Check | Finding | Suggested fix | Status |
|---|---|---|---|---|
| H-35 | Guides | DG "Run it against a test server" (DG:85-103) says it doesn't touch your real configuration, but sets no `token_entry` and no `[pubsub] subscription`. The test server reads the real `goldman/token.json` entry and, with Google Cloud credentials, pulls the real subscription; a sandbox server acknowledges, so discards, production webhooks (`C/src/server/listener.rs`). | Set both in the recipe's config, as the UG tutorial does. | Fixed |
| H-36 | Code | If a later migration fails, the earlier ones stay committed (`C/src/storage/mod.rs`, `migrate_after`). The next start copies that half-upgraded database over `backups/pre-vN-*.db`, the only copy of the original (UG "Back up the database" says to restore it). Needs two or more pending migrations. | Never replace a copy taken from an older schema, or roll back every pending migration. Test a failure in the last of two. | Fixed |
| H-37 | Code | Revoking a token doesn't close streams already open with it (`C/src/server/api/events.rs` `stream`, `runtime.rs` `follow_logs`): a revoked device keeps receiving the server log until a restart. UG says a revoked token stops working at once. | Re-check the token on each keep-alive or tick and end the stream. Test it. | Fixed |

### Guides

| ID | Check | Finding | Suggested fix | Status |
|---|---|---|---|---|
| H-38 | Guides | UG:2934 quotes `certificate does not match the pinned fingerprint`, which users never see. | Quote the message in `C/src/client/tls.rs`. | Fixed |
| H-39 | Guides | `rules apply` sends due alerts, but UG's lists of what checks or sends alerts (near lines 630 and 1679) omit it; the line 630 list also omits `txn-category assign`. | Add them. | Fixed |
| H-40 | Guides | UG:2540 says `accounts` leaves out accounts of a replaced Item only; accounts retired by a takeover are left out too. | Say both, with a link. | Fixed |
| H-41 | Guides | DG Release steps omit retaking the screenshots. DG Design decisions says the Python build's commands, output and database are kept. Each guide's contents misses a section. UG has merge leftovers (lines 2119, 2287, 2386, 2652). | Correct each. | Fixed |

### Docs structure, language, architecture, records

| ID | Check | Finding | Suggested fix | Status |
|---|---|---|---|---|
| H-42 | Changelog | There is no `CHANGELOG.md`. | Write it from the releases and history. | Fixed |
| H-43 | Docs layout | Reports are in `docs/health-checks/` and each effort is a folder in `docs/work/`; the standard wants `docs/work/health-checks/` and one `docs/work/plans/plan-<date>-<slug>.md` each. | Migrate. | Fixed |
| H-44 | Docs layout | `docs/README.md` lists images with a placeholder and shorthand names. | One line for `images/`, no file entries. | Fixed |
| H-45 | Language | Words the glossary says to avoid are shown to users: "Uncategorized" (`C/ui/js/views/system.js:336`), "queued for review" (`domain/classify.rs`), "unclassified" (`domain/model.rs`), "Cap" (`cli/read.rs`, `views/categories.js`). The Item definition excludes the Amazon Item, which has no login. | Fix the app's wording and the definition; for CLI output, change it or accept it in the glossary. | Fixed |
| H-46 | Architecture | `A/modules/ui.md:119` describes page transitions that `C/ui/js/transition.js` doesn't do. `A/modules/storage.md:129-131` names `v_transactions` and an old spend rule; analytics reads `v_spend`. | Rewrite both. | Fixed |
| H-47 | Architecture | The overview diagram lacks several dependencies and `mdns` and `doctor`; data ownership omits `backups/` and the app's saved layout. | Add them. | Fixed |
| H-48 | Architecture | Module docs: interface entries mostly aren't headings; `domain.md` copies signatures and fields; `system.md` has no behavior IDs; only 8 of 61 behavior IDs appear in tests. | Restructure to the template; add IDs to the tests. | Fixed |
| H-49 | Records | Released efforts look unfinished: `2026-12-28-changes/plan.md` says Approved, and three "Next phase" sections still await review or release. Eight older plans have no frontmatter. `docs/requests/2026-12-27-animations.md` is linked from no plan. | Set the statuses and frontmatter while migrating. | Fixed |
| H-25 | Records | Plan 003's phase 9 has no results, and the relay redeploy reminder is still owed. | Mark it dropped and give the redeploy steps (decided). | Fixed |

### Code, tests, metadata, CI, git

| ID | Check | Finding | Suggested fix | Status |
|---|---|---|---|---|
| H-08 | Tests | `C/ui/js` (about 14,000 lines) has no tests. The cents helper is written three times; `rule-dialog.js` parses money a second way. | `node --test`, run by CI and `ci-check.sh`; one cents helper. | Fixed |
| H-09 | Tests | The real-gpg and mDNS tests pass without running when gpg or a network is missing; two `sleep_unless_stopped` tests use real time. | Mark ignored with a reason; move the sleep tests. | Fixed |
| H-10 | Code | `client` imports from `server`, `ui` from `cli` (now also `retire`), and `logging`, `doctor` and `secrets` import upward. | Move shared types down. | Fixed |
| H-11 | Code | `server/services.rs` (2,030 lines) and `cli/mod.rs` (1,577) mix many responsibilities. | Split, with H-10. | Fixed |
| H-31 | Metadata | `C/--output-format=coff` is tracked; `scripts/release-notes.sh` lists `crates/goldman-relay`. | Delete both. | Fixed |
| H-50 | CI/CD | `release-notes.sh`'s component paths omit `src/config`, `src/system`, `secrets.rs`, `logging.rs`, `lib.rs`, `error.rs` and `main.rs`, so such a release reports no component changed. | Add them. | Fixed |
| H-51 | CI/CD | GitHub warns that the `@v4` checkout and artifact actions use a deprecated Node runtime. | Move to current majors. | Fixed |
| H-33 | Git practice | Thirteen merged local branches remain. | `git branch -d` them. | Fixed |
| H-30 | Metadata | `cargo set-version` was missing on portal. | | Resolved |
| H-32 | Git practice | Commits under your name with a Claude trailer. Every commit since is authored as Claude; history stays. | | Fixed |

## Checks

| Check | Area (paths) | Judged against | Rules fingerprint | Last run (date, commit) | Result |
|---|---|---|---|---|---|
| README and license | `README.md` `LICENSE` `Cargo.toml` `relay/pyproject.toml` | `documentation` | 77f8e881e8a0 | 2026-12-30, 23e2734 | No findings |
| Changelog | `CHANGELOG.md`, releases and history | `documentation` | 77f8e881e8a0 | 2026-12-30, 23e2734 | H-42 |
| Guides | `docs/USER_GUIDE.md` `docs/DEVELOPER_GUIDE.md` `docs/user-guide` `crates` `relay` `scripts` `deploy` `.github` | `documentation` | 77f8e881e8a0 | 2026-12-30, 23e2734 | H-35, H-38 to H-41 |
| Docs layout and index | `docs` except health check reports | `sdlc` | 2da4ed147844 | 2026-12-30, 23e2734 | H-43, H-44 |
| Language | `docs/GLOSSARY.md` `crates` | `sdlc` | 2da4ed147844 | 2026-12-30, 23e2734 | H-45 |
| Architecture | `docs/architecture` `crates` `relay` | `sdlc` | 2da4ed147844 | 2026-12-30, 23e2734 | H-46 to H-48 |
| Records | `docs/work` except reports, `docs/requests` | `sdlc`, `sdlc-define`, `sdlc-plan` | 7effac962940 | 2026-12-30, 23e2734 | H-25, H-49 |
| Tests | `crates` `relay` | `sdlc`, `projects-py` | a88ca7a2a551 | 2026-12-30, 23e2734 | H-08, H-09 |
| Code | `crates/goldman/src` `crates/goldman/ui` `relay` | `sdlc`, `projects-py` | a88ca7a2a551 | 2026-12-30, 23e2734 | H-10, H-11, H-36, H-37 |
| Metadata and versions | `Cargo.toml` `Cargo.lock` `crates/goldman` `relay` `rust-toolchain.toml` | `projects-py`, `git-workflow` | b35288916e04 | 2026-12-30, 23e2734 | H-31 |
| CI/CD and release | `.github` `scripts` | `projects-py`, `git-workflow`, `sdlc-release` | 055cb2fdfaed | 2026-12-30, 23e2734 | H-31, H-50, H-51 |
| Git practice | Branches and commits | `git-workflow` | a1365d1c83eb | 2026-12-30, 23e2734 | H-33 |
| Agent instructions | `AGENTS.md` `CLAUDE.md` `.claude` | `sdlc` | 2da4ed147844 | 2026-12-30, 23e2734 | No findings |
| Unattended operation | `crates/goldman/src/server` `relay` `deploy` | `health-check.md` advice | 7727ac53387b | 2026-12-30, 23e2734 | Advice only |

There is no Rust language skill. The relay's tests (71) and ruff passed; no Rust build, test or clippy ran. The v0.38.0, v0.39.0 and v0.39.1 release runs succeeded. Not examined: the app on screen, Windows behavior, documented commands and most sample output, the deployed relay and GCP resources, dependency vulnerabilities, and parts of the JavaScript views, the CLI and older guide text.

## Advice

- **Server jobs:** a finally failed sync, report or backup, or a status email dropped after retries, reaches only the log and job history. Email it or warn in the client.
- **Scheduler or webhook thread panic:** the server keeps serving, so nothing restarts it or warns (read from the code, not tested). Exit the process, or include it in the warning.
- **Server down:** use an external heartbeat check.
- **Relay:** alert on errors and on a non-empty dead-letter topic.
- **Release pipeline:** set a read-only top-level `permissions:` and pin actions by commit SHA.
- **crates.io:** publishing is skipped while `CARGO_REGISTRY_TOKEN` is unset.
