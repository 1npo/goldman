---
Status: Done
Level: Light
Plan: Not needed, one session
Date: 2026-12-29
Work branch: fix/actions-button
Request: "Fix the checked-row buttons on Transactions and the gap in the Connected clients table"
---

# Actions button and client table spacing

## Summary

In 0.39.0, checking a row on Transactions squeezes the search box or adds a line of buttons that
pushes the table down, so a second click can select every row. On System, the Device column takes
all the spare width. This replaces the buttons with one **Actions** menu and spreads the width.

## Outcome

Built on `fix/actions-button`: Transactions has one **Actions** menu
(`ui/js/views/actions-menu.js`), and Connected clients is a grid whose columns share the spare
width. The requirements were checked in the UI harness, and `scripts/ci-check.sh` passes.

Departures:

- `Requests`, being right-aligned, takes no share of the spare width.
- A long device name is cut with "…" (the whole name is in its tooltip), and in the narrow card
  the "You" tag, the version and the date and time go on a second line. Cells that wrap by
  chance leave uneven gaps.
- With rows checked, closing the menu with Escape puts the focus on the table, not on **Actions**,
  so a second Escape clears the checks.

Review found the gaps unequal, a 1 px shift on checking every row, and focus lost after a
shortcut with the menu open; these and smaller findings are fixed. Accepted as they are:

- The menu repeats some of the filter panel's open and close code and CSS.
- After a click on the menu's padding, an unused key leaves the focus on the table with the menu
  open.

Not tried: Windows and macOS web views, a screen reader, a shortcut rebound to a modified
Enter, arrow, Home or End. The ticked box that was not counted did not reproduce.

## Scope

- The Transactions search row and what can be done with checked rows.
- Column widths in System's Connected clients table.

## Out of scope

- The duplicate device entry in Connected clients after an upgrade.
- Releasing the fix.

## Requirements

Replaces FR-008 and FR-043 of [the 0.39.0 design](plan-2026-12-28-changes.md).

| ID | Requirement | Verified by |
|---|---|---|
| FR-001 | The search row is Search, Filter, Columns and **Actions**, on one line. **Actions** replaces **Re-categorize…** and the checked-row buttons | Seen at 880, 936 and 1400 px |
| FR-002 | Checking or unchecking rows moves and resizes nothing. The number checked shows on **Actions**, in space kept for it | Screenshots with none, one and all checked, compared |
| FR-003 | **Actions** opens a menu under the button. With nothing checked it holds **Re-categorize…** (by date). With rows checked it holds the actions that apply to them, as today, then **Re-categorize…** (those rows) and **Clear selection**, each with its shortcut | Each kind of row tried |
| FR-004 | The menu works by mouse and keyboard: Enter or Space opens it, ↑ and ↓ move, Enter runs, Esc or a click outside closes it and keeps the selection. Existing shortcuts are unchanged | Each way tried |
| FR-005 | In Connected clients, the space between neighbouring columns is equal, and no column takes all the spare width | Screenshots at both card widths, with short and long device names |

## Quality attribute priorities

1. Nothing moves under the pointer.
2. Every action stays reachable.
3. The least new code.

## Design

### Modules and interfaces

All in `ui`. No module, dependency, data, HTTP API, CLI or config changes, and no new or renamed
command, so saved keyboard shortcuts keep working.

- The menu is new, small and used only by this page.
- The table still reports checked rows to the page through `check(rows)`.

### Failures and trust

Nothing new: the menu runs the same commands the buttons ran.

### Testing

The app's JavaScript has no automated tests. Each requirement is checked in `scripts/ui-harness.sh`
with sample data. The user guide's Transactions section and the screenshots are updated.

## Alternatives considered

- **Buttons replacing the search row**, and **a floating bar**: you rejected both.

## Decisions

- **One menu button:** nothing has to move, at the cost of a second click.
- **"all N loaded"** after the count is dropped; the count alone shows on the button.

## Approvals

| What | Approved on |
|---|---|
| Scope and requirements | 2026-12-29 |
| Module responsibilities and seams, interfaces, dependencies and data ownership | 2026-12-29 |
| Understanding check waived | 2026-12-29 |
| Review fixes, including the cut device names and where Escape puts the focus | 2026-12-30 |

## Open questions

None block the handoff. One of your screenshots shows a ticked box that the page did not count as
selected. It has not been reproduced; Build tries again and reports the result.

## Notes

- Toolbar: `ui/js/views/transactions.js` `drawShell`, `drawCheckedActions` (about 455-572);
  `.checked-actions` and `.transactions-page .search` in `ui/app.css` (about 2645-2680).
- The count badge: follow `#filter-count`. An anchored panel already exists: the filter panel.
- Re-categorize runs `transactions.bulk-recategorize` with rows checked, else `classify.reclassify`.
- Esc order: toasts, then the menu, then clearing checks (`ui/js/main.js` about 531).
- Only Transactions uses `multiSelect`.
- Client widths: `.about-clients` in `ui/app.css` (about 1335-1356), fixed rem widths under
  `table-layout: fixed`, so Device takes the rest. Markup: `views/system.js` `clients()`.
  Auto table layout shares spare width by content, not equally; FR-005 asks for equal gaps.
- Docs: USER_GUIDE.md lines 739-763; comments at `transactions.js:1-8`, `536-540`.
- Ticked-box bug: no path found by reading (click, Shift+click, Space, redraw, windowing all set
  the box from `table.checked`). Reproduce by comparing `table.checked` with `[data-check]:checked`.

## Progress

Built, FR-001 to FR-005. User guide and `docs/images/transactions.png` updated.

- Checked in `scripts/ui-harness.sh` with `scripts/sample-data.sql`: toolbar at 880, 936, 1400;
  none, one, several and all checked; plain, linked, covering, PayPal and refund rows; Enter,
  Space, ↑, ↓, Esc, Tab, outside click, a shortcut with the menu open.
- Clients: short and long device names at 936 and 1400. `justify-content: space-between` did not
  spread the table's grid in WebKitGTK; the default stretch of `auto` tracks does.
- Ticked box: tried click then Space, double click, Shift+click, press and drag off. Boxes and
  count agreed each time.
- Harness: wait about 3 s after a scroll before clicking, and use a tall window to see the whole
  System page.
- Not tried: Windows and macOS web views, a screen reader.

Review (2026-12-30): findings fixed (design.md, Outcome). Clients checked with a long device
name at window widths 880, 936, 1140, 1160 and 1400. The even spacing holds only
while every cell fits its intended lines, so new client cells must not wrap by chance.

## Next phase

Released as 0.39.1. No further prompt.
