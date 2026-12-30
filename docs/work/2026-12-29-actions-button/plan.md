# Actions button and client table spacing: plan

Design: [design.md](design.md)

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

Read first: design.md.
Goal: release the branch.
Current state: branch `fix/actions-button`, reviewed, committed, not merged or pushed.
Verification: `scripts/capped.sh scripts/ci-check.sh`.
Open issues: none blocking.

Priming prompt:

Model: Sonnet 5.6, Medium (a routine release)

```text
/sdlc-release fix/actions-button
```
