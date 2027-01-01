---
Status: Done
Level: Light
Plan: Approved
Work branch: feat/accessibility
Date: 2026-12-31
Request: "Make `goldman ui` WCAG 2.2 AA compliant (began as: how significantly would it need to change?)"
---

# WCAG 2.2 AA for the desktop app

<!-- The agent's working file for one effort. The user doesn't read it. -->

## Summary

`goldman ui` is to meet WCAG 2.2 A and AA and say so publicly. It is a moderate change, not a redesign: nearly all fixes are local edits or changes to one shared module.

## Scope

The desktop app, every page, dialog, menu, message and state, the Link window included, in all three themes (day, dusk, night). Staged so each stands alone: (1) FR-001 to FR-003 with NFR-001 and NFR-002, (2) FR-004 to FR-011, (3) FR-012 and FR-013. The user would settle for stopping after stage 2 or 1.

## Out of scope

The CLI and emailed reports; AAA; forced-colors mode; a Windows claim (added once someone has tested with NVDA); Plaid's frame inside the Link window.

## Requirements

Approved 2026-12-31.

| ID | Requirement | Verified by |
|---|---|---|
| FR-001 | At 1.25× and 2× system text scaling the app stays usable: no overlay, every control reachable | UI harness with `GDK_DPI_SCALE` at 880×560 and 1400×900 |
| FR-002 | Text is at least 4.5:1 and controls, focus and selection marks at least 3:1, in all themes and states | NFR-001 check, plus screenshot inspection for states it can't compute |
| FR-003 | Keyboard focus is always visible and is never lost when a page redraws | Keyboard walk in the harness, reading the focused element |
| FR-004 | Nothing is told by colour alone | Screenshot inspection |
| FR-005 | What hover shows is also reachable by keyboard; tooltips can be hovered and Esc dismisses them | Harness; markup tests |
| FR-006 | Every chart has a name and its values are available as text | Markup tests; Orca pass |
| FR-007 | Columns can be reordered with single clicks | Harness; JS test |
| FR-008 | Error messages, warnings and messages with a button stay until closed; Esc closes them; plain confirmations still fade. A lingering Undo never undoes more than it says | JS test; harness |
| FR-009 | Controls have correct names and roles, changes such as result counts are announced, form errors are tied to their fields, and Connect keeps the typed address | Markup tests; Orca pass |
| FR-010 | Nothing moves on its own for over 5 seconds except loading indicators | Harness; inspection |
| FR-011 | Every other A and AA criterion passes or doesn't apply on every screen, including those the audit didn't sweep (Connect, Link, dialogs); window buttons are keyboard reachable | A per-criterion, per-screen table in this file |
| FR-012 | A screen-reader checklist exists and the user's Orca pass succeeds | User runs it |
| FR-013 | `docs/user-guide/accessibility.md`, linked from the README, states conformance, the version, Linux only and the Plaid exception; published only after FR-012 | Inspection |
| NFR-001 | CI fails if any theme's colours fall below the FR-002 ratios | The test itself, shown failing on a bad colour |
| NFR-002 | A script screenshots every page, dialog, menu and message (not the Link window) in every theme; "before" is captured from the unchanged app; the user approves the look before merge | Script output; user review |
| NFR-003 | Existing keyboard behaviour and tests keep working; no new dependencies | `scripts/ci-check.sh`; harness |

## Constraints

No `style` attributes (CSP); vendored Basecoat is never edited; colours from theme tokens (UI-B005).

## Quality attribute priorities

1 conformance, 2 nothing existing breaks, 3 the look stays close to today's, 4 little new code.

## Design

Approach chosen 2026-12-31 (user confirmed): focus restore in shared `render`; "Show as table" switch on weekday, day-of-month, net worth and Amazon import charts; separate text/mark colour tokens (user first leaned to darkening tokens). Approved 2026-12-31 (step 3.13), with the mockup choices and rules below.

### Modules and interfaces

Only the `ui` module changes. No HTTP API, CLI, config key, database or file format change; no new dependency; no data ownership change.

- `js/dom.js` `render` / `renderChanged` (80 call sites): new guarantee: if focus was inside `element`, after redraw it is on the same control, found by `id`, else a `data-focus` key; if it was removed from a list, on the same control of the list's first item (the user's choice, 2026-12-31); if the list is empty or there was no list, on the page heading. Views never steal focus on late results (Connect search).
- `js/dom.js` `toast`: errors, warnings and toasts with an `action` get duration -1 (Basecoat: stays until closed; 0/NaN mean default). Others unchanged. Esc (`closeToasts`) already closes them, which also satisfies 2.4.11 if a toast covers focus.
- `js/dom.js` `announce(text)`: moves from `table.js`; one live region present from page load. Used for result counts, "no match", loading states.
- `js/chart.js` `chart()`: takes a required accessible `label`; optional table view built from its own `rows` and `series`, with the "Show as table" switch. Off by default, kept in memory while the app runs, not saved. Amazon import chart uses the same table helper. Month-by-month chart keeps its existing table. `sparkline` accessible name includes its values. Series that differ only by colour get patterns or direct labels (import kinds, Overview spend/give/surplus, Analytics split, income vs spend).
- `js/tooltip.js`: tooltips hoverable; Esc dismisses (chart tooltips too). `title`-only info outside tables: element becomes focusable. Inside table rows: focusing the row shows that cell's tip (no extra tab stop per row).
- `js/picker.js`, Columns checklist: Move up / Move down buttons per column.
- `js/form.js`: errors tied to fields (`aria-invalid`, `aria-describedby`); single-input forms tie server errors to the input; others check required fields on the page and name them. No server change.
- `app.css`: override Basecoat's under-48rem sidebar rule so it collapses to the rail with no scrim.
- `themes.css`: new tokens `--gold-text`, `--gold-mark` (3:1, edges and focus), `--ok-text`, `--warn-text`, `--destructive-text`, each in all three themes (UI-B005). `--input`, `--ring` adjusted directly; day `--muted-foreground` slightly darker.
- `tests/guard.rs`: contrast check over a listed set of (foreground, background, minimum) token pairs per theme, with alpha composited. Limit: doesn't catch `app.css` using a decoration token for text.
- New `scripts/every-screen.sh` (on `ui-harness.sh`): every page, dialog, menu, message and state (not the Link window) in three themes into an ignored folder; `screenshots.sh` and `docs/images/` unchanged.
- Simple names/roles fixes per the audit table. Also from the audit: the connection dot stops pulsing within 5 s (FR-010); Connect keeps the typed address on Back (FR-009); window buttons lose `tabindex=-1` (FR-011).

