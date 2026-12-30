---
Commit: "583b75a (`main`, 7 commits ahead of `origin`: phase 1 of plan 010, not yet released)"
---

# Health check: 2026-12-28

First health check: every check ran.

## Findings

Decided 2026-12-28: every finding still open takes its suggested fix without further review.
H-01 to H-06 and H-34 are defined in [the plan file](../plans/plan-2026-12-28-health-check-fixes.md)
(H-06 by removing the hook). Where a suggestion left a choice: H-09 mark the tests ignored with a
reason and move the sleep tests; H-25 mark phase 9 dropped and give the relay redeploy steps; H-32
set the identity per commit and rewrite no history; H-33 delete the merged branches with
`git branch -d`.

The documentation was migrated to the standard after this check, so findings and areas name the files as they were at the commit above. Paths are relative to the repository root. `C` is `crates/goldman`, `DG` is `docs/developer-guide.md`, `UG` is `docs/user-guide.md`.

### Bugs and safety

| ID | Check | Finding | Suggested fix | Status |
|---|---|---|---|---|
| H-01 | Code | `C/src/server/tls.rs` (`load_or_create`) makes a new certificate and key whenever either file fails to read, for any reason, and writes over the old ones. Every client's pin then breaks. The module doc and both guides say it is never regenerated. | Generate only when both files are missing; otherwise stop with an error naming the file. Test the unreadable and half-present cases. | Fixed on `fix/health-check-h01-h06` |
| H-02 | Code | `relay/main.py` treats every 4xx from Plaid as "unknown key id", including 429 and 401, and refuses that key for 5 minutes with a misleading log line. The endpoint takes unauthenticated requests, so forged key ids could cause rate limiting that then blocks real webhooks (inferred, not tested). | Treat only Plaid's unknown-key answer that way; test 429 and 401. | Fixed on `fix/health-check-h01-h06`; relay redeployed 2026-12-28 |
| H-03 | Code | The scheduled backup creates `backups/` with default permissions before the code that would create it private (`C/src/server/services.rs`, `backup_database`). The copies themselves are private. | Remove the `create_dir_all`; `storage::backup_into` creates the folder. | Fixed on `fix/health-check-h01-h06` |
| H-04 | CI/CD | `release.yaml` pushes the tag before creating the GitHub Release. If the release step fails, the next run sees the tag and does nothing, and a rerun fails at `git tag`. | Accept an existing tag on the same commit, and decide "new" by the Release, not only the tag. | Fixed on `fix/health-check-h01-h06`; no real release yet |
| H-05 | CI/CD, Tests | `--no-default-features` (headless) is first compiled during the release build. | Add a headless clippy run to `integration.yaml` and `scripts/ci-check.sh`. | Fixed on `fix/health-check-h01-h06` |
| H-06 | Agent instructions | The push hook (`scripts/claude-pre-push.sh`) misses `git -C <dir> push` and `git -c k=v push` (tried against its pattern). | Allow options that take an argument. | Fixed on `fix/health-check-h01-h06`: hook removed |
| H-07 | Records | Plan 010 notes `scripts/windows-check.sh` wasn't run for phase 1, which added a Windows process spawn. portal lacks the toolchain. | Run `scripts/windows-check.sh setup` (needs sudo), then `clippy` and `test`, before the next release push. | Fixed on `fix/health-check-h01-h06`: both pass on portal, and `windows-check.sh` sets `WINEPATH` |

### Tests and design

| ID | Check | Finding | Suggested fix | Status |
|---|---|---|---|---|
| H-08 | Tests | The desktop UI's JavaScript (`C/ui/js`) has no tests, including money sums, date helpers and HTML escaping. The cents helper is written three times. | `node --test` for the pure modules, run by CI and `ci-check.sh`; one cents helper. | Open |
| H-09 | Tests | Some tests depend on the machine: the real-gpg and mDNS tests pass silently without gpg or a network, and two unit tests of `sleep_unless_stopped` use real time (reported by a subagent; only the gpg file header was rechecked). | Mark them ignored with a reason, or fail in CI; move the sleep tests. | Open |
| H-10 | Code | `client` imports constants from `server`, `ui` imports from `cli`, and `logging`, `doctor` and `secrets` import upward from `server` and `services`. | Move shared protocol types and constants down into their own module. | Open |
| H-11 | Code | `server/services.rs` (1,940 lines) and `cli/mod.rs` (1,549) mix many responsibilities behind wide interfaces. | Split by concern, with H-10. | Open |

### README, license and guides

