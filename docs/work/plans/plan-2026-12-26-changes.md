---
Status: Done
Date: 2026-12-26
Request: "../../requests/2026-12-26-changes.md"
---

# 007: Plan for the 2026-12-26 changes

The request is [007-changes-2026-12-26.md](../../requests/2026-12-26-changes.md). This plan was checked
against the code at `b73edbc` (version 0.31.0). It is one branch (`feat/ui-changes-007`) and
one release (0.32.0), small enough for one session.

Paths below are relative to `crates/goldman/` unless they start with `docs/` or `scripts/`.

## Decisions

- First-time merchants get **their own tab** on Analytics.
- With that moved out, the old Anomalies tab holds only the period's largest purchases and
  nothing anomalous, so it is renamed **Largest purchases**.
- "Nx typical" is removed entirely: detection, data, API fields, column, tests, and docs. No
  compatibility with older apps is kept for it.
- Settings and About are two buttons on one row in the sidebar's button group, with Commands
  and Sync, above the theme picker and connection status.
- The Banks page becomes Institutions throughout, including its command ids
  (`institutions.*`, `view.institutions`): they are not all banks.
- Row buttons on Budgets and Institutions are always visible.

## Order of work

Six commits, in this order. The command rename and the anomaly change are the ones that touch Rust.

### 1. Sidebar (`ui/js/main.js`, `ui/index.html`, `ui/app.css`, `ui/themes.css`)

- **Version under the title:** stack the two parts of `.app-name` (`small` as a block, tight
  line height). The collapsed rail already hides the whole span.
- **Blue production pill:** `drawChrome()` gives it `data-variant="destructive"`. Use a class
  of its own colored from `--link-hue`, which each theme already defines as blue. Check the
  text contrast in day, dusk, and night. Sandbox stays as it is.
- **Nav groups:** `NAV` becomes one list of groups, Money = budgets, transactions, analytics,
  balances, alerts, categories, rules, institutions. The "Plaid" and "goldman" groups go.
- **Settings and About buttons:** inside `.foot-actions`, a row under Commands and Sync,
  split in two, styled like them (outline, small, icon and name), with `aria-current` on the
  open one. Their keys go in the tooltip: half the sidebar can't hold icon, name, and keys.
  Collapsed, they stack as icons like the others.
- **Keep next/previous page working:** `PAGES` is `NAV` flattened, so append `settings` and
  `about` to it, or Ctrl+PageDown will skip them.

### 2. Institutions (`ui/js/views/banks.js`, renamed `institutions.js`)

- **Rename through and through:** the file, view id, title, `VIEWS`, `NAV`, `NEEDS_SERVER`,
  CSS classes and element ids, and in `src/ui/keys.rs` the scope, the ids
  (`view.institutions`, `institutions.link`, `.fix`, `.remove`, `.sort`, `.sort.reverse`),
  and titles. Default keys don't change. Update `tests/unit/ui/keys.rs`.
- **Old bindings:** no aliases. A `keybindings.toml` that names `banks.*` gets the existing
  "no command is called" warning. This machine's has none.
- **Wording:** every "bank" the app says about a linked institution becomes "institution":
  this page, the attention banner and Sync toasts in `main.js`, About's sync summaries and
  counts, and the message in `src/cli/link.rs` (with `tests/unit/cli/link.rs`). Grep
  `ui/js` for `bank` to sweep. Account kinds ("bank and investment accounts") and the Link
  window's OAuth title really mean banks and stay.
- **Width:** `page wide` becomes `page` (56rem, as Settings and About).
- **Row buttons:** a `fixed: true` column with "Fix login" and "Remove", marked
  `data-row-stop`. Remove the actions footer, `drawActions()`, and the `select` hook. The
  status explanation the footer showed is already the badge's tooltip.
- At 56rem the five columns are tight. Truncate the accounts column first (`min-width:
  19rem` now), with full names in tooltips; only then make the buttons icons with
  `aria-label` and `title`.

### 3. Budgets (`ui/js/views/budgets.js`)

- **Add a budget** moves to a header row at the top of the table card, right-aligned. The
  footer goes. The empty state keeps its button.
- **Edit cap and Transactions** become a `fixed: true` column of row buttons marked
  `data-row-stop`. The `E` key and Enter still act on the selected row.

#### Row buttons act on their own row (sections 2 and 3)

`table.js` ignores clicks on buttons, so clicking a row's button does **not** select that
row. Calling the existing `remove(this.table.selected())` from it would remove a different
institution. So:

- The handler looks up the item by the key of the button's own `<tr>` and passes that item
  to the action. It never reads the selection.
- It also calls `selectKey()`, so the highlight matches what is being acted on.
- If no row has that key any more (a refresh in between), it does nothing.
- One delegated listener on the table's container, which survives a redraw on sort.
- The Remove confirmation keeps naming the institution.

Keyboard commands (`F`, `Delete`, `E`, Enter) still act on the selected row.

### 4. Transactions, Balances, Settings, About

**Transactions width** (`ui/app.css`, `ui/js/views/transactions.js`): `.transactions-page`
has `max-width: 88rem` and `min-width: max-content`; the other Money pages are 72rem. Set
72rem and remove the `min-width` that lets the table push past it. Truncate gracefully:

- Date, Amount, the checkbox, and the actions button are never cut.
- Description gives up width first and may give up the most; both its lines end in an
  ellipsis.
- Account and the two category columns get smaller caps and end in an ellipsis after that.
- Every cut value shows in full in a tooltip.
- If it is still too tight, the link pill shrinks to its icon and count (with a label for
  screen readers).