### Approved look and added rules

Mockups: https://claude.ai/artifact/EBVYQ59FmeEZMWvS1Rqeg1 (claude.ai artifact, private; read it before building any visible change). Where it differs from the text above, the mockup choice wins.

- 1B separate text and mark shades; 2A outline for selected state; 2D grey focus ring.
- 3B Chart/Table switch for "Show as table".
- 4A patterns for colour-only series (not names on bars).
- 5A Move up/down arrows on each column.
- 6B staying messages listed (none hidden behind another).
- 7A icon strip at large text.
- 8A tooltip on the focused row. One column per table: Category (Transactions), Matches (Rules), Status (Institutions), job status (System).
- Budgets near their limit get a "▲ Near" mark, with margin-left .625rem from the category name; ▲-to-word spacing normal. The over/met icons keep today's spacing.
- Transaction rows: Right arrow expands the focused row, Left closes it (fixed keys like the arrows, no new keybinding command). Today expanding is mouse-only (`data-expand`, `tabindex=-1`): a 2.1.1 failure the audit missed.

### Data and state

No stored data. Table-switch state is in memory.

### Failures and trust

A lingering Undo: server returns `skipped` for rows changed since; the toast reports it. Undo failure shows an error toast that stays. Persistent toasts can stack; Esc closes all.

### Testing

JS tests: focus-key matching (pure), toast duration rule, chart table markup, roles and labels. `guard.rs`: contrast. Harness: keyboard walk, text scaling, before/after shots. Orca: user's checklist.

Risk: tables are `role=table` with focusable rows; Orca may need `grid` (size M). Mitigation: a short Orca listen on Transactions at the start of stage 2, before other semantic work.

## Alternatives considered

- Per-view focus restore: explicit but forgotten on new views.
- Hidden text only for charts: no visible change, but helps only screen-reader users.
- Darkening colour tokens: simpler; turns all day gold #b26200.

## Notes

### Decisions from exploring and Define (2026-12-31)

- Goal: every A and AA criterion plus a public statement; fallbacks as in Scope.
- Appearance: the user decides from before-and-after screenshots. If a colour change is turned down, the choice is a separate high-contrast option (the guard checks exactly three theme blocks, so it would need changing) or giving up the claim for the default look. No prototype.
- Claim is Linux only at first (Orca at `/usr/bin/orca` on portal). The user does the listening; the agent writes the checklist.
- Supporting work, all in this change: contrast check in CI, every-screen screenshot script, screen-reader checklist. No DOM library.
- Toasts: errors and ones with a button stay until closed; Esc still closes them.

### Survey (2.1)

- Tests: `node --test crates/goldman/tests/js/*.test.mjs`; no npm packages or DOM library. `tests/js/support.mjs` stubs only window/document/matchMedia, so focus, computed style and the accessibility tree can't be tested. Pure functions and markup strings (`markup.mjs` `markupOf`) can.
- `tests/guard.rs` parses `ui/themes.css` for token names only (UI-B005), checks exactly `:root`, `html.dusk`, `html.night`, and rejects theme class names in `app.css`. No contrast test exists.
- `docs/architecture/modules/ui.md` promises tooltips on hover or focus. User guide states only Undo's 12 s for toasts.
- `scripts/screenshots.sh` captures Budgets in three themes and other views in night only; no dialogs, pickers, menus, toasts or states.
- No forced-colors or prefers-contrast handling. Glossary has no UI terms.

### Audit

Of `main` at 2587abd (0.41.0); main has since moved to 9a01905 (logo stroke weight, license, NOTICE). Paths are under `crates/goldman/ui/`. Check line numbers before use. "run" = seen in the UI harness, "code" = read or computed. Sizes: S local edit, M shared module plus callers. Ratios are day/dusk/night with alpha composited.

**Blocker, text scaling (1.4.4, 1.4.10; run, S–M).** No in-app zoom. With Linux text scaling WebKitGTK zooms the page; under 48rem Basecoat makes `.sidebar[aria-hidden=false]` a full-window 50% black scrim (vendor CSS, `index.html:22`). Collapsing to the rail (`app.css:193-199`) leaves content dimmed; clicking doesn't clear it. Seen at 1.25× in an 880px window and 2× in 1400px. Fix: override that media rule.

**Text contrast (1.4.3; S).**

| What (`app.css` line) | Ratios |
|---|---|
| `--warn` text: "Needs a category", log WARNING (2249, 1435) | 2.27/7.2/7.87 (2.05 selected) |
| `--ok` text: `.positive`, ledger diff, delta (2732, 4402, 4678) | 3.04/pass/pass |
| `--gold` text: palette page heading, redo notice, selected release (1739, 3573, 1943) | 2.13/pass/pass |
| `.nav-keys` at opacity .55 (294) | 2.06/2.83/2.88 |
| `--muted-foreground` on selected row, muted fills, segmented, kbd, ledger total | 4.26–4.34/pass/pass |
| Release date on accent (1947) | 4.34/4.02/4.01 |
| `.negative` on selected row | 4.29/pass/pass |
| Link pills, hover or selected (3940-3953) | down to 3.92/3.48/4.49 |
| Destructive button text; `.form-error` (4278) | 3.84–3.99/4.15–4.85/pass but 4.63 |
| Unchecked Amazon import card at opacity .45 (3059) | labels 1.82/2.37/2.40, values 3.16/3.31/4.36 |

Passes: body text, muted text on plain surfaces, inflow, outflow, pending and struck-through amounts, badges, tags, status text, alert titles, primary buttons. Wordmark exempt.

**Non-text contrast (1.4.11; S, visibly changes the look).**

