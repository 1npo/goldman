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

## Next phase

Read first: design.md, this file, AGENTS.md, the ui-elements skill.
Goal: build FR-001 to FR-005, with the user guide and screenshots in step.
Current state: branch `fix/actions-button`, design committed, no code changed.
Verification: screenshots from `scripts/ui-harness.sh` for each requirement; `scripts/capped.sh scripts/ci-check.sh`.
Open issues: the unreproduced ticked box (see Notes); not blocking.

Priming prompt:

Model: Sonnet 5.6, Medium (a contained UI change)

```text
/sdlc-build docs/work/2026-12-29-actions-button/design.md
```
