---
Status: Approved
Level: Light
Date: 2026-12-29
Plan: Needed
Request: "The remaining phases (2–7) of plan.md for the changes in ../../requests/2026-12-28-changes.md, plus the additions below, released as 0.39.0"
---

# The 2026-12-28 changes, released as 0.39.0

## Summary

The rest of the 2026-12-28 request: Transactions, Budgets, System, multi-condition rules, the Re-categorize dialog and HTML replicas of rare screens. Added on 2026-12-29: a screenshot gallery, narrow Budgets images in the README, no "Experimental" line, a Plaid Category column, and your decisions on existing on-screen text. Phase 1 (wording, sidebar, About) shipped in 0.38.0 without review.

## Outcome

Built 2026-12-29 in nine sessions on `feat/0.39.0`: slices 1 to 15 of the [plan](plan.md), nothing
cut. Not yet reviewed, released, pushed or merged into `main`.

Verified on the final code: `ci-check.sh` passed (1955 Rust tests, 4 sandbox tests ignored; 71 relay
tests). `windows-check.sh clippy` and `test` passed after the last session that changed platform
code. The main flows were driven in the UI harness with sample data.

Not verified: the app on Windows, linking a bank again against Plaid, and a successful answer from a
real decision model.

Departures from the design are listed under the plan's [Deviations](plan.md#deviations), for you to
approve at Review, with the screens and wording in `~/goldman-ui-examples/0.39.0/index.html`.

## Scope

- Phases 2–7 of the [plan](plan.md), as changed by the decisions below, and the additions.
- Review also covers phase 1 (commits `cb6d5fd`..`e860b87`).

## Out of scope

- The Re-categorize progress view and its end states, apart from FR-033, FR-034, FR-041 and FR-042.
- On-screen text on the Analytics and Alerts pages; you will review those later.
- Work on the About window; you will bring it up later.
- A choice of decision model provider.
- Times in the Custom date range.
- Automated tests for the app's JavaScript.
- A known flaw, left as it is: correcting an Amazon item's category can suggest a rule `merchant is "Amazon"`, which can't match that item.

## Requirements

"Seen" means checked in screenshots from `scripts/ui-harness.sh`, in day, dusk and night.

### Transactions and list cards

| ID | Requirement | Verified by |
|---|---|---|
| FR-001 | Every centered list card behaves like the command palette: key hints, PageUp/PageDown with the same glide, Home/End, Esc and backdrop close, same spacing | Seen; each key tried |
| FR-002 | A **Columns** button opens one card listing every column with a check mark. Enter shows or hides and the card stays open; Shift+↑/↓ moves the column; at least one stays shown | Seen; each key tried |
| FR-003 | Default columns: Date, Account, Link, Description, Amount, Plaid Category (hidden), Transaction Category, Transaction Category From (hidden), Budget Category. Saved arrangements reset once | Seen with a new and an old profile |
| FR-004 | Plaid Category shows Plaid's detailed code, else the primary code, else nothing | Seen |
| FR-005 | Date shows the year with `MMM DD` below. Category cells are centered with no subtext; the source (Rule, Decision model, By hand, Inherited) is in its own column, one line per covered purchase | Seen; API test for covered purchases |
| FR-006 | Amounts: money out red, money in green, pending grey, zero uncolored, struck-through grey | Seen; contrast checked |
| FR-007 | Category names show in full; Description shrinks first, keeping its ellipsis, tooltip and expand arrow | Seen at 880, 936 and 1400 px |
| FR-008 | No per-row "…" button. Checked rows get buttons: Set category…, Re-categorize…, Clear; with one row, Create rule…, Link to charge…, Link to refunded purchase…, Unlink and Show linked where each applies; with several, Create rule… only if they share a merchant or description. Rows don't jump when the first box is checked | Seen for each kind of row |
| FR-009 | With one row checked, keys act on it. With several, E sets the category of all, and L, Shift+L, U and V only say to check one. With none, they act on the highlighted row. Setting one row's category offers "Also add a rule" | Each case tried |

### Budgets

| ID | Requirement | Verified by |
|---|---|---|
| FR-010 | A **Transactions** column before Spent counts payments for each category shown, budgeted or not: PayPal with its card charge is 1, a charge for three Amazon items is 1, refunds and interest or dividends earned are 0, interest charged is 1 | Domain tests on both storage backends; seen |