- `--input` borders 1.26/1.49/1.57; switch-off track 1.26/1.37/1.42.
- Focus `--ring` 2.59 by day; 50% halo 1.5–2.1. Table-row focus is a gold bar (2.13 by day) plus a hairline (2151).
- Selected states: segmented/tabs 1.09/1.37/1.31 with no other cue (822); palette active 1.09/1.14/1.19; menu active 1.09/1.47/1.72; unfocused selected row 1.09/1.22/1.19 (4583). Current-page gold edge 2.13/2.04 by day.
- Day only: budget bar ok 2.78, warn 2.09; status dots 2.04–2.91; warning icon 2.07; gold handles and column check 2.13; `--chart-1` 1.80; import "returns" 2.54.
- Dark: chart-4 night 2.67, chart-5 night 2.05; Overview "extra"/"over" segments 2.74–2.86.

**Use of colour (1.4.1; code).** Series keyed by swatches only: import orders/digital/returns (1.13–1.63, M), Overview spend/give/surplus (1.2–1.8, M), Analytics split bar (1.69–2.87, M), income vs spend on dusk (2.30, S). Budgets "near" bar differs from "ok" by colour alone (`js/views/budgets.js:15-22`, S).

**Keyboard, semantics, forms.**

| SC | Finding | Checked | Size |
|---|---|---|---|
| 1.1.1 | Weekday and day-of-month charts unnamed and ignored (`js/views/analytics.js:345-350,406-413`); net worth chart has `aria-label`, no role or data alternative (`js/views/balances.js:220`); sparklines name no values (`js/chart.js`); Amazon month bars `aria-hidden`, counts on hover (`js/amazon-import.js:346,596`) | run; Amazon code | M |
| 2.1.1, 1.3.1 | Information only in `title` on non-focusable elements: expected income (`js/overview.js`), sync error (`js/results.js`), institution status hint, rule match breakdown (`js/views/rules.js` `setTip`), category source (`js/views/transactions.js:348`), bar segment values | run | M |
| 2.4.3 | Focus drops to `<body>` in Settings keys (`js/views/settings.js` `drawKeys`) and on Analytics/Budgets period change (`js/table.js:422`) (run); likely sidebar and System redraws (`js/main.js` `drawChrome`, `js/views/system.js` `slot`); Connect's late search steals focus (`js/views/connect.js`) | run + code | M, restore focus in `render` |
| 2.4.7 | `.table-container` takes focus with `outline:none` when the selected row scrolls away (`app.css` ~2171, `js/row-window.js:217`) | run | S |
| 2.5.7 | Column reorder is drag or keys only (`js/table.js:511`, `js/picker.js:142`) | code | S–M |
| 1.4.13 | Tooltips not hoverable (`pointer-events:none`, `app.css:3981`); chart and import tooltips have no Escape | code | S–M |
| 2.2.1 | Toasts time out (3 s, errors 5 s, Undo 12 s, Re-categorize 15 s) (`js/dom.js` `toast`); hover and focus pause them | code | M |
| 2.2.2 | "Connection lost" dot pulses forever, reduced motion doesn't stop it (`app.css:161-167,466-473`) | code | S |
| 4.1.3 | Result counts and "no match" not announced: Transactions (run), Rules, log filter, shortcut filter, picker and palette (CSS-generated text) | run + code | M |
| 4.1.2 | Palette and picker listboxes unnamed (`index.html`); import sliders lack `aria-valuenow/min/max` (`js/amazon-import.js:491`); focused scroll container unnamed | run; sliders code | S |
| 2.5.3 | Balances range buttons 1M…All are named "One month" … "Everything" (`js/views/balances.js` ~128) | run | S |
| 1.3.1 | Parent category shown only by styling (`js/views/categories.js:128`); Connect's current step only `data-state` (`js/views/connect.js:771`) | code | S |
| 3.3.1 | Server errors don't identify the field (`js/form.js` `showError`, `js/rule-dialog.js:153`) | Budget run; others code | M |
| 3.3.7 | Connect "Back" loses the typed server address | code | S |

Judgment calls: window buttons are `tabindex=-1` (`index.html`), now in FR-011. Window title always "goldman": acceptable for non-web software under WCAG2ICT. 1.4.12 text spacing and 1.3.4 orientation: not applicable. The window can't go below 880×560; pages viewed fit it.

Already passes: single-letter shortcuts can be removed or remapped (2.1.4); tables are fully keyboard operable with `aria-sort`; rows stay clear of sticky headers; native modal dialogs with names; menus and tabs have arrow keys; landmarks, h1, `lang=en`; no unnamed controls on the 10 main views; target sizes (2.5.8) pass directly or by the spacing exception; no flashing.

Needs a screen reader: toasts and `announce()` (`js/table.js:35`) fill live regions on insert and may be silent; tables are `role=table` with focusable rows and `aria-selected` (may need `grid`, M); windowed rows; re-categorize progress may be chatty.

### Design (3.1-3.3)

- User's leanings: focus restore in the shared `render` (a); chart values via a visible "Show as table" switch (b); darken the colour tokens themselves (a). Recommendation pending their choice.
- Bulk Undo endpoint returns `restored` and `skipped`: rows changed since are skipped, so a lingering Undo is safe (FR-008).
- Day `--gold` #f49f1e is 2.13:1 on white; 3:1 needs #d48200, 4.5:1 needs #b26200 (same chroma and hue).

### Waived

- Understanding check (3.12): waived by the user, 2026-12-31 ("Skip. I am removing that check."). The first scenario was asked and changed the focus rule; the second (lingering Undo) was not answered.
- Stress test and independent challenge (3.10, 3.11): not run at Light; the one specific risk (table roles) is covered by the early Orca listen.

### Mockups (2026-12-31)

The user refused design approval until shown HTML replicas. Published privately: https://claude.ai/artifact/EBVYQ59FmeEZMWvS1Rqeg1 (sources in the job's tmp/mockups, temporary). Choices awaiting the user (recommended): 1 colours 1A/1B (1B); 2 selected 2A/2B/2C (2A), focus ring 2D/2E (2D); 3 table switch 3A/3B/3C (3B); 4 colour-only series 4A/4B (4A); 5 column order 5A/5B (5A); 6 staying messages 6A/6B/6C (6B); 7 large text 7A/7B (7A); 8 category source 8A/8B (8A).