- Headings wrap between words; nothing is cut mid-glyph or overlaps.

**Expanding a row** (same files):

- A small arrow button sits at the end of each Description cell, pointing right when the row
  is collapsed and down when it is expanded, with `aria-expanded` and a label.
- Expanding wraps everything cut in that row (description, its second line, account,
  categories) so it reads in full. Collapsing puts the ellipses back.
- Any number of rows can be open. Keep their ids in the view, so they stay open through a
  sort, a refresh, and reordered columns.
- The button acts on its own row, as in "Row buttons act on their own row" above: it takes
  the id from its `<tr>`, selects that row, and doesn't check it.
- It is marked `data-row-stop`, so Tab reaches it on the selected row. Enter on it toggles
  the row and doesn't run the row's main action.

Don't add `overflow-x` to the card: it would break the sticky table headings. Check with long
names, expanded and collapsed rows, checked rows (the bulk bar), stacked rows, and reordered
columns.

**Balances** (`ui/js/views/balances.js`):
- Remove the paragraph under "Net worth over time" and the `.hint` under the chart.
- Give the accounts card a header, "Overview", and remove its footer.

**Settings** (`ui/js/views/settings.js`):
- Remove the Appearance subtitle, **and the code at the end of `saveHours()` that rewrites
  it**, which would otherwise throw on every save.
- Server card: remove "Saved in …" and add a `Config` row to the facts list. Show it when
  not connected too.
- Remove the Keyboard shortcuts subtitle. The capture box's "Press keys…" becomes
  "Press keys or chord, ESC to cancel...". The "… then…" state after a first stroke stays.

**About** (`ui/js/views/about.js`, `ui/app.css`):
- Remove "Personal finance on a home server." and the `.about-brand > p` rule.
- Drop the API row. Client reads `0.32.0 (API v1)` from `state`; Server reads the same from
  `/about`, keeping the "Differs from the client" chip, or "—" when not connected.
- Card title "Banks" becomes "Institutions" (with its column and count).
- **The gap:** the name column takes all the width the fixed time and status columns leave.
  Size the name and time columns to their content and let Status take the rest, with a
  `max-width` on the name so a long one still ellipsizes.

### 5. Analytics layout (`ui/js/views/analytics.js`)

- **Overview:** remove the "Where the … is heading" card, `projection()`, and the CSS only it
  used (`.projection`, `dl.sum .total`). The "Projected" figure in the strip above stays, so
  the server still computes the projection.
- **Trends:** order becomes Fixed/variable/discretionary and Year over year (side by side),
  then the bar chart, Categories, and Month by month.
- **Spending:** order becomes By day of the week, By day of the month, By category, Top
  merchants.

### 6. Anomalies and the new tab

- `src/domain/insights.rs`: remove `ANOMALY_RATIO`, `Anomaly::typical`, `Anomaly::ratio`,
  and the per-category medians in `anomalies()`. `flagged()` is `first_time`. Keep the top-15
  rule and keeping smaller first-time rows. `flag()` has one possible value left, so remove
  it and the `flag` field in `src/server/api/analytics.rs`; the UI needs only `first_time`.
- `analytics.js`: two tabs.
  - **Largest purchases** (was Anomalies): the first 15 rows; no flag or "Usual" column.
  - **First-time merchants** (new, after it): the rows with `first_time`, with the subtitle
    "$100 or more at a merchant not paid before." and an empty message.
- Update the file's opening comment ("five views" becomes six). The tab commands walk `TABS`,
  so they need no change.
- Tests: in `tests/unit/domain/insights.rs`, replace the ratio test with one showing that a
  purchase far above its category's usual size is **not** flagged, and rework the small
  flagged row in the ordering test to be a first-time merchant. Update
  `tests/unit/server/api.rs` and `tests/golden/domain.rs`'s snapshot shape.
- `tests/fixtures/fixture-db/expected.json`: edit by hand, only in the `anomalies` arrays
  (drop the typical, ratio, and flag entries). Any other golden difference is a bug.

## Docs

`docs/user-guide.md`, in the same commits: the sidebar row (version, groups, bottom buttons,
blue `production`), Budgets' buttons, the Overview, Largest purchases, and First-time
merchants descriptions, the Transactions row arrow, "The Banks view" (heading, contents link, links to it, row buttons), the About row, and the keys
tables. Grep `docs/developer-guide.md` for the same names. The repo has no CHANGELOG.

## Checking it

1. `scripts/capped.sh cargo build --locked`, then `scripts/ui-harness.sh start production`
   (the harness does not build, and the UI is embedded in the binary).
2. Screenshot every changed page and **look at each one**: day, dusk, and night for the
   pill; a narrow window for Transactions, Institutions, and the sidebar; the sidebar
   collapsed; About and Settings with no server.
3. Row buttons: with row A selected, click Remove on row B; the dialog must name B. Cancel,
   repeat after sorting, then confirm once (sandbox) and check that only B is gone. Do the
   same for Edit cap. This needs two linked institutions: add one with `HARNESS_SQL` or
   through sandbox Link, and say so if neither works.
4. Ctrl+PageDown reaches Settings and About; saving Auto hours works.
5. `scripts/capped.sh scripts/ci-check.sh`.

## Release

Follow the `git-release` skill: merge to main, bump to 0.32.0 (`Cargo.toml`, `Cargo.lock`),
check that `ssh-add -l` lists the `github-1npo` key, `git push`, then watch with
`scripts/ci-watch.sh` and report the result.