### System

| ID | Requirement | Verified by |
|---|---|---|
| FR-011 | Narrower label column on the goldman, Client and Server cards; the "Syncing and jobs" cards share column widths | Seen |
| FR-012 | Copy buttons for Client, Server, Web engine, Configuration, Shortcuts, Address, Certificate, Data folder, Database and Log, copying the value alone, with a toast on success or failure | Each pasted back |
| FR-013 | A red **Disconnect** button on the Client card, also a palette command. Two confirmations, the second after typing `disconnect`, with the wording in the [plan](plan.md#disconnect-dialog-text) | Seen |
| FR-014 | Disconnect revokes only this device's token on the server, then forgets it here and stops the app's live connections | Server and bridge tests |
| FR-039 | If the token can't be revoked, because the server can't be reached or for any reason but "token not accepted", Disconnect is refused with a dialog that offers **Disconnect anyway**. That dialog also warns what forcing it does; one more confirmation follows, after typing `disconnect`, showing the commands to revoke and reissue the token, each with a copy button. Wording in the [plan](plan.md#disconnect-dialog-text) | Bridge tests; seen |
| FR-040 | Connecting elsewhere (**Change servers**, `goldman connect`) deletes the old token on the previous server once the new connection works. If it can't, you stay connected to the new server and are told the old token remains, why, and how to revoke it. Entering the same token again keeps it | CLI and bridge tests; seen |
| FR-015 | When disconnected: the button is a greyed **Disconnected**, the Server card shows a green **Connect to a server** (connected: **Change servers**), and Connect fills in the old address | Seen; bridge tests |

### Rules

| ID | Requirement | Verified by |
|---|---|---|
| FR-016 | A rule has one or more conditions joined by and/or (and binds first), one transaction category and one priority. Fields: merchant, description, Plaid category, account, amount. Text: contains, does not contain, is, is not, regex. Amount: between, with at least one end; purchases are positive. Rules made only of amount or "not" conditions are allowed | Matching tests |
| FR-017 | On imported Amazon lines, Merchant conditions read the item's name. A transaction with no Plaid category matches "Plaid category is not X" | Matching tests |
| FR-018 | Existing rules match the same transactions after the upgrade, and the server backs up the database before upgrading it | Migration test on a populated database |
| FR-019 | The New rule dialog: no subtitle; each "or" alternative is its own card of "and" rows, with **When** left of its first row and no "Value" heading; **Set transaction category to** and **Priority** are labeled to the left; amount shows `[any] to [any]`; rows and cards can be added and removed; no spend field or "Try it on". The Rules page shows several conditions readably; Create rule from Transactions fills in one | Seen |
| FR-020 | **Test here** takes a description, plus amount, account or Plaid category when the entered conditions use them, and shows the category the sample would get with this rule added. It says when the answer depends on something not asked | API tests; seen |
| FR-021 | `rules add` keeps one positional condition and takes repeatable `--and` and `--or` in order, with `--min`/`--max` for amount. `rules edit` replaces all conditions; single-condition flags work only on a simple rule (one text condition, with or without an amount range) | CLI tests |
| FR-022 | "Hide Plaid categories" covers only simple Plaid category rules, and `rules init` recreates one you added other conditions to | Tests |

### Re-categorize

| ID | Requirement | Verified by |
|---|---|---|
| FR-023 | No subtitle. **How to re-categorize**: Decision model and rules (default), Decision model only, Rules only. Rules only leaves unmatched transactions alone; model only asks about every included one. "Which categories to redo" stays | Classification tests; seen |
| FR-024 | **Transactions to include**: All time, last 30 days, last 90 days, Custom. Custom has inclusive start and end dates, either may be empty (any), end not before start, matched on the authorized date, else posted | Tests; seen |
| FR-025 | A red or amber **What will change** box with a warning icon lists the counts. An informational **What will not change** box counts hand-chosen and inherited transactions in the range or selection, hidden when both are 0 | API tests; seen |
| FR-026 | `reclassify` takes the method and an end date, and its dry run shows what won't change | CLI tests |

### Existing on-screen text

Numbers are your subtext inventory's; the [plan](plan.md#existing-on-screen-text) has each file and string. Text you didn't name stays.

- 67–69 are blue notices; 59 is a yellow warning titled "Warning".
- 72, for a category with no budget: "The *{category}* category will be removed from Budgets. You can restore it at any time. Past spending will remain in reports."
- With 30 removed, the **Net worth over time** card is hidden until there are two days of readings.

| ID | Requirement | Verified by |
|---|---|---|
| FR-032 | Removed: 11, 16, 17, 25, 26, 28, 29, 30, 65, 66, 77. The Add a budget category dialog also loses its **Name** field label | Seen |
| FR-033 | Kept and reworded as regular text or a styled alert: 02, 06, 07, 24, 31, 58, 59, 63, 67–69, 71, 72, 78, 79, and the error in 23 | Seen; wording read against the plan |
| FR-034 | Data shown as sentences or sublines becomes fields or columns: 18, the progress line beside 23, 73, 74, 88, 89 | Seen |
| FR-035 | **Sort by** lists each sortable column twice, ascending and descending, in every table | Seen; each choice tried |
| FR-036 | The empty Categories page has a button that adds the starting set, above the command | Bridge test; seen |
| FR-041 | When a re-categorization completes, its progress dialog stays open, showing the final counts, until you close it. In the window that started the run, the list of moved transactions follows | Seen for a started and a reopened dialog |
| FR-042 | In the dialogs this work changes, a red error is the first element, a form's save error included; a check on one field stays beside its field. Other dialogs are left as they are, and this is not a rule for new ones | Seen |

### Linking a removed bank again

| ID | Requirement | Verified by |
|---|---|---|
| FR-037 | Linking a removed bank again counts nothing twice. A new account with the same institution, type, subtype, mask and name as a removed one takes it over: the old account is retired, and its transactions from the new one's earliest date are hidden. Older history stays. An account with no match, or more than one, is left alone and named in the link result. A link made with **Replace** takes over the replaced link's accounts the same way, instead of hiding everything from one date. Only links made from 0.39.0 on | Sync tests on both storage backends; token and API tests |
| FR-038 | What you set on a hidden transaction moves to its new copy, when exactly one hidden and one new transaction on the account share date, amount and description: a category chosen by hand (or inherited from one), charge and refund links, and unlinked pairs. A choice already on the copy wins. Other links on hidden transactions are deleted, and automatic ones are found again | Sync and reconcile tests on both storage backends |

### Versions, screens, docs and release

| ID | Requirement | Verified by |
|---|---|---|
| NFR-001 | The API version is 2. 0.38.0 and 0.39.0 refuse each other before anything changes, naming the side to upgrade | Client and server tests |
| FR-027 | `~/goldman-screens/` holds an HTML replica of every dialog and screen state, toasts together on one page, an index saying when each appears, day/dusk/night opening in night, openable from disk | Inventory by search; each page opened |
| FR-028 | The README shows Budgets at 936×961 in day, dusk and night, side by side | Seen on the rendered page |
| FR-029 | A gallery page linked from the README shows the ten sidebar pages and Connect, at 936×961, in night | Each image looked at |
| FR-030 | A committed script with its sample data retakes FR-028 and FR-029 | Run it from a clean tree |
| NFR-002 | Screenshots and replicas hold no real financial data and nothing from your machine or server | Each looked at |
| FR-031 | The README's "Experimental" line is gone; docs match; 0.39.0 is released | Review; CI green |
| NFR-003 | New and changed screens show data as fields, values and tables, not prose, with no subtext under elements unless you ask or convention calls for it (your `ui-elements` skill) or you kept it above | Every line of text on each screen read |

## Constraints

- [AGENTS.md](../../../AGENTS.md): capped builds, `ci-check.sh` before pushing the version bump, docs in step, approval for interface changes.
- This machine's app is connected to your real server, so screenshots come only from the throwaway harness.

## Prototype findings

Two HTML replicas of the New rule dialog: a flat list with and/or switches, and a card per "or". You chose the cards and rejected the list.

- **Labels:** as in FR-019, which drops the request's "Value" heading.
- **Matches:** a count, labeled totals (Will change, Already there, Earlier rule, Set by hand; zeros left out) and a table of sample transactions, greyed when they won't change. No sentences.
- **Test here:** inputs keep their placeholders; the result is labeled values, or "Depends on" with a table.
- **Errors** sit beside their field. **The apply confirmation** is labeled totals and two buttons.

## Quality attribute priorities

1. Nothing is lost by surprise: categories, rules or access.
2. Counts and rule matches are correct.
3. The app is clear and consistent.
4. The code stays simple and reuses what's there.
5. Older versions keep working.

## Design

No new module, and no module changes what data it owns.

### Modules and interfaces

**HTTP API:** every route moves to `/api/v2`, and `API_VERSION` is 2. An older peer gets "not found" with the version header, so nothing runs.

| Route | Change |
|---|---|
| `POST /rules`, `PUT /rules/{id}`, rule previews | The rule is `when`, `category` or `category_id`, `priority`, `enabled` |
| `POST /rules/test` (replaces `GET`) | `{text, amount?, account?, plaid_category?, draft?, id?}` → `{depends_on: [field], outcomes: [{category, rule, draft}], draft_matches}` |
| `rule-options`, `PUT …/category` | A suggested or chosen rule is one `{field, op, value}` |
| `POST /classify`, `/classify/preview` | Adds `until` (inclusive) and `method` (`both`, `model`, `rules`) |
| `/classify/selected`, its preview | Adds `method` |
| Redo previews | Add `by_hand` and `inherited`, counted in the range or selection |
| `DELETE /devices/self` (new) | Revokes that token, and no other |
| `GET /budgets/plan` | Budgeted lines and `unbudgeted` entries add `payments`; which rows show is unchanged |
| `GET /transactions` | Each covered purchase adds `source` |
| `GET /classify/progress` | Adds `last`, the finished run's final counts |

A rule's conditions, at exactly two levels (outer "or", inner "and"):

```json
{"when": {"any": [{"all": [
  {"field": "name", "op": "contains", "value": "CREDIT CARD"},
  {"field": "amount", "op": "between", "min": "50.00"}
]}]}, "category": "credit-card-payments", "priority": 100}
```

`op` is `contains`, `not_contains`, `exact`, `not_exact`, `regex` or `between`.

**domain** holds all matching, so callers never read conditions one by one:

```rust
pub struct Rule { id, priority, when: Conditions, transaction_category_id, created_from, enabled }
pub struct Conditions { pub any: Vec<AllOf> }          // AllOf { all: Vec<Condition> }
pub enum Condition {
    Text { field: RuleField, op: TextOp, value: String },
    Amount { min: Option<Money>, max: Option<Money> },
}
pub enum Redo { Between { since: Option<Date>, until: Option<Date> }, Ids(Vec<String>) }
pub enum Method { Both, Model, Rules }                 // passed to redo and its preview
```

- **Matching:** `not_x` is exactly the opposite of `x`, so "Plaid category is not X" means neither of its two codes is X. A rule with no conditions matches nothing, and one bad pattern skips the whole rule.
- **Test here** is three-valued; its `text` stands for merchant and description: a condition on a field the sample lacks is "unknown", and the answer lists what it depends on.
- **Method** reuses the pipeline: rules only runs with no classifier, model only with no rules.

**Re-link and Replace:** when a link is made, the server records in its token entry the accounts it takes over (`resumes`, a new optional field): matching ones of the replaced Items, or of Items no longer in the token store. Sync hides each one's overlap from its new account's earliest date. A replaced Item and all its accounts are still retired. An entry without the field, linked before 0.39.0, keeps today's whole-Item cutoff. The transaction that hides rows also does FR-038, so no link is left on a hidden row.

**storage:** the same operations; a `Rule` is read and written whole. `open` backs up an existing database before any pending migration.

**CLI:** kinds are `contains`, `not-contains`, `exact`, `not-exact`, `regex`, and `between MIN..MAX` with either end empty.

| Command | Change |
|---|---|
| `rules add FIELD PATTERN CATEGORY` | Adds `--and` and `--or "FIELD KIND VALUE"`, in order. `FIELD` may be `amount` with `MIN..MAX`. `--min`/`--max` join the first condition with "and" |
| `rules edit ID` | `--when "FIELD KIND VALUE"` with `--and`/`--or` replaces all conditions |
| `rules list` | One `WHEN` column (conditions joined by and/or) replaces field, kind, pattern and spend |
| `rules test TEXT` | Adds `--amount`, `--account`, `--pfc`; prints what the answer depends on |
| `reclassify` | Adds `--until` and `--method` |
| `connect` | Deletes the old token; says so, with the reason and the revoke command, when it can't |

**App:** the bridge allow-list adds `POST /categories/init`; a `disconnect(local_only)` bridge command; `state` adds `saved_url`, apart from whether you're connected; `config::client` saves the device name and server version, which `/about` already returns, beside the token, for the dialogs; `config::client` removes the saved token; `system`'s file seam gains `remove`.

### Data and state

- Migration 012 adds `rule_conditions` (rule, group, position, field, op, value, amounts), fills it from each rule, then drops the old columns. An old spend range becomes an "and" amount condition. Rule ids are kept.
- Deleting a rule deletes its conditions; editing replaces them in the same transaction.
- The pre-upgrade copy is `backups/pre-v12-goldman.db`, a name the nightly pruning never matches. It is made while holding the write lock, after checking the version again, written aside and then renamed, so two openers can't damage it. A retry replaces it. If it can't be written, nothing is migrated.

### Failures and trust

- **Disconnect:** the server is checked when you press it, and revoked before the local token is removed. A "token not accepted" answer counts as already revoked. Any other failure, at the press or at the revoke, changes nothing: only **Disconnect anyway** and the typed confirmation after it forget the token locally. Their commands are `goldman server token revoke NAME` and `token add NAME`; a name that still has a token can't be added again. If the app never learned its name, it shows `goldman server token list` too.
- **Re-categorize:** `until` before `since` is refused. A half-typed date is refused rather than read as empty, and the button stays off until the preview for the current values has arrived.
- **Rules:** conditions are validated on the server: at least one group, each with at least one condition, a value for text, a compiling regex, at least one amount end, minimum not above maximum.

### Testing

| Seam | Covers |
|---|---|
| `domain` (both storage backends) | Matching, negation, the Amazon exception, test verdicts, redo selection and methods, payment counts |
| Storage integration | Migration 012 on a populated database, the backup, cascades |
| Server API, client | v2 routes, version refusal both ways, `devices/self` |
| Bridge, CLI | Disconnect, revoking on connect, `--and`/`--or` order, refusals |
| Screenshot harness | Every screen change |

## Alternatives considered

- **A flat condition list with joiners:** every reader would have to apply "and binds first" itself.
- **Keeping `/api/v1` with a version check before writes:** more logic, and an old client's writes would still run.

## Decisions

- **Kept from the plan:** and binds before or; date pickers without times; "decision model" wording.
- **Method and filter are two controls:** the new names say how to categorize, and the old filter is still useful.
- **API version 2:** the new rule format breaks old clients; you upgrade both together.
- **Disconnect revokes on the server** (replaces the plan's local-only removal), so reconnecting just works.
- **Offline, Disconnect refuses first** and keeps a confirmed way through, so a stray token is never left by accident and a lost server can still be left.
- **Connecting elsewhere deletes the old token without asking**, unlike Disconnect.
- **Count payments, not the glossary's purchases:** one Amazon charge can hold several purchases.
- **"Allocation"** stays as the label; the glossary now defines it.
- **Screenshots are night** unless several themes are asked for.

## Checks

- **Independent challenge:** done for the rules migration, Disconnect and the date range, then again for re-linking and offline Disconnect. FR-040 to FR-042 came later and were not challenged.
- **Understanding check:** walked through offline Disconnect; you replaced the behavior (FR-039).

## Approvals

| What | Approved on |
|---|---|
| Scope and requirements, with the New rule layout | 2026-12-29 |
| Disconnect dialogs; Replace by account and revoking the old token on connect, in 0.39.0 | 2026-12-29 |
| Changing-rows, progress and old-token screens | 2026-12-29 |
| FR-042 narrowed to this work's dialogs; colors for 59 and 67–69, 72 without a budget, the empty net worth card (at Plan) | 2026-12-29 |
| Module responsibilities and seams, interfaces, dependencies and data ownership, with the glossary's **Rule** entry | 2026-12-29 |

## Open questions

None.