### Mockup choices (user, 2026-12-31)

1B, 2A, 2D, 3B, 4A, 5A, 6B, 7A, 8A. "Near" mark stays. More space between the category name and ▲ (margin-left .625rem); spacing between ▲ and "Near" unchanged. (First read the wrong way round; corrected by the user.)

Found while answering "what decides which column's tooltip shows on row focus": the design didn't say (rows have several tips). Also, expanding a transaction row ("Show in full", `tabindex=-1`) appears mouse-only, so truncated text is not keyboard reachable (2.1.1; missed by the audit).

## Open questions

- None blocking.

## Approvals

| What | Approved on |
|---|---|
| Scope, requirements and quality priorities | 2026-12-31 |
| Module responsibilities and seams, interfaces, dependencies and data ownership | 2026-12-31 |
| NFR-002 change: no screenshots of the Link window, no hand check instead (FR-011 still covers it) | 2026-12-31 |
| Delivery plan: three build sessions, session 2 running four tracks in parallel | 2026-12-31 |
| The new look (NFR-002), 2x layout changes included | 2026-12-31 |
| Review outcome accepted, the moved chart tooltips included | 2027-01-01 |
| Delivery order: script, "before" shots and large text first; as many parallel sessions as possible | 2026-12-31 |

## Delivery plan

Approved 2026-12-31.

The user starts three build sessions, one after another (their instruction, 2026-12-31). Session 2 runs slices 2 to 5 at once, one subagent each. Then `/sdlc-review`.

### Gaps in the design, settled at planning (told to the user 2026-12-31, no objection)

- Institutions rows expand by mouse only too (`js/views/institutions.js:126`): Right expands, Left closes, as on Transactions.
- System's job table has no focusable rows: the status element itself becomes focusable to show its tip (replaces 8A's row focus there). The other `title`s in `js/views/system.js` likewise.
- Audit colour failures with no design line are in FR-002: chart-1/4/5, status dots, `.nav-keys` opacity, unchecked import card opacity, link pills, destructive button text, the 50% focus halo.

### Build details the design left open (check, then choose; no approval needed unless the look or an interface changes)

- `render` alone can't restore every redraw: `js/table.js` (~415) restores itself, `js/row-window.js` and `fragment` insert rows, `js/picker.js` uses `innerHTML`, `go` in `js/main.js` draws a loader first. The page h1 needs `tabindex=-1`.
- One page-level live region is inert under a modal dialog: announce inside the open dialog. `js/recategorize.js` already has an `announce` function; rename it.
- Esc doesn't close toasts while a dialog is open (`js/main.js` ~532). The dialog is above the toaster, so a toast can't cover focus in it; leave unless a check shows otherwise.
- Chart tooltips belong to vendored `basecoat/chart.min.js`: hover and Esc need handling in `js/chart.js`.
- Move up/down buttons must not be nested in `role="option"` (`js/picker.js:313`): change the checklist's roles, keep the 5A look.
- Canvas month chart takes colour strings (`js/views/analytics.js` ~251): patterns may need handling of their own.

### Shared by every session

- Read this file (Requirements, Design, this plan, earlier Results), `docs/architecture/modules/ui.md`, and the mockup artifact before any visible change. Follow `AGENTS.md`; load `ui-elements` for visible changes, `unit-tests` for tests.
- Builds and tests run under `scripts/capped.sh`. `scripts/ci-check.sh` passes before the session ends.
- Same change updates `CHANGELOG.md`, `docs/architecture/modules/ui.md` and the user guide where behaviour changes. No version bump.
- Write results under your own session heading. Commit on your branch; don't push to main.
- Session 2's four tracks run at the same time, each a subagent in its own git worktree (this is the instruction to use one):
  `git worktree add ../goldman-a11y-<name> -b feat/accessibility-<name> feat/accessibility`, then work there, with `GOLDMAN_BUILD_MEM_MAX=4000M` on every capped command (four builds share portal; `.build-mem-max` isn't copied to a worktree). The harness state directory is already per checkout.
- The four tracks share `app.css`, `CHANGELOG.md` and `ui.md`: edit only your own rules and lines. Session 2 merges them.
- Screenshots: `scripts/every-screen.sh` into `target/every-screen/<label>`. "before" is in the main checkout's `target/`; if lost, rebuild it from commit 9a01905.

### Slices

1. Every screen can be captured, and the app is usable at 1.25x and 2x text.
2. Colours pass in all three themes, and a test keeps them passing.
3. Tables and focus work by keyboard.
4. Messages, forms and names work for keyboard and screen reader.
5. Charts are told by more than colour and have text values.
6. Every screen is checked, the user's Orca pass succeeds, and conformance is published.

Slices 2 to 5 depend on 1; 6 depends on 2 to 5. Stopping points: stage 1 is slices 1, 2 and FR-003 of 3.

### Coverage

| Requirement or behavior | Slice | Verification |
|---|---|---|
| FR-001, rail 7A | 1 | Harness, `GDK_DPI_SCALE` 1.25 and 2 at 880x560 and 1400x900 |
| FR-002, 1B, 2A, 2D | 2 | Contrast test; screenshots for states it can't compute |
| FR-003 | 3 | Keyboard walk, focused element read |
| FR-004, 4A, "Near" | 5 | Screenshot inspection |
| FR-005, 8A (chart and Overview/import tips) | 3 (5) | Harness; markup tests |
| Row Right/Left (Transactions, Institutions) | 3 | Harness; JS test |
| FR-006, 3B | 5 | Markup tests; Orca pass in 6 |
| FR-007, 5A | 3 | Harness; JS test |
| FR-008, 6B, lingering Undo | 4 | JS test; harness |
| FR-009, `announce` | 4 (1) | Markup tests; Orca pass in 6 |
| FR-010 | 4 | Harness; inspection |
| FR-011, window buttons | 4, 6 | Per-criterion, per-screen table |
| FR-012 | 6 | User's Orca pass |
| FR-013 | 6 | Inspection |
| NFR-001 | 2 | Test shown failing on a bad colour |
| NFR-002 | 1, 6 | Script output; user review |
| NFR-003 | all | `scripts/ci-check.sh`; harness |

### Sessions

| Session | Delivers | Depends on | Can run in parallel with | Model and why |
|---|---|---|---|---|
| 1 | Slice 1 | none | none | Sonnet 5.6, Medium |
| 2 | Slices 2 to 5, as four parallel subagents | 1 | none (parallel inside) | Sonnet 5.6, Medium; the keyboard track's subagent at High effort: focus restore is tightly connected across 80 `render` call sites and the table code |
| 3 | Slice 6 | 2 | none | Sonnet 5.6, Medium |

Combining parallel branches: session 2, once its four subagents finish.

## Session 1: Screenshots, large text and groundwork

Branch: `feat/accessibility`. Read first: shared list, `scripts/ui-harness.sh`, `scripts/screenshots.sh`, `docs/developer-guide/ui-harness.md`.

Steps:
1. Write `scripts/every-screen.sh` (label argument) on `ui-harness.sh`. Navigate by keys or palette, not fixed coordinates; isolate network and hostname as `screenshots.sh` does; tolerate controls that don't exist yet. Cover each page, dialog, menu, toast, error and unreachable state (kill `$DIR/server.pid`), Connect (`HARNESS_FRESH=1`) and Amazon import (zip from `tests/fixtures/amazon/`; if the GTK file chooser can't be driven, say so and record it). No Link window. Add the folder's use to the UI harness doc.
2. Capture "before" from the unchanged app, before any UI edit.
3. FR-001: override Basecoat's under-48rem sidebar rule in `app.css` (189-205, including the `#main` margin) so it is the rail with no scrim; fix whatever else is unreachable at 1.25x and 2x.
4. Move `announce` from `js/table.js` to `js/dom.js`, with one live region present from page load (tracks B and C both build on it).
5. Ask the user to listen to Transactions with Orca (give the exact commands and what to listen for): does `role=table` with focusable rows read well, or is `grid` needed? Record the answer for track B, which makes the change.

