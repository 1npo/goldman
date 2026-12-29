# 004: Fixes from the user's QA of goldman 0.22.0

The user reviewed the desktop app (0.22.0) on 2026-12-19 and listed 40-odd changes, in no particular order. This plan groups them into five sessions and ends with release 0.23.0. A session told "Start phase N as outlined in docs/work/2026-12-19-qa-0-22/plan.md" reads [Shared context](#shared-context) and then its own phase.

## Contents

- [Shared context](#shared-context)
- [Models by phase](#models-by-phase)
- [Request-to-phase map](#request-to-phase-map)
- [Phase 1: Shell, dialogs, Connect card, and `server fingerprint`](#phase-1-shell-dialogs-connect-card-and-server-fingerprint)
- [Phase 2: Tables for results, and the Banks page](#phase-2-tables-for-results-and-the-banks-page)
- [Phase 3: The Transactions page](#phase-3-the-transactions-page)
- [Phase 4: Categories view and net worth zoom](#phase-4-categories-view-and-net-worth-zoom)
- [Phase 5: Docs, full QA pass, and release 0.23.0](#phase-5-docs-full-qa-pass-and-release-0230)
- [Risks and open questions](#risks-and-open-questions)

---

## Shared context

Every phase reads this section first.

### Where things are

- Frontend (plain ES modules, Basecoat CSS, no build step): `crates/goldman/ui/` (`index.html`, `app.css`, `js/main.js` the shell, `js/table.js`, `js/period.js`, `js/palette.js`, `js/picker.js`, `js/form.js`, `js/dom.js` with `toast`, `js/format.js`, `js/chart.js`, `js/views/*.js`).
- Rust side of the app: `src/ui/bridge.rs` (the `ALLOWED` list of API calls the page may make; anything new the page calls must be added and tested there), `src/ui/keys.rs` (commands and default keys; new commands need entries and conflict tests), `src/ui/app.rs` (Tauri commands such as `state`).
- Server API: `src/server/api/` (`transactions.rs`, `reference.rs`, `manage.rs`, `operations.rs`, `links.rs`), `src/server/services.rs` (`SyncReport`), `src/sync.rs` (`ItemOutcome::summary`).
- CLI: `src/cli/mod.rs` (`ServerCommand`, `token_command`), `src/server/tls.rs` (`Identity`, `fingerprint_of_pem`).

### Skills every phase loads

`git-workflow` and `git-commit` before any branch or commit; `docs-project` (plus `docs-user-guide` and `docs-dev-guide` when behaviour, commands, or setup change); `mattpocock-skills:tdd` for server and Rust changes (write the failing test first); `run` (or the headless-UI memory) to look at the result; `git-release` in phase 5.

### Working rules

- Follow `CLAUDE.md` exactly: every build and test goes through `scripts/capped.sh` (stargate's cap is in `.build-mem-max`); run `scripts/capped.sh scripts/ci-check.sh` before every push; push with `git push` over the `github-1npo` identity after `ssh-add -l` shows the key; watch CI with `scripts/ci-watch.sh` and report the result. Run `scripts/windows-check.sh clippy` (and `test`) when a change touches paths, files, or `cfg` code (phase 1's `server fingerprint` does).
- One feature branch per phase off `main` (`feat/qa-0-22-<n>-<name>`), merged with a merge commit as in the log (`Merge feat/...`). Don't edit golden fixtures to make a test pass.
- API changes are additive (the API stays v1): add fields, never rename or remove, so an older app still works with a newer server and the CLI keeps its output. The page never redoes money arithmetic beyond adding cents (see the plan 003 results for phase 7).
- Anything new the page reads or writes goes through `ALLOWED` with a test; new commands get keys with a conflict test.
- **Check your own work by looking at it (required, every phase).** The user wants the UI validated visually before it is called done. After each change that has a visible effect, build and run the real app and look at it: take screenshots and open them with the Read tool (it shows images), compare against what the user asked, and fix what looks wrong (spacing, alignment, overflow, contrast, clipped text, a stuck state) before moving on. Do this in light and dark and at two window widths (for example 1000 and 1600 px), for every view and dialog a phase touches, including empty, loading, error, and long-content states (a long bank name, 500 rows, a failed sync). Keep the screenshots in the scratchpad directory and list the ones that mattered in Results. Never report a visual item done on the strength of the code alone.
- **The harness** (built in phase 1, step 1, then used by every phase): a script `scripts/ui-harness.sh` (committed; documented in the developer guide) that starts the headless sway, a throwaway `goldman server` over a copy of the fixture database with its own XDG dirs, a throwaway client config, and the app, and offers `shot <name>`, `keys <wtype args>`, `resize <w> <h>`, `theme <light|dark>`, and `stop` (kill by PID, never `pkill -f`). Every command targets the headless sway's socket and Wayland display explicitly, never the user's session; the `headless-ui-testing` memory lists the traps.
- **Pointer input** (hover, click, drag, wheel). The earlier note said pointer events don't reach the app on headless sway because it has no pointer device. Fix that in phase 1 rather than skipping the checks: in the harness, create a virtual pointer through the `zwlr_virtual_pointer_v1` protocol (try `wlrctl` if it is installed or installable, else a small Python or Rust client in `scripts/`; `ydotool` needs uinput, which is not wanted), so the harness can `move <x> <y>`, `click`, `drag <x1> <y1> <x2> <y2>`, and `scroll <n>`. Verify it with a click on a sidebar link and a hover on a button's tooltip. If after a time-boxed attempt (one hour) it still can't work, fall back to a debug-only hook: an env-gated (`GOLDMAN_UI_TEST=1`) script the page loads that dispatches synthetic pointer events (`pointerenter`, `mousedown`/`mousemove`/`mouseup`, `wheel`) on elements named by selector, driven by a file the harness writes; record the fallback in Results. Update the `headless-ui-testing` memory with what worked.
- **Handing off to the next phase.** The user asked for this explicitly: the last thing a session says, after the Results are written and committed, is the model for the next phase and the one line to start it, so they can copy it. Use the [models table](#models-by-phase) and this form, with the next phase's number filled in and nothing else:

  > Next: use **<model>**, then type: `Start phase <n> as outlined in docs/work/2026-12-19-qa-0-22/plan.md`

  If the session cut or moved work, say in one line before it which phase picks it up. After phase 5 there is no next line; say the release is done and what is left for the user.
- At the end of a phase, write what was done, cut, and decided under its **Results** heading and commit the plan with the work. Each phase starts by reading earlier phases' Results and `git log` for work moved to it.

### Shared pieces built once

- **`resultTable`** (phase 2, `js/results.js`): a small helper that renders rows as a compact Basecoat table, used by the Sync toast, About's Latest jobs and Last sync, and the Banks account details. Phases 1 and 3 must not invent their own.
- **Persistent UI preferences** (phase 1, `js/prefs.js`): a thin wrapper over `localStorage` (the webview keeps it per app) for the sidebar state (phase 1) and column order and widths (phase 3). Keys are namespaced `goldman.ui.*`. Nothing here needs the Rust side.

---

## Models by phase

| Phase | Model | Why |
|---|---|---|
| 1: Shell, dialogs, Connect card, `server fingerprint` | Opus 5.5 | The harness (virtual pointer on headless sway, with a fallback) and the sidebar root cause are the hard parts. |
| 2: Tables for results, and the Banks page | Sonnet 5.5 | Well specified: a structured sync field, one migration, a shared table helper, layout fixes. Use Opus if the toast needs its own component. |
| 3: The Transactions page | Opus 5.5 | The largest phase: server rows, sticky layout, filter panel, tooltip component, column drag and keyboard moves. |
| 4: Categories view and net worth zoom | Opus 5.5 | Custom two-axis zoom with many edge cases, plus a new view. |
| 5: Docs, full QA pass, and release 0.23.0 | Sonnet 5.5 | Documentation, a checklist walk-through, and the release steps. |

Fable 5.2 is the fallback for phase 3 or 4 if Opus struggles.

---

## Request-to-phase map

| Request | Phase |
|---|---|
| Connect card: subtitle, step 1 hint, step 2 wording/hint/button, step 3 field width and instructions | 1 |
| Sidebar pinned open by default; toggle moved into the sidebar | 1 |
| Sync button to the bottom of the sidebar; "production" pill to the bottom of the sidebar | 1 |
| Remove Refresh button | 1 |
| Heading: no rule, larger page title | 1 |
| Command palette and other popups: spacing | 1 |
| "This {period}" looks like a button | 1 |
| `goldman server fingerprint` | 1 |
| Sync toast as a table | 2 |
| About: Latest jobs, Last sync as tables; "This app" becomes "Client" | 2 |
| Banks: account details as a table; whitespace gap; remove the production pill from the page | 2 |
| Transactions: sticky toolbar; one search + one filter button; search covers merchant, description, category; link column; coloured link pills with immediate tooltips; sortable and reorderable columns; split categories stacked; year visible; transaction and budget categories as separate columns | 3 |
| Balances: net worth chart zoomable in time and in dollars | 4 |
| View and manage transaction and budget categories | 4 |

---

## Phase 1: Shell, dialogs, Connect card, and `server fingerprint`

**Read first**: [Shared context](#shared-context); `ui/index.html`, `ui/js/main.js` (`drawChrome`, `sync`, the `sidebar.toggle` command), `ui/js/period.js`, `ui/js/views/connect.js`, `ui/js/dom.js`, `ui/js/palette.js`, `ui/js/picker.js`, `ui/js/form.js`, `ui/app.css` (sidebar, topbar, `.command-dialog`, `.picker-title`, `.steps`, `.input-with-action`, `.fingerprint`), `src/cli/mod.rs` (`ServerCommand`, the `Command::Server` arm), `src/server/tls.rs`, `src/ui/bridge.rs` (`State`), and the sidebar and command code in `ui/vendor/basecoat/all.min.js`.

**Steps**

1. **The harness first** (see the harness and pointer-input bullets in the shared context): build `scripts/ui-harness.sh`, get screenshots working and readable, get the pointer working, and check them on the unchanged 0.22.0 app by screenshotting Connect, Budgets, Banks, and Transactions as the baseline. Look at the baseline: it shows the problems the user listed and will show your fixes. Everything after this uses it.
2. **`goldman server fingerprint`** (test first). Add `ServerCommand::Fingerprint`. It reads the certificate in the server's data dir (`Identity` already knows `server-cert.pem`) and prints the SHA-256 fingerprint in the same form the server prints at start-up (`Certificate fingerprint (SHA-256): …`) and the Connect step shows. It must not create a certificate: if there is none, fail with a message saying to start the server once. It needs no running server and no client config (it runs where `server token add` runs). Share the formatting with `run_server`'s start-up lines so the two cannot drift. Cover with an integration test in `tests/integration/cli.rs` (prints the fingerprint of a certificate made by `Identity::load_or_create`; fails clearly when there is none) and update the `goldman connect` text (`src/cli/connect.rs`) and the server start-up message so both name `goldman server fingerprint`. Run the Windows check.
3. **Preferences and the sidebar.** Add `js/prefs.js`. Find out first why the sidebar does not stay open (Basecoat's sidebar script closes it on a nav click or below a width breakpoint; confirm in `all.min.js` and by testing at a normal window width). Then own the state: `app.sidebarOpen` (default `true`, persisted), applied by setting `aria-hidden` and a class on `#sidebar`/`body`, with CSS for the open and closed layouts; don't call Basecoat's `toggle()` or leave its auto-close hooks attached. Navigation must never change it. Move the toggle button from the top bar into the sidebar header beside the brand; when the sidebar is closed, a button must still be reachable to open it (a small floating button at the top-left of the page, or the same button docked in the collapsed rail; choose the simpler and note it). Keep the `sidebar.toggle` command and key on the same state.
4. **Top bar and heading.** Remove the Refresh button and `#refresh` styles; keep the `app.refresh` command and its key (Retry on a failed view uses it), and say so in Results. Remove the bottom border of the heading and leave only the page title, larger (about 1.5rem, weight 600, tight tracking) with more space below it. The `topbar-actions` slot goes away unless the chord indicator (`#chord`) needs it; move the chord indicator to the sidebar footer or a corner so the pending key chord is still visible.
5. **Sidebar footer.** In order from the bottom: the **Sync** button (full width, outline, with its spinner and key hint, disabled while syncing, hidden with no server), the connection pill, and the environment pill (`production` is the destructive variant, anything else secondary). The environment is currently only known from `GET /link/items`; add `environment` to `GET /status` (additive; the server already has it, as `SyncReport.environment` shows) with a test, and store it in `app.status`. Don't show a pill when it is unknown. Remove the pill from Banks' header (phase 2 handles the rest of that page). Keep the Commands button.
6. **Popups.** Fix the spacing of every `dialog.command-dialog` (palette and picker) and the form dialogs (`form.js`): the input needs equal padding from the card edge, a divider, and the list needs inner padding so options don't touch the border or the input; the picker's title needs the same inset. Fix it once in `app.css` for all popups; check the palette, the picker with and without groups and a title, and a form dialog with fields (Remove bank, dates filter, budget edit). Look at them in light and dark.
7. **Period button.** In `period.js` the "This month" button is `data-variant="ghost"`; make it a real outline button (with a rotate-ccw or calendar icon) at the same height as the arrow buttons, so it reads as a button next to them. It is shared by Budgets and Analytics.
8. **Connect card** (`views/connect.js`):
   - Remove the grey subtitle in the card header.
   - Step 1: remove the hint under the address field. Keep the placeholder.
   - Step 2: the text becomes "The server at **{server}** is presenting a certificate with this fingerprint. Run `goldman server fingerprint` on your server to confirm it's yours." (render the command as `<code>`). Remove the paragraph under the hash. Give the hash block a small "SHA-256" label (a badge in the block's corner, so it reads as a hint on the code block). Rename "It matches" to "Continue".
   - Step 3: "Show/Hide" must not resize the field: give the toggle a fixed width (`min-width` for the longer word, or an eye/eye-off icon button with an aria-label) and make the input flex `1` with `min-width: 0`. Replace the hint with instructions in normal text style, not `.hint`: "To authorize this device to access your goldman server, run `goldman server token add {client}` on `{server}`." `{client}` is the client machine's hostname: add `hostname` to the bridge's `State` (the Rust side has `crate::server::hostname()`; it is used for the same purpose in `cli/host.rs`), with a unit test of the state. `{server}` is the hostname of the server: use the name the user chose in step 1 (the mDNS name when they picked a found server, else the host part of the address they typed). Don't try to resolve it. Both go in `<code>`.
9. Add or adjust unit tests for anything in `ui/bridge.rs`, `ui/keys.rs`, and the status field; the front end has no test runner, so write down in Results what was checked by hand.

**Deliverables and checks**: `goldman server fingerprint` prints the same fingerprint the Connect step shows for that server (check by hand against a throwaway server). The sidebar stays open across view changes, stays closed when closed, survives restarting the app, and starts open on a fresh profile. All of phase 1's items verified in the headless sway (screenshots with `grim`, light and dark). `ci-check.sh` and the Windows check green.

**Cut line**: if the collapsed-state affordance for the sidebar grows, ship the floating button and note a rail as a follow-up.

**Acceptance**: every phase 1 row of the [map](#request-to-phase-map) is done or recorded as cut.

**Branch and release**: `feat/qa-0-22-1-shell`; merge to `main`, push, watch CI; no release (phase 5 releases).

**Results**

Branch `feat/qa-0-22-1-shell`. Every row of phase 1 in the map is done; nothing was cut.

- **Harness** (`scripts/ui-harness.sh`, `scripts/vptr.c`, `scripts/wlr-virtual-pointer-unstable-v1.xml`; documented in the developer guide). The virtual pointer worked first time through `zwlr_virtual_pointer_v1`, so the debug-hook fallback was **not** needed. `wlrctl` isn't installed, so `vptr.c` is a small C client built on first use with `wayland-scanner` and `gcc`; it keeps one pointer for the compositor's lifetime and takes commands from a FIFO. Verified by clicking sidebar links, buttons, and form fields, and hovering (the cursor shape changes). Traps found: `WEBKIT_DISABLE_COMPOSITING_MODE=1` makes the page paint only a corner; the harness's mDNS browse finds the user's real server; a `start` with output piped hangs the calling tool. The `headless-ui-testing` memory is updated.
- **Sidebar root cause.** Basecoat's sidebar script closes the sidebar on a click whose target is no longer inside it. Every nav click redraws `#nav` (to move `aria-current`), so by the time the click bubbles to the sidebar the link is detached and Basecoat treats it as an outside click. Reproduced on the unchanged 0.22.0 app. Fix: `main.js` calls the component's `_destroy()` and owns the state (`app.sidebarOpen`, default `true`, saved with `js/prefs.js` as `goldman.ui.sidebar`; `applySidebar()` sets `aria-hidden`, `inert`, and `body[data-sidebar]`; Basecoat's CSS does the layout from `aria-hidden`). Navigation never changes it. Checked: stays open across view changes, stays closed when closed, survives an app restart, opens on a profile with no saved value, Ctrl+B works.
- **Collapsed affordance**: the toggle is in the sidebar header beside the brand; when the sidebar is hidden the same kind of button appears at the left of the page title (no floating button or rail). Simplest option; a rail is a possible follow-up.
- **Top bar.** Refresh button and `#refresh` styles removed; the `app.refresh` command, its keys (Ctrl+R, F5) and palette entry stay (Retry and live-event reloads use it). The title is 1.5rem/600 with no rule under it. `topbar-actions` is gone; the pending-chord indicator moved to the top of the sidebar footer.
- **Sidebar footer**, top to bottom: chord, Commands, environment pill, connection, **Sync** (full width, with its spinner and key hint; hidden with no server). `GET /status` gained `environment` (null when the server doesn't know; `Operations::environment()` has a default of `None`, `Services` answers from its settings). The pill is the destructive variant for `production`, secondary otherwise, and absent when unknown. Banks' own pill is **not** removed yet: phase 2 rewrites that page's header.
- **Popups**: one rule set for `.command-dialog` (palette and picker): the card has no padding, the input has equal inset and a rule under it, the list has padding, options have more room, the picker title is inset like the input; the list height is bounded by the window. Form dialogs (Edit cap) already looked right and were left as they are.
- **Period button**: "This {period}" is an outline button with a rotate-ccw icon at the arrows' height.
- **Connect card**: subtitle and step 1 hint removed; step 2 text, "SHA-256" badge on the hash block, no paragraph under it, "Continue"; step 3 toggle has a fixed minimum width (checked: the field's edges don't move between Show and Hide), the hint is replaced by the instruction with `{client}` (new `hostname` in the bridge `State`, with a unit test) and `{server}` (the name of the found server, else the host the user typed). If they typed an IP address the instruction shows the IP (a later improvement: the server reports its hostname in the probe). The error box got a margin above the field.
- **`goldman server fingerprint`**: prints `Certificate fingerprint (SHA-256): …` (the start-up line, built by the shared `fingerprint_line`), never makes a certificate, and fails with a message to start the server once when there is none. The start-up output and `goldman connect` now name it. Integration tests cover both cases. Checked by hand: the CLI and the Connect step show the same value for the throwaway server. The Windows check ran (see below).
- **Tests added**: `status_names_the_plaid_environment_when_the_server_knows_it`, `names_this_machine_for_the_connect_instructions`, `server_fingerprint_prints_the_start_up_line_for_the_certificate_on_disk`, `server_fingerprint_does_not_make_a_certificate`. No new commands or keys, so `ui/keys.rs` is unchanged. `/status` was already in `ALLOWED`. The front end has no test runner: everything visual was checked by hand in the harness (below).
- **Checked by hand (screenshots in `/tmp/claude-1000/s/756096951678/scratchpad/h/shots/`)**: `baseline-budgets`, `baseline-banks`, `base-palette` (0.22.0), `s1c` (new shell), `s1-nav-tx` and `s1-closed` (nav keeps it open; toggle), `s1-closed-restart` (persisted), `s1-palette`, `s1-picker`, `s1-form`, `s1-period` (light); `s1-connect1`, `s1-connect2`, `s1-connect3a`/`3c` (Connect, dark), `s1-fresh-dark`, `s1-dark-palette-1000b` (dark); `s1-prod-1000` (production pill, 1000 px). Light and dark, 1000 and 1400 px each seen for the shell; popups in both themes. Not checked: a Windows window, an actual LAN-found server (the throwaway one is on loopback; the found real server was deliberately left alone).
- **Findings for later phases**: the fixture database has no linked Items, so Banks shows its empty state in the harness; phase 2 needs Items (seed a few rows into `items` and the token store, or test from the unit side). The harness server logs a Pub/Sub warning that shows as a banner and shifts click positions.

**Handoff**: end the session with: Next: use **Sonnet 5.5**, then type: `Start phase 2 as outlined in docs/work/2026-12-19-qa-0-22/plan.md`

---

## Phase 2: Tables for results, and the Banks page

**Read first**: [Shared context](#shared-context); phase 1's Results; `ui/js/views/about.js`, `ui/js/views/banks.js`, `ui/js/dom.js` (`toast`), `ui/js/table.js`, the Basecoat toast code (`all.min.js`, how `toast({category, title, description})` renders), `src/server/services.rs` (`SyncReport`, the sync and `sync_all` code near line 900), `src/sync.rs` (`ItemOutcome`), `src/server/api/operations.rs`, `src/server/schedule.rs` (job runs and their `message`), `src/server/api/reference.rs` (`status`), `src/server/api/links.rs` (`/link/items`), and the `jobs` table and migrations.

**Steps**

1. **Structured sync results** (test first). Add `item_results` to `SyncReport` (additive): per Item `{item_id, institution, added, modified, removed, outcome: "ok" | "needs_login" | "failed", error?}`. Keep `items` (the lines the CLI prints) unchanged so CLI output and golden tests don't move. Add `refresh_errors` as structured entries only if cheap; otherwise leave the strings. The page gets the structure and never parses text. Test through the API (`tests/integration/api.rs`) and the sync cases.
2. **Latest jobs.** A job run's `message` is a string today. Look at what the sync job writes. Decide between (a) a new nullable `detail` JSON column on the job runs table (migration 010, never edit an old one; keep the golden and conformance fixtures untouched, check the migration tests) filled with the same `item_results`, and (b) deriving the table from the message. Choose (a) if the message is free text; this is the clean way, and old runs without detail just show their message. Expose `detail` in `GET /jobs` (additive).
3. **`js/results.js`**: `resultTable({columns, rows})`, a compact table using Basecoat `.table` styles with right-aligned numeric columns (tabular numbers), muted zeros, `+n` in the positive colour and `-n` in the negative, a status badge for a failed Item. Plus `syncResultTable(item_results)` for the three-number case: columns Institution, Added, Changed, Removed, Result.
4. **Sync toast.** Extend `toast()` to take a DOM node or markup as the description (Basecoat's toast may escape text; find out how it renders and, if it can't take markup, render our own toast element in `#toaster` with the same classes and auto-dismiss rather than patching the vendor file). Use it in `sync()` in `main.js`: title "Synced", the table, then the classified line and refresh errors as text underneath. Failed syncs keep the error styling and still show the table of what did happen. The toast must stay up long enough to read a table (no shorter than the text version; say if you changed the duration) and be dismissible.
5. **About.**
   - Rename the "This app" label to "Client".
   - Latest jobs: columns Job, Started, Result (badge); when a run has `detail`, a row expands (or a nested compact table sits beneath it) with the per-institution table; runs without detail show their message as before. Don't show the "Updates as the server runs them." subtitle unless the user still wants it (it is a grey subtitle of the kind they asked to remove elsewhere; drop it and say so).
   - Server status, Last sync: a table of Institution and Last synced (`when`), not a list of strings. "Needs attention" gets the same treatment (Institution, Problem).
6. **Banks.**
   - Account details as a nested table inside the Item row (or an expandable detail row; prefer always visible if the page stays readable): Account, Type, Mask, optionally Balance if it is cheap from `/balances`. Use `resultTable`.
   - **The whitespace gap in the middle.** Reproduce it in the headless sway first, then fix the cause (likely the `wide-cell` accounts column, `.page`/`.page.wide` max-width, and the table's auto layout stretching a column): give the table sensible column widths, make the accounts table take the remaining width, and keep "Linked" and "Status" close to their neighbours. Check at several window widths.
   - Remove the grey sentence and the `production` pill from the header (the pill now lives in the sidebar from phase 1). Keep Link an account.
7. Tests for the pieces above; write down in Results what was checked by hand.

**Deliverables and checks**: a manual Sync in the app against the fixture-backed throwaway server shows the table in the toast; About shows the tables; Banks has no gap at 1000, 1400 and 1900 px widths. `ci-check.sh` green; migration 010 (if added) is covered by the migration and python-db fixture tests.

**Cut line**: if toast markup turns out to need a vendor patch, build the minimal own toast; don't patch `vendor/`.

**Acceptance**: every phase 2 row of the map is done or cut with a reason.

**Branch and release**: `feat/qa-0-22-2-results`; merge, push, watch CI; no release.

**Results**

Branch `feat/qa-0-22-2-results`, branched from `feat/qa-0-22-1-shell` (phase 1 was not yet merged to `main` when this session started; merge phase 1 first, then this). Every phase 2 row of the map is done; nothing was cut except as noted.

- **No migration.** Job runs are not in the database: they are a JSON history file (`schedule.rs`, `History`). So `JobRun` gained `detail` (optional, `#[serde(default)]`, left out when empty), which old history files read fine; there is no migration 010 and no fixture changed.
- **Structured sync results.** `sync::ItemResult` (`item_id`, `institution`, `added`, `modified`, `removed`, `outcome` = `ok|needs_login|failed`, `error?`), built by `ItemOutcome::detail()`. `POST /sync` returns it as `item_results` (additive; `items` lines, so CLI output and goldens, are unchanged). `refresh_errors` stayed strings. The scheduler asks the runner for `JobRunner::detail(job)` after each run (default `None`); `Services` keeps the last sync job's detail for that. Tests: `a_requested_sync_lists_each_item_s_numbers_for_the_page`, `a_failing_item_is_listed_with_its_error`, `the_sync_job_keeps_the_per_item_detail_for_the_run_history`; `GET /jobs` shows `detail` through the existing `JobRun` serialization.
- **`js/results.js`**: `resultTable({columns, rows, caption, className})`, `syncResultTable`, `delta`, `outcomeBadge`.
- **Sync toast**: Basecoat's `toast()` already takes `html: true` and `duration`, so no vendor patch and no own toast. `dom.js` `toast()` accepts markup from `html``; the table toast stays 12 s (default 3 s, 5 s for errors), is dismissible, and widens the toaster to 36rem while it shows (`#toaster:has(.result-table)`). Failed syncs keep the error toast and still show the table. Older servers (no `item_results`) get the text lines as before.
- **About**: "This app" is "Client"; Last sync and Needs attention are tables; Latest jobs has no subtitle (dropped, as the plan allowed), and a run with `detail` shows its per-bank table beneath the row, other runs show their message.
- **Banks**: accounts are a nested table (Account, Type, Mask) in the row; balances were cut (not cheap: `/balances` is a separate call per refresh). The gap was the `wide-cell` rule (`max-width: 0`, `width: 100%`) squeezing the accounts column; Banks now uses its own `accounts-cell` (minimum 19rem) and `bank-name` (wraps at 15rem). The grey sentence and the environment pill are gone from the header (the pill is in the sidebar).
- **Checked by hand** in the headless sway (screenshots in `/tmp/claude-1000/s/880062328758/scratchpad/h/shots/`: `banks2`, `toast5`, `about-dark`, `banks-1900`, `banks-1000b`): Banks at 1000, 1400, 1900 px, the toast, About in dark; light and dark covered for About and Banks. The fixture server has no linked Items or Plaid, so I checked the Banks, Sync, and About pages by **mocking the page's API answers temporarily** in `js/tauri.js` (reverted, not committed); the server side is covered by the tests above. Not checked: a real sync against Plaid.
- `ci-check.sh` passes. No Windows check (no path or `cfg` code).


**Handoff**: end the session with: Next: use **Opus 5.5**, then type: `Start phase 3 as outlined in docs/work/2026-12-19-qa-0-22/plan.md`

---

## Phase 3: The Transactions page

**Read first**: [Shared context](#shared-context); phases 1 and 2's Results (`prefs.js`, `results.js`); `ui/js/views/transactions.js`, `ui/js/table.js`, `ui/js/picker.js`, `ui/js/form.js`, `ui/app.css` (`.toolbar`, `.chips`, `.data-table`, `.txn-desc`, `.badge`), `src/server/api/transactions.rs`, `src/server/api/links.rs`, `src/domain/reconcile.rs` (links: a detail is linked to a settlement; a settlement "covers" its details), the user guide's Transactions section.

**Steps**

1. **Server rows** (test first; additive): for each row add `linked` (when it is a detail: the settlement `{transaction_id, name, merchant_name, amount, date, account_name}`) and `covered` (when it is a settlement: its live details, same shape plus `category` and `budget_category`, capped at a sensible number with a `covered_more` count). This feeds the Link column, the tooltip, and the stacked categories without a request per hover. Also make `text` search match the transaction category's name and the budget category's name (`haystack` takes both; it currently has only merchant and name) (merchant, description, and category only, as asked; not the account). Tests in `tests/integration/api.rs`.
2. **Sticky second heading.** Put the toolbar (search and filter button, chips, and the count) in a `position: sticky; top: 0` bar inside the scrolling `#view`, with an opaque background and a bottom shadow when scrolled; the table's `<thead>` is sticky beneath it (`top` = the toolbar's height, set through a CSS variable measured in JS, since the toolbar's height changes with chips). Check the table's `overflow` container isn't breaking `position: sticky` (`.table-container` has overflow, which does; give the Transactions table a version without it or make the container the scroller).
3. **One search, one filter button.** Replace the Category, Account, Dates, and Needs-a-category buttons with a single **Filter** button (with a count badge of active filters). It opens a **filter panel**: a popover anchored under the button, non-modal (no backdrop, closes on Escape and on an outside click, doesn't hide the table), containing: Budget category, Transaction category, Account (select or searchable list), From / Until dates with the presets (This month, Last month, Last 30 days, This year), Needs a category (checkbox), and Linked state (any / linked / not linked) if the data allows it, then Clear all and Apply (apply on change is fine; choose and note). Use Basecoat's popover component (`all.min.js` has it) or a small own element with the same classes. Keep the chips for active filters, since they are how filters are removed at a glance. Keep the keyboard commands (`transactions.filter.*`) working: each opens the panel focused on its field. The search placeholder becomes "Search merchant, description, or category". Add the transaction-category filter to the server (`category_id` is the budget category today; add `txn_category_id`, additive).
4. **Columns.** The table becomes: Date (with the year always: use `fullDate` or `Nov 21, 2026`; it is a deliberate change from `day()`, which hides the current year), Description (merchant and bank text, plus only the pending badge), **Link**, Account, **Transaction category**, **Budget category**, Amount, actions. Rename the old Category sort and filter references.
   - **Link column**: a pill per link in its own column. Colours: not grey. Use two distinct, accessible hues from the theme's chart palette: one for "linked to a charge" (a detail), one for "covers N purchases" (a settlement), with text and icon so colour isn't the only signal; check contrast in light and dark. 
   - **Tooltip**: hovering (and focusing) a pill shows at once, with no delay, a formatted card: for a detail, the charge that paid for it (merchant, amount, date, account); for a settlement, a small table of its purchases (`resultTable`: purchase, amount, category). Build it as one reusable `js/tooltip.js` (a positioned element in the body, `mouseenter`/`focus` to show, `mouseleave`/`blur`/Escape to hide, flips to stay on screen, `role="tooltip"` with `aria-describedby`). Don't use the `title` attribute (it has a delay and can't be formatted). The page's CSP is strict (no inline styles), so position with the CSSOM (`element.style.left`) not style attributes in markup. Check it with the harness's pointer (hover a pill, screenshot the tooltip, look at it, including near the right and bottom edges).
   - **Categories**: no more "split among its purchases". The two category columns show the categories of the row's covered purchases stacked one above the other in the same cell, one line per purchase (deduplicated with a count when equal, e.g. "Groceries ×2"). A settlement without covered details falls back to its own category. "Needs a category" stays in the transaction column, as now. Transaction category's sublines (source badges: rule, jev, manual) stay but quieter.
5. **Sortable and reorderable columns.** Every column gets a `sort` (Link: by link kind, then count; Date uses the ISO date). Extend `Table` with `reorderable` and a `storageKey`: drag a header to move the column (HTML5 drag events on the `<th>`, with a drop-position marker), and a keyboard route (focus a header, `Alt+Left`/`Alt+Right` move it, announced through `aria-live`) plus a "Columns…" command and picker listing the columns to move up or down and to show or hide (reusing `choose`). The order (and hidden columns) persist through `prefs.js` per table. The actions column stays last and can't be moved. The sort buttons inside headers must not interfere with the drag (drag from the header cell, click on the label to sort). Other tables (Banks, Balances) get the same capability for free, but only Transactions opts in now; note it.
6. Keep `transactions.sort`, `.sort.reverse`, `.categorize`, link and unlink commands working after the column changes (they use `sort` keys). Update `ui/keys.rs` for the new commands (`transactions.filter.open`, `transactions.columns`) with conflict tests.

**Deliverables and checks**: viewed in screenshots (light and dark, two widths): scroll 500 rows and the search bar and header row stay put; search "groceries" finds by category; the filter panel works with the keyboard; the year is visible in every row; swapping Account and Category persists after restart; link pills have colours and the tooltip content is right (check by script, as above). `ci-check.sh` green.

**Cut line**: if drag-and-drop is slow to get right, ship the keyboard and picker route first and drag second; if the Linked-state filter needs more server work than a few lines, cut it.

**Acceptance**: every phase 3 row of the map is done or cut with a reason.

**Branch and release**: `feat/qa-0-22-3-transactions`; merge, push, watch CI; no release.

**Results**

Branch `feat/qa-0-22-3-transactions`. Every row of phase 3 in the map is done; nothing was cut.

- **Server rows** (additive): `linked`, `covered` (at most 20, with `category` and `budget_category`) and `covered_more`; filters `txn_category_id` and `linked=true|false`. `text` also matches the names of the categories the row *shows*: a charge with live purchases matches on theirs, not on its own hidden one. The `category_id` and `txn_category_id` filters still look at the row's own category, so filtering by groceries lists the purchases, not the charge that covers them. The tests are in `tests/unit/server/api.rs` (the plan said `tests/integration/api.rs`, but that file is only for what needs a socket): `a_detail_names_the_charge_that_paid_for_it`, `a_charge_lists_its_live_purchases_with_their_categories`, `a_charge_with_many_purchases_lists_twenty_and_counts_the_rest`, `the_search_also_matches_the_categories_a_row_shows`, `transactions_can_be_filtered_by_transaction_category_and_by_link`.
- **Sticky bar and headings.** The bar holds the search, the Filter button, the count, and the chips. The card uses `overflow: clip` and the table container no overflow, so `#view` is the only scroller. The bar's height goes into `--table-top` (a `ResizeObserver`). Sticky offsets count from inside the scroller's padding, so `#view` has no top padding on this page. Changing a filter scrolls back to the top.
- **Narrow windows.** With all seven columns the table is wider than the view at 1000 px with the sidebar open: the page then scrolls sideways and the bar stays in place (`--view-width`). Hiding a column or the sidebar avoids it.
- **Filter panel** (`js/views/transaction-filters.js`): a small element of our own rather than Basecoat's popover, so when it opens and closes is ours to decide. Changes apply at once. The selects are native. `R` still switches "needs a category" directly instead of opening the panel (one key instead of three); every other `transactions.filter.*` command opens the panel on its field.
- **Link pills**: blue (a purchase) and violet (a charge). The theme's chart palette is five shades of one blue, so it has no second hue: both colours are set in `app.css`, per theme. A click on a pill shows the linked rows together. The tooltip (`js/tooltip.js`) shows at once, on hover and focus, flips above at the bottom edge and stays inside the right edge.
- **Columns**: `Table` takes `reorderable`, `storageKey`, `stickyHeader`, and `fixed` columns. Dragging uses **pointer events, not HTML5 drag and drop**: Tauri's file-drop handler takes over HTML5 drags on Windows. Left and Right walk the headings, Alt+Left and Alt+Right move one; `O` (or the button in the last heading) opens the picker, which also resets. Only Transactions opts in. Column *widths* are not adjustable (this phase's steps did not ask for it).
- **New commands**: `transactions.filter.open` (`F`), `transactions.filter.transaction-category` (`T`), `transactions.columns` (`O`), with a keys test.
- **Found and fixed on the way**: a picker opened straight after another was closed by the first one's late `close` event (`js/picker.js`); Enter on a button inside a row also ran the row's main action; a Transactions load that finished after leaving the view drew over the next view.
- **Harness**: `HARNESS_SQL=FILE` loads more rows over the fixture.
- **Checked by hand** in the headless sway, with 600 extra rows, a charge with 5 purchases and one with 25, and long names: light at 1400 and 1600 px, dark at 1000 px (screenshots in `/tmp/goldman-harness-1000/shots/`: `tip1`, `tip2`, `a1`, `a2`, `b`, `C1`, `C3`, `C5`, `d1`, `d2`, `d3`, `E`): scrolling, search by category, the filter panel by keyboard with a bad date, the empty state, tooltips by pointer and by focus and at the bottom and right edges, dragging, moving by keyboard, hiding, resetting, and the order kept after a restart. Not checked: a Windows window.

**Handoff**: end the session with: Next: use **Opus 5.5**, then type: `Start phase 4 as outlined in docs/work/2026-12-19-qa-0-22/plan.md`

---

## Phase 4: Categories view and net worth zoom

**Read first**: [Shared context](#shared-context); phases 1 to 3's Results; `ui/js/views/balances.js`, `ui/js/chart.js`, `ui/js/views/budgets.js` (how it edits budgets), `ui/js/form.js`, `src/server/api/manage.rs` and the routes in `src/server/api/mod.rs` (`/categories`, `/categories/init|rename|archive`, `/transaction-categories`, `…/assign|describe|rename|archive`), `src/cli/mod.rs` (the `budget category` and `txn-category` commands: the CLI is the reference for what is possible), `src/domain/categories.rs`, the user guide's Categories section.

**Steps**

1. **Net worth zoom** (in time and in dollars; the user's words: show a smaller or larger slice of time or dollars). Own it without a plugin (a Chart.js zoom plugin is not vendored and needs a gesture library; Chart.js scales take `min` and `max`, which is enough). In `js/chart.js` add a `zoom` option for `timeline` charts that keeps a view window `{x: [from, to], y: [low, high]}` (null means fit the data), applied to the scales' `min`/`max` and redrawn without animation:
   - **Time**: a segmented range control above the chart in the style of the period selector (1M, 3M, 6M, YTD, 1Y, All; ranges longer than the data are disabled), plus a pan-and-zoom on the chart itself: the wheel zooms the time axis around the pointer, a drag pans it, and a drag along the axis selects a span to zoom to.
   - **Dollars**: the same wheel with Shift (or a vertical drag-select) zooms the value axis; by default the value axis auto-fits the visible points (so zooming in time also zooms dollars), and "Fit" re-enables that; a manual dollar zoom turns auto-fit off until Fit or Reset.
   - **Buttons for everything the pointer does** (zoom in, zoom out, Fit/Reset on both axes), reachable by keyboard, with commands `balances.zoom-in`, `balances.zoom-out`, `balances.zoom-reset`, and `balances.range` in the palette and keys (conflict tests). The view is kept while the page stays open, and the range is kept in `prefs.js`.
   - Limits: no zoom past a few days or a few dollars; never pan beyond the data; the "since …" tile follows the visible range.
   - Check it (see the next section's pointer harness): screenshots at All, 3M, a dollar-zoomed state, and after Reset.
2. **Server gaps** (test first). Check what the page can't do yet and the CLI can: list including archived, add a budget category (name, counts toward spend), add a transaction category (under a budget category, with a description), rename, describe, archive, assign a transaction category to another budget category. Is there an unarchive or restore? If not, the page can't restore an archived category, and the server should get `POST /categories/restore` and the transaction-category equivalent (additive, tested), since "manage" implies undoing an archive. Also decide what archiving a category that has transactions or budgets does (read `manage.rs` and `domain/categories.rs`); the page must warn in plain words.
3. **Allow-list** the calls in `ui/bridge.rs` (`POST /categories`, `/categories/rename`, `/categories/archive`, `POST /transaction-categories`, `/transaction-categories/assign|describe|rename|archive`, plus restore if added); test it. Don't allow `/categories/init` unless the empty state needs it.
4. **Categories view** (`views/categories.js`, nav under Money after Budgets; icon `tags`; keys following the `view.*` pattern: add `view.categories` with a `G`-chord, and view commands `categories.add`, `.rename`, `.archive`, `.assign`, `.describe`, `.show-archived`; conflict tests in `keys.rs`):
   - One page with the budget categories as groups and their transaction categories beneath each (a table per group using `Table`, or one tree-like table), with: name, description, counts toward spend (budget categories), how many transactions (if cheap; otherwise leave out), and the current budget cap for budget categories (read-only here, with a link to Budgets to change it).
   - Actions on the selected row and on a group: Add (budget category or transaction category), Rename, Edit description, Move to another budget category (assign), Archive/Restore. Use `form()` and `choose()` as Budgets does. A "Show archived" toggle.
   - After a change, reload, toast, and refresh the lists the other views hold (Transactions and Budgets reload their categories on mount, so nothing more is needed; confirm). The server already emits `categories_changed`; handle it in this view's `onServerEvent`.
   - From Transactions' category picker, a "Manage categories…" footer item leads here.
5. Hand-check in headless sway against a throwaway server with a copy of the fixture database: add, rename, move, archive, restore; check Transactions shows the change. The undo of a user's category change is an archive, not a delete; say that in the dialog.

**Deliverables and checks**: viewed in screenshots: the chart changes ranges, zooms and pans in time and in dollars (wheel, drag, buttons, keys), Reset works, and the stat updates; categories can be listed, added, renamed, moved, and archived in the app with the CLI showing the same afterwards (`goldman budget category list`, `goldman txn-category list`). `ci-check.sh` green.

**Cut line**: restore (if the server lacks it) and "Manage categories…" in the picker are cuttable, in that order; record what was cut.

**Acceptance**: every phase 4 row of the map is done or cut with a reason.

**Branch and release**: `feat/qa-0-22-4-categories`; merge, push, watch CI; no release.

**Results**

Branch `feat/qa-0-22-4-categories`. Both phase 4 rows of the map are done; nothing was cut (restore and "Manage categories…" are in).

- **Zoom** (`js/zoom.js`, class `ChartZoom`; `chart()` takes it as `zoom`). It is its own module rather than part of `chart.js`, so the window arithmetic is separate from the drawing. A view is `{x, y}`, null meaning fit. Wheel: time, around the pointer; Shift+wheel: dollars; a drag pans; a drag along the time axis or the dollar axis selects a span; Escape cancels a drag. The limits are 3 days and $5, and never past the data. Once the chart is zoomed all the way out, the wheel scrolls the page again. Zooming lasts through a theme change, a reload, and a visit to another view; the *range* is saved (`goldman.ui.balances.range`), a hand-made zoom is not.
- **Controls**: 1M to All (each ends at the last reading; ranges that reach past the data are disabled), Time (earlier, out, in, later), Dollars (out, in, Fit), Reset. With the chart focused the arrow keys pan. Keys: `R` range picker, `+` or `=` in, `-` out, `0` reset. The dollar buttons have no keys of their own (Tab reaches them).
- **Axis labels**: round days (daily, weekly, firsts of months) instead of arbitrary ones, and whole dollars when the labels are under $100 apart. The readings' dots disappear above 90 in view. All charts' labels now use the theme's muted colour: they had Chart.js's default grey, too dark in the dark theme.
- **The tile** says how net worth moved over the readings in view ("since Sep 17", "from Aug 21 to Nov 16", or "fewer than two readings in view").
- **Server** (additive): `POST /categories/restore` and `POST /transaction-categories/restore`. Restoring a budget category doesn't bring back the budget its archive ended; restoring a transaction category is refused while its budget category is archived. The page also calls the existing `GET /budgets/current`. The CLI got `goldman budget category restore` and `goldman txn-category restore` afterwards, at the user's request (`feat/qa-0-22-4b-restore-and-counts`).
- **What archiving does** (unchanged): a budget category is refused while it has unarchived transaction categories, and needs `force` while it has a budget. The page names the transaction categories to move first, and says before archiving that the budget ends. A transaction category is refused while an enabled rule uses it; the dialog shows the server's message. Rules can only be disabled with `goldman rules disable`.
- **Categories view** (`js/views/categories.js`): one table, each budget category followed by its transaction categories; the description is a line under the name (a column of its own was squeezed at 1000 px). A Transactions column counts them (added afterwards, at the user's request: `GET /transaction-categories?counts=true`); a budget category's count includes its archived transaction categories, shown or not. The count, or "Show its transactions" (`T`, an addition to the plan's commands), opens the filtered list. Keys: `G Y` to open it (no number key: 1 to 6 keep their meaning), `A`, `R`, `D`, `M`, `Delete` (archive or restore), `V`, `T`. Whether a category counts as spending is set when it is added and can't be changed, as in the CLI.
- `/categories/init` is not allowed: the empty state names the CLI command.
- **Shared changes**: `form()` selects the text already in its first field, has more room between fields, keeps long titles clear of the close button, and no longer tints checked choices (Edit cap gets these too).
- **Tests**: `restoring_a_category_undoes_its_archive_but_not_the_end_of_its_budget`, `restoring_a_transaction_category_needs_its_budget_category`, `archived_categories_can_be_restored`, `manages_categories_but_does_not_create_the_default_ones`, `the_categories_view_and_the_balances_chart_have_keys`.
- **Checked by hand** in the headless sway with 20 months of made-up balances, with the fixture's four readings, and with no categories; light at 1400 px, dark at 1000 and 1400 px, and Balances in dark at 1600 px. Chart: ranges, wheel, Shift+wheel, pan, both axis selections, Escape, the zoom keys, Fit and Reset, a theme change while zoomed. Categories: add (both kinds), rename, describe, move, archive (refused by a rule, refused by members, with a budget), restore (done and refused), the CLI showing the same names, a rename from the CLI appearing in the open page, "Manage categories…". The screenshots were in the session's temporary directory and are not kept. Not checked: a Windows window, a touchpad's sideways scroll, and the alert a move can cause (the fixture server has no mail).
- **For phase 5**: the user guide still needs the Categories view, the Balances controls, and the new keys.

**Handoff**: end the session with: Next: use **Sonnet 5.5**, then type: `Start phase 5 as outlined in docs/work/2026-12-19-qa-0-22/plan.md`

---

## Phase 5: Docs, full QA pass, and release 0.23.0

**Read first**: [Shared context](#shared-context); every phase's Results; `docs/user-guide.md`, `docs/developer-guide.md`, `README.md`; the `git-release` skill.

**Steps**

1. Update the user guide for: the Connect step's wording and `goldman server fingerprint`; the sidebar (pinned, where Sync and the environment are); the Transactions toolbar, filter panel, Link column, column order, and year; the Categories view; Balances' range control; the new API fields in the developer guide's API section and the migration, if any. Keep the anchors stable (phase 7 learned that headings take anchors). The command list in the user guide and `goldman --help` must agree; check `goldman server --help`.
2. Walk the user's original list item by item in the real app (headless sway, throwaway server) and tick each in this file's [map](#request-to-phase-map) in Results with how it was checked and what only a pointer can check. Look at light and dark and two window sizes. Take screenshots of the Connect steps, sidebar, Banks, Transactions, and the Sync toast and keep them outside the repo (scratchpad), listing the paths in Results.
3. Bump to 0.23.0 (minor: new view, new command, new API fields) with `git-release`; push `main`; watch the release run to green; confirm the tag and that all six artifacts are on the release.
4. Record what remains for the user's own checks: anything the harness could not exercise (OAuth bank login, Windows), and say plainly if the pointer fallback was used.

**Acceptance**: CI and the release are green, and the user can run their QA list again against 0.23.0.

**Branch and release**: `docs/qa-0-22-5`, then `chore/release-0.23.0` as in the log.

**Results**

Branch `docs/qa-0-22-5`, then `chore/release-0.23.0`.

- **User guide**: added The Categories view, the Balances range and zoom controls, `goldman server fingerprint` in the reference, and the new keys (`view.categories`, `balances.*`, `categories.*`). The Connect wording, sidebar, Transactions, Banks and About sections were already updated by phases 1 to 3. The developer guide's API section, harness, and frontend notes were already current. `goldman --help` and `goldman server --help` list the commands the guide documents.
- **Map walk** (every row has been done in its phase; this session re-looked at the real app, headless sway, throwaway server over the fixture copy):
  - Connect card, step 1: seen (`connect1`; the harness finds the user's real server on the LAN, which was not clicked). An error state is in `connect2`/`connect3`. Typing the throwaway server's address through the harness did not land in the field this time, so steps 2 and 3 were **not** re-walked here; phase 1 checked them (`s1-connect2`, `s1-connect3a`/`3c`).
  - Sidebar (pinned, Sync and the environment pill at the bottom, no Refresh, plain larger title): seen on every screenshot, dark at 1400 px and light at 1000 px.
  - Transactions (`tx`), Categories (`cat-dark`, `cat-light-1000`), Balances with its range and zoom controls (`bal-dark`), About with tables (`about-light-1000`): seen.
  - Not re-checked here: the Sync toast and Banks' account table (the fixture server has no linked Items or Plaid; phase 2 checked them with mocked answers), Transactions' hover tooltips, dragging, and chart zoom by pointer (phases 3 and 4 checked them with the virtual pointer; the debug-hook fallback was never needed).
- Screenshots are in `~/goldman-qa-0-23-shots/` (outside the repo).
- **Left for the user's own checks**: a real bank login (OAuth) and a real sync with the Sync toast, Banks with real Items, a Windows window, a touchpad's sideways scroll, and a LAN-found server through the whole Connect flow.

**Handoff**: none; say the release is done and what is left for the user.

---

## Risks and open questions

- **Job detail needs a migration** (phase 2) if the job's message is free text. It is the only schema change planned, so the Python-era fixture databases (`tests/fixtures/python-db`) and the migration tests need a look.
- **Sidebar closing.** The cause is probably Basecoat's own sidebar script; if the fix means not using its component, the CSS for the open/closed layout is ours to write and test at several widths.
- **Pointer input in headless sway** may need the virtual-pointer route or the debug-hook fallback (phase 1, step 1). If neither works, hover, drag, and wheel items (phase 3 and 4) are checked by dispatching events in the page and the rest is left for the user; say so in Results.
- **`{server}` hostname on the Connect card** is the name the user picked or typed, not something the app can verify; if they type an IP address the instruction shows the IP, where they'd want the server's own name. Phase 1 says so in Results; a later improvement is for the server to report its hostname in the probe.
- **The Refresh command stays** (key and palette) even though its button is gone, because the "Try again" button and live-event reloads use it.
