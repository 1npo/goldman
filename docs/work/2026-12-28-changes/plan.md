# 010: Plan for the 2026-12-28 changes

The request is [010-changes-2026-12-28.md](../../requests/2026-12-28-changes.md). Read both. This plan
was checked against the code at `22a5020` (version 0.37.7). It is seven phases, one session
each, released together as 0.38.0.

Paths below are relative to `crates/goldman/` unless they start with `docs/` or `scripts/`.

## Phases

| # | Phase | Model | Branch | Done |
|---|---|---|---|---|
| 1 | Wording, sidebar, About | Sonnet 5.6 | `feat/010-shell` | 2026-12-28 |
| 2 | Pickers and Transactions | Sonnet 5.6 | `feat/010-transactions` | |
| 3 | Budgets count and System | Sonnet 5.6 | `feat/010-budgets-system` | |
| 4 | Multi-condition rules: data, server, CLI | Opus 5.6 | `feat/010-rules` | |
| 5 | The New rule dialog | Opus 5.6 | `feat/010-rules` (continues) | |
| 6 | The Re-categorize dialog | Sonnet 5.6 | `feat/010-recategorize` | |
| 7 | HTML replicas, docs sweep, release | Opus 5.6 | `chore/release-0.38.0` | |

## Every phase

- Branch from `main`. The `git-workflow` and `git-commit` skills apply.
- Update `docs/user-guide.md` (and `docs/developer-guide.md` where it names what changed)
  in the same commits.
- Look at every changed screen with `scripts/ui-harness.sh`, in day, dusk, and night, and
  narrow. Build first (`scripts/capped.sh cargo build --locked`); the UI is embedded.
- Before merging: `scripts/capped.sh scripts/ci-check.sh`. A phase that touches paths,
  files, or processes also runs `scripts/windows-check.sh clippy`.
- Merge to `main`. No version bump until phase 7 (phase 4 is merged only with phase 5,
  since the old dialog can't use the new API).
- Mark the phase done in the table, note anything the later phases need under "Notes from
  earlier phases", and end by giving the user the snippet for the next phase.

## Decisions

Answered by the user on 2026-12-28:

- Re-categorize's "Custom" range is **two date pickers, no times** (transactions have dates
  only).
- In a rule, **AND binds before OR**: `A OR B AND C` is `A OR (B AND C)`.

Chosen while planning (change them if the user says otherwise):

- **Decision model wording:** every word the user reads says "decision model". Jev is named
  only where the default provider itself matters (setting up its API key). Stored values
  (`source = 'jev'`), the `typesafe-api-key` secret, and code identifiers stay. There is no
  provider setting. The CLI takes `--source model`, with `jev` kept as an alias.
- **Budget's Transactions count:** purchases, not rows. Count
  `DISTINCT coalesce(settlement_id, transaction_id)` over the category's rows in the period
  with positive spend, so one charge that paid for three Amazon items is 1, a PayPal
  purchase and its card charge are 1, and refunds are 0.
- **"When disconnected: this should be greyed out"** means the Disconnect button: it
  becomes a disabled "Disconnected".
- **Disconnect** removes this machine's saved device token only. The URL and fingerprint
  stay, and the token stays valid on the server until revoked there; the dialog says so.

## Phase 1: Wording, sidebar, About

- **12-hour times in tooltips:** `themeTitle()` in `ui/js/main.js` builds `HH:MM` by hand.
  Format with `hour12: true` (a helper in `format.js`), and sweep every `title`, `setTip`,
  and `tooltips()` for other times. `theme.js`'s `clock()` compares times; leave it.
- **Decision model:** UI strings (`recategorize.js`, `rules.js`, `categories.js`,
  `transactions.js`), server messages that reach the user (`src/services/jev.rs`,
  `src/doctor.rs`, `src/server/services.rs`), CLI help and output (`src/cli/`), and the
  docs. `grep -rniE 'jev|typesafe'` and judge each hit. Update tests that assert messages.
  Don't change a golden `expected.json` for this unless a message in it changed on purpose.