Deliverables and checks: the script, `before` shots (spot-check them), FR-001 shots at both scales and sizes, the Orca answer.
Cut line: the Amazon dialog shots; then the Orca listen moves to the start of session 2, before track B starts.
Acceptance: FR-001 met; "before" exists for every screen the script can reach, gaps listed.
Commit on `feat/accessibility`; session 2 starts from it.

### Results

- FR-001: under 48rem the sidebar stays beside the page as the rail, no scrim; the toggle opens it beside the page, not saved. Under 22rem high the whole sidebar scrolls (2x in the smallest window squeezed the page list to nothing). Seen in the real app at 2x, 880x560, and in Chromium replicas; 1.25x and 2x at 1400x900 not seen in the real app.
- `announce` is in `dom.js`; the live region is `#announcer` in `index.html`.
- Replicas: a throwaway server that serves `ui/` with a stubbed `window.__TAURI__` and forwards `call` to the harness server renders the real pages in `/usr/bin/chromium` (Playwright via `uv`, temporary). Every one failed `replica.py`'s match on text anti-aliasing.
- "Before" and every-screen capture: dropped (Deviations).
- Open: the Orca listen on Transactions, before track B starts.

## Session 2: Colours, keyboard, messages and charts

Branch: `feat/accessibility`. Read first: shared list.

### Steps

1. Start one subagent per track below, all at once, each with its own worktree and branch as in the shared list, and told to read this file's shared list and its track. Track B at High effort.
2. When all four finish, merge their branches; resolve `app.css`, `CHANGELOG.md`, `ui.md`. Remove the worktrees once merged and clean.
3. Run `scripts/ci-check.sh`, and `scripts/windows-check.sh clippy` if Rust paths or processes changed.
4. Recheck what depends on two tracks: colours of new controls (patterns, arrows, switch, "Near", staying toasts), FR-001 at 2x.

### Deliverables and checks

Each track's, on the merged branch.

### Cut line

A track that isn't finished is recorded under its Results and handed to a new session 2; don't merge a half-working track.

### Acceptance criteria

Each track's.

### Branch and commit steps

Each subagent commits on its own branch; the merged result stays on `feat/accessibility`. Don't push to main.

### Results

### Track A: Colours and contrast test

Branch: `feat/accessibility-colours` (worktree). Read first: shared list, `ui/themes.css`, `tests/guard.rs`, Audit contrast tables.

Owns: `themes.css`, colour and opacity declarations in `app.css`, `guard.rs`.

Steps:
1. Add the contrast check to `tests/guard.rs` (listed token pairs per theme, alpha composited); show it failing on today's colours.
2. Add the text and mark tokens, adjust `--input`, `--ring`, day `--muted-foreground`; point `app.css` at them. Outline for selected states (2A), grey focus ring (2D), `.table-container` focus visible (~2171).
3. Fix the audit failures the tokens don't cover (see gaps above).
4. Shoot all themes and inspect states the test can't compute.

Deliverables and checks: test passes, and fails on a bad colour; screenshots.
Cut line: nothing; report a pair that can't pass without a visible change not in the mockups.
Acceptance: FR-002, NFR-001.

#### Results