| ID | Check | Finding | Suggested fix | Status |
|---|---|---|---|---|
| H-12 | README | Install commands name `0.22.0` packages, so they fail against the latest release (0.37.7). Older versions also appear in sample output (README, DG, UG). | Use `X.Y.Z`. | Fixed |
| H-13 | README | `cargo install` is said to work "anywhere Rust runs"; Linux needs WebKitGTK and other packages. | State the prerequisites. | Fixed |
| H-14 | README | Long mixed status and description, no screenshot, no link from Usage to Install, no word on Plaid credentials, two developer guide links missing. | Restructure to the standard. | Fixed |
| H-15 | License | `relay/pyproject.toml` has no `license` field. | Add `license = "MIT"`. | Fixed |
| H-16 | Guides | DG states wrong things: Amazon digital orders "not imported" (they are); `unsafe_code` "forbidden" (it is `deny`); `goldman listen` (now `goldman server`); a "sandbox recorder" that doesn't exist; new migrations need a Python dump (dumps stop at v09); the clippy command and CI targets. | Correct each. | Fixed |
| H-17 | Guides | DG omits things: scripts, CLI and domain files in the layout; four API routes; two bridge commands; the custom title bar; the required `ci-check.sh`, `windows-check.sh` and `ci-watch.sh` steps in Release. Some commands and prompts run cargo without `capped.sh`. | Add them. | Fixed |
| H-18 | Guides | DG lacks a Debugging section, a CI/CD table, and the layers, inputs and external-systems parts of Architecture. Few change recipes for UI work or dependencies. | Add them (with H-27). | Fixed |
| H-19 | Guides | UG is wrong about: `db migrate` output (version 2, now 11); the `database` doctor check (no schema or WAL check); Enter in Rules (lists actions, doesn't edit); which banners close; `K` in Budgets (it has none); which commands work unconnected (`ui` and `doctor` behave differently); capitalised category names in sample output. The doctor table is broken by a blank line. About mentions crates.io, where goldman isn't published. | Correct each. | Fixed |
| H-20 | Guides | UG omits the "Checking…" and "Unknown" institution statuses and the `GCLOUD_PROJECT`, `GOOGLE_APPLICATION_CREDENTIALS` and `CLOUDSDK_CONFIG` variables. | Add them. | Fixed |
| H-21 | Guides | UG lacks a Getting started tutorial, a safe-test-run recipe and a Limitations section; Troubleshooting isn't a symptom table and doesn't end with how to get logs; it keeps history about the removed terminal UI. | Add and tidy. | Fixed |
| H-22 | Guides | Both guides are far past the size where the standard splits them (UG about 2,640 lines, DG 910), and are named in lowercase, not `USER_GUIDE.md` and `DEVELOPER_GUIDE.md`. `scripts/release-notes.sh` links the current name. | Your choice: rename and split, or record that the names and single files stay. | Fixed |

### Docs structure, language, architecture, records, instructions

| ID | Check | Finding | Suggested fix | Status |
|---|---|---|---|---|
| H-23 | Docs layout | There was no `docs/README.md`. | Created by this check. | Fixed |
| H-24 | Docs layout, Records | Requests and plans are mixed in `docs/plans/`, with no `design.md` for any effort. | Keep them as history; use `docs/requests/` and `docs/work/` from the next effort. | Fixed |
| H-25 | Records | Plan 003's phase 9 (relay in Rust) has no results and the relay is still Python. It holds a reminder owed to you: how to replace the deployed relay. | Schedule it or mark it dropped. | Open |
| H-26 | Language | No glossary. One name for two things, or several for one: Institution and Item; "link" (account, transaction, refund); budget and transaction category both "category"; cap, budget and allocation; needs review, uncategorized, unclassified; categorize, classify, reclassify. | Write `docs/GLOSSARY.md` with `domain-modeling`. | Fixed |
| H-27 | Architecture | No `docs/architecture/`; the developer guide carries its content. | Add an overview and module docs (domain, storage, server, services, client first), moving text from DG. | Fixed |
| H-28 | Agent instructions | `CLAUDE.md` has no change protocol and no documentation rules. | Add a short section for each. | Fixed |
| H-29 | Agent instructions | `CLAUDE.md` leaves `sandbox`, `--lib` and `--bins` out of the test targets. `ci-check.sh`'s header says "before every push" and "newest Python" (it is bump pushes, and the relay pins 3.13). | Correct them. | Fixed |
| H-34 | Agent instructions | Added after the standard changed on 2026-12-28: agent rules belong in `AGENTS.md`, with a `CLAUDE.md` that contains only `@AGENTS.md`. They are all in `CLAUDE.md`. | Move them to `AGENTS.md`; update the places that name `CLAUDE.md`. | Fixed on `fix/health-check-h01-h06` |

### Metadata and git

| ID | Check | Finding | Suggested fix | Status |
|---|---|---|---|---|
| H-30 | Metadata | `cargo set-version`, which DG says to bump with, isn't installed on portal. | `scripts/capped.sh cargo install cargo-edit --locked` | Open |
| H-31 | Metadata | An empty file `crates/goldman/--output-format=coff` is tracked, apparently a stray compiler output. `release-notes.sh` also lists a `crates/goldman-relay` path that doesn't exist. | Delete the file and the path. | Open |
| H-32 | Git practice | Commits with a Claude trailer were authored under your name, including 19, 8 and 11 on 26, 27 and 28 December. Seven of them are not yet pushed. | Set the identity per commit. Pushed commits stay; re-author the unpushed seven only if you want. | Open |
| H-33 | Git practice | Twelve merged local branches remain. Two older commits went straight to `main` (history, left alone). | `git branch -d` the merged ones (perhaps keep `feat/010-shell` until plan 010 ends). | Open |

## Checks

| Check | Area (paths) | Judged against | Rules fingerprint | Last run (date, commit) | Result |
|---|---|---|---|---|---|
| README and license | `README.md` `LICENSE` `Cargo.toml` `relay/pyproject.toml` | `documentation` | f0d6781dcce2 | 2026-12-28, 583b75a | H-12 to H-15 |
| Guides | `docs/user-guide.md` `docs/developer-guide.md` `crates` `relay` `scripts` `deploy` `.github` | `documentation` | f0d6781dcce2 | 2026-12-28, 583b75a | H-16 to H-22 |
| Docs layout and index | `docs` except `docs/health-checks` | `sdlc` | 54e62ff84aa4 | 2026-12-28, 583b75a | H-23, H-24 |
| Language | `crates` `docs/user-guide.md` `docs/developer-guide.md` | `sdlc` | 54e62ff84aa4 | 2026-12-28, 583b75a | H-26 |
| Architecture | `crates` `relay` `docs/developer-guide.md` | `sdlc` | 54e62ff84aa4 | 2026-12-28, 583b75a | H-27 |
| Records | `docs/plans` | `sdlc`, `sdlc-define`, `sdlc-plan` | 2072a22fbd54 | 2026-12-28, 583b75a | H-07, H-24, H-25 |
| Tests | `crates` `relay` | `sdlc`, `projects-py` | 0e5493d47e2d | 2026-12-28, 583b75a | H-05, H-08, H-09 |
| Code | `crates/goldman/src` `crates/goldman/ui` `relay` | `sdlc`, `projects-py` | 0e5493d47e2d | 2026-12-28, 583b75a | H-01 to H-03, H-10, H-11 |
| Metadata and versions | `Cargo.toml` `Cargo.lock` `crates/goldman` `relay` `rust-toolchain.toml` | `projects-py`, `git-workflow` | 313a4d6742e2 | 2026-12-28, 583b75a | H-30, H-31 |
| CI/CD and release | `.github` `scripts` | `projects-py`, `git-workflow`, `sdlc-release` | 8ea50c7ba4e5 | 2026-12-28, 583b75a | H-04, H-05 |
| Git practice | Branches and commits | `git-workflow` | ed710094e08d | 2026-12-28, 583b75a | H-32, H-33 |
| Agent instructions | `CLAUDE.md` `.claude` | `sdlc` | 54e62ff84aa4 | 2026-12-28, 583b75a | H-06, H-28, H-29 |
| Unattended operation | `crates/goldman/src/server` `relay` `deploy` | `health-check.md` advice | 9e9f0280823f | 2026-12-28, 583b75a | Advice only |

There is no Rust language skill, so Rust code, tests and metadata were judged by the other standards.

Not checked: no Rust build, test or clippy run (the relay's tests passed, 59 of 59). Sample outputs, the desktop app on screen, Windows behaviour, the deployed relay and GCP resources, dependency vulnerabilities, and large parts of `domain/` and `storage/` were not examined.

## Advice

- **Server jobs:** a failed sync, report or backup reaches the log and job history, but no email or client warning was found. Email after a job finally fails.
- **Server down:** the unit restarts on failure, but nothing tells you if it stays down. Use an external heartbeat check.
- **Relay:** no alert is documented. Alert on errors and on a non-empty dead-letter topic.
- **Release pipeline:** set a read-only top-level `permissions:`, and pin third-party actions by commit SHA.
- **crates.io:** publishing is skipped until the `CARGO_REGISTRY_TOKEN` secret is set.