- **"Add a budget":** the "Amount" label becomes "Allocation" (and in "Edit the budget").
- **Sidebar** (`ui/js/main.js`): a fourth `NAV` group, "Configuration", below Setup, with
  `system` then `settings`. `FOOT_PAGES` goes. The bottom buttons are Sync, Commands,
  About, then the theme picker. Check the collapsed rail and a short window.
- **About:** a dialog with the command palette's frame (not a page): logo, name, version,
  build, author, repository link, license (MIT, from `LICENSE`), all centered. Command
  `view.about` in `src/ui/keys.rs` (global, `G A`), in the palette, and on the new button.
  - Build: `build.rs` has no commit today. Add the short git hash (and `unknown` when there
    is no git, as in a source archive; `release-notes`/CI builds must still work).
  - The link must open in the system browser. See how `src/ui/app.rs` uses its opener;
    a new command needs `build.rs`'s `COMMANDS` and a capability.

## Phase 2: Pickers and Transactions

**Pickers** (`ui/js/picker.js`, `palette.js`, `index.html`): every centered list card
behaves like the palette: the key hints footer, PageUp and PageDown with the same glide,
Home and End, backdrop and ESC close, the same spacing and formatting. Share the code
rather than copying it. This covers every `choose()` caller.

**Columns:** the button is renamed **Columns**. One picker lists every column with a check
mark; choosing one shows or hides it and the picker stays open. Moving a column left or
right stays possible. At least one column stays shown.

**Table** (`ui/js/table.js`, `ui/js/views/transactions.js`):
- Default order: Date, Account, Link, Description, Amount, Transaction category,
  Transaction category from (hidden), Budget category.
- `Table` needs a per-column "hidden by default". A saved arrangement would override the
  new default order, so change the storage key (`table.transactions.v2`).
- **Date:** year on one line, `MMM DD` below it.
- **Amount:** money leaving is red, money entering green, using the theme's existing
  colors. Check contrast in all three themes.
- **Widths:** both category columns show their names in full; Description gives up the
  space (ellipsis, tooltip, and the existing expand arrow). Check long names at 1400 px and
  narrow.
- **Category subtext:** remove `.source`, so the category is centered like the budget
  category. The new column shows "Rule", "Decision model", "By hand", "Inherited"; stacked
  (covered) rows show one per line.
- **No per-row "…" button**, and no actions column. The Columns button moves to the toolbar.

**Selection bar** (`drawBulkBar()`): every action the "…" menu had is a button, shown when
it applies to the checked rows:
- Always: Set category…, Re-categorize…, Clear.
- One row: Create rule…, Link to charge…, Link to refunded purchase…, Unlink, Show linked,
  each as `can()` allows.
- Several: Create rule… only when they share a merchant or description, as today.
- `can()` and `link()`, `linkRefund()`, `unlink()`, `showLinked()` read the *selected* row.
  Make them act on the one checked row when there is one; keys with nothing checked still
  act on the selected row.
- Let the toolbar wrap onto a second line in place of hiding controls, without the rows
  jumping under the pointer when the first box is checked (reserve the space, or overlay).

## Phase 3: Budgets count and System

**Budgets** (`src/domain/plan.rs`, `src/storage/{sqlite,memory,query}.rs`,
`ui/js/views/budgets.js`): a **Transactions** column before Spent, counted as under
Decisions, for budgeted and unbudgeted lines. `spend_by_category` already returns a row
count (`n`); that is rows, not purchases. Join `transaction_links` for the settlement id;
no migration should be needed. Test in the domain cases, on both backends: a PayPal
purchase with its card charge, a multi-item charge, a refund.

**System** (`ui/js/views/system.js`, `ui/app.css`):
- Narrow the label column of the goldman, Client, Server, and Connected clients cards
  (the first four; check `SECTIONS`, and that the fourth is a fact list at all; if it is a
  table, the first three are what this is about).
