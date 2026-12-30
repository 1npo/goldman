---
Status: Done
Date: 2026-12-20
Request: "Page navigation keys, sidebar hints, bulk edit, rules and re-categorizing in the client, About page"
---

# 006: Page navigation keys, sidebar hints, bulk edit, rules and re-categorizing in the client, About page

Requested 2026-12-20. Eight items; the eighth (themes) already has its own plan, `005`. Seven
items are split here into five phases. A session told "Start phase N as outlined in
docs/work/2026-12-20-navigation-bulk-edit-rules/plan.md" reads [Shared context](#shared-context)
and then its own phase. Each phase ends with the line to type for the next session, and the
model to start it on.

## Contents

- [Request, item by item](#request-item-by-item)
- [Order of work](#order-of-work)
- [Shared context](#shared-context)
- [Phase 1: Page keys, keybind hints, Actions column](#phase-1-page-keys-keybind-hints-actions-column)
- [Phase 2: About page redesign](#phase-2-about-page-redesign)
- [Phase 3: Select and edit many transactions](#phase-3-select-and-edit-many-transactions)
- [Phase 4: Rules in the client](#phase-4-rules-in-the-client)
- [Phase 5: Re-categorize from the client](#phase-5-re-categorize-from-the-client)
- [Risks and open questions](#risks-and-open-questions)

---

## Request, item by item

| # | Request | Where it lands |
|---|---|---|
| 1 | Keybinds for the next and previous page (Next on Budgets goes to Categories) | Phase 1 |
| 2 | Show the sidebar-toggle keybind beside its button; show each page's keybind to the right of its sidebar entry | Phase 1 |
| 3 | Select many transactions and apply a change to all (10 transfers to `contribution-savings`) | Phase 3 |
| 4 | Manage rules from the client (savings transfers whose description names the savings account) | Phase 4 |
| 5 | Re-categorize transactions after changing categories, "where it makes the most sense" | Phase 5 |
| 6 | Settings > Keyboard shortcuts: the "+" buttons aligned in an "Actions" column | Phase 1 |
| 7 | About page cards look bad; redo until a UI designer would sign off | Phase 2 |
| 8 | Day/dusk/night themes | Its own plan: `005-day-dusk-night-themes-plan.md` (three phases, release 0.25.0) |

## Order of work

Run `005` first (it releases 0.25.0). It rewrites the sidebar footer (`#nav-footer`),
`settings.js`'s Appearance card, and `app.css` tokens, which phases 1 and 2 here also touch;
doing it first means these phases are written against the final tokens and the three themes
(check every visual change in day, dusk, and night). Then phases 1 to 5 here, in order: each
one is a release of its own. Phase 3 builds the selection and the bulk endpoint that phase 5
reuses, and phase 4's "apply to existing transactions" step reuses what phase 5 shows, so
keep the order.

Take the version for each release from the CHANGELOG at the time (the next minor, per
`git-release`); this plan does not hardcode numbers.

If `005` is not done when a phase here starts, the phase still works: skip the theme checks
and do not touch what `005` names.

## Shared context

Every phase reads this section first.

### The codebase (checked 2026-12-20, version 0.24.0)

- One crate, `crates/goldman`. Frontend in `crates/goldman/ui/` (plain JS modules, Basecoat CSS,
  no build step, no JS test runner), embedded at build time. Views are in `ui/js/views/*.js`;
  `ui/js/main.js` holds `NAV` (the sidebar's groups: Money = budgets, categories, transactions,
  analytics, balances, alerts; Plaid = banks; goldman = settings, about), the `COMMANDS` table
  (`view.*`, `sidebar.toggle`, `theme.cycle`, ...), and `drawChrome()` (sidebar, footer, top bar,
  banners). `ui/js/keys.js` turns key presses into strokes and runs commands.
- Commands, their default keys, titles, and scopes are declared in Rust: `src/ui/keys.rs`
  (`Command` table, `Keymap`, conflict detection). Users override them in `keybindings.toml`;
  the Settings view edits them through `src/ui/bridge.rs` (`bind`, `reset_keys`).
  `keyHint(id)` in `main.js` already renders " (Ctrl+K)"-style hints for `title` attributes,
  and the footer's Commands and Sync buttons already show a `<kbd class="kbd">` (see
  `drawChrome()`): reuse that pattern.
- The UI reaches the server through `bridge.call(method, path, body)`, which only lets
  through the paths that `allowed()` in `src/ui/bridge.rs` lists. **Every new endpoint the
  client uses must be added there**, with a test in `tests/unit/ui/bridge.rs`.
- Server API (`src/server/api/mod.rs`): rules exist already (`GET/POST /api/v1/rules`,
  `POST /rules/init`, `/rules/{id}/enable`, `/rules/{id}/disable`, `GET /rules/test`),
  `GET /transactions/{id}/rule-options`, `PUT /transactions/{id}/category`
  (`links::recategorize`), and `POST` reclassify (`operations.rs`, "Runs the rules and the
  classifier again over automatic classifications", body `{since, source}`). There is **no
  bulk category endpoint** and **no rule edit or delete** (only enable/disable). The UI uses
  none of the rules or reclassify endpoints yet.
- Rules (`src/domain/model.rs`, `classify.rs`): one condition each: `field`
  (`merchant|name|plaid_pfc|account`), `pattern`, `match_kind` (`exact|contains|regex`),
  optional `min_spend`/`max_spend`, a `priority` (lower first; hand-made rules are 100,
  seeded Plaid rules 900 and 1000), `enabled`, and `created_from`. A rule can't combine
  conditions (such as "account is Checking AND name contains SAVINGS"). A manual category is
  never replaced by a rule or Jev.
- User preference (memory `rules-vs-categories`): the user avoids rules and prefers
  well-described categories. They have now asked for rules in the client explicitly, so build
  it, but keep it simple, and let the category pickers and descriptions stay the main path.

### Conventions

- Skills: `git-workflow`, `git-commit`, `docs-project` (with `docs-user-guide`,
  `docs-dev-guide`), `git-release` for the release. For anything visual, drive the app through
  `scripts/ui-harness.sh` (headless sway; memory `headless-ui-testing`), never the user's
  desktop. Look at the screenshots (`shot`) yourself before saying a layout is fine.
- One branch per phase (`feat/<name>`), merged to main at the end of the phase, a release
  per phase (`git-release`: bump, CHANGELOG, merge, push). Commit at natural points.
- Every build and test goes through `scripts/capped.sh`. Before the release push run
  `scripts/capped.sh scripts/ci-check.sh`; watch CI with `scripts/ci-watch.sh` and report what
  it said. If the change touches paths, locks, processes, or `cfg(unix)`/`cfg(windows)` code,
  also `scripts/windows-check.sh clippy`. If a test fails only sometimes, find the cause; never
  edit a golden or fixture to pass.
- A new keybound command is declared in `src/ui/keys.rs` (default keys, title, scope) and
  given a handler in `main.js`; a new endpoint is allowed in `bridge.rs`; a new
  server behavior gets unit tests in `tests/unit/` and, where the pipeline is touched, a case
  in `tests/cases/`. Docs change in the same change: `docs/user-guide.md` (user-visible
  behavior, keys table, any `goldman` CLI parity), `docs/developer-guide.md` (architecture,
  conventions), CHANGELOG.
- Each phase writes its results (what was cut, decisions, surprises) back into this file under
  the phase. The next phase starts by reading those, `git log`, and the CHANGELOG, and picks
  up anything moved to it.

---

## Phase 1: Page keys, keybind hints, Actions column

**Model for this session:** Sonnet 5.5.

**Read first:** Shared context; `src/ui/keys.rs` (how `view.*`, `sidebar.toggle`, and
`theme.cycle` are declared; the conflict rules and the default keys already taken);
`ui/js/main.js` (`NAV`, `COMMANDS`, `keyHint`, `drawChrome`, `NEEDS_SERVER`);
`ui/js/views/settings.js` (the keyboard card, lines ~60 to 200) and the `.key-chips`,
`.reset-cell`, and keyboard-table rules in `ui/app.css`; `docs/user-guide.md`'s keyboard
shortcuts table. Load `git-workflow`, `git-commit`, `docs-project`.

**Steps**

1. Branch `feat/page-keys`.
2. **Next and previous page.** Add commands `view.next` ("Next page") and `view.previous`
   ("Previous page") in `keys.rs`, scope global. "Page" means the order the sidebar shows:
   flatten `NAV` (budgets, categories, transactions, analytics, balances, alerts, banks,
   settings, about) and wrap at the ends. Skip views that can't open now (`NEEDS_SERVER`
   views while no server is connected: land on the next one that can). Keep one list: derive
   the order from `NAV` in `main.js`, so adding a view never needs a second edit. Pick default
   keys that collide with nothing (check the `Keymap` conflict test and the table's existing
   keys, including the table's own Page Up/Page Down and each view's bindings): propose
   `Ctrl+PageDown` / `Ctrl+PageUp` (the browser-tab convention) and, only if free,
   `Alt+ArrowRight` / `Alt+ArrowLeft`; if neither is safe, choose and say why in the results.
   The keys must work while a table or the view has focus, and must not fire while typing in
   an input (follow how other global commands are exempted). The `connect` view is not in the
   order; leaving it is not "previous".
3. **Sidebar toggle hint.** `drawChrome()` already puts `keyHint("sidebar.toggle")` in the two
   buttons' `title`. Add a visible hint beside the close-sidebar button in the sidebar header
   (a `<kbd class="kbd">` that follows the user's binding, hidden when unbound or when the
   sidebar is narrow enough that it would wrap) and beside the open-sidebar button in the top
   bar. It re-renders when the binding changes (it reads `app.bindings`).
4. **Page keys in the sidebar.** Each sidebar link shows its `view.<id>` binding, right-aligned
   (`<kbd class="kbd">`, same look as the footer's Commands row, muted until the row is
   hovered or current). Chords show as two `<kbd>`s (`keysMarkup`). A page with no keys
   shows nothing, not an empty box. The unread badge on Transactions must still fit: badge
   then keys, or the keys then badge; look at it with a count of 3 digits and at the narrowest
   sidebar width, with long labels, and fix overflow.
5. **Settings > Keyboard shortcuts: Actions column.** The "+" (add) button is rendered inline
   after the chips, so it sits at a different x for each row. Make the table's columns:
   Command | Shortcuts | Actions, where Actions is a fixed-width right-aligned column holding
   the add "+" button and the "Default" (reset) button together, in the same order for every
   row (reset button's slot stays reserved when it isn't shown, so the "+" never moves). The
   column has a header, "Actions". The capture state ("Press keys…") stays in the Shortcuts
   column and doesn't shift the Actions column. Check with a row that has no keys, one with
   three chips, a customized row, and a capturing row.
6. Tests: `keys.rs` unit tests for the new commands (defaults, no conflicts with the full
   default set, rebinding, round trip through `keybindings.toml`); bridge tests are unchanged
   unless `state` changes. Docs: user guide (shortcuts table, sidebar, Settings), CHANGELOG.
7. Verify in the harness (`scripts/ui-harness.sh`): press the keys through every view in order
   and back, wrap-around, with no server connected, while a dialog is open (they must not
   navigate under a dialog), and while typing in the transaction search box. Screenshot the
   sidebar and the keyboard card in each theme.

**Deliverables and checks:** both commands work, are listed and rebindable in Settings, and
appear in the user guide; the sidebar shows each page's keys and the toggle's hint; the Actions
column is aligned in a screenshot; `scripts/capped.sh scripts/ci-check.sh` green; released;
CI watched.

**Cut line:** the visible hint for the open-sidebar button (keep its `title`) is the first
thing to cut.

**Acceptance:** requests 1, 2, and 6 hold.

**Next session:** type `Start phase 2 as outlined in docs/work/2026-12-20-navigation-bulk-edit-rules/plan.md`
and start it on **Opus 5.5** (design judgment).

---

## Phase 2: About page redesign

**Model for this session:** Opus 5.5.

**Read first:** Shared context; phase 1's results; the screenshot
`~/2026-12-20T14:01:28,458987231-05:00.png` (look at it again before writing anything and
list what is wrong, below); `ui/js/views/about.js` (115 lines); `.about-head`, `.facts`,
`.jobs-table`, `.detail-row`, `.result-table`-style rules in `ui/app.css`; `ui/js/results.js`
(`resultTable`, `syncResultTable`); `ui/js/format.js`. Load `git-workflow`, `git-commit`,
`docs-project`.

**What is wrong in the screenshot (the session confirms and extends this list)**

- Cards use two different layouts: the Version card is a label/value list; Server status is a
  label/value list with whole tables as values; Latest jobs is a table with a second table
  nested in every row. Label and value columns don't line up between cards.
- In Server status, "Last sync" and its nested table: the label is top-aligned to the table
  header, the table has its own header, border weights, and a width (about 450 px) that
  matches nothing else; the "Needs attention", "Waiting for a category", and "Webhooks"
  values start at a different x than the table's first column. Row heights and dividers are
  unlike the rows below them.
- In Latest jobs, each sync row has a nested table indented with different padding than its
  parent, a column grid (Institution/Added/Changed/Removed/Result) that doesn't align with the
  parent's (Job/Started/Result), numbers right-aligned in columns that float mid-card, "Result"
  badges in a column that ends at 60% of the card width, a hover highlight on the nested row
  only, and a gap before the next job with no divider where a failed job is (inconsistent
  separators: some rows have lines, some don't). Failed jobs' long messages wrap under the
  badge instead of into a message column.
- No consistent vertical rhythm (card header, body padding, gaps between cards), and the
  Version card is cut off at the top of the visible area, hiding its title.

**Steps**

1. Branch `feat/about-page`. Restate the design in a short paragraph in the results below
   before coding: one layout system for the whole page.
2. **Design rules to apply** (an experienced UI designer's checklist, written so it can be
   verified): one spacing scale (use the existing spacing tokens; no ad hoc px); every card
   has the same header height, title style, and body padding; label/value lists use one
   component (`dl` grid with a fixed label column, say 11rem, values left-aligned at the same x
   in every card, labels muted, baseline-aligned); tables never nest inside tables; a table
   sits flush with the card's padding, with a single header style, one divider style (hairline
   between rows, none after the last), numbers right-aligned with tabular figures, status in
   one column with a badge of a fixed width, a message column that wraps in itself; times use
   one format and are not wrapped; nothing is clipped at the viewport; every column of a
   table has a header (the Server status table included); and the page reads at the app's
   narrowest window width without horizontal scroll.
3. **Redo the content structure.** Suggested (change it if a screenshot says otherwise):
   - Card "goldman" (version, server version, API, device, server address) as a two-column fact
     grid; the server address as a link-looking monospace value with a copy button if the
     codebase has a copy pattern.
   - Card "Server" with facts that are single values (needs attention, waiting for a
     category, webhooks), each one line, with problems shown as a coloured status chip, and
     the per-bank last-sync as a separate table card ("Banks") whose columns are Bank, Last
     synced, and Status (needs-attention state folded in here, so "Needs attention" stops
     being its own nested table).
   - Card "Latest jobs": one flat table, one row per job (Job, Started, Result, Message); a
     job that synced several banks gets a disclosure control (chevron button, keyboard
     accessible, `aria-expanded`) that expands a per-bank sub-table that uses the same column
     grid as the parent (sub-rows indented only in the first column, numbers aligned under
     matching headers, or the per-bank numbers shown as a compact "Ally 0 · PayPal 0 ·
     Chase +4" summary in the message column). Decide by screenshot which looks best; default
     collapsed except for failures, so the card is scannable.
4. Keep `onServerEvent` refresh working, keep text content and accessibility (captions,
   `scope="col"`, focus order), and keep the three themes' tokens (no hardcoded colours).
5. **Review loop (the acceptance test is visual).** Build, `scripts/ui-harness.sh`, `shot`
   the About page: at a wide window, at the narrowest width, with zero jobs, with a failed
   job with a long message, with no server connected, with 1 and with 12 banks; in day, dusk,
   and night. Put each screenshot through the checklist in step 2 and the question "would
   this pass QA at a serious software shop, would a designer sign off on the spacing, layout,
   and presentation?". If any answer is no, fix it and shoot again; repeat until all are yes.
   Record in the results how many passes it took and what each fixed. Do not report done on
   the first screenshot.
6. If other views reuse the same patterns badly (the shared `.facts` or result tables; check
   Banks, Balances, Alerts), fix only what the new components touch, and list anything else
   as a follow-up here rather than widening the change.
7. Docs: only if user-visible text or behavior changed (user guide's About section),
   CHANGELOG. Release.

**Deliverables and checks:** screenshots from the review loop, kept as a list of the
checklist verdicts in the results; ci-check green; released; CI watched.

**Cut line:** the disclosure control (default to the compact per-bank summary) before any
alignment or spacing work.

**Acceptance:** request 7 holds, by the checklist and by your own honest answer to the QA
question for every screenshot.

**Next session:** type `Start phase 3 as outlined in docs/work/2026-12-20-navigation-bulk-edit-rules/plan.md`
and start it on **Opus 5.5**.

---

## Phase 3: Select and edit many transactions

**Model for this session:** Opus 5.5.

**Read first:** Shared context; earlier phases' results; `ui/js/table.js` (one row is
selected; arrows, Home/End, Enter), `ui/js/views/transactions.js` (563 lines: the actions list,
`recategorize`, the picker), `ui/js/picker.js`, `src/server/api/links.rs` (`recategorize`),
`src/server/services.rs` (how a category change is stored, the alerts check after a change,
the `Manual` source), `docs/user-guide.md`'s Transactions and Review sections. Load
`git-workflow`, `git-commit`, `mattpocock-skills:tdd` for the endpoint, `docs-project`.

**Steps**

1. Branch `feat/bulk-edit`.
2. **Server: a bulk category endpoint.** `PUT /api/v1/transactions/category` with
   `{ids: [...], transaction_category_id}` (or by category name, as the single endpoint does:
   match it), in one database transaction (all or nothing), marking each `Manual`, and
   running the alerts check once after, as a single change does. Cap the batch (for example
   500) and refuse an empty list, an unknown or archived category, and unknown ids (name them).
   Return the count changed and the ids skipped (already in that category). Add to
   `allowed()` in `bridge.rs`. A matching CLI command (`goldman categorize` taking many ids)
   keeps the CLI and the client in step: check whether `categorize` already accepts several;
   if not, extend it, and document it. Tests: unit (`tests/unit/server/api.rs`, `services.rs`,
   bridge), and a case for "bulk change then reclassify leaves manual choices alone".
   Decide in the results whether other bulk fields are wanted (the request says "apply
   changes"; the category is the one that matters; a bulk "mark reviewed" or "set link" is
   cut unless it falls out for free).
3. **Selection in the table.** Add a multi-select mode to `table.js` that doesn't break the
   single-selection model other tables use: checkboxes column on Transactions (shown always
   or after the first selection; decide by screenshot), Space toggles the current row,
   Shift+click and Shift+Arrow extend a range, Ctrl+click toggles, `Ctrl+A` selects every
   loaded row (and says "all N loaded rows", and offers "select all M matching the filters"
   when the filters match more than the loaded page), `Escape` clears. Selection survives
   a refresh and sorting by id, and is cleared by changing filters or leaving the view. Header
   checkbox with the indeterminate state. Keep screen-reader semantics (`aria-selected`,
   a live "N selected").
4. **Bulk action bar.** When one or more rows are selected, a bar (sticky, above the table or
   in the toolbar, not over rows) shows "N selected", **Set category…** (the existing picker,
   searchable by name and description, with each category's budget category shown), and
   **Clear**. Keyboard: a command `transactions.bulk-category` (declared in `keys.rs`, scope
   transactions, default key chosen free of conflicts; add it to the command palette), the
   palette lists it only when a selection exists. The confirm step states the count and the
   target ("Change 10 transactions to contribution-savings?") with the current categories
   summarized ("7 transfers, 3 uncategorized"), and a toast after with **Undo** that puts back
   each transaction's previous category and source (the response of the bulk call includes the
   previous values to make this possible; if undo is not feasible, say so in the results
   instead of dropping the confirm).
5. The "waiting for a category" badge and counts update after the change; the alert check
   result (a budget pushed over) is surfaced the way a single change surfaces it.
6. Docs (user guide: Transactions section, shortcuts table, CLI reference if changed;
   developer guide: the table's selection model), CHANGELOG.
7. Verify in the harness with a 10-row selection by mouse and by keyboard only; run the
   harness against a sandbox database, never the user's data, and say which one was used.

**Deliverables and checks:** selecting 10 transfers and setting them to `contribution-savings`
works, with undo; endpoint tests; ci-check green; released; CI watched.

**Cut line:** the "select all matching the filters" offer, then Undo (keep the confirm).

**Acceptance:** request 3 holds.

**Next session:** type `Start phase 4 as outlined in docs/work/2026-12-20-navigation-bulk-edit-rules/plan.md`
and start it on **Opus 5.5**.

---

## Phase 4: Rules in the client

**Model for this session:** Opus 5.5.

**Read first:** Shared context; earlier phases' results; `src/domain/classify.rs` (`Rule`
matching, `rule_for_correction`, `validate_rule`, `init_rules`), `src/server/api/manage.rs`
(the rules endpoints, `rule-options`), `src/cli/write.rs` (`goldman rules`),
`ui/js/views/categories.js` (a management view to imitate), `docs/user-guide.md` "Rules".
Load `git-workflow`, `git-commit`, `mattpocock-skills:tdd`, `docs-project`.

**The motivating case.** Transfers from Checking to Savings carry no counterparty account
metadata, only a description. A rule must be able to say "when the description names my
savings account, the category is `contribution-savings`". Find the real descriptions first:
ask the server (`goldman transactions`, or the Transactions view filtered to the transfer
category) for the checking account's transfers to savings, and record two or three real
description strings (with account numbers masked) in the results.

**Steps**

1. Branch `feat/rules-client`.
2. **Decide what a rule can express**, from those descriptions. Today a rule is one condition
   (`name contains "<text>"` handles most cases) plus optional spend bounds. Decide, and write
   down in the results, whether that suffices. The likely gap: the same text can appear on the
   savings account's own incoming side (the other half of the transfer) and on other accounts,
   and a rule can't say "only the Checking account" or "only money out". If so, add to `Rule`
   an optional **account scope** (`account_id`, null for any) and an optional **direction**
   (`out|in|any`), as nullable columns in a new migration (`crates/goldman/migrations/`), loaded
   and matched in `classify.rs`, shown in `goldman rules list`, and settable by
   `goldman rules add --account NAME --direction out`. Tests in `tests/cases/classify.rs`
   (matching, scope, direction, existing rules unaffected, migration on an existing db).
   Keep the engine's first-match-by-priority behavior; do not add boolean logic or rule groups.
3. **Server additions the client needs:** edit a rule (`PUT /rules/{id}`: pattern, field, kind,
   category, priority, bounds, scope, direction, enabled; validated by the same
   `validate_rule`), and delete a rule (`DELETE /rules/{id}`; classifications it made stay,
   as for disable). Add both, and the existing rules endpoints, to `allowed()` in `bridge.rs`.
   A `POST /rules/preview` (`{rule}` returns the count and the 20 most recent transactions
   it would match and, of those, how many it would change versus keep because they are manual
   or already in that category) so the UI can show an effect before saving. CLI parity for
   edit and delete (`goldman rules edit`, `rules delete`). Tests for each.
4. **Rules view in the client.** Where: a **Rules** page in the sidebar under Money, after
   Categories (it gets a `view.rules` command and keys like the other pages; phase 1's
   next/previous follows `NAV`, so it joins the cycle automatically). The page is a table of
   rules in the order they are tried: Priority, When (field, kind, pattern, shown as a
   sentence: `Name contains "TRANSFER TO SAV 1234"`), Category (transaction category and its
   budget category), Scope (account, direction, amount range, "any"), Origin (user, correction,
   Plaid seed), Matches (live count, from the preview endpoint, loaded lazily), Enabled
   (toggle). Row actions: Edit, Disable/Enable, Delete (with a confirm that says what stays).
   Filters: text, hide disabled (default on, like `rules list`), hide the Plaid seeds. A
   **New rule** button opens a dialog: field, kind, pattern, category (the picker),
   scope, amount range, priority (default 100, explained in one line), a live "would match N
   transactions, M would change" line from the preview, and a test box ("try a description")
   that uses `GET /rules/test`. The dialog validates the same way the server does (a regex that
   doesn't compile, an empty pattern).
5. **Entry points that make rules easy.** From a transaction (Transactions view actions and
   from phase 3's bulk bar when the selected rows share a description): **Make a rule from
   this…** opens the dialog prefilled from `rule-options` (the server already suggests
   options for a transaction). After saving, offer "Apply to existing transactions" (phase 5's
   re-categorize, scoped to those the rule matches; if phase 5 isn't done, call the reclassify
   endpoint with the same scope and list what changed).
6. **The savings-transfer case, end to end,** is the acceptance test: create the rule from a
   real transfer, see the preview, apply it, and see those transfers become
   `contribution-savings` in the Transactions view while a manually categorized one is left
   alone.
7. Docs: user guide (new Rules page, Rules section updated, CLI reference for new flags and
   commands, the keys table), developer guide (the rule model, the migration, preview), a
   note in the user guide that Jev and categories with good descriptions remain the main
   way and rules are for what descriptions can't tell. CHANGELOG. Release.

**Deliverables and checks:** endpoint, domain, and migration tests; harness screenshots of
the Rules page and dialog in the three themes (with empty state, 1 rule, 40 rules); ci-check
green; `scripts/windows-check.sh clippy` if paths or locks were touched; released; CI watched.

**Cut line:** account scope and direction are cut only if step 2 shows `name contains` is
enough for the user's real descriptions (then say so in the results); the per-row live match
count and the Plaid-seed filter go next.

**Acceptance:** request 4 holds; the savings-transfer case is shown working.

**Next session:** type `Start phase 5 as outlined in docs/work/2026-12-20-navigation-bulk-edit-rules/plan.md`
and start it on **Sonnet 5.5**.

---

## Phase 5: Re-categorize from the client

**Model for this session:** Sonnet 5.5.

**Read first:** Shared context; earlier phases' results (above all how phases 3 and 4
already call reclassify); `src/server/api/operations.rs` and the `reclassify` service,
`ui/js/views/categories.js`, `ui/js/views/transactions.js`, `docs/user-guide.md` "Run the
pipeline again". Load `git-workflow`, `git-commit`, `docs-project`.

**Where it goes (decided here; change it only with a reason written in the results).**
Re-categorizing is a reaction to changing categories, so its home is the **Categories page**:
a **Re-categorize…** button in that page's toolbar, plus a prompt right after a change that
makes it useful. A second entry in the command palette (`classify.reclassify`, no default
key) and a **Re-categorize…** item on the Transactions page's toolbar for use there cover
the rest. The Rules page (phase 4) already offers it after saving a rule.

**Steps**

1. Branch `feat/recategorize`.
2. **Dialog.** One shared dialog (a module in `ui/js/`, used by every entry point) calling
   the reclassify endpoint: choices **Source** (rules and Jev, rules only, Jev only; maps to
   `source`), **Since** (all, last 30/90 days, a date; maps to `since`), and a line that says
   what is left alone ("Manual choices and categories inherited from a pending transaction
   are never changed"). Show a dry-run summary before running if the server supports it; if
   it doesn't, add `dry_run` to the reclassify body (count of transactions that would be
   examined and, by source, how many would change category) with tests. The result is
   shown in the dialog (N examined, N changed, N still waiting; the list of the first few
   changes as "name: old category → new category") and as a toast; the Transactions view and
   the sidebar badge refresh. A long run shows progress or at least a busy state that can't be
   double-started, and survives the server's job time (check how `reclassify` runs: if it is a
   job, follow it through `job_finished`).
3. **The prompt after a change.** When the user archives, restores, renames, re-describes, or
   moves a transaction category, or adds one, in the Categories page, show a dismissible
   banner or a toast action: "Categories changed. Re-categorize transactions?" which opens
   the dialog with Source "rules and Jev" preselected. It appears at most once per burst
   of changes (debounce), not per edit, and never blocks the edit. Renames and moves that
   don't affect classification still offer it (Jev reads the description), but the text is
   not alarming. Archiving a category that holds transactions says how many are in it and
   offers to move them first (the existing archive dialog names the blockers; add the count and
   a link to this dialog).
4. Command and keys: `classify.reclassify` in `keys.rs` (no default key, appears in the
   palette and in Settings so the user can bind one).
5. Docs: user guide (Categories page, Transactions page, "Run the pipeline again" with a
   pointer to the dialog, CLI `reclassify --dry-run` if added), developer guide if an
   endpoint changed, CHANGELOG. Release.
6. Verify in the harness against a sandbox database: change a category's description, accept
   the prompt, see transactions move; check that a manual choice is untouched.

**Deliverables and checks:** tests for `dry_run` (if added) and the allowed-path list;
screenshots of the dialog and prompt in the three themes; ci-check green; released; CI
watched.

**Cut line:** the dry-run preview (run directly with a confirm that explains the effect) and
the "move first" shortcut in the archive dialog.

**Acceptance:** request 5 holds.

**Next session:** none. After this phase, write the final summary of what shipped and what
was cut at the top of this file's Results section, and list any follow-ups.

---

## Risks and open questions

- **Next/previous keys.** `Ctrl+PageDown`/`Ctrl+PageUp` may be intercepted by the webview on
  some platforms (tab switching); phase 1 tests them in the harness and picks another pair if
  needed, and reports the choice. The user may rebind them in Settings.
- **Bulk edit scope.** Only the category is built as a bulk action. Other fields (mark
  reviewed, tags) are not planned.
- **Rules model.** One condition per rule stays; account scope and direction are added only if
  the real descriptions need them (phase 4 step 2). Users who prefer well-described categories
  over rules (memory `rules-vs-categories`) keep that path; the docs say so.
- **About page** is judged by eye. Expect one round of feedback after the release.
- **Order with `005`.** If `005` is delayed, phases 1 and 2 can run first; the theme checks
  in them are skipped, and `005` then re-verifies the pages it changes.
- **Version numbers** come from the CHANGELOG when each phase ships, not from this file.

## Results

(Each phase writes its results here, under its own heading.)

### Summary

All seven items planned here shipped, in five releases: page keys, sidebar key hints, and the Actions column (0.26.0);
the About page (0.27.0); bulk category changes with undo (0.28.0); the Rules page (0.29.0); re-categorizing from the
client (0.30.0). Item 8 (themes) was `005` (0.25.0).

**Cut:** "select all matching the filters" (phase 3), a rule's account scope and direction (phase 4), and "move first"
in the archive dialog (phase 5).

**Follow-ups:** the banners span the whole main column while pages are centred; Settings still uses the old `.facts`
list; a budget category's rename or move
offers no re-categorize (only transaction categories change what rules and Jev choose).

### Phase 1 (branch `feat/page-keys`)

- **Keys chosen:** `view.next` = `Ctrl+PageDown`, `view.previous` = `Ctrl+PageUp`. `Alt+ArrowRight`/`Alt+ArrowLeft` were
  *not* added: `table.js` uses Alt+Left/Right to move a column when a heading has focus. Both chosen keys worked in the
  headless webview (not tested on a desktop that maps them to tab switching; the user may rebind).
- **Order:** `PAGES` in `main.js` is `NAV` flattened; `stepPage()` wraps and skips views that need a server while none is
  connected. From Connect (not in `NAV`) next goes to the first page, previous to the last.
- Dialogs block the keys (the key engine already ignores strokes under an open `dialog`); typing in the search box does not
  (Ctrl strokes are allowed there, as for the other global commands). Checked in the harness.
- **Sidebar:** each link shows its `view.<id>` binding right-aligned (chords as two `<kbd>`), muted until hover/current;
  the label ellipsizes, the Transactions badge sits before the keys. The close-sidebar and open-sidebar buttons both show
  the toggle's keys (`Ctrl+B`); the open-sidebar hint was not cut.
- **Settings:** table is Command | Keys | Actions; the "+" and "Default" live in a two-slot grid, the Default slot is reserved
  (hidden, not removed) so "+" never moves. New classes `key-actions*`; the names `actions`/`actions-cell` already belong to
  the transactions/categories tables.
- **Surprise:** `scripts/ui-harness.sh start` does not build; run `scripts/capped.sh cargo build --locked` first, or a stale
  UI is shown (the UI is embedded at build time).
- **No CHANGELOG file exists in the repo** (the 0.25.0 bump touched only Cargo.toml and Cargo.lock), so none was updated.
- Checked in night and day at 1400 px, at 760 px wide, with no server. Dusk not separately shot (same tokens).

### Phase 2 (branch `feat/about-page`)

- **Design.** One layout system for the page: four cards (goldman, Server, Banks, Latest jobs), each with the
  same header (3.25rem, 0.9375rem semibold title, optional right-aligned meta, a hairline under it) and a body of
  rows with a hairline between them and none after the last. Rows are either facts (`.about-facts`: an 11rem muted
  label column, values baseline-aligned at the same x in every card) or a table (`.about-table`: flush with the
  card's 1rem padding, one tinted header row, tabular figures, `table-layout: fixed`). No table nests in another: a
  sync's banks are rows of the jobs table under their job, in the same columns. Statuses are one component
  (`.status`: a dot and a word on a wash of `--ok`/`--warn`/`--bad`, so all three themes work). Sizes come from
  Basecoat's `--spacing`.
- **Content.** "Needs attention" stopped being its own table: the Banks card (Bank, Last synced, Status) shows each
  bank's status and the header counts those that need attention. For that, `GET /status`'s `last_sync` entries now
  also carry `item_id` and `status` (additive; unit test updated). Jobs: one row per job (Job, Started, Result,
  Message); job names read as words ("Daily report", raw name in the tooltip); a sync's Message is a one-line
  summary ("Chase: 4 added, 1 changed · 3 unchanged", failures first in red). **The disclosure was kept** (not cut):
  a chevron button (`aria-expanded`, `aria-controls`, Tab + Enter) shows each bank's row; collapsed by default,
  open when a bank failed; the state survives a refresh. Times: one compact format, `whenShort()` in `format.js`
  ("Dec 20, 1:46 PM", with the year when not this year).
- **Narrow windows.** Below a 44rem card (a container query), the jobs table folds Started under the job's name so
  the message keeps ~17rem; checked at 880 px (the window's minimum width) with the sidebar open.
- **No copy button** for the server address: the codebase has no copy pattern; the value is monospace and
  selectable.
- **Surprise:** Basecoat has a `.message` chat component (`display: flex`), which turned a cell named `message` into
  columns; the cell is `.msg-cell`.
- **Harness:** `HARNESS_JOBS=FILE` seeds the throwaway server's `jobs.json` (documented in the developer guide).
- **Review loop: 7 passes.**
  1. Wide: fact rows 1rem further in than tables (inherited `.card > dl` margin), smaller sub-row font, cramped
     wrapped message, awkward "no changes at 3 banks more". Fixed.
  2. Wide: a two-line message overflowed its row (a fixed `height` on cells collapses in WebKitGTK; padding only
     now); "Venmo - Personal" truncated; red error text beside a red chip too loud. Fixed.
  3. Wide: passes the checklist; chips made rows 2px taller than fact rows (chip 1.25rem now). Narrow (880 px):
     Message squeezed to ~120px and split into columns (the `.message` clash). Fixed with the container query and
     the rename.
  4. Narrow: passes, but "· 3 unchanged" broke inside a phrase and a bank name was cut. Fixed (summary parts don't
     break inside; wider Job column when narrow).
  5. Narrow day, 12 banks in night: pass. Wide sub-row name still cut (block span took the cell's width). Fixed.
  6. Zero jobs with 1 bank in dusk; no server: the empty-state line was 1rem in (`.card > p` margin). Fixed.
  7. Zero jobs narrow day; wide day expanded by mouse and toggled by keyboard: all checklist items yes.
- **Checklist verdicts (final pass):** one spacing scale — yes; same card header/title/padding — yes; one fact
  component with a fixed label column — yes; no nested tables — yes; tables flush, one header style, hairlines,
  none after the last — yes; tabular figures — yes; status in one fixed column — yes (chips vary in width, start at
  the same x); message column wraps in itself — yes; one time format, unwrapped — yes; nothing clipped — yes; every
  column has a header — yes (the chevron column's is screen-reader only); narrowest width, no horizontal scroll — yes.
  QA question: yes for each shot.
- **Follow-ups (not widened):** the banners above every page span the full main column while pages are 56rem wide
  and centred, so on a wide window a banner's edges don't line up with the cards (all views). Settings still uses
  the older `.facts` list; Banks, Balances, and Alerts use `.data-table` and were not touched.

### Phase 3 (branch `feat/bulk-edit`)

- **Endpoint.** `PUT /transactions/category` (`{ids, category_id | category}`, like the single one), all or nothing in
  one database transaction, at most 500 (`BULK_LIMIT`), refusing an empty list, an archived category (by name or by
  id), and unknown ids (all named in one 404). Each becomes `Manual`; one already *manually* in that category is
  skipped (one there by a rule or Jev becomes manual, since the user chose it). Alerts are checked once after, as for
  one change. The answer carries each change's previous classification.
- **Undo is real, not cut.** `POST /transactions/category/undo` takes the `changed` list back. It makes the previous
  classification current again through a new `Tx::restore_classification` (no row is deleted, so history stays and
  the in-memory store's ids stay unique); with no previous one the transaction goes back to having none (back in the
  review queue). A transaction changed again since is skipped and named. Tested on both backends (`tests/cases`).
- **CLI parity.** `goldman categorize ID... CATEGORY` takes several ids (the bulk endpoint); `--rule` takes one.
- **Other bulk fields: none.** Category is the one the request needs; "mark reviewed" is the same thing here (a
  category is what takes a row out of review), and a bulk link has no sensible meaning. Nothing else fell out for free.
- **Selection model.** Opt-in `multiSelect` in `table.js`: checks are separate from the one selected row (the keyboard
  cursor keeps `aria-selected`; checkboxes carry the checked state for screen readers, and a live region says "N
  selected"). Checkboxes are shown always: in the screenshot they cost one narrow column and make the feature
  findable by mouse.
- **Bulk bar** sits at the end of the toolbar row, beside Filter. First placed as a row under the toolbar: it pushed the
  table ~50 px down the moment the first box was checked, so a Shift+click aimed at a row hit another. In the toolbar
  the rows don't move (checked by a pixel diff). Below about 1000 px wide the bar wraps onto its own line and the
  shift returns; left as is.
- **Command** `transactions.bulk-category`, `Shift+E`, in the palette only while rows are checked; also in the row's
  **…** list. The confirm reads "Change 10 transactions to contribution-savings? Now: 7 transfers, 3 without a
  category." `form.js` with no fields is now a confirm: no empty band, focus on the submit button (Enter confirms).
  `toast()` takes an `action` (Basecoat puts an inline `onclick` on its action button, which the CSP refuses, so the
  listener is added to the element).
- **Cut:** "select all M matching the filters". The list loads at most 500, which is also the bulk cap, so there is
  never more to offer than `Ctrl+A` already checks.
- **Verified** in the harness against the sandbox fixture plus 10 seeded `ONLINE TRANSFER TO SAV XXXXXX4821` rows (7
  `transfers` by Jev, 3 uncategorized) and a `contribution-savings` category: by keyboard only (`/`, search, Enter,
  `Ctrl+A`, Space to uncheck the manual "TRANSFER TO SAVINGS", `Shift+E`, Enter, Enter): 10 changed, the manual one
  left alone, the sidebar badge 19 → 16. By mouse (click, Shift+click, Ctrl+click, **Set category…**, **Undo**): all 10
  back to their previous category and source. Day, dusk, night; 1400 and 900 px.
- **Harness fix:** `start` now resets the saved pointer extent; a size left by an earlier `resize` made every click
  land at the wrong height.

### Phase 4 (branch `feat/rules-client`)

- **Real descriptions** (from `goldman transactions` on the user's server, read only; account numbers masked here):
  Checking → savings: `Internet transfer to Savings account XXXXXX####`; the savings side of the same transfer:
  `Internet transfer from Spending account XXXXXX####`; Checking → the other checking account:
  `Internet transfer to Spending account XXXXXX####`. All are `transfer` today.
- **Step 2 decision: no account scope or direction (cut, as the cut line allows).** The outgoing side names the savings
  account and the incoming side doesn't, so `name contains "to Savings account XXXXXX####"` (or the exact description)
  matches only Checking's transfers to savings. No migration, no change to `Rule`. If a later case needs "only this
  account", the plan's design (nullable `account_id` and `direction`) still fits.
- **Server.** `PUT /rules/{id}` (full replace, validated by `validate_rule`, keeps id and `created_from`),
  `DELETE /rules/{id}` (clears `classifications.rule_id` first: it is a foreign key; the classifications stay),
  `POST /rules/preview` (draft, stored, or stored-as-edited; counts by outcome `change | manual | already | earlier`
  and the newest 20), and **`POST /rules/{id}/apply`**, added because reclassify can't be scoped to one rule's
  matches: it runs `classify_transactions` over the `change` ones only, so manual and inherited choices and
  transactions an earlier rule decides stay. Phase 5 can reuse it. `Tx` gained `update_rule` and `delete_rule` (both
  backends). CLI: `goldman rules edit` (only what is given; `--no-min`/`--no-max`), `rules delete`, `rules apply`.
  Bridge allows every rules endpoint except `POST /rules/init`.
- **Client.** Rules page under Money after Categories (`view.rules`, `G R`), columns Priority, When (a sentence),
  Category, Amount, Origin, Matches (lazy, four previews at a time), On (a switch), and **…**. Filters: search, Hide
  disabled (default on), Hide Plaid categories. Keys `A E D R Delete V P /`. Below a 44rem page (the 880 px window
  with the sidebar open) Amount and Origin fold into a line under the sentence. The dialog (`js/rules.js`) previews
  as you type (the server's 422 message shows in place, a broken regex is flagged locally before a category is
  chosen), has **Try it on** (the draft's match, and which saved rule wins now, via `GET /rules/test`), and after
  saving offers **Apply to N existing transactions?**. Entry points: Transactions **Make a rule from this** (`M`, row
  **…**), and **Make a rule…** in the bulk bar when the checked rows share a merchant or description. The prefill is
  computed in the client the way `rule_for_correction` does (exact merchant, else exact description) rather than by
  `rule-options`, which needs a category the rows may not share.
- **Acceptance case, shown in the harness** (sandbox fixture plus `Savings` account, six
  `Internet transfer to Savings account XXXXXX4751` rows: four `transfers` by Jev, one without a category, one
  `transfers` by hand; two incoming rows on Savings; one transfer to spending): from Transactions, search, `M`, pick
  `contribution-savings`; preview "Matches 6: 5 would change; 1 chosen by hand stays"; save; apply: five became
  `contribution-savings` (source `rule`), the manual one stayed `transfers`, the badge went 17 → 16. Same through the
  bulk bar and through `R` on the Rules page.
- **Screenshots checked:** Rules page with 40 rules (day, night, dusk), 1 rule (day), empty (day), at 1400 and 880 px;
  dialog new, edit (bounds prefilled), invalid regex; delete confirm (dusk); disable (dusk).
- **Fixed during review:** dialog footer clipped on a 900 px window (fields scroll now); "groceries / in groceries"
  shown twice; disabling a rule unhid disabled rules but left the box checked; page overflowed at 880 px (grid track,
  then a CSS order bug); apply toast listed every name (now "4 were in transfers, 1 had no category").
- **No CHANGELOG** in the repo still; none written.

### Phase 5 (branch `feat/recategorize`)

- **Where:** as planned (Categories toolbar and prompt, Transactions toolbar, command palette `classify.reclassify`
  with no default key; `nearly_every_command_has_keys` now lists it as the one unbound command).
- **Dry run is its own route, `POST /classify/preview`,** not `dry_run` in the body: the server ignores unknown fields,
  so a newer client would have made an older server re-categorize for real. It tries the rules only (asking Jev costs
  money), so it says how many go to Jev, not where. CLI: `reclassify --dry-run`.
- **The answer of `POST /classify`** also carries `examined`, `changed`, `waiting`, and `moves` (first 20, by name).
- **Source choices** are worded as what they are, which categories to redo (everything automatic, rules', Jev's): the
  `source` field filters by what chose the current category, not by which engine runs.
- **Fixed on the way:** a redo where Jev failed replaced a transaction's category with a queued one, emptying it. It now
  keeps the category.
- **Prompt:** a toast with a **Re-categorize…** action, 1.5 s after the last change, not repeated while one is up.
  Offered for transaction category changes (and a new budget category made with one).
- **Archive dialog:** says how many transactions are in the category. "Move them first" was cut: a re-categorize before
  archiving would still offer that category, so it could not move them; the prompt after archiving does.
- **The run is one request,** not a server job: the button reads "Re-categorizing…" and a second start is refused.
  Closing the dialog doesn't stop it; the toast still reports it.
- **Verified** in the harness against the sandbox fixture plus one `merchant contains nopa → coffee` rule: preview
  "rules would move 1", the run moved it and listed `dining → coffee`; the inherited and, after `categorize`, the manual
  Nopa stayed. Describing a category raised the prompt, whose button opens the dialog. Day, dusk, night. No Jev in the
  harness, so the Jev path is covered by `tests/cases/classify.rs` only.