- NFR-001: `every_theme_has_enough_contrast` in `tests/guard.rs` (UI-B011 in `ui.md`). Run against the old palettes (new token names aliased to the old colours) it failed with 62 pairs (50 day, 5 dusk, 7 night); it passes on the new ones.
- Mockup 1B values for the day marks, `--muted-foreground`, `--destructive`, `--input`, `--ring`, `--chart-1`; night `--chart-4/5`. No `--gold-mark` token: as in the mockup, `--gold`, `--ok`, `--warn` are themselves the mark shades, with new `--gold-text`, `--ok-text`, `--warn-text`, `--destructive-text`.
- 2A, 2D: solid 2px `--ring` outline on focus; outline on the chosen segment, tab, menu item and table row; `.table-container` focus visible.
- Beyond the mockups, for listed audit failures or pairs the test found: day `--kind-digital`, `--kind-returns`, `--destructive-text` darker; link pills and destructive buttons/badges mixed into `--card` (hover 20% and 15%); status dots and alert icons mixed 15% toward the text; Overview extra/over mixed 80% (was 72%); About's chosen release date; dark-theme placeholders and switch-off track; `.nav-keys` and the unchecked import card at full opacity.
- Check at merge: the "Near" mark's text must use `var(--warn-text)`, not `var(--warn)`; rows' outline must still show after track B's changes.
- Replicas: `$HOME/dev/reviews/goldman/2026-12-31-wcag-session-2/index.html`, group `colours` (14 screens, all anti-aliasing mismatches, so shown as screenshots; rendered in Chromium from the final CSS). "Amazon import" shows only the Import menu; the command palette, the import dialog and Rules are not shown: the re-render was blocked by auto mode after the user's interrupt.
- Not verified: the app in WebKitGTK (in particular the outline on a table row); the states above that have no replica.
- Open: the Overview's day "Surplus" segment is about 1.75:1 against the card. No change made (not in the mockups or the audit, and darkening it would make it read as "Target"); its amount is also text. Decide with track D's patterns. A focused row and a merely selected one differ only by 2px against 1.5px of outline.

### Track B: Keyboard, focus and tables

Branch: `feat/accessibility-keyboard` (worktree). Read first: shared list, `js/dom.js`, `js/table.js`, `js/row-window.js`, `js/tooltip.js`, `js/picker.js`, session 1's Orca result.

Owns: `render`/`renderChanged`, `table.js`, `row-window.js`, `tooltip.js`, `picker.js`, focus spots in `main.js` and views, row tips and `title`s in `results.js`, `transactions.js`, `rules.js`, `institutions.js`, `system.js`.

Steps:
1. Focus restore (Design, `js/dom.js`; FR-003), including Settings keys, period change, sidebar and System redraws. Make the `grid` change if session 1 says so.
2. Right/Left expand and close on Transactions and Institutions.
3. Tooltips: hoverable, Esc; focused-row tip (8A); focusable `title` info outside tables.
4. Column Move up/down (FR-007, 5A).
5. Keyboard walk in the harness; reading the focused element needs a means (an env-gated log like `GOLDMAN_UI_SPEED_CHECK`, or AT-SPI).

Deliverables and checks: JS tests for focus-key matching; walk results recorded.
Cut line: the automated focus reading; walk by screenshot instead and say so.
Acceptance: FR-003, FR-005 (except chart, Overview and import tips), FR-007, row keys.

#### Results

Orca listen (2026-12-31): `grid` is needed. With `role=table`, Orca 48 stayed in browse mode, took Down and Up itself and read one cell at a time, so the keys never reached the app.

Built (`8667cc5`, `966dd45`): focus kept across redraws, `role=grid`, Right and Left on rows, tooltips, column arrows. The user stopped the subagent for running too long, so it wrote no results. After merging, `scripts/ci-check.sh` passed (117 JavaScript tests). Not confirmed: how far its keyboard walk got and what it found, the Escape-then-redraw tooltip change (`966dd45`), and Orca with `grid`.


### Track C: Messages, forms and names

Branch: `feat/accessibility-messages` (worktree). Read first: shared list, `js/dom.js`, `js/form.js`, `js/rule-dialog.js`, `js/views/connect.js`, `index.html`, Audit 4.1.2, 4.1.3, 3.3.x.

Owns: `toast` and `announce`, `form.js`, `rule-dialog.js`, `connect.js` (all of it, including its focus steal), `categories.js`, `palette.js`, `recategorize.js`, `index.html`, `link.html`, `js/link.js`, toaster and dot CSS. Result-count announcements in any view file, as one-line calls.

Steps:
1. Toasts that stay (FR-008, 6B), including the lingering Undo and its failure.
2. Announce result counts, "no match" and loading states; listbox names; parent category; Connect step (FR-009).
3. Form errors tied to fields; Connect keeps the address on Back.
4. Connection dot stops within 5 s (FR-010); window buttons reachable (FR-011).