- "Syncing and jobs": Institutions, Latest jobs, and Schedule share column widths.
- A copy button at the right of the rows Client, Server (in the goldman card), Web engine,
  Configuration, Shortcuts, Address, Certificate, Data folder, Database, and Log. It copies
  the value alone, not its tags. `navigator.clipboard.writeText` is already used for the
  log. Toast on success and failure.
- **Disconnect:** a red button at the right of the Client card header, with a centered
  confirm (`form({danger: true})`). Needs a `disconnect` bridge command
  (`src/ui/bridge.rs`, `app.rs`, `build.rs`, capability, and
  `config::client` to delete `client-token`), which also has to stop the event stream and
  forget the cached client. Then the app redraws as never connected: nav disabled, sidebar
  "Not connected", the button disabled as "Disconnected".
- The Server card's button reads **Change servers** when connected, and a green **Connect
  to a server** when not. Check the Connect page's URL field still behaves with no saved
  server.
- Tests in `tests/unit/ui/bridge.rs`; run `scripts/windows-check.sh clippy` and `test`.

## Phase 4: Multi-condition rules (data, server, CLI)

A rule is now: conditions, each `field kind value`, joined by AND/OR; one transaction
category; one priority.

- **Fields:** merchant, name, plaid_pfc, account, **amount**.
- **Kinds:** contains, **not_contains**, exact ("is"), **not_exact** ("is not"), regex for
  text; **between** (and only between) for amount. Between has optional inclusive ends.
  Amount is *spend*, as today: purchases positive, refunds and income negative.
- **Matching:** AND binds before OR. A negated kind on a field with two texts (Plaid
  category) is true only when neither matches. The existing Amazon exception for Merchant
  applies per condition.
- **Model** (`src/domain/model.rs`, `classify.rs`): `Rule.conditions`, replacing `field`,
  `pattern`, `match_kind`, `min_spend`, `max_spend`. `validate_rule` wants at least one
  condition, a pattern for text, a sane range for amount.
- **Migration** `012_rule_conditions.sql`: rebuild `rules` as `008` did (classifications
  reference it; keep every `rule_id`), with a `rule_conditions` table. An old rule becomes
  its text condition, AND an amount condition when it had `min` or `max`. Test the
  migration against a populated database, and see what the python-db fixtures and backup
  tests expect.
- **Everything that reads the old fields:** both storage backends, `rule_for_correction`,
  `init_rules` (dedup key), `rule_options` and `recategorize` in `src/server/api/links.rs`,
  `RuleBody` in `manage.rs`, `src/cli/read.rs` (`rules list`) and `write.rs`.
- **Test endpoint:** `/rules/test` must also take a draft rule, and answer which category
  the sample text would get with that draft placed by its priority among the stored rules.
  The server decides, so `draftMatches()` in the UI goes. A sample is text only, so amount
  conditions are ignored, and the answer says so.
- **CLI:** keep `rules add FIELD PATTERN CATEGORY` for one condition; add repeatable
  `--and "FIELD KIND VALUE"` and `--or "…"` in the order given; `--min`/`--max` stay as
  shorthand for an amount condition. `rules edit` replaces the conditions when any is given.
- **Compatibility:** an older app can't edit rules on a newer server. Decide whether
  `API_VERSION` (`src/lib.rs`) goes to 2 and say why in the commit; 007 kept no
  compatibility for removed fields.
- For this phase alone, adapt `ui/js/rules.js` and `views/rules.js` only as far as they
  must to read the new shape.

## Phase 5: The New rule dialog

(`ui/js/rules.js`, `ui/js/views/rules.js`, `ui/app.css`)

- No grey subtitle. "When the" becomes **When**, "Text" **Value**, "Its category is" **Set
  transaction category to**. "Only when the spend is" and its hint go.
- A list of condition rows: joiner (AND/OR, from the second), field, kind, value; add and
  remove buttons; keyboard reachable. Rows that AND together are visibly grouped, so the
  precedence can be seen.
