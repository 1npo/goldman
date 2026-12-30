---
Status: Done
Level: Light
Plan: Not needed, one session
Date: 2026-12-30
Work branch: feat/about-dialog
Request: "Enhance the About dialog: a table of app version, API version, build, web engine, platform and locale; the changelog linked; license and changelog text shown in the dialog when clicked."
---

# About dialog redesign

## Summary

The About dialog shows more about the build and can show the license and the changelog. The user
picked the design from HTML prototypes (sdlc-explore): "Timeline 2" at
`~/dev/projects/goldman-prototypes/about-dialog/6-timeline-2.html` (throwaway, outside the repo).

## Outcome

Built as designed, with one addition: windows 40rem tall or shorter get tighter spacing, so the
panel has room at 880x560. Verified: `scripts/ci-check.sh`; `scripts/windows-check.sh clippy`
and `test`; the unit test in a checkout with `core.symlinks=false`; the UI harness (panels,
second press, Esc, version list by mouse and Down, day and night, 880x560). `cargo package`
builds the packaged crate with both files, then fails its last check because Tauri's build step
writes `gen/` into the source folder; `main` fails the same way. Reviewed; see Review.

## Scope

The desktop app's About dialog, one new webview command, and the two files in the crate package.

## Out of scope

The HTTP API, CLI, config, database, dependencies, the System page (its web engine row stays a
bare number), the server's version, a link to the changelog on GitHub, a version bump, a push.

## Requirements

| ID | Requirement | Verification |
|---|---|---|
| FR-001 | A left panel shows the logo, "goldman", the author, and a link that opens the repository | Screenshot from the UI harness |
| FR-002 | A table with one row each: App version, API version, Build, Web engine (engine name and version: WebKitGTK, WebView2, WKWebView), Platform ("linux x86_64"), Locale | JS test of the engine name; screenshot |
| FR-003 | **Changelog** and **MIT License** buttons open a panel below, and close it on a second press; it starts closed each time | Harness |
| FR-004 | The changelog panel lists releases stacked on the left and shows the selected one's notes on the right; Unreleased is left out | JS test of the parsing; harness |
| FR-005 | The license panel shows the text of `LICENSE` as written, email included | Harness |
| FR-006 | The text is the root `LICENSE` and `CHANGELOG.md`, built into the program, also from the published crate | Rust unit test; `cargo package` |
| FR-007 | Esc or a click outside closes the dialog; it fits the smallest window (880x560) | Harness |

## Constraints

- One copy of `LICENSE` and `CHANGELOG.md` to edit.
- Windows checkouts may hold a symbolic link as a text file naming its target.

## Design

### Modules and interfaces

- `ui` gains the command `documents`: no arguments, answers `{license, changelog}` (both the
  files' text). Caller: `js/about.js` only. Allowed to the main window only.
- `build.rs` copies the crate's `LICENSE` and `CHANGELOG.md` into `OUT_DIR`. In the repository
  those are symbolic links to the root files; `cargo package` stores their contents.
- `js/about.js` parses the changelog (Keep a Changelog headings and bullets) and the inline
  Markdown it uses. It reads `details` for the web engine, OS and architecture, and `Intl` for
  the locale.

### Failures and trust

Both texts are the project's own, built in; they are still escaped before rendering. If
`details` or `documents` fails, the dialog opens with what it has and says so in a toast.

## Decisions

- Splitting releases happens in the page, where it is rendered and `node --test` covers it.
- The version list is a vertical tab list (Up, Down, Home, End).

## Approvals

| What | Approved on |
|---|---|
| Scope and requirements | 2026-12-30 |
| Module responsibilities and seams, interfaces, dependencies and data ownership | 2026-12-30 |

The user approved building in the Define session and waived the understanding check. They asked
for a merge to local `main` without a push; no review was run.

## Progress

- 2026-12-30: built, documented and committed on the branch. Waiting on the user before the merge: no review was run.
- 2026-12-30: reviewed (spec, standards, architecture, bugs) and fixed. Accepted by the user on 2026-12-30; merged to local `main`, not pushed.

## Review

Fixed: a text-selection drag ending outside the dialog closed it; About could open over another
dialog; hover replaced the selected release's highlight; the card's bottom margin differed from
the prototype; the two panel buttons stayed enabled when the texts failed to load; stale docs.
Added JS tests that read the real `CHANGELOG.md` for forms About cannot show.

Verified after the fixes: `scripts/ci-check.sh`; `scripts/windows-check.sh clippy` and `test`;
the UI harness (night and day, both panels, second press, Down, Esc, outside click, a drag out
of the card, 880x560). Screenshots:
`~/dev/projects/goldman-prototypes/about-dialog/built/`.

Left unfixed:
- A failure toast is behind the dialog's backdrop, as for the app's other dialog toasts.
- The license is shown without its title line and with its hard wraps joined, as in the
  approved prototype (FR-005 says "as written").
- `.about-*` class names are shared with the System page's older styles; none collides.
- `cargo publish` verification fails (Tauri writes `gen/` into the source folder), before this
  branch too. CI skips publishing while `CARGO_REGISTRY_TOKEN` is unset.