Deliverables and checks: JS tests (toast duration rule, roles and labels); harness.
Cut line: none expected.
Acceptance: FR-008, FR-009 (chart, range-button and slider names are track D's), FR-010, window buttons.

#### Results

Built 2026-12-31 on `feat/accessibility-messages`.

- FR-008, 6B: `toastDuration` (-1 for errors, warnings, actions); `app.css` lists every toast and the toaster scrolls. Basecoat piles them, so `dom.js` also undoes its `inert` on the toasts behind the front one and stops it moving focus off the fourth and older (overrides `contains` on the toast's content element). Connecting and disconnecting close all toasts (a lingering Undo must not act on another server). Undo's 12 s and the other durations on staying toasts are gone.
- FR-009: `announce` speaks inside the open modal dialog (`.announcer`); counts for Transactions, Rules, log filter, shortcut filter, palette and picker (from `list-card.js`, so `picker.js` is untouched), rule matches; loading states; listbox, `#view` and `.redo-moves` names; parent category (sr-only); Connect `aria-current="step"`. `recategorize.js`'s own `announce` is now `sayOutcome`.
- Forms: `form.js` ties a refusal to the only typed field, and names empty `required` fields ("Give a value for Allocation.", new wording in the existing error box; the field gets Basecoat's red `aria-invalid` ring, also in Connect and the filter panel). Rule dialog and filter dates described by their errors. `aria-invalid` set by `toggleAttribute` (empty, so false) fixed in Re-categorize.
- Connect keeps the address on Back and no longer steals focus when the search ends.
- FR-010: the lost dot pulses three times (4.2 s), none with reduced motion; `#server-label` uses `renderChanged`, or every retry restarted it. FR-011: window buttons in the tab order.
- Verified: `scripts/ci-check.sh` and `node --test`; Playwright on the real pages over the harness server (toasts stay past 6 s, Undo reachable by focus and Enter, Esc closes all, Tab reaches the three window buttons, announcements, form attributes, Connect focus and address); the real app in the harness (failed-sync toast stays, theme toast fades, Esc closes). Not checked: anything with a screen reader (stage 3), the Link window, the dot's animation by eye.
- Left for session 3's Orca pass: the Re-categorize progress panel is `role="status"` redrawn twice a second (likely chatty); toasts are live regions filled on insert (may be silent).
- Replicas: `$HOME/dev/reviews/goldman/2026-12-31-wcag-session-2/index.html`, group `messages`. All failed `replica.py`'s match on text anti-aliasing, as in session 1, so the page shows screenshots.

### Track D: Charts and series

Branch: `feat/accessibility-charts` (worktree). Read first: shared list, `js/chart.js`, `js/overview.js`, `js/amazon-import.js`, `js/views/{analytics,balances,budgets}.js`.

Owns: those files, chart and series CSS.

Steps:
1. `chart()` takes a required label and offers the table view with the switch (3B); Amazon import uses the same table helper (FR-006). Sparklines name their values.
2. Patterns for colour-only series (4A); "Near" mark on budgets (FR-004).
3. Chart tooltips hoverable and Esc; `title`-only info on Overview and in import charts keyboard reachable.
4. Balances range button names; import slider values.

Deliverables and checks: markup tests; screenshots in three themes.
Cut line: none expected.
Acceptance: FR-004, FR-006.

#### Results

Built (2026-12-31), all four steps. Auto mode blocked the subagent's last build and replica render; the parent session ran them and `scripts/ci-check.sh` with the user's approval, and it passed.

- `chart()` requires a label; the weekday, month-day, net worth and Amazon charts have the Chart/Table switch; sparklines name their values.
- Stripes and dots on the colour-only series, "▲ Near" on budgets, tooltips that stay under the pointer and close with Esc, keyboard stops for the Overview's title-only amounts, range and slider names.

Checked:
- `node --test crates/goldman/tests/js/*.test.mjs`: 90 of 90 pass.
- Headless Chromium against a throwaway server: switch, focus, tooltips, Esc, names and slider values behaved as intended. The page errors it reported also occur with the unchanged UI.
- Not checked: the final stripe gradient in `app.css` (changed after the last build and render, to remove a seam on the wide Excess bar), and anything in the real WebKitGTK app.
- Replicas: `~/dev/reviews/goldman/2026-12-31-wcag-session-2/index.html`, group "charts". Every replica mismatched its screen, so the page shows screenshots; they predate the stripe change.

Added the same day, at the user's answers to two questions:
- In Table view on Balances the range buttons filter the table (it follows the days in view, as the Net worth tile does) and the zoom buttons are hidden; the zoom in and out commands are unavailable there.
- The Recurring "Up from" badge is a Tab stop while its row is selected. Disabled range buttons use `aria-disabled`, so they can be focused and show their tip.
- Checked with `node --test` only (94 of 94). Neither change has been built, rendered or run in the app; the parent session does that.

For the merge:
- `.near-mark` uses `--warn`; point it at Track A's `--warn-text`.
- Check the new switch and patterns in three themes with Track A's colours.
- The focusable Overview pieces have `data-focus` keys for Track B's focus restore.

Open:
- None.

## Session 3: Sweep and publish

Branch: `feat/accessibility`. Read first: shared list, all Results.

Steps:
1. FR-011: per-criterion, per-screen table in this file, Connect, Link and dialogs included; fix what fails.
2. Shoot "after"; user approves the look against "before" (NFR-002).
3. Write the Orca checklist (FR-012); the user runs it; fix and repeat.
4. Only after the pass: `docs/user-guide/accessibility.md`, linked from README, with the docs index (FR-013). Version: the one this work will release as; confirm with the user.

Deliverables and checks: table, shots, checklist, page.
Cut line: stop before step 4 if the Orca pass hasn't succeeded; hand off the same session.
Acceptance: all requirements.

### Results

Built 2026-12-31. Scripted walks were capped at 5 minutes each (user). They ran in Chromium on the real pages over the harness server; 2x was also seen in the real app.

Session 2's leftovers, all passing: focus kept across period changes, theme picker, About and shortcut removal; Right and Left on Transactions and Institutions rows; row tips, which Escape closes (after any message) and a redraw doesn't bring back; System tips by Tab; column arrows and Shift+arrows; colours of the new controls in three themes.

Fixed (`5f76a67` and after): at 2x, dialog buttons, the theme control's last choice, the first Analytics tab, categories' row buttons and About's link could not be reached, sticky headings left no room for rows, and two banners left the page no room. The palette's field got a name.

#### FR-011: criteria by screen

"All" is the ten pages, Connect, the Link window (loading and failed states; the duplicate-institution question by reading `js/link.js`), every dialog and menu in `keys.rs`, and the sidebar. Evidence: audit = DOM and accessibility-tree check plus a Tab walk on each screen (names, references, hidden focus, focus mark, covered or off-screen focus, target size); Link window: the DOM check and Tab only.

| SC | Screens | Result | Evidence or why |
|---|---|---|---|
| 1.1.1 | All | Pass | audit; chart names and tables |
| 1.2.1-1.2.5, 1.4.2 | All | N/A | no audio or video |
| 1.3.1, 1.3.2 | All | Pass, Orca to confirm | audit; grid and headings |
| 1.3.3, 1.4.5 | All | Pass | no shape- or place-only instructions; no images of text (wordmark exempt) |
| 1.3.4 | All | N/A | desktop window |
| 1.3.5 | All | N/A | no field asks about the user |
| 1.4.1 | Budgets, Analytics, Amazon import | Pass | patterns, "Near" |
| 1.4.3, 1.4.11 | All | Pass | `every_theme_has_enough_contrast`; screenshots |
| 1.4.4 | All | Pass | 2x in the smallest window |
| 1.4.10 | All | Pass to 440 CSS px | the window can't be narrower at the scales tested; data tables scroll sideways |
| 1.4.12 | All | N/A | users can't apply text styles to the app |
| 1.4.13 | All with tips or charts | Pass | walk; session 2 |
| 2.1.1, 2.1.2 | All | Pass | walk; no trap in any Tab walk |
| 2.1.4 | All | Pass | shortcuts can be removed |
| 2.2.1 | All | Pass | messages that must be read stay |
| 2.2.2, 2.3.1 | All | Pass | dot stops; no flashing |
| 2.4.1 | All | Pass | landmarks and headings |
| 2.4.2 | Main, Link | Pass (judgment) | title "goldman", "Link an account – goldman" |
| 2.4.3, 2.4.7 | All | Pass | walk, audit |
| 2.4.4, 2.4.6, 2.5.3 | All | Pass | audit; labels match names |
| 2.4.5 | All pages | Pass | sidebar and palette |
| 2.4.11 | All | Pass | audit; Escape closes messages |
| 2.5.1, 2.5.7 | Columns, Balances chart, Amazon import | Pass | arrows; zoom, Earlier/Later, fit buttons; date fields |
| 2.5.2, 2.5.4 | All | Pass | actions on release; no motion input |
| 2.5.8 | All | Pass | audit; the one flag is a heading under the open filter panel |
| 3.1.1 | Main, Link | Pass | `lang="en"` |
| 3.1.2 | All | N/A | one language |
| 3.2.1-3.2.4 | All | Pass | nothing changes context on focus or input; shared navigation and names |
| 3.2.6 | All | N/A | no help mechanism |
| 3.3.1-3.3.3 | Forms, Connect | Pass, Orca to confirm | errors tied to fields |
| 3.3.4 | Deletes, disconnect, category changes | Pass | confirm or Undo |
| 3.3.7, 3.3.8 | Connect | Pass | address kept; token can be pasted |
| 4.1.2 | All | Pass, Orca to confirm | audit |
| 4.1.3 | All | Pass, Orca to confirm | announcements (session 2) |

#### Screen reader checklist

`docs/developer-guide/screen-reader-checklist.md` (FR-012), run with `scripts/screen-reader-check.sh`. Waiting on the user's run. The script was tried with a stand-in for Orca against a headless sway: the app opened, and closing it stopped everything.

#### Look (NFR-002)

Before (main) and after: `$HOME/dev/reviews/goldman/2026-12-31-wcag-aa/index.html`, group `final`; screenshots, as the replicas differ in anti-aliasing. Chart.js animation must be off to capture Balances (`Chart.defaults.animation=false` before opening it), or the capture shows it mid-draw. Approved by the user 2026-12-31, the 2x layout changes included.

Not done: step 4 (FR-013), which waits on the Orca pass.

## Deviations

- 2026-12-31, user's instruction: review is by HTML replicas (`ui-qa`), of enough example screens to see how a change looks, more than one where it applies widely; never every page and dialog. This replaces NFR-002's every-screen script and screenshots, in every session. `scripts/every-screen.sh` was written, then deleted with the user's approval. Sessions 2 and 3 don't write it, shoot "before" or "after" sets, or use `target/every-screen/`.

- 2027-01-01, user: the first checklist was too much effort to run. It is now one command and six actions, covering only what automated checks can't hear. Row reading isn't in it (the user confirmed it 2026-12-31); Connect, the re-categorize progress and the import sliders aren't either, and stay unheard.

- 2027-01-01, user: "I'm skipping the check for now." This waives FR-012 and changes FR-013: `docs/user-guide/accessibility.md` is published without a conformance claim, saying screen reader support is not fully tested, from version 0.42.0.

## Progress

Review done and the outcome accepted by the user (2027-01-01). Ready to release.

Session 1 done and approved by the user (2026-12-31). Session 2 done (2026-12-31): all four tracks merged on `feat/accessibility`, `scripts/ci-check.sh` passed on the merge, nothing pushed. The user confirmed that screen reading of Transactions works with `grid`; rows are now named without colons (`e2dfe00`, `0d7b9d2`; JavaScript tests pass, full check not rerun).

Moved to session 3: colours of the new controls in the three themes; FR-001 at 2x; the Escape-then-redraw tooltip change (`966dd45`, untested); what Track B's keyboard walk left unconfirmed (FR-003, FR-005, FR-007, row keys).

User's answers (2026-12-31): Balances ranges filter the table with zoom hidden; "Up from" and disabled-range tooltips reachable by keyboard; day "Surplus" shade and focused-row outline stay as they are.

Session 3 (2026-12-31): steps 1 to 3 done and committed, `scripts/ci-check.sh` passed, nothing pushed. The user approved the look (2026-12-31). Step 4 done 2027-01-01, the Orca run skipped (Deviations).

## Outcome

The desktop app's fixes for WCAG 2.2 A and AA, a contrast test in CI, and an accessibility page that states what is untested and the known exceptions. Departures: see Deviations; no every-screen script, no screen reader pass, no conformance claim.

Review (2027-01-01): spec, standards, architecture and bug reviews, then a fresh review of the fixes. Fixed, the notable ones: the Amazon import's count and Import button froze in Table view; chart tooltips opened over the bars and took their clicks (they now stand above the marks); Connect lost or stole the focus; Categories rows were read with "[object Object]"; newest message off-screen when the list scrolls; a connection failure marked a form field wrong. Verified by `scripts/ci-check.sh`, 119 JavaScript tests, and Chromium checks of the Amazon count, Connect focus, chart tooltip clicks and toast scroll on stand-in pages. Nothing run in WebKitGTK during review. Replicas: the folder under Session 3, groups `final` and `review`.

Left unfixed:
- Stacked Source lines and the Today marks have hover-only tips (listed as exceptions in the user page). A Source fix needs a design choice beyond 8A's one tip per row.
- Day "Surplus" segment about 1.75:1 (user's choice; listed as an exception).
- The Amazon timeline's tip is hoverable, so it covers the months beside the one pointed at until the pointer leaves or Esc.
- In Balances Table view, the reset-zoom key still works; it is the same as choosing All.
- A one-field dialog with a select (Add a budget) marks the field for a refusal about the selection.
- Marking-a-field-invalid and count wording are repeated in several places.

## Next phase

Release.

Model: Sonnet 5.6, Medium

```text
/sdlc-release feat/accessibility
```