- Choosing **amount** makes "between" the only kind and shows `[any] to [any]`.
- No "Try it on" heading or field. The box at the bottom gets an icon and the title **Test
  here**, holds the sample input, and says which category the sample would get with this
  rule added (from the phase 4 endpoint), including when an earlier rule wins. No "Choose
  its category to see…" text.
- Keep the match preview and the apply offer. Keep the dialog scrollable with many rows.
- The Rules page's sentences and Amount column show multiple conditions readably.
- "Create rule" from Transactions prefills one condition.

## Phase 6: The Re-categorize dialog

(`ui/js/recategorize.js`, `src/domain/classify.rs` `RedoPreview` and `Redo`,
`src/server/api/operations.rs`, `src/server/services.rs`)

- No subtitle. **How to re-categorize**: "Decision model and rules", "Decision model only",
  "Rules only". **Transactions to include**: All time, The last 30 days, The last 90 days,
  **Custom**.
- Custom shows start date and end date beneath, both inclusive, end not before start.
  `Redo::Since` needs an `until`, in the preview and the run; a server without it must not
  run over more than was asked (a new field an old server ignores would do that; check).
- **What will change:** a red or amber alert box with a warning icon, holding a short table
  or bullets of the counts (not prose).
- **What will not change:** a second, informational box below, with the number chosen by
  hand and the number inherited from a pending transaction, within the same source and date
  range. The server's preview has to count them. Hidden when both are 0. The old hint goes.
- Selected-transactions mode gets the same two boxes, counting within the selection.
- The progress view and its end states are not part of the request; leave them.

## Phase 7: HTML replicas, docs sweep, release

**Replicas** in `~/goldman-screens/`, after all the changes, so they show the app as it is:
- One static HTML page per screen or state, plus `index.html` listing them with when each
  appears. They open from disk, with the app's CSS copied beside them, and switch between
  day, dusk, and night.
- Faithful markup matters: render the real templates rather than retyping them. One way:
  serve a copy of `ui/` with a stub `js/tauri.js` feeding made-up data (never the real
  database), drive each state in a headless browser, and save the DOM.
- Make the inventory by grep, not memory: every `toast(` (about 60), `form({`, `choose({`,
  `<dialog`, banner, `empty-state`, `about-empty`, `form-error`, `role="alert"`, and each
  view's loading and failure states; also the Link window (`ui/js/link.js`).
- The request names these: every state of the Re-categorize progress view (stages, waiting,
  rate-limit notice, decision model failures, old server, finished, moves list, "already
  running"), every toast (including sync outcomes), and every step and error of the Connect
  screen.

Then: sweep the user guide for the old names and screens, follow the `git-release` skill
(0.38.0), check `ssh-add -l` lists the key, `git push`, watch with `scripts/ci-watch.sh`,
and report the result.

## Notes from earlier phases

From phase 1:

- `scripts/windows-check.sh` was not run: portal lacks the `x86_64-pc-windows-gnu` target and
  mingw (`scripts/windows-check.sh setup`, which needs sudo). Phase 1 added a process spawn
  (`src/system/browser.rs`, `rundll32` on Windows), so run `clippy` and `test` once it is set
  up, and before phase 7's push at the latest. Phase 3 needs it too.
- The `git-workflow` and `git-commit` skills (and `git-release`) are broken symlinks on
  portal: their target under `~/.local/share/encamp` is missing. Phase 1 followed the style
  in `git log`.
- In `scripts/ui-harness.sh`, a chord typed as `keys g a` loses its first key. Use
  `keys g -s 300 a`.
- Phase 2: the category subtext still exists and now reads "decision model" for `jev`
  (`categoryCell`, `SOURCES`). About is a `command-dialog` with no list, sharing the
  palette's open animation by id in `app.css`.
- Phase 7: the stub for `state` needs `build`, `author`, `repository`, and `license`, which
  About shows.
