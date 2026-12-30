---
Status: Done
Level: Light
Plan: Approved
Date: 2026-12-29
Work branch: feat/0.39.0
Request: "The remaining phases (2–7) of this plan for the changes in ../../requests/2026-12-28-changes.md, plus the additions below, released as 0.39.0"
---

# The 2026-12-28 changes, released as 0.39.0

## Summary

The rest of the 2026-12-28 request: Transactions, Budgets, System, multi-condition rules, the Re-categorize dialog and HTML replicas of rare screens. Added on 2026-12-29: a screenshot gallery, narrow Budgets images in the README, no "Experimental" line, a Plaid Category column, and your decisions on existing on-screen text. Phase 1 (wording, sidebar, About) shipped in 0.38.0 without review.

## Outcome

Built 2026-12-29 in nine sessions on `feat/0.39.0`: slices 1 to 15 of the plan, nothing
cut. Reviewed the same day for spec, standards, architecture and bugs, and fixed as you approved.
Not released, pushed or merged into `main`.

Verified on the final code: `ci-check.sh` passed (1958 Rust tests, 4 sandbox tests ignored; 71 relay
tests). `windows-check.sh clippy` and `test` passed after the last build session that changed
platform code; the review changed none. The changed screens were seen in the UI harness with sample
data, and the images in `docs/images/` retaken.
The HTML replicas in `~/goldman-screens/` (FR-032) were not remade: they show the screens from before
the Review.

Not verified: the app on Windows, linking a bank again against Plaid, connecting to a server that
moved between two real machines, and a successful answer from a real decision model.

Fixed at Review:

- A server that moved to a new address no longer tells you to revoke the new token.
- `rules add` takes amounts below zero; `reclassify --method rules` no longer blames a missing
  classifier; the harness keeps your database and token settings from its throwaway server.
- Re-categorize counts what stays under **What will not change**; **Added by** says **Plaid
  categories** only for the rules `rules init` makes; category columns have one line per covered
  purchase.
- The disconnected banner no longer repeats "Cannot reach the server at".
- Your screen changes: the Transactions rows (FR-008, FR-043), with no second set of buttons for
  checked rows and one **Re-categorize…**, the empty Balances page's command below its button, headings instead of **Sort by**
  (FR-035), the arrow on a cut institution name (FR-044), **Link an account** on an empty Balances
  page (FR-045), **PgUp** and **PgDn**, the disconnect dialogs, "starter set", bold names, notices
  under their fields, banners as wide as the cards, the stuck card title's border, and horizontal
  scrollbars that stay after a sort.
- Docs: one "Server and clients" glossary section, with **Paired** and **Disconnect**, and no
  claims about servers older than 0.37.

Accepted as they are:

- The plan's [Deviations](#deviations).
- A category carried to a re-linked copy from an inherited one becomes **By hand**.
- Two new link warnings: "Not matched to a removed account, so nothing was hidden: …" and "Could
  not save which accounts this link carries on: …".
- The app gives up on the server check and the token deletion after 30 seconds.
- `rules test` skips a rule with a bad regex, and migrations run under one lock.
- `client` also deletes the device's token and words the commands for it, and can end an event
  stream (`only_while`).
- Some new tests stand outside test groups.
- A category name that wraps can still push the lines of the category columns apart.

## High-impact changes

Please read these before releasing. A mistake in one of them loses rules, access or history.

### Your rules are rewritten when the upgraded server first starts

A rule used to be one field, one pattern and an optional spend range, in columns of the `rules` table. Migration 012 moves them into a new `rule_conditions` table and drops those columns. If the copy is wrong, rules match other transactions, or none, from then on.

Each rule keeps its id. Its text condition is copied first, then its spend range as a second condition:

```sql
INSERT INTO rule_conditions (rule_id, group_no, position, field, op, value)
SELECT rule_id, 0, 0, field, match_kind, pattern FROM rules;
```

```sql
INSERT INTO rule_conditions
    (rule_id, group_no, position, field, op, min_cents, max_cents, currency)
SELECT rule_id, 0, 1, 'amount', 'between', min_cents, max_cents, currency
FROM rules
WHERE min_cents IS NOT NULL OR max_cents IS NOT NULL;
```

Both go in group `0`, and conditions in one group are joined by "and", which is what a rule with a spend range already meant.

Before any pending migration, the server copies the database:

```rust
    let versions = migrate_after(&mut conn, MIGRATIONS, |latest| {
        copy_before_upgrade(path, latest)
    })
```

The copy is `backups/pre-v12-<database file name>` beside the database, a name the nightly pruning never deletes. If it can't be written, nothing is migrated. 0.38.0 refuses an upgraded database, so going back means stopping the server and putting that copy back, which loses what happened since.

Tested on a filled version 11 database (`every_rule_matches_the_same_transactions_after_the_upgrade`, `nothing_is_migrated_when_the_copy_cannot_be_made`). Not tried on your database.

Source: [012_rule_conditions.sql](../../../crates/goldman/migrations/012_rule_conditions.sql), [storage/mod.rs](../../../crates/goldman/src/storage/mod.rs), [upgrade.rs](../../../crates/goldman/tests/integration/upgrade.rs)

### A device can now delete its own token

Before, only `goldman server token revoke` on the server ended a token. Now **Disconnect** does, and so does connecting elsewhere. If this is wrong, another device loses access, or a token stays good while you think it is gone.

The server deletes the token the request was made with, matched by its hash, so no other token is touched, not even a newer one of the same name:

```rust
        let gone = hash(token);
        self.change(|devices| {
            devices.retain(|d| d.hash != gone);
            Ok(())
        })
```

Disconnect deletes on the server first:

```rust
            Client::new(self.remote.transport(url, pin)?, token).delete_own_token()?;
        }
        config::client::remove_token(self.fs.as_ref(), &config)?;
```

The first `?` stops on any failure, so the copy here is kept. A token the server already refuses counts as deleted. **Disconnect anyway** skips the server call and leaves the token good there.

When you connect elsewhere, the old token is sent to the new address only if the certificate there is the old one:

```rust
    let at = if previous.fingerprint.eq_ignore_ascii_case(fingerprint) {
        url.to_owned()
    } else {
        previous.url
    };
```

Either way the connection is pinned to the old certificate (`previous.fingerprint`), so another server can't receive the old token.

Tested against the server in the CLI and bridge tests (`the_old_token`, `connecting_elsewhere`). Not tried between two real machines.

Source: [devices.rs](../../../crates/goldman/src/server/devices.rs), [bridge.rs](../../../crates/goldman/src/ui/bridge.rs), [connect.rs](../../../crates/goldman/src/cli/connect.rs)

### Linking a bank again hides the history it downloads twice

Before, linking a removed bank again counted its history twice, and **Replace** hid everything on the old link from one date. Now each new account takes over its old one. If the match is wrong, real transactions disappear from your totals.

An old account matches a new one when type, subtype, mask and name are all the same, and nothing else is ambiguous:

```rust
        let one_account = !matches.is_empty()
            && matches.iter().all(|old| items.insert(&old.item_id))
            && matches
                .iter()
                .filter(|old| old.retired_at.is_none())
                .count()
                <= 1
            && new.iter().filter(|other| of(other) == wanted).count() == 1;
```

On each sync, the old account's transactions from the new one's first day on are hidden:

```rust
            if let Some(cutoff) = cutoff {
                let old = account_transactions(tx, old_id)?;
                overlap.extend(old.into_iter().filter(|t| t.date >= cutoff));
            }
```

Hidden rows are marked removed, not deleted, but nothing in goldman brings them back. A category you chose by hand moves to the new copy only when exactly one hidden and one new transaction share date, amount and description:

```rust
    lone(hidden)
        .into_iter()
        .filter_map(|(like, old)| Some((old?.to_owned(), new.get(&like).copied()??.to_owned())))
        .collect()
```

Otherwise your choice stays on the hidden row and the new one is categorized afresh.

Tested on both storage backends (`taking_over`, `carrying_over`). Never run against real Plaid: if your bank reports the same account with another mask or name, nothing is taken over, its history counts twice, and the link result names the account.

Source: [link.rs](../../../crates/goldman/src/server/link.rs), [sync.rs](../../../crates/goldman/src/sync.rs)

## Scope

- Phases 2–7 of the plan, as changed by the decisions below, and the additions.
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
| FR-008 | No per-row "…" button. Checked rows get buttons: Set category…, Re-categorize…, Clear; with one row, Create rule…, Link to charge…, Link to refunded purchase…, Unlink and Show linked where each applies; with several, Create rule… only if they share a merchant or description. The buttons show in the search row, on the lines below when they don't fit, which moves the table down. Re-categorize… is the row's one button, and covers the checked rows while there are any | Seen for each kind of row |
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
| FR-013 | A red **Disconnect** button on the Client card, also a palette command. Two confirmations, the second after typing `disconnect`, with the wording in the [plan](#disconnect-dialog-text), but the alerts are titled **Warning** and the second dialog **Confirm disconnect**, its confirm field red | Seen |
| FR-014 | Disconnect revokes only this device's token on the server, then forgets it here and stops the app's live connections | Server and bridge tests |
| FR-039 | If the token can't be revoked, because the server can't be reached or for any reason but "token not accepted", Disconnect is refused with a dialog that offers **Disconnect anyway**. That dialog also warns what forcing it does; one more confirmation follows, after typing `disconnect`, showing the commands to revoke and reissue the token, each with a copy button. Wording in the [plan](#disconnect-dialog-text) | Bridge tests; seen |
| FR-040 | Connecting elsewhere (**Change servers**, `goldman connect`) deletes the old token on the previous server once the new connection works, or through the new address when the certificate is the same (the server moved). If it can't, you stay connected to the new server and are told the old token remains, why, and how to revoke it. Entering the same token again keeps it | CLI and bridge tests; seen |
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
| FR-025 | A red or amber **What will change** box with a warning icon lists the transactions included, those a rule would move and those the decision model would be asked about. An informational **What will not change** box counts those a rule leaves as they are, those left alone, and hand-chosen and inherited ones, in the range or selection; hidden when all are 0 | API tests; seen |
| FR-026 | `reclassify` takes the method and an end date, and its dry run shows what won't change | CLI tests |

### Existing on-screen text

Numbers are your subtext inventory's; the [plan](#existing-on-screen-text) has each file and string. Text you didn't name stays.

- 67–69 are blue notices; 59 is a yellow warning titled "Warning".
- 72, for a category with no budget: "The *{category}* category will be removed from Budgets. You can restore it at any time. Past spending will remain in reports."
- With 30 removed, the **Net worth over time** card is hidden until there are two days of readings.

| ID | Requirement | Verified by |
|---|---|---|
| FR-032 | Removed: 11, 16, 17, 25, 26, 28, 29, 30, 65, 66, 77. The Add a budget category dialog also loses its **Name** field label | Seen |
| FR-033 | Kept and reworded as regular text or a styled alert: 02, 06, 07, 24, 31, 58, 59, 63, 67–69, 71, 72, 78, 79, and the error in 23 | Seen; wording read against the plan |
| FR-034 | Data shown as sentences or sublines becomes fields or columns: 18, the progress line beside 23, 73, 74, 88, 89 | Seen |
| FR-035 | Tables sort by clicking a heading; there is no **Sort by** list. From the keyboard, Tab reaches the headings, ← and → move along them, Enter sorts and Shift+S reverses | Seen; each way tried |
| FR-036 | The empty Categories page has a button that adds the starter set, above the command | Bridge test; seen |
| FR-041 | When a re-categorization completes, its progress dialog stays open, showing the final counts, until you close it. In the window that started the run, the list of moved transactions follows | Seen for a started and a reopened dialog |
| FR-042 | In the dialogs this work changes, a red error is the first element, a form's save error included; a check on one field stays beside its field. Other dialogs are left as they are, and this is not a rule for new ones | Seen |

### Screens, added at Review

| ID | Requirement | Verified by |
|---|---|---|
| FR-043 | Transactions keeps Search, Filter, Columns and Re-categorize on one row, checked rows or not; the filter chips stay while rows are checked | Seen at 880, 936 and 1700 px |
| FR-044 | An institution name too long for its column has an arrow that shows it in full | Seen |
| FR-045 | The empty Balances page has a **Link an account** button | Seen; clicked |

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
| At Review: its fixes, with the changes to FR-025 and FR-040 and the glossary, and the departures under Outcome | 2026-12-29 |
| At Review: your screen changes, FR-008 with no room kept for the buttons, FR-035 without the **Sort by** list, and FR-043 to FR-045 | 2026-12-29 |
| After Review: checked rows reveal buttons in the search row, one Re-categorize…, and the Balances command below its button | 2026-12-29 |

## Open questions

None.

## Notes

### Define progress (2026-12-29)

- Level: Light, plus an independent challenge of the design (step 3.11), aimed at the rules
  migration, Disconnect and the Re-categorize date range.
- Done 2026-12-29: requirements, design, screens and interfaces approved. See [Next phase](#next-phase).
- The user is strict about on-screen wording: follow `~/.agents/skills/ui-elements/SKILL.md`
  in every screen (data as data, no subtext; input placeholders stay).

#### New rule layout (from the chosen prototype, since deleted)

- Dialog about 40rem, title "New rule", no subtitle. One card per "or" alternative, with a
  centered "OR" divider between cards and a "+ or" button below the last.
- Card rows: a fixed left column holding "When" (first row) or "and" (later rows), field
  select, kind select, value input (amount: `[any] to [any]`), remove button. "+ and" at the
  card's foot. No column headings.
- "Set transaction category to" and "Priority" labeled at the left, controls aligned. No
  priority hint.
- Matches: heading with a count badge; stat tiles (like `.redo-stats`) Will change, Already
  there, Earlier rule, Set by hand, zeros omitted; table Date, Description, Current category,
  Amount (4 sample rows), rows that won't change greyed with the reason in a tooltip. Hidden
  until every condition is complete.
- "Test here" box with a flask icon: Description input (placeholder "e.g. CHASE CREDIT CRD
  AUTOPAY"), then Amount (placeholder "e.g. 75.00"), Account, Plaid category only when the
  entered conditions use them. Result as tiles: Category, Decided by, Priority, This rule,
  When; undetermined: "Depends on" tile and a table Category, When, Decided by.
- Validation errors beside their field ("Required", "From or to required", "Not a number",
  "From is above to", "Invalid regex: …"). Apply confirmation: "Apply to existing
  transactions?", New category tile, the four counts, Cancel and Apply.
- Conversion actions accepted, alongside the change: behavior IDs for rule matching
  (`DOMAIN-B008`+); a committed screenshot script and sample data; no JavaScript test toolchain.
- Glossary: added **Allocation** and **Payment**. No "Condition" entry (generic term; the user
  rejected it). The **Rule** entry says "A condition": change to "one or more" with the docs
  approval at 3.14.
- `design.md` wins over the sections below, which are the 2026-12-28 plan against `22a5020`.
  Stale there: release is 0.39.0 (`chore/release-0.39.0`); guides are `docs/USER_GUIDE.md` and
  `docs/DEVELOPER_GUIDE.md`; skills are `git-workflow` and `/sdlc-release` (user-invoked);
  portal now has the Windows gnu target and mingw; Disconnect now revokes on the server.
- Window measured from the user's sway: 936×961 px.

#### Design notes (Part 3)

- User answers: version refusal by moving to `/api/v2` ("standard practice"). Don't ask the
  user to pick wire formats or schemas.
- Payments: distinct `coalesce(settlement_id, transaction_id)` over rows with raw `amount < 0`
  (refunds and earned interest are positive, so excluded). New `CategorySpend` field, not
  `count`. No database view changes.
- `devices.verify(token)` already returns the device name (`server/devices.rs` :152).
- Backup prefix must not be `<stem>-` (`copies_to_delete`, `storage/mod.rs` :148).
- Preview outcome `manual` includes inherited: label that tile "By hand or inherited".
- `PreviewItem` already has the current category.
- Disconnect also: reset `app.status`, notices, connection; remount System; new `follow_log` id.
- Screenshot script: `scripts/screenshots.sh` with its SQL; gallery is
  `docs/user-guide/screenshots.md`.
- Seeds: dedup only against rules whose single condition is that Plaid category (FR-022).
- `POST /rules/test` replaces the GET for the CLI too; add it to the bridge allow-list.
- Found, not in scope: `rule_for_correction` on an Amazon line suggests `merchant is
  "Amazon"`, which can't match it. Tell the user at design approval.

#### Independent challenge (step 3.11, done; fixes are in design.md)

- `TransactionFilter.until` is exclusive (`sqlite.rs` :663): add a day or compare separately.
- Matcher: don't let an empty group match (`iter().all`); a bad regex skips the whole rule
  (`domain/classify.rs` :857).
- Backup: `storage::backup` removes `dest` on failure (`storage/mod.rs` :87), so write to a
  temp name and rename, under the migration's `BEGIN IMMEDIATE`.
- Simple rule (one text condition, optional amount): used by `rules edit` flags
  (`cli/write.rs` :446), seed dedup and the Plaid filter.
- Held up: v2 refusal both ways, migration atomicity and ids, revoke-by-caller.

#### Second independent challenge (re-link and offline Disconnect; fixes are in design.md)

- A hidden row keeps its links: `drop_stale` skips a settlement whose details are all removed
  (`domain/reconcile.rs:420`, test `tests/cases/reconcile.rs:651`), so the charge stays taken
  and both count (PayPal today, on Replace). Manual charge links leave the detail claimed
  (`link_for_detail`); refunds: `domain/refunds.rs` `linked.contains_key`.
- A category chosen while pending is `Inherited` on the posted row (`sync.rs:244`).
- Old token left valid: `ui/bridge.rs:376`, `cli/connect.rs:58`.
- `/about` already returns `device` (`server/api/mod.rs:449`), so no new route for the name.
- A version refusal or an unreadable `devices.json` is neither unreachable nor 401, hence
  "any other failure".
- Held up: card-side auto links are remade; sync applies all pages in one transaction before
  classification; `resumes` survives entry updates; 401 as already revoked is safe.

#### Disconnect dialog text

The user's wording, approved 2026-12-29 after three rounds
(`~/goldman-ui-examples/disconnect-dialogs.png`). "goldman v{version}" is bold and the server
address is in code style. `{version}` is the last one the server reported; the commands use the
token's device name.

**Reachable, 1 of 2.** Title "Disconnect". Yellow alert "Destructive action": "This device will be
unpaired. Its access token will be deleted here and on the server." Body: "Do you want to
disconnect from the **goldman v{version}** server at `{server_uri}`?" Buttons Cancel, Continue.

**Reachable, 2 of 2.** Title "Confirm destructive action". Body: "Are you sure? You will need to
re-pair this device before using this server again." Space, label "Type `disconnect` to confirm",
input. Buttons Cancel, Disconnect (off until typed).

**Unreachable, 1 of 2 (the refusal).** Title "Disconnect". Red alert "Error" with an error icon
(circle with a cross): "Unable to delete the token on the **goldman v{version}** server at
`{server_uri}`." Then, spaced below, "Reason: {reason}". Under it, yellow alert "Destructive
action": "This device will remain paired on the server, but will appear disconnected in this
client." Body: "Do you want to disconnect from the **goldman v{version}** server at
`{server_uri}`?" Buttons Disconnect anyway…, Close.

**Unreachable, 2 of 2.** Title "Confirm destructive action". Body: "Are you sure?", a blank line,
"Before you can use this server again, you will need to delete the old device token on the server
and create a new one." Generous space, then "To revoke the old token" (`goldman server token
revoke NAME`) and "To issue a new token" (`goldman server token add NAME`), each with a copy
button, then space, the confirm label and input. Buttons Cancel, Disconnect (off until typed).

#### Old-token warning (FR-040)

Approved 2026-12-29 (`~/goldman-ui-examples/approved-other-screens.png`). Title "Change
servers". Red alert "Error": "Unable to delete the token on the **goldman v{version}** server at
`{old_server_uri}`." Then "Reason: {reason}". Yellow alert "Warning": "This device will remain
paired on `{old_server_uri}` until you revoke its token."
"To revoke the old token" (`goldman server token revoke NAME`) with a copy button. Button Close.
`goldman connect` prints the same words. A token saved by 0.38 has no saved name or version: show
`goldman server token list` too.

#### Re-categorize progress dialog (24, 23, FR-041)

Approved (same picture). A red error is the first element. Running: a blue information box "Keeps running on the
server after closing this dialog", in regular weight; no stage heading above the progress bar;
counts; the three totals; the Asking / Longest waiting / For table. Complete: the
dialog stays open, titled "Re-categorization complete", with any error first, then the full
bar, final counts and totals. The list of moved transactions opens after it is closed. A dialog reopened on a
running job needs the finished run's last counts from the server.

#### Existing on-screen text

User's decisions, 2026-12-29. Numbers, strings and `file:line` are in the list below; anything
not named is kept. Analytics (32-55) and Alerts (56, 57) stay whole, pending their own review.
The 13 "already going" items stay removed. Keep the command palette footer (03, asked for).

| # | Where | Do |
|---|---|---|
| 01 | `main.js:436` attention banner line | Keep as is (bank name and reason) |
| 02 | `main.js:431` connection banner | Title "Disconnected from the server"; drop "Retrying. What you see may be out of date."; red "Cannot reach the server at {server}: {reason}" (keep the reason); spinner + "Retrying" while retrying (`ui/app.rs:600`: always, when `lost`) |
| 06 | `connect.js:58` | Alert: "No *goldman* servers found on the LAN" |
| 07 | `connect.js:90` | One sentence per line |
| 11 | `budgets.js:172` | Remove |
| 16, 17 | `transactions.js:631`, `:653` | Remove |
| 18 | `transactions.js:749` | Yellow alert "Warning" under the title: "Rules and the decision model won't change these transactions afterwards." Then a table Current category / Transactions, only as wide as its content, centered, tight rows (approved) |
| 23 | `recategorize.js:77` | Red alert "Error", body in regular weight: "Request to decision model failed: {reason}". The grey progress line becomes a table Asking / Longest waiting / For. See the progress dialog below (approved) |
| 24 | `recategorize.js:127` | Info alert "Keeps running on the server after closing this dialog" |
| 25, 26, 28, 29, 30 | `balances.js:241,243,193,196,251` | Remove. With 30 gone, hide the whole chart card until there are two readings |
| 31 | `balances.js:259` | Two lines: "Link an institution with `goldman link`." / "Balances will appear after the first sync." |
| 58 | `institutions.js:129` | "Link an institution first." (a Link an account button is already there) |
| 59 | `institutions.js:162` | Yellow alert "Warning": "The Link will be deleted in Plaid and *goldman* will stop syncing its data until you re-add the institution. Existing transactions will remain." |
| 63 | `categories.js:211` | "Add one here, or create a starter set with the button or command below." Button (label draft "Add the starting set") above the command, `POST /categories/init` with `with_transaction_categories` |
| 65 | `categories.js:313` | Remove |
| 66 | `categories.js:350` | Remove the "Name" field label and "(not for income or transfers)" |
| 67, 68 | `categories.js:35` | Blue notice: "Description is sent to the decision model. Including it may improve the accuracy of the model's decisions." |
| 69 | `categories.js:370` | Blue notice: "Applies to all transactions using this category" |
| 71 | `categories.js:416` | Regular text: "The *{category}* category will remain on existing transactions, but it won't be available to new transactions. You can restore it at any time." |
| 72 | `categories.js:432` | "The *{category}* category will be removed from Budgets, and its budget of {amount} a {period} will end now. You can restore the category at any time, but not its budget. Past spending will remain in reports." With no budget: "The *{category}* category will be removed from Budgets. You can restore it at any time. Past spending will remain in reports." |
| 73 | `views/rules.js:92` | "Added by" column; the amount is part of When |
| 74 | `views/rules.js:99` | "Budget Category" column |
| 77 | `views/rules.js:266` | Remove |
| 78 | `views/rules.js:370` | After When and Category fields: "The rule will be deleted and won't sort new transactions. Transactions it sorted will keep their category. To keep the rule, disable it instead." |
| 79 | `js/rules.js:291` | Above the prototype's totals: "Matching transactions will move to the *{category}* category. Transactions you categorized by hand won't change." |
| 88 | `system.js:344` | Columns for platform, address and connected time |
| 89 | `system.js:480` | "Started" column |

15 is kept: descriptions are only ever typed by the user (the starting set adds none).
05 (`table.js:310` `pickSort`, the one sort picker, shared by every table): two entries per
sortable column, "Date, ascending" and "Date, descending". Header clicks still cycle.

61 and 62 are kept.

Re-link after Remove (FR-037, added 2026-12-29, after the independent challenge, so not
challenged): `sync.rs:339` `retire_replaced` runs only for Items in `replaces`, and
`remove_linked` (`server/services.rs:778`) leaves the database Item and accounts as they were.
Match at `link_exchange` (`services.rs:1225`); hide per account, by that account's earliest
date, not the Item's.

FR-038: the user said yes to carrying hand-chosen categories (2026-12-29). Do it in
`retire_replaced` before classification runs; Replace pairs accounts the same way as FR-037.

The inventory (also in the session scratchpad with screenshots, which may be cleared):

| # | Screen | How to reach it | Exact text | File:line | Status |
|---|---|---|---|---|---|
| 01 | Any screen · attention banner | a linked bank needs a new login | Second Bank: sign in again in Institutions. | crates/goldman/ui/js/main.js:436 | debatable |
| 02 | Any screen · connection banner | the server stops answering | Retrying. What you see may be out of date. (Cannot reach the server at https://127.0.0.1:18765: cannot connect) | crates/goldman/ui/js/main.js:431 | debatable |
| 03 | Command palette · footer | Ctrl+K | ↑ ↓ move · PageUp PageDown page · Home End first, last · Enter run · ESC Ctrl+K close | crates/goldman/ui/index.html:58, crates/goldman/ui/js/palette.js:79 | debatable |
| 04 | About dialog · footer | About button, or G A | ESC close | crates/goldman/ui/index.html:65 | debatable |
| 05 | Any table · Sort by picker | S on a table, after a column is sorted | ascending; again for descending (also: descending; again for the default order) | crates/goldman/ui/js/table.js:316 |  |
| 06 | Connect · find the server | first start, no server on the LAN | No server answered on the LAN. Give its address below. | crates/goldman/ui/js/views/connect.js:58 | debatable |
| 07 | Connect · check the certificate | give an address, Continue | The server at 127.0.0.1 is presenting a certificate with this fingerprint. Run goldman server fingerprint on your server to confirm it's yours. | crates/goldman/ui/js/views/connect.js:90 | debatable |
| 08 | Connect · device token | Continue from the certificate step | To authorize this device to access your goldman server, run goldman server token add portal on 127.0.0.1. | crates/goldman/ui/js/views/connect.js:124 | debatable |
| 09 | Connect · found server in the list | first start, with a server on the LAN | <server URL> · goldman <version> (under the server's name) | crates/goldman/ui/js/views/connect.js:63 | not captured |
| 10 | Budgets · month header | 1 | Dec 1 – Dec 31, 2026 · now | crates/goldman/ui/js/period.js:59 | debatable |
| 11 | Budgets · empty | 1, with no budgets | Add one to see what is spent against it. | crates/goldman/ui/js/views/budgets.js:172 | debatable |
| 12 | Budgets · Edit budget dialog | a budget row, edit | Now $50.00 a month, since Jan 1, 2026. | crates/goldman/ui/js/views/budgets.js:216 | debatable |
| 13 | Transactions · Description column | 2 | AMC THEATRES (the bank's description under the merchant) | crates/goldman/ui/js/views/transactions.js:235 | debatable |
| 14 | Transactions · category column | 2 | decision model (also: rule, inherited) | crates/goldman/ui/js/views/transactions.js:287 | already going in this work |
| 15 | Transactions · category picker | E on a row; also the category picker in New rule | Cafes and coffee (the category's description) | crates/goldman/ui/js/views/transactions.js:629, crates/goldman/ui/js/rules.js:57 | debatable |
| 16 | Transactions · category picker | E on a row, bottom of the list | add, rename, move, archive | crates/goldman/ui/js/views/transactions.js:631 |  |
| 17 | Transactions · Also add a rule picker | set a row's category | only this transaction | crates/goldman/ui/js/views/transactions.js:653 |  |
| 18 | Transactions · change selected dialog | check rows, set their category | Now: 1 entertainment, 1 groceries, 1 income, 1 housing. Each becomes your choice, which rules and the decision model leave alone. | crates/goldman/ui/js/views/transactions.js:749 | debatable |
| 19 | Re-categorize dialog · subtitle | Re-categorize… on Transactions or Categories | Runs your rules and the decision model again, with the categories as they are now. | crates/goldman/ui/js/recategorize.js:164 | already going in this work |
| 20 | Re-categorize dialog · preview | same dialog | Looks at 45 transactions: rules would move 3; 5 stay where a rule put them; 37 go to the decision model, which decides when you run it. | crates/goldman/ui/js/recategorize.js:45 | already going in this work |
| 21 | Re-categorize dialog · selected rows | check rows, Re-categorize… | Looks at 2 transactions: 2 go to the decision model, which decides when you run it. 2 of the selected stay as is: chosen by hand, inherited, not this source, or covered by linked purchases. | crates/goldman/ui/js/recategorize.js:36 | already going in this work |
| 22 | Re-categorize dialog · note | same dialog | Categories you chose by hand, and ones inherited from a pending transaction, are never changed. | crates/goldman/ui/js/recategorize.js:191 | already going in this work |
| 23 | Re-categorize · progress | run it while the decision model fails | Decision model request failed: network error (could not connect). A transaction the decision model fails on keeps the category it has. | crates/goldman/ui/js/recategorize.js:77 | debatable |
| 24 | Re-categorize · progress, reopened | close a running one, open it again | You can close this; the run goes on, on the server. | crates/goldman/ui/js/recategorize.js:127 |  |
| 25 | Balances · Assets tile | 3 | bank and investment accounts | crates/goldman/ui/js/views/balances.js:241 |  |
| 26 | Balances · Liabilities tile | 3 | cards and loans | crates/goldman/ui/js/views/balances.js:243 |  |
| 27 | Balances · Net worth tile | 3 | −$1,166.91 since Oct 12 | crates/goldman/ui/js/views/balances.js:201 | debatable |
| 28 | Balances · Net worth tile, one reading | 3, after only one day of syncs | assets less liabilities | crates/goldman/ui/js/views/balances.js:193 |  |
| 29 | Balances · Net worth tile, zoomed in | 3, zoom the chart in between readings | fewer than two readings in view | crates/goldman/ui/js/views/balances.js:196 |  |
| 30 | Balances · chart card | 3, after only one day of syncs | The line starts after a second day of syncs. | crates/goldman/ui/js/views/balances.js:251 | debatable |
| 31 | Balances · empty | 3, with no accounts | Link an institution with goldman link; its balances appear after the first sync. | crates/goldman/ui/js/views/balances.js:259 | debatable |
| 32 | Analytics · period header | 4 | Dec 1 – Dec 31, 2026 · now | crates/goldman/ui/js/period.js:59 | debatable |
| 33 | Analytics · Spent tile | 4, current period | 92% of the month gone | crates/goldman/ui/js/views/analytics.js:176 | debatable |
| 34 | Analytics · Spent tile, past period | 4, previous arrow | October 2026 | crates/goldman/ui/js/views/analytics.js:176 | debatable |
| 35 | Analytics · Budget left tile | 4 | across the budgeted categories | crates/goldman/ui/js/views/analytics.js:179 |  |
| 36 | Analytics · Budget left tile, no budgets | 4, Quarter | No quarterly budgets | crates/goldman/ui/js/views/analytics.js:179 |  |
| 37 | Analytics · Savings rate tile | 4 | $3,100.00 came in | crates/goldman/ui/js/views/analytics.js:181 | debatable |
| 38 | Analytics · Projected tile | 4, current period with budgets | against $1,040.00 budgeted | crates/goldman/ui/js/views/analytics.js:184 | debatable |
| 39 | Analytics · Projected tile, no budgets | 4, Quarter | by the end of the period | crates/goldman/ui/js/views/analytics.js:184 |  |
| 40 | Analytics · Projected tile, past period | 4, previous arrow | only for the current period | crates/goldman/ui/js/views/analytics.js:185 |  |
| 41 | Analytics · Overview card | 4, current period | The line is how much of the period is gone: a bar past it is spending faster than time passes. | crates/goldman/ui/js/views/analytics.js:199 |  |
| 42 | Analytics · Overview card, past period | 4, previous arrow | How much of each cap the period used. | crates/goldman/ui/js/views/analytics.js:198 |  |
| 43 | Analytics · Overview, no budgets | 4, Quarter | No quarterly budgets. Add one in Budgets. | crates/goldman/ui/js/views/analytics.js:200 | debatable |
| 44 | Analytics · Trends, fixed/variable card | 4, Trends | The month's spending by how much choice it leaves. | crates/goldman/ui/js/views/analytics.js:305 |  |
| 45 | Analytics · Trends, bucket legend | 4, Trends | housing, utilities, subscriptions, health / groceries, transport, and the rest / dining, entertainment, shopping, travel | crates/goldman/ui/js/views/analytics.js:34 |  |
| 46 | Analytics · Trends, Year over year | 4, Trends | 2025-12, and the year to date, against a year earlier. | crates/goldman/ui/js/views/analytics.js:319 |  |
| 47 | Analytics · Trends, under a year of history | 4, Trends | Shown once there is a year of history. | crates/goldman/ui/js/views/analytics.js:319 | debatable |
| 48 | Analytics · Trends, twelve months | 4, Trends | Income and spending each month. Click a month for its transactions. | crates/goldman/ui/js/views/analytics.js:241 |  |
| 49 | Analytics · Trends, Categories | 4, Trends | December 2026 against the month before and the average of the three before that; new categories first, then the biggest change. | crates/goldman/ui/js/views/analytics.js:246 |  |
| 50 | Analytics · Spending, by day of month | 4, Quarter, Spending | Every month of the quarter together. | crates/goldman/ui/js/views/analytics.js:353 |  |
| 51 | Analytics · Spending, Top merchants | 4, Spending | Against the month before. | crates/goldman/ui/js/views/analytics.js:362 |  |
| 52 | Analytics · Recurring, count tile | 4, Recurring | 1 went up | crates/goldman/ui/js/views/analytics.js:429 | debatable |
| 53 | Analytics · Recurring, yearly tile | 4, Recurring | about $1,529.98 a month | crates/goldman/ui/js/views/analytics.js:431 | debatable |
| 54 | Analytics · Recurring, table card | 4, Recurring | Found in the last two years of transactions: three charges at a steady amount and interval (two for a yearly one), the latest recent enough to be active. | crates/goldman/ui/js/views/analytics.js:435 |  |
| 55 | Analytics · First-time merchants | 4, First-time merchants | $100 or more at a merchant not paid before. | crates/goldman/ui/js/views/analytics.js:476 |  |
| 56 | Alerts · table footer | 5 | The server emails an alert when a budget crosses one of its thresholds or a single charge is large; see goldman alerts. | crates/goldman/ui/js/views/alerts.js:65 |  |
| 57 | Alerts · empty | 5, with no alerts | The server emails an alert when a budget crosses one of its thresholds or a single charge is large. It needs [email] in its config.toml. | crates/goldman/ui/js/views/alerts.js:69 | debatable |
| 58 | Institutions · empty | 6, with nothing linked | Link an institution to have the server sync its transactions and balances. | crates/goldman/ui/js/views/institutions.js:129 | debatable |
| 59 | Institutions · Remove dialog | 6, a bank, Remove | goldman stops syncing its accounts, and the link is deleted at Plaid. Its transactions stay. This cannot be undone. | crates/goldman/ui/js/views/institutions.js:162 | debatable |
| 60 | Link window · already linked | link a bank that is already linked | Some of the accounts you chose may already come from it. Plaid recommends fixing the existing link instead of linking the same accounts twice. Replacing links the new one and removes the old one. | crates/goldman/ui/js/link.js:76 | not captured |
| 61 | Categories · line under a name | G Y | No transaction categories | crates/goldman/ui/js/views/categories.js:147 | debatable |
| 62 | Categories · line under a name | G Y | 1 of its transactions is in archived categories | crates/goldman/ui/js/views/categories.js:146 | debatable |
| 63 | Categories · empty | G Y, with no categories | Add one here, or make a starting set with goldman budget init --with-txn-categories | crates/goldman/ui/js/views/categories.js:211 | debatable |
| 64 | Categories · all archived | G Y, with every category archived | Show the archived ones to restore them, or add another. | crates/goldman/ui/js/views/categories.js:210 | debatable |
| 65 | Categories · Add a category picker | Add a category | what a transaction is / what budgets and reports add up | crates/goldman/ui/js/views/categories.js:313 |  |
| 66 | Categories · Add a budget category dialog | Add a category, Budget category | (not for income or transfers) | crates/goldman/ui/js/views/categories.js:350 |  |
| 67 | Categories · Add a transaction category dialog | Add a category, Transaction category | What belongs here. The decision model reads it when it chooses a category. | crates/goldman/ui/js/views/categories.js:35 |  |
| 68 | Categories · Describe dialog | a transaction category, Describe | What belongs here. The decision model reads it when it chooses a category. | crates/goldman/ui/js/views/categories.js:35 |  |
| 69 | Categories · Rename dialog | a category, Rename | Its past transactions show the new name too. | crates/goldman/ui/js/views/categories.js:370 |  |
| 70 | Categories · Move picker | a transaction category, Move | not spending | crates/goldman/ui/js/views/categories.js:396 | debatable |
| 71 | Categories · Archive dialog | a transaction category, Archive | 1 transaction is in it. No new transaction goes to it. The ones it has keep it, and their spending still counts. Nothing is deleted: you can restore it. | crates/goldman/ui/js/views/categories.js:416 | debatable |
| 72 | Categories · Archive budget category dialog | a budget category, Archive | It leaves the lists and Budgets. Its budget of $50.00 a month ends now, this month included, and restoring the category doesn't bring it back. Past spending stays in reports. Nothing is deleted: you can restore it. | crates/goldman/ui/js/views/categories.js:432 | debatable |
| 73 | Rules · line under each rule | G R | Added by you · at most $80.00 | crates/goldman/ui/js/views/rules.js:92 | debatable |
| 74 | Rules · line under a category | G R, category with a differently named parent | in dining | crates/goldman/ui/js/views/rules.js:99 | debatable |
| 75 | Rules · table end | G R, with a filter hiding rules | 1 more hidden by the filters. | crates/goldman/ui/js/views/rules.js:258 | debatable |
| 76 | Rules · nothing matches | G R, search that matches nothing | 4 rules are hidden by the search or the filters. | crates/goldman/ui/js/views/rules.js:269 | debatable |
| 77 | Rules · empty | G R, with no rules | Add one for transactions a category's description can't sort, such as transfers to a savings account. Or make one from a transaction: its … menu has Make a rule from this… | crates/goldman/ui/js/views/rules.js:266 | debatable |
| 78 | Rules · Delete dialog | a rule, Delete | Merchant contains “netflix” → subscriptions. Transactions it sorted keep their category. To stop it for now and keep it, disable it instead. | crates/goldman/ui/js/views/rules.js:370 | debatable |
| 79 | Rules · Apply to existing dialog | save a rule that matches past transactions | They move to subscriptions, set by this rule. Transactions you chose a category for by hand stay as they are. | crates/goldman/ui/js/rules.js:291 | debatable |
| 80 | New rule dialog · subtitle | New rule | Rules are for what a category's description can't tell the decision model. A manual choice is never changed by a rule. | crates/goldman/ui/js/rules.js:229 | already going in this work |
| 81 | New rule dialog · Text | New rule | Case is ignored. A regex may match anywhere in the text. | crates/goldman/ui/js/rules.js:114 | already going in this work |
| 82 | New rule dialog · spend | New rule | Purchases are positive, refunds and income negative. Leave both empty for any amount. | crates/goldman/ui/js/rules.js:134 | already going in this work |
| 83 | New rule dialog · Priority | New rule | Lower is tried first; the first rule that matches decides. Yours start at 100, those from Plaid's categories at 900 and 1000. | crates/goldman/ui/js/rules.js:139 | already going in this work |
| 84 | New rule dialog · preview, no text | New rule | Type the text to match to see what the rule would catch. | crates/goldman/ui/js/rules.js:162 | already going in this work |
| 85 | New rule dialog · preview, no category | New rule, type a text | Choose its category to see what the rule would catch. | crates/goldman/ui/js/rules.js:178 | already going in this work |
| 86 | New rule dialog · preview | New rule, text and category | Matches 3 transactions: none would change; 3 decided by an earlier rule stay. | crates/goldman/ui/js/rules.js:187 | already going in this work |
| 87 | New rule dialog · Try it on | New rule, give a sample | This rule matches it. Now rule 4 (Merchant contains “netflix”) sends it to subscriptions. | crates/goldman/ui/js/rules.js:216 | already going in this work |
| 88 | System · Connected clients | G S | linux x86_64 · 127.0.0.1 / Connected: Dec 29, 2:00 AM | crates/goldman/ui/js/views/system.js:344 | debatable |
| 89 | System · Latest jobs | G S | Dec 28, 10:30 PM (the start time under a job's name) | crates/goldman/ui/js/views/system.js:480 | debatable |
| 90 | System · Server configuration header | G S, bottom | Secrets redacted | crates/goldman/ui/js/views/system.js:734 | debatable |
| 91 | Settings · shortcuts, command column | Ctrl+, | palette.open (each command's id under its name) | crates/goldman/ui/js/views/settings.js:210 | debatable |
| 92 | Settings · shortcut capture box | Ctrl+,, + on a command | Press keys or chord, ESC to cancel… | crates/goldman/ui/js/views/settings.js:217 | debatable |

### Survey notes (2026-12-29, at `bd0e2ab`)

Paths relative to `crates/goldman/` unless they start with `docs/` or `scripts/`.

#### Transactions, pickers, Budgets, System

- `choose()` callers: `ui/js/table.js` :144 :178 :322; `views/transactions.js` :624 :651 :794
  :825; `views/categories.js` :274 :310 :392; `views/rules.js` :298; `rules.js` :253 (over a
  form dialog); `views/balances.js` :172. Picker lacks footer hints, paging (`turnPage` is
  private to `Palette`, `palette.js` :57), glide stop, palette width and animation
  (`app.css` scoped by `#palette`/`#about`), multi-check mark.
- A stay-open toggle can't reopen `choose()` as `pickColumns` does (loses filter and scroll).
- `table.js`: "Reset to the default columns" (`rearrange([], [])`, :157) would unhide
  hidden-by-default columns; `layOut` :92 needs a rule for columns saved prefs don't name;
  hidden columns can still be sorted. `.data-table td.name-cell` widths are shared by Account
  and both categories: give categories their own class.
- Transaction rows already carry `pfc_primary`/`pfc_detailed` (the whole `Transaction` is
  serialized), so Plaid Category needs no API change.
- Covered purchases carry no `source` (`src/server/api/transactions.rs` :228): needs a field.
- Selection bar: `setRows` fires `check` only when the count changes (`table.js` :196), so
  redraw on every draw. The link pill selects its row then calls `showLinked()`
  (`transactions.js` :579): give handlers an explicit target row. `categorize()` (:641) also
  needs retargeting and is the only path offering "Also add a rule". Bulk limit 500
  (`domain/classify.rs` :1080). Superseded charge: unlink label "Unlink its purchases".
- Amounts: `.amount.inflow` is `--ok`; `tr.superseded .amount` is struck and muted.
- Count: don't change `CategorySpend.count` (report emails use it); unbudgeted lines already
  serialize `count` as rows, so use a new field. Budgeted lines come from `budget_status`
  (no count), merge by category in `month_plan`. `v_spend` flips contribution income positive:
  exclude it. Join `transaction_links` on `detail_id` (`sqlite.rs`, `memory.rs` :860).
  `storage/query.rs` is irrelevant.
- System: the fourth card is a table; narrow only the first three.
- Disconnect: `client-token` is shared with the CLI (`src/cli/mod.rs` :994); `server token
  add` refuses a taken name (`src/server/devices.rs` :108); `devices.revoke` :140 is CLI only,
  no HTTP route. `state()` returns `server: None` without a token (`ui/bridge.rs` :300), so
  Connect's URL is empty. `Fs` has no remove (`system/mod.rs` :25). Reset `app.status`,
  `notices`, `connection`, remount System; the event follower (`ui/app.rs` :573) checks its
  generation only when an event arrives. A bridge command also needs `build.rs` `COMMANDS`
  and `capabilities/main.json`.

#### Rules

- Also reads or writes the rule shape, beyond Phase 4's list: `NewRule` (`server/api/
  manage.rs` :276), `PreviewBody` :440, `test_rule` :494; `cli/mod.rs` :468–545, :1270–1322;
  `cli/review.rs` :156–220 (would accept new kinds silently); `cli/write.rs` `rules_apply`,
  `find_rule`, `rules_init`, `categorize`; `ui/bridge.rs` :57 allows only `GET /rules/test`;
  `ui/js/views/transactions.js` :641–700; `views/rules.js` `isSeed` :19, sort by `pattern`
  :91; `storage/memory.rs` :705, `tx.rs` :225, `sqlite.rs` :315, :1137. No database view
  exposes rules.
- Migration 012 is next. Don't copy 008's rebuild: create `rule_conditions`, backfill, then
  `ALTER TABLE rules DROP COLUMN` (checked: works with foreign keys on, classifications
  untouched). Cascade delete and replace-on-update on both backends (`rule_id` values are
  reused). Don't revalidate old patterns.
- Golden dumps include `rules` rows: fold conditions back in `tests/support/dump.rs`, don't
  edit `expected.json`. `LATEST = 11` in `tests/integration/storage.rs` :12.
- Matching today (`domain/classify.rs`): by (priority, id), first match wins, a draft sorts
  after its priority; lowercase compare; regex unanchored; merchant falls back to name; a bad
  stored regex is skipped, but `rules test` errors on it.
- `rule_for_correction` on an Amazon line proposes `merchant is "Amazon"`, which can't match
  it (existing quirk).
- Old server ignores unknown fields: never send legacy flat fields beside `conditions`.
  clap derive loses the order between `--and` and `--or`: use `indices_of` or one flag.
- Test seams: `tests/cases/classify.rs`, `cases/conformance.rs` :29 :906,
  `integration/storage.rs`, `unit/server/api.rs` :694, :1193–1400, `unit/cli/`.
- Docs: `docs/architecture/modules/{domain,server,storage,ui,cli,client}.md`, USER_GUIDE
  :274, :700, :757, :1341, :2487; DEVELOPER_GUIDE :306 ("Add a rule field").

#### Re-categorize and versions

- Skipped today (`domain/classify.rs` :594): removed, superseded settlements, `manual`,
  `inherited`, filtered sources. Never-categorized rows are always included. Rules run first,
  then the model (:503); a model failure keeps the category.
- `inherited` covers any category copied from a pending transaction (`sync.rs` :244) and
  Amazon refunds (`orders.rs` :381).
- Only `since`, inclusive, on `period_date` (`server/services.rs` :563, `sqlite.rs` :657).
  `TransactionFilter.until` is exclusive (+1 day). `requestOf` is `recategorize.js` :27.
- No `deny_unknown_fields`: an old server ignores new fields. The client checks the API
  version only after the server handled the request (`client/mod.rs` :227), so NFR-001 needs
  a check before writes (both directions). Bumping `API_VERSION` trips `cli/mod.rs` :38.
- `RedoPreview` has no `serde(default)` (`classify.rs` :936). Selected mode's "stay as is"
  mixes manual, inherited, filtered, covered and removed: count separately.

#### Screens, docs, release

- Replicas: `titlebar.js` :11 uses `window.__TAURI__`, so stub that global; ES modules need
  http while capturing; saved pages script-free but for a small one; strip the CSP meta in
  the copy; stub `window.Plaid`; DOM saves lose dialog top layer, input values, charts,
  toasts. Only Firefox and WebKitGTK here (no Chromium). About 58 `toast()`, 16 `form()`, 14
  `choose()` calls.
- Screenshots: `scripts/ui-harness.sh` with `HARNESS_WIDTH=936 HARNESS_HEIGHT=961`; the data
  behind the current `docs/images/budgets.png` isn't committed. Never connect it to a LAN
  server.
- Release: `cargo set-version --workspace --bump minor`; `ci-check.sh`; `windows-check.sh
  clippy` and `test`; `ssh-add -l`; push; `ci-watch.sh`. CI may `cargo publish` (can't be
  undone). `git fetch --tags` before `release-notes.sh`.

### Plan-stage survey (2026-12-29, at `27caa58`)

Paths relative to `crates/goldman/` unless they start with `scripts/` or `docs/`.

#### Server side

- NFR-001 needs only the prefix move: the other side's routes answer 401 or the fallback 404
  with `X-Goldman-Api-Version`, so no handler runs. Change `src/lib.rs:25`, `src/cli/mod.rs:37`,
  every route in `src/server/api/mod.rs:107-304`, `src/client/tls.rs:150`, `tests/fakes/api.rs`
  and `remote.rs:35`, and "API v1" samples in `README.md` and `USER_GUIDE.md`. The `/api/`
  routes of the local Link page are unrelated.
- A 0.38 server has no `devices/self`: revoking there is a "can't delete", not "already revoked".
- `migrate` takes only a `Connection` (`src/storage/mod.rs:212`); the pre-upgrade backup needs
  the path, from `open` (:65).
- `RedoRunning`'s `Drop` clears the redo state (`server/services.rs:424-449`), so `last` is
  stored separately.
- FR-037: match after `enrich` in `link_exchange`; name unmatched accounts in
  `LinkResult.warnings`, which the app's toast and the Link page already show (no client
  change). FR-038 needs a new query for unlinked pairs (`rejected_for` looks up by detail only,
  `tx.rs:145`). New `TokenEntry`/`LinkedItem` fields break struct literals in tests.
- Shared files, separate functions: `domain/classify.rs` (rules :72-490, redo :590-1050; redo
  tests use the `rule()` helper rules work rewrites), `server/services.rs` (redo, re-link),
  `storage/{sqlite,memory,tx}.rs` (rules, payments count, re-link), `ui/bridge.rs` allow-list,
  `tests/unit/server/api.rs` (append collisions).

#### App

- Every `form()` save error is below the fields (`ui/js/form.js:26`): put an "Error" alert
  directly under `<h2>`. Other red errors not first: `recategorize.js:77`, `.rule-invalid` in
  `rules.js`.
- `form.js` also needs: a custom cancel label, submit off until a word is typed, a keep-open
  state (it closes when `save` succeeds, ~:57), and "no inputs" as the test for focusing the
  submit button (:40).
- Missing shared pieces: an `alert()` helper with warning and notice colors, a compact centered
  table, a copy button and command block, a labeled row, generic stat tiles (`.redo-stats` is
  fixed at three), `circle-x` and flask icons, and the palette's paging and hints shared with
  `picker.js`.
- Same functions, so same session or in sequence: `system.js` `client()`/`server()`/`click()`
  (System and Disconnect); `transactions.js` `categorize`/`ruleSource`/`makeRule`
  (Transactions and the New rule dialog).
- With several rows checked, L, Shift+L, U and V need `can()` true and a message from the
  handler (`main.js` `run` returns early otherwise).
- Removing items 88 and 89 removes the narrow-card fallbacks; the new columns still need one.

#### Harness and parallel work

- `scripts/ui-harness.sh` can't run twice: port 18765 is fixed (:116) and the state directory
  is shared (:30). Add `HARNESS_PORT`, set `GOLDMAN_HARNESS_DIR`, and start them one at a time.
- A new worktree has no `.build-mem-max` (gitignored), so it falls back to 2000M. Its target
  builds from cold (the current one is 35 GB; 612 GB free on portal).
- The fixture database is made up and committed (`tests/fixtures/fixture-db/goldman.sql`,
  schema v9): no Plaid categories, dates end 2026-11-21. Extra `HARNESS_SQL` is written for v9.
- The harness has no Plaid (re-link is covered by tests) and no `pass` store, so Institutions
  is empty until a throwaway GPG key and token store are set up.
- Other states: unreachable = kill `$DIR/server.pid`; token not accepted = `server token revoke
  harness-app`; other refusal = corrupt `devices.json`.
- `HARNESS_FRESH=1` browses the real LAN, so a Connect screenshot could show the real server and
  this machine's name: the screenshot script must prevent that (NFR-002).

### The 2026-12-28 plan

The request is [010-changes-2026-12-28.md](../../requests/2026-12-28-changes.md). Read both. This plan
was checked against the code at `22a5020` (version 0.37.7). It is seven phases, one session
each, released together as 0.38.0.

Paths below are relative to `crates/goldman/` unless they start with `docs/` or `scripts/`.

Its phase table and per-phase git steps are superseded by the sessions below. The phase notes
stay for their detail; where they differ from design.md or a session, those win.

### Decisions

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

### Phase 1: Wording, sidebar, About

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

### Phase 2: Pickers and Transactions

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

### Phase 3: Budgets count and System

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

### Phase 4: Multi-condition rules (data, server, CLI)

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

### Phase 5: The New rule dialog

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

### Phase 6: The Re-categorize dialog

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

### Phase 7: HTML replicas, docs sweep, release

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

### Notes from earlier phases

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

## Scope and sources

Phases 2–7 of the 2026-12-28 request and the 2026-12-29 additions, built for release as
0.39.0: every requirement in design.md. The release itself is `/sdlc-release`,
after `/sdlc-review`, which also covers phase 1 (`cb6d5fd`..`e860b87`).

Sources: design.md, the [request](../../requests/2026-12-28-changes.md) and the
[Notes](#notes) above. Order of authority: design.md, then the session, then the Notes.

## Shared by every session

**Read first:** design.md, this section, your session and its slices, then the notes your
session names. Start by checking `git log` and Progress for what earlier sessions cut or left.

**Skills:** `sdlc-build`, `git-workflow`, `unit-tests`, `documentation`; `ui-elements` for any
screen.

**Screens**

- Data as fields, values and tables, not prose; no subtext under elements unless design.md keeps
  it. Input placeholders stay.
- A warning is a yellow alert with a short title, above the data it is about. A notice is tinted
  blue. No sentence is a bold alert title.
- A second confirmation asks "Are you sure?" with the consequence; the input's label says what to
  type. No extra step that only repeats a warning.
- Small tables are only as wide as their content, centered, with tight rows.
- No stage heading above a progress bar. A finished progress dialog stays open.
- FR-042 covers only this work's dialogs: a red alert titled "Error", its sentence in the body,
  first in the dialog. A check on one field stays beside the field. The dialogs: New and Edit
  rule, Apply to existing, Delete rule, Re-categorize, its progress and moved list, Set category
  for checked rows, Add and Edit budget, Add a transaction category, Add a budget category,
  Rename, Describe, Archive, Remove institution, Disconnect, Change servers. Change the schedule
  stays as it is.
- Don't stop to have a screen or wording approved: commit it, save a screenshot in
  `~/goldman-ui-examples/0.39.0/` and list it under "To approve" in your Results (the user's
  choice, 2026-12-29). Session 9 gathers them into `index.html` there; the build's report and
  Review show them all to the user.
- Look at every changed screen in day, dusk and night, and narrow.
- Screenshots come only from `scripts/ui-harness.sh`, never this machine's own app, which is
  connected to the real server. Build first: the UI is embedded.

**Code and docs**

- Interfaces change as design.md's Design section says. Anything else: ask first.
- Tests go at the seams in design.md's Testing table. No JavaScript test toolchain.
- The guides, module docs and glossary change in the same commits as the behavior.
- Builds and tests run through `scripts/capped.sh`. With two sessions at once on portal, set
  `GOLDMAN_BUILD_MEM_MAX=5000M` (lower `CARGO_BUILD_JOBS` if a build is killed); on stargate, up
  to four at `10000M`.
- A session that touches paths, files, locks or processes also runs
  `scripts/windows-check.sh clippy` and `test`.
- No version bump, push or merge to `main`.

**Branches**

- `feat/0.39.0` collects the work. Sessions 1 and 9 commit on it directly, in the main checkout.
- Sessions 2–8 each work in their own worktree, so the main checkout stays clean on
  `feat/0.39.0`: `git worktree add ../goldman-<slug> -b <branch> feat/0.39.0`.
- To finish, a session commits on its branch and reports. The lead then, one branch at a time,
  merges `feat/0.39.0` into it in its worktree, resolves conflicts (asking the user if both sides
  change the same behavior), runs `scripts/capped.sh scripts/ci-check.sh`, runs
  `git merge --no-ff <branch>` in the main checkout, updates Progress, commits, removes the
  worktree and deletes the branch. A session started on its own does these steps itself.
- Commit as `git-workflow` says, never under the user's identity.
- A session writes only under its own heading; the lead updates the rest.

Once session 3 is merged, the app's rule screens on `feat/0.39.0` don't match the server until
session 7. That is expected.

## Slices

No walking skeleton: the app-to-server-to-storage path already exists.

### Slice 1: old and new versions refuse each other

Depends on: none
Acceptance criteria: the API is under `/api/v2` and `API_VERSION` is 2; a 0.38 client and a new
server, and the reverse, refuse before anything changes and name the side to upgrade.
Verification: client and server tests in both directions.

### Slice 2: errors come first, and Sort by offers both directions

Depends on: none
Acceptance criteria: in the existing dialogs listed under Screens, a failed save shows first;
**Sort by** lists each sortable column ascending and descending in every table.
Verification: screenshots; each sort choice tried.

### Slice 3: list cards behave like the command palette, and Columns

Depends on: 1, 2
Acceptance criteria: FR-001 and FR-002; items 16 and 17 gone.
Verification: screenshots; each key tried.

### Slice 4: the Transactions table

Depends on: 3
Acceptance criteria: FR-003 to FR-007.
Verification: screenshots at 880, 936 and 1400 px, with a new and an old profile; contrast
checked; API test for covered purchases' `source`.

### Slice 5: acting on checked rows

Depends on: 4
Acceptance criteria: FR-008 and FR-009; item 18.
Verification: each kind of row and each key case tried, with screenshots.

### Slice 6: multi-condition rules match and survive the upgrade

Depends on: 1
Acceptance criteria: FR-016, FR-017, FR-018, FR-021, FR-022.
Verification: matching tests on both storage backends; migration and backup tests on a populated
database; CLI and server tests; golden fixtures unchanged.

### Slice 7: the server tests a sample against the rules

Depends on: 6
Acceptance criteria: `POST /rules/test` and `goldman rules test` answer as design.md says,
including what the answer depends on.
Verification: domain, API and CLI tests.

### Slice 8: the System page

Depends on: 1, 2
Acceptance criteria: FR-011 and FR-012; items 88 and 89.
Verification: screenshots, wide and narrow; each copied value pasted back.

### Slice 9: Disconnect and reconnect

Depends on: 8
Acceptance criteria: FR-013 to FR-015, FR-039, FR-040; items 02, 06, 07.
Verification: server, bridge and CLI tests; every dialog of both paths in screenshots.

### Slice 10: Budgets counts payments

Depends on: 1
Acceptance criteria: FR-010; item 11.
Verification: domain tests on both storage backends; screenshot.

### Slice 11: Categories, Balances and Institutions text

Depends on: 2
Acceptance criteria: items 25, 26, 28–31, 58, 59, 63, 65–69, 71, 72, the Name label, and
FR-036.
Verification: bridge test for `categories/init`; screenshots, wording read against the Notes.

### Slice 12: a re-linked bank counts nothing twice

Depends on: 1
Acceptance criteria: FR-037 and FR-038.
Verification: sync and reconcile tests on both storage backends; token and API tests.

### Slice 13: the New rule dialog and Rules page

Depends on: 5, 6, 7
Acceptance criteria: FR-019, FR-020 in the app; items 73, 74, 77, 78, 79.
Verification: screenshots of the dialog in each state, the apply confirmation, the delete dialog
and the Rules page.

### Slice 14: Re-categorize

Depends on: 6
Acceptance criteria: FR-023 to FR-026, FR-041; items 23 and 24.
Verification: classification, API and CLI tests; screenshots of the dialog, both boxes, and a
started and a reopened run.

### Slice 15: screens, screenshots and docs

Depends on: 1–14
Acceptance criteria: FR-027 to FR-030, FR-031 apart from the release, NFR-002, NFR-003.
Verification: inventory by search; each page opened and each image looked at; the script run
from a clean tree; every line of text on each screen read.

## Coverage

| Requirement or behavior | Slice | Verification |
|---|---|---|
| FR-001 list cards | 3 | Seen; each key tried |
| FR-002 Columns card | 3 | Seen; each key tried |
| FR-003 default columns | 4 | Seen, new and old profile |
| FR-004 Plaid Category | 4 | Seen |
| FR-005 date, category and source columns | 4 | Seen; API test |
| FR-006 amount colors | 4 | Seen; contrast |
| FR-007 widths | 4 | Seen at three widths |
| FR-008 checked-row buttons | 5 | Seen |
| FR-009 keys | 5 | Each case tried |
| FR-010 Transactions count | 10 | Domain tests; seen |
| FR-011 label widths | 8 | Seen |
| FR-012 copy buttons | 8 | Pasted back |
| FR-013 Disconnect button | 9 | Seen |
| FR-014 revoke this device | 9 | Server and bridge tests |
| FR-015 disconnected state | 9 | Bridge tests; seen |
| FR-016 conditions | 6 | Matching tests |
| FR-017 Amazon and no category | 6 | Matching tests |
| FR-018 upgrade and backup | 6 | Migration tests |
| FR-019 New rule dialog | 13 | Seen |
| FR-020 Test here | 7, 13 | API tests; seen |
| FR-021 CLI rules | 6 | CLI tests |
| FR-022 Plaid filter and seeds | 6 | Tests |
| FR-023 method | 14 | Classification tests; seen |
| FR-024 date range | 14 | Tests; seen |
| FR-025 What will and will not change | 14 | API tests; seen |
| FR-026 CLI reclassify | 14 | CLI tests |
| FR-027 HTML replicas | 15 | Inventory; opened |
| FR-028 README images | 15 | Rendered page |
| FR-029 gallery | 15 | Each image |
| FR-030 screenshot script | 15 | Run from clean tree |
| FR-031 "Experimental", docs, release | 15, `/sdlc-release` | Review; CI green |
| FR-032 removals: 16, 17 / 11, 25, 26, 28–30, 65, 66, Name / 77 | 3 / 10, 11 / 13 | Seen |
| FR-033 rewording: 02, 06, 07 / 31, 58, 59, 63, 67–69, 71, 72 / 78, 79 / 23, 24 | 9 / 11 / 13 / 14 | Seen, against Notes |
| FR-034 data as fields: 88, 89 / 18 / 73, 74 / progress line | 8 / 5 / 13 / 14 | Seen |
| FR-035 Sort by | 2 | Each choice tried |
| FR-036 starting-set button | 11 | Bridge test; seen |
| FR-037 re-link | 12 | Sync and API tests |
| FR-038 carried choices | 12 | Sync and reconcile tests |
| FR-039 refused Disconnect | 9 | Bridge tests; seen |
| FR-040 old token on connect | 9 | CLI and bridge tests; seen |
| FR-041 progress stays open | 14 | Seen |
| FR-042 error first | 2, 9, 13, 14 | Seen |
| NFR-001 version refusal | 1 | Client and server tests |
| NFR-002 no real data | 15 | Each looked at |
| NFR-003 data, not prose | every screen slice, 15 | Text read |

## Sessions

| Session | Delivers | Depends on | Can run in parallel with | Model and why |
|---|---|---|---|---|
| 1. Shared pieces | Slices 1, 2 | — | — | Sonnet 5.6, Medium |
| 2. Transactions | Slices 3–5 | 1 | 3–6, 8 | Sonnet 5.6, High: columns, selection and keys are tightly connected |
| 3. Rules underneath | Slices 6, 7 | 1 | 2, 4–6 | Opus 5.6: the migration rewrites your real rules, and a matching mistake is silent |
| 4. System and Disconnect | Slices 8, 9 | 1 | 2, 3, 5–8 | Sonnet 5.6, High: token removal with several failure paths |
| 5. Budgets and text pages | Slices 10, 11 | 1 | 2–4, 6–8 | Sonnet 5.6, Medium |
| 6. Re-linking | Slice 12 | 1 | 2–5, 7, 8 | Sonnet 5.6, High: hidden rows, links and counts interact |
| 7. New rule dialog | Slice 13 | 2, 3 | 4–6, 8 | Sonnet 5.6, High: a dense dialog over a new rule shape |
| 8. Re-categorize | Slice 14 | 3 | 2, 4–7 | Sonnet 5.6, High: the run must cover no more than asked, and counts must match |
| 9. Screens and docs | Slice 15 | 1–8 | — | Sonnet 5.6, High: rendering every screen state takes a purpose-built stub |

One start builds all nine, with no stop between sessions; the user reviews once, at the end.
The lead (Sonnet 5.6, High) gives every session, 1 and 9 included, its own subagent with the
model and effort in the table (`sdlc-build`, Several sessions).

Order: 1, then 2–6, then 7 and 8, then 9. A session starts as soon as the ones it depends on are
merged, so 8 may start after 3, and 7 after 2 and 3. Two at once on portal: 3 and 2 first.

Combining parallel branches: the lead checks each finished branch and merges it into
`feat/0.39.0` (see Branches).

## Session 1: Shared pieces

Branch: `feat/0.39.0`
Read first: Notes, Plan-stage survey (all), "Existing on-screen text" item 05;
`docs/architecture/modules/{server,client,ui}.md`.

### Steps

1. API v2 (survey, Server side). Add tests that `/api/v1` changes nothing on the new server and
   that a client told version 1 says to upgrade the server. Update the "API v1" samples.
2. `ui/js/form.js`: an option that puts a failed save in a red "Error" alert directly under the
   title, outside the scrolling form. Pass it from the existing dialogs listed under Screens.
   Focus the submit button when a dialog has no inputs, so a body of only an alert or table
   keeps Enter.
3. Shared pieces later sessions use: an alert helper (red, yellow, blue; `--warn`,
   `--link-hue`), a compact centered table beside `resultTable`, stat tiles generalised from
   `.redo-stats`.
4. `ui/js/table.js` `pickSort`: two entries per sortable column; header clicks still cycle.
5. `scripts/ui-harness.sh`: `HARNESS_PORT`, and two worktrees able to run it at once (state
   directory, port, Wayland socket).
6. `scripts/sample-data.sql`, made-up data for `HARNESS_SQL` (schema v9) that sessions 2, 5, 7,
   8 and 9 share: Plaid categories, dates in the current period, a PayPal purchase with its card
   charge, a multi-item charge, a refund, pending and struck-through rows, long category names.
7. A throwaway GPG key and token store in the harness, so Institutions lists made-up banks.

### Deliverables and checks

Slices 1 and 2; `ci-check.sh` and `windows-check.sh` pass; two harnesses run side by side;
DEVELOPER_GUIDE describes the harness settings and sample data.

### Cut line

Step 7 moves to session 5; then the stat tiles move to session 7.

### Acceptance criteria

Slices 1 and 2.

### Branch and commit steps

Commit on `feat/0.39.0`; small commits, one per step.

### Results

Done 2026-12-29, all seven steps, nothing cut. `ci-check.sh`, `windows-check.sh clippy` and
`test` pass.

**Shared pieces for later sessions** (`ui/js/`):

- `form({…, errorFirst: true})`: a failed save shows as a red "Error" box directly under the
  title. Every dialog listed under Screens passes it; give new ones (Disconnect, Change servers)
  the same. It covers only what `save` throws: preview and load errors inside a dialog
  (Re-categorize's preview line, `.rule-invalid`, the progress error) are sessions 7 and 8.
- `form()` focuses the submit button when the dialog has no `input`, `select` or `textarea`, so a
  body of only an alert or table keeps Enter. A `textarea` is now focused but not selected.
- `alert.js` `alertBox(tone, body, { title })`: `tone` is `"error"` (red), `"warning"` (yellow) or
  `"notice"` (blue); `body` is text or `html`; returns markup.
- `results.js` `compactTable({ columns, rows, caption, header, className })`: `resultTable`'s
  arguments, only as wide as its content, centered, tight rows.
- `results.js` `statTiles([{ label, value }])`: tiles that wrap; numbers are grouped. Leave out
  zeros at the call (the New rule dialog does that).
- `table.js` `sortTo(key, descending)` sorts one way; `sortBy(key)` is the heading-click cycle.
- `icons.js` has `circle-x`. The flask icon is still to be added (session 7).

**Harness**

- Two run at once: each checkout has its own state directory,
  `/tmp/goldman-harness-$UID-<checkout directory>` (screenshots in its `shots/`), and takes the
  first free port from 18765 (`HARNESS_PORT` overrides). Nothing to set in a second worktree.
- `HARNESS_SQL=scripts/sample-data.sql scripts/ui-harness.sh start` adds a made-up current month
  (see DEVELOPER_GUIDE). Its ids are `x-…` and `amazon:901-1:…`; categories, transaction
  categories and rules it adds are 101 and up. It is schema v9, so no refund link: link
  `x-target-refund` to `x-target` in the app if you need one.
- The narrowest window is 880 px (`min_inner_size`); narrower only clips.
- Institutions lists First Platypus Bank and Second Bank. Plaid is never asked, so their status
  is **Unknown** and a "Could not ask Plaid" toast shows. About 30 s after start, a "The server
  reports a problem" banner says webhooks can't be pulled (it did before too; × closes it).
  Session 9: close both before the gallery shots.
- `keys a` opens Add a budget on Budgets; after a `theme` change wait a few seconds before typing.

**Decisions**

- The server's config in the harness names a made-up Pub/Sub subscription, and the server gets
  no Plaid, decision model, SMTP, password store or Google variables from the caller, so it can't
  reach real services with them.
- `scripts/sample-data.sql` also adds two rules (one with an amount range, for the migration to
  meet) and balances for 45 days.
- A picker now scrolls to its current choice when it opens: the longer **Sort by** list left it
  out of sight. Session 2's picker work should keep that (`showCurrent` in `picker.js`).

**Open, for session 5:** "Give it a name." (`views/categories.js` `nameOf`) is thrown from `save`,
so in Rename and the two Add category dialogs it now shows in the top "Error" box. FR-042 says a
check on one field stays beside its field; it was below all the fields before, not beside one.

**Not checked:** the moved list and a running Re-categorize were not opened (no decision model
here), so their error-first option and tiles in place were not seen; the tiles, compact table,
warning and notice were seen in a temporary dialog in day, dusk and night, since removed. No
real 0.38 binary was run against 0.39: the refusal is covered by tests of both sides.

**To approve** (in `~/goldman-ui-examples/0.39.0/`):

- `s1-save-error-{day,dusk,night,narrow}.png`: a save error at the top of a dialog.
- `s1-save-error-confirm-day.png`: the same on a confirm.
- `s1-sort-by-{day,dusk,night,narrow}.png`: **Sort by** with both directions.

## Session 2: Transactions

Branch: `feat/transactions`
Read first: Notes, "Phase 2" of the 2026-12-28 plan, Survey notes (Transactions), Plan-stage
survey (App), items 15–18 under Existing on-screen text; `docs/architecture/modules/ui.md`.

### Steps

1. List cards: move the palette's paging and key hints where `picker.js` can share them, without
   changing `choose()`'s callers (FR-001).
2. Columns: one card with check marks that stays open; Shift+↑/↓ moves (FR-002).
3. Table: hidden-by-default columns in `table.js`, the new default order, storage key
   `table.transactions.v2`, date, Plaid Category, centered categories, source column, amount
   colors, widths (FR-003 to FR-007). Add `source` to covered purchases in
   `server/api/transactions.rs`, with a test.
4. Checked rows: buttons in place of the "…" column, handlers given an explicit target row, the
   keys of FR-009 (`can()` true for L, Shift+L, U, V with several checked), and the
   change-selected dialog (item 18).
5. Remove items 16 and 17.

### Deliverables and checks

Slices 3–5 with screenshots; USER_GUIDE and `ui.md` updated. Check "Also add a rule" and
"Create rule…" on your branch before merging `feat/0.39.0` into it: session 7 adapts them to the
new rule shape.

### Cut line

Defer in this order: widths polish at 880 px, then slice 5's "several rows" messages.

### Acceptance criteria

Slices 3, 4 and 5.

### Branch and commit steps

Shared by every session, Branches. One commit per slice at least.

### Results

Done 2026-12-29, all five steps (slices 3, 4 and 5; items 16, 17 and 18), nothing cut.
`ci-check.sh` passes.

**For session 7**

- "Also add a rule" (one row's category change, checked or highlighted) and **Create rule…** (one
  checked row, or several sharing a merchant or description) work on this branch; both were tried
  in the harness. They are `categorize` and `makeRule`/`ruleSource` in `views/transactions.js`.
- The row "…" menu is gone, so `views/rules.js`'s empty state ("its **…** menu has **Make a rule
  from this…**", item 77's place) is now wrong: a row is checked, then **Create rule…**, or `M`.

**For session 9**

- `USER_GUIDE.md`, "The Transactions view", is current. Its screenshots were not retaken.
- The harness's sample data has more than 60 transactions, so Transactions is virtualized there.

**Shared pieces** (`ui/js/`)

- `list-card.js`: `pageKeys(input, list)`, `keyHints(footer, [[keys, what]])`, `MOVING`,
  `fromTheTop(list)`; used by the palette and `picker.js`.
- `picker.js`: `choose()` is unchanged; `checklist({title, placeholder, items, toggle, move})` is
  the card that stays open (Columns).
- `table.js`: a column may be `hiddenByDefault`; `activate(row, {pointed: true})` for a double
  click.

**Fixed on the way** (the first is on `main`; this branch's wider columns and taller card brought
out the other two)

- Past 60 rows, `table.js` bound the row click and double-click handlers to the virtual scroll's
  spacer, so clicking a row or its checkbox did nothing to the table (the box only looked
  checked). This affected every virtualized table.
- A table wider than the window was clipped by its card. Transactions now scrolls sideways under
  its bar: the narrow layouts ask `#view`'s width, not `#txn-results`'s.
- The picker card ran past the bottom of a short window (880×800 for Columns); it now stops there
  and its list scrolls.

**Decisions**

- Column headings are Title Case, as FR-003 writes them; other pages use sentence case.
- Saved arrangements reset by the new storage name `table.transactions.v2`.
- Amount red and green are mixed with the text color (and grey darkened a little) to reach 4.5:1
  on plain, selected and hovered rows in day, dusk and night; lowest is 5.11 (computed from the
  theme's colors, not measured on screen).
- The checked-row bar lies over the Columns and Re-categorize row, so no row moves. At 880 px it
  wraps to two lines and **covers the column headings, the select-all box included, while rows
  are checked**. `Ctrl+A` and Escape still work.
- Columns and Re-categorize moved from the search row to the row under it.
- Category names wrap to at most 13rem, 8rem or 6rem by window width, so a narrow window has
  tall rows for long names; a Plaid code wraps at 10rem, after underscores.
- `E` and Enter act on the one checked row even when another is highlighted (FR-009); a double
  click acts on the row clicked.
- A change to one checked row's category clears the check.

**Not checked:** `speed-check.js` was not run. The sideways scroll was tried with the pointer's
horizontal wheel only. Not tried on Windows or macOS (no path, process or `cfg` code changed).

**To approve** (in `~/goldman-ui-examples/0.39.0/`)

- `s2-transactions-{day,dusk,night,narrow}.png`: the new columns.
- `s2-transactions-checked-{day,dusk,night,narrow}.png`: a linked purchase checked.
- `s2-columns-{day,dusk,night,narrow}.png`: the **Columns** card.
- `s2-change-several-{day,dusk,night}.png`: the change-selected dialog (item 18).
- `s2-hidden-columns-{night,narrow}.png`: Plaid Category and Transaction Category From shown,
  scrolling sideways.
- New wording: the toast "Check one transaction"; the dialog's headings "Current category" and
  "Transactions"; the buttons "Set category…", "Create rule…", "Link to charge…", "Link to
  refunded purchase…", "Show linked".

## Session 3: Rules underneath

Branch: `feat/rules`
Read first: design.md Design (all of it, Testing included); Notes, both independent challenges,
"Phase 4", Survey notes (Rules), Design notes (Seeds);
`docs/architecture/modules/{domain,storage,server,cli}.md`.

### Steps

1. Domain: `Rule.when`, `Conditions`, `Condition`, matching, negation, the Amazon exception,
   validation; behavior IDs `DOMAIN-B008` onward in `domain.md`, referenced by tests.
2. Storage: `012_rule_conditions.sql` (add the table, backfill, drop columns; no table rebuild),
   both backends, cascade and replace-on-edit, the pre-upgrade backup. Fold conditions back in
   `tests/support/dump.rs`; don't edit a golden `expected.json`.
3. Server: the rule body on `POST`/`PUT`, previews, `rule-options`, `PUT …/category`, seeds.
4. Sample test: three-valued evaluation and `POST /rules/test`, replacing the GET.
5. CLI: `rules add --and/--or/--min/--max`, `rules edit --when`, `rules list` WHEN column,
   `rules test` options (order kept with `indices_of` or one flag).

Leave the app's JavaScript and bridge allow-list to session 7.

### Deliverables and checks

Slices 6 and 7; USER_GUIDE, DEVELOPER_GUIDE ("Add a rule field") and module docs. Run the
migration on a copy of a populated v11 database made from the fixtures and compare what each
rule matches before and after.

### Cut line

Nothing in slice 6. Slice 7 may move to session 7.

### Acceptance criteria

Slices 6 and 7.

### Branch and commit steps

Shared by every session, Branches. Migration and its tests in one commit.

### Results

Built 2026-12-29 on `feat/rules`: slices 6 and 7, nothing cut. One commit holds both, because the
matcher, the rule body and the CLI are shared.

**Before and after.** A v11 database made from `fixture-db/goldman.sql`, `scripts/sample-data.sql`
and hand-written edge rules (33 rules, 67 transactions) was read by the old code, then upgraded and
read by the new. What each rule matches, its preview counts and the rule that decides each
transaction were identical (403 lines, `cmp`). Classifications were unchanged, and the copy's
`.dump` equalled the original's. `tests/integration/upgrade.rs` keeps a smaller version of this,
against a second copy of the 0.38.0 matcher.

**Checks.** `ci-check.sh` passed (unit 1290, integration 487, golden 5). `windows-check.sh clippy`
and `test` passed (unit 1285, integration 469). The debug binary, as a throwaway server on the v11
database, upgraded it, made the copy, and answered `rules list`, `add` and `test`; with `backups` a
plain file it refused to start and left the database at v11. The app was not looked at.

The first Windows run failed in `several_openers_make_one_copy_…`. Its fixture wasn't in WAL mode,
and several first openers of such a file can get "the database is busy" from the switch to WAL in
`storage::connect` (5 of 12 runs under Wine, 4 of 40 on Linux). That code is older than this
change, and a database goldman has opened is already WAL, so only the fixture changed; then 20 and
60 runs passed.

**Decisions**

- All pending migrations run under one lock, a savepoint each (was a lock each). Otherwise a second
  opener could replace the copy with a half-upgraded database. A failed migration still undoes only
  itself.
- "Simple" is one text condition with or without an amount range (design, FR-021). So a seeded Plaid
  rule with only an amount range still counts for `rules init`; "single condition" in Seeds doesn't
  say this.
- A stored rule with one bad regex is skipped whole. `rules test` skips it too; it used to fail.
- `depends_on` names condition fields (`plaid_pfc`), while the request key is `plaid_category`.
- `POST /rules` also takes `category_id` and `enabled`, as `PUT` does.
- `rules test` judges each rule alone, so it can list outcomes that exclude each other.
- The JSON has no currency. An amount in another currency, which no interface can create, shows as
  a plain number, and saving that rule makes it USD. Matching from the database is unaffected.

**For session 7** (shapes in full: `server.md`, Writes)

- Until it is built, the app's rule screens don't work with this server: the rule list, the rule
  dialog, its preview and test, and the rule offered after a correction all use the old shape.
- A rule is `{id, priority, when, transaction_category_id, created_from, enabled}`, `when` being
  `{"any": [{"all": [condition]}]}`. A condition is `{field, op, value}`, or
  `{"field": "amount", "op": "between", min?, max?}` with amounts as text. Unknown keys are refused.
- `POST /rules/test` `{text, amount?, account?, plaid_category?, draft?, id?}` answers
  `{depends_on, outcomes: [{category, rule, draft}], draft_matches}`. `draft` needs a category. A
  new draft's rule has id 0. Bad drafts and amounts are 422.
- `GET /rules/test` is gone: change the bridge allow-list and `tests/unit/ui/bridge.rs`.
- `rule-options` entries, and `rule` in `PUT /transactions/{id}/category`, are `{field, op, value}`,
  text only. `ui.md` and the guide's app sections still describe the old dialog.

**For session 8**

- The redo code in `classify.rs` is unchanged. Matching moved to `domain/matching.rs`, and
  `rule_matches` lost its `check_spend` argument.
- Tests build rules with `rule(field, value, op)` and `rule_when(conditions)` in
  `tests/cases/classify.rs`.

## Session 4: System and Disconnect

Branch: `feat/system-disconnect`
Read first: Notes, "Phase 3" (System), "Disconnect dialog text", "Old-token warning", items 02,
06, 07, 88, 89, Survey notes (Disconnect, System), both independent challenges, Plan-stage
survey; `docs/architecture/modules/{ui,client,config,system,server,cli}.md`.

### Steps

1. System page: label widths, shared column widths, a copy button (and a command-and-copy block
   for the dialogs), items 88 and 89 as columns with a narrow layout (FR-011, FR-012).
2. Server and config: `DELETE /devices/self`, saved device name and server version, token
   removal (`Fs::remove`).
3. Bridge and app: `disconnect(local_only)`, `state.saved_url`, reset of status, notices and
   connection, the event follower, `build.rs`, capability, palette command.
4. Dialogs: `form.js` gains a cancel label and a typed confirmation; both Disconnect paths.
5. Revoke the old token on connect, in the bridge and `goldman connect` (FR-040), with its
   warning.
6. Connect page and banner: items 02, 06, 07; the URL filled from `saved_url`.

### Deliverables and checks

Slices 8 and 9, with a screenshot of every dialog. Unreachable, rejected-token and other
refusals produced as the Plan-stage survey says; the old-token warning with a second harness
server. USER_GUIDE and module docs.

### Cut line

Nothing in steps 2–5. Step 1's narrow layout may move to session 9.

### Acceptance criteria

Slices 8 and 9.

### Branch and commit steps

Shared by every session, Branches.

### Results

Done 2026-12-29: all six steps, slices 8 and 9, nothing cut (the narrow layout is done).

**Checks**, on the code as committed: `ci-check.sh` passed (unit 1343, integration 488).
`windows-check.sh clippy` passed, and `test` passed under Wine (guard 3, integration 470,
unit 1338).

**Built**

- `DELETE /api/v2/devices/self` ends the sending token only (`DeviceStore::revoke_token`).
  `Client::delete_own_token` counts 2xx and 401 as deleted and nothing else.
- Bridge `disconnect(local_only)`; `state` adds `saved_url`; `connect` revokes the previous token
  (`cli::retire`, shared with `goldman connect`); `Fs::remove`; `config::client` `saved`,
  `remove_token`.
- `ui/js/disconnect.js` (both paths and the old-token warning), `ui/js/copy.js`, `form()` options
  `cancel: "label"|false`, `preferCancel`, `confirmWord`, `holdOpen`. Palette command
  `server.disconnect`, no default key.
- System, Connect and the connection banner: FR-011, FR-012, FR-015, items 02, 06, 07, 88, 89.

**Decisions** (the user was not asked; the ones marked * are not named in design.md's text)

- \* `state.server` also carries `version` and `commands` (the token commands for this device), so
  the dialogs need no second call. \* `connect` answers `old_token` when the old one couldn't be
  deleted.
- The device name and server version are in `client-about.json` beside the token. \* It is tied to
  the token by its SHA-256, so it is never read for another one. Recorded on connect, on each
  `/about`, and on each event-stream `hello`.
- The server is checked with `GET /about`, 30 s timeout; a "Checking the server…" toast shows
  after 0.4 s. A failure at the revoke, after both confirmations, opens the same refusal dialog.
- \* A call refused with 401 is made once more if the saved token has changed, because
  `goldman connect` now deletes the token a running app holds.
- \* The event and log followers end at the next line once unwanted (`EventStream::only_while`), so
  a quiet server's stream is dropped within a keep-alive.
- "Token not accepted" (401) shows the reachable dialogs and succeeds.
- Command names a shell would split or read are quoted.
- Item 06 uses the blue notice box.
- System's Schedule names now wrap: at the shared column width "Refresh at the banks, then sync"
  overlapped the next column. `.alert-box strong` (session 1) now styles only the title.

**Fixed on the way:** after connecting, the sidebar could stay on "Connecting" with the server
live: the page set that state after the follower had already said "live". It now asks
(`connection`).

**Changed tests:** `follows_a_new_connection` expected every request to carry the new token; the
replaced one is now sent once, to be deleted. `MemFs::remove` is renamed `delete` (the trait has
`remove` now).

**Not checked**

- Windows only under Wine; the app's screens not on Windows or WebView2.
- The "Not copied" toast, the "Checking the server…" toast, and the log follower's early end were
  not provoked.
- The old-token warning was not seen on screen for a connection saved without a name, nor was a
  disconnect whose local delete fails; tests cover both.
- Known edge: a server reinstalled at the same address can't be reached with the old
  certificate pin, so connecting to it warns, and the revoke command names a device that may
  now be the new one.
- Not changed, seen while here: System's Client card doesn't redraw when the connection state
  changes while it is open, so it can say **Live** under the "Disconnected from the server"
  banner until the page is opened again. On Connect, "On this network" is blank while connected
  until **Search again** is pressed.

**For session 9**

- A `state` stub for replicas needs `saved_url`, and `server.version` and `server.commands`
  (`{list, revoke, add}`, `list` null when the name is known).
- Connect in the harness browses the real LAN. To keep it away, run the whole harness in a
  network of its own:
  `unshare --map-current-user --keep-caps --net sh -c 'ip link set lo up; scripts/ui-harness.sh start; while [ -f /tmp/goldman-harness-$(id -u)-<checkout>/sway.pid ]; do sleep 2; done'`,
  in the background. `shot`, `keys` and `click` work from outside; `restart-app`, `theme` and
  `cli` must run inside (`nsenter --preserve-credentials -U -n -t $(cat <dir>/sway.pid)`).
  The token step of Connect shows the machine's hostname: don't screenshot it as is.
- Failure states: unreachable, `kill -9 "$(cat <dir>/server.pid)"`; rejected token,
  `goldman server token revoke harness-app` through the harness's `server-cli`; other refusal,
  overwrite `<dir>/server/.local/share/goldman/devices.json` with junk; old-token warning, a
  second `goldman server` with its own `HOME` and port, then stop the first and connect to it.
- The theme can't be changed while a dialog is open.

**To approve** (in `~/goldman-ui-examples/0.39.0/`; `*` is `day`, `dusk`, `night`, `narrow`
unless listed):

- `s4-disconnect-{1,2}-*`: the two confirmations.
- `s4-refused-{1,2}-*`: the refusal and **Disconnect anyway**; also
  `s4-refused-server-error-day.png` (a server-side failure's reason).
- `s4-old-token-*`: the **Change servers** warning. `goldman connect` prints the same words.
- `s4-system-*` and `s4-system-disconnected-*`; wide and narrow tables in
  `s4-system-{jobs-day,jobs-narrow,clients-narrow,schedule-narrow}.png`.
- `s4-banner-{day,dusk}.png`; `s4-connect-{notice-day,notice-night,narrow,certificate-day}.png`.
- Wording not given by the plan: "Checking the server…", "<what> copied", "Not copied",
  "Disconnect from the server…" (palette).

## Session 5: Budgets and text pages

Branch: `feat/budgets-text`
Read first: Notes, "Phase 3" (Budgets), Design notes (Payments), Survey notes (Count), items 11,
25–31, 58, 59, 63–72; `docs/architecture/modules/{domain,storage,ui}.md`.

### Steps

1. Payments count: a new `CategorySpend` field, both backends, `month_plan`, budgeted and
   unbudgeted lines, the column (FR-010). Leave `count` alone.
2. Remove item 11.
3. Categories: items 63 (button, `POST /categories/init` in the bridge allow-list), 65–69, the
   Name label in `addGroup` only, 71 and 72 with and without a budget.
4. Balances: items 25, 26, 28, 29, 31; hide the chart card until two readings (30).
5. Institutions: items 58 and 59.

### Deliverables and checks

Slices 10 and 11 with screenshots; USER_GUIDE and module docs.

### Cut line

Steps 4 and 5 move to session 9.

### Acceptance criteria

Slices 10 and 11.

### Branch and commit steps

Shared by every session, Branches.

### Results

Built 2026-12-29 on `feat/budgets-text`: slices 10 and 11, all five steps, nothing cut. No
Windows check, as nothing touches paths, files, locks or processes.

**Decisions**

- `CategorySpend.payments` is not serialized; `month_plan` writes it on `budgets` and
  `unbudgeted`, so `GET /analytics`'s `by_category` is unchanged (design.md names only the
  plan).
- A "payment" is money going out on a row the category's spending counts. A contribution put
  away counts; what it earned doesn't.
- The new column didn't fit at 936 or 880 px (the card hides what overflows it), so long
  category names now wrap there and the bar is shorter; at 880 px the bar is left out, and the
  percentage and warning stay (`app.css`, `.budget-categories`).
- "Give it a name." is now said beside the Name field (the session 1 open point).
- Item 71's new sentence replaces the count of transactions ("3 transactions are in it") too.
  `docs/USER_GUIDE.md` still said archiving says how many; corrected.
- The blue notice sits above the Description field, not under it.

**Not checked:** a zoom between two balance readings (item 29's blank) was not tried.

**For session 9**

- Seen and left as they are, neither from this session: at 936 px the Categories table's **…**
  column and the Balances accounts table's right columns are off the right edge (Balances
  scrolls sideways; Categories clips).
- A Budgets screenshot at 936 px shows the short bar; with the sample data's long category
  name, that row is tall.

**To approve** (in `~/goldman-ui-examples/0.39.0/`, each in day, dusk, night and narrow unless
said)

- `s5-budgets-*.png`: the **Transactions** column.
- `s5-add-budget-category-*.png`: no Name label, and "Give it a name." beside the field.
- `s5-add-transaction-category-*`, `s5-describe-*`, `s5-rename-*`: the blue notices.
- `s5-archive-transaction-category-*`, `s5-archive-with-budget-*` (items 71, 72).
- `s5-empty-categories-*`, `s5-empty-institutions-*`, `s5-empty-balances-*`.
- `s5-remove-institution-*`: the yellow **Warning**.
- `s5-balances-*` and `s5-balances-one-reading-*`: no sublines; no chart card with one reading.
- New wording the design didn't fix: the button **Add the starting set**, its toast "Added
  the starting set", and the failure toast "The starting set was not added".

## Session 6: Re-linking

Branch: `fix/relink-accounts`
Read first: design.md "Re-link and Replace"; Notes, second independent challenge, the Re-link and
FR-038 paragraphs under Existing on-screen text, Plan-stage survey (FR-037);
`docs/architecture/modules/{sync,services,server,storage,domain}.md`.

### Steps

1. Tests first: the cases of FR-037 and FR-038 and those in the second challenge.
2. `TokenEntry.resumes`; match accounts at `link_exchange`; name unmatched ones in
   `LinkResult.warnings`.
3. Per-account retiring in `sync.rs`; an entry without `resumes` keeps the whole-Item cutoff.
4. In the same transaction, move hand choices and links to the new copies; a query for unlinked
   pairs.

### Deliverables and checks

Slice 12; USER_GUIDE (Replace and re-linking) and module docs. No app change.

### Cut line

None. If it doesn't fit, stop at a passing step and hand off the rest.

### Acceptance criteria

Slice 12.

### Branch and commit steps

Shared by every session, Branches. Don't merge part of the slice.

### Results

Built 2026-12-29 on `fix/relink-accounts`: slice 12, all four steps, nothing cut. No app change.

**Checks** (portal, 2026-12-29, all on the final code):

- `scripts/ci-check.sh`: all checks passed (guard 3, unit 1398, integration 524, golden 5; the 4
  sandbox tests are ignored, so only compiled).
- `scripts/windows-check.sh clippy` and `test`: both exit 0 (test results 3, 506 and 1393 passed,
  none failed).
- Link check of `README.md` and the docs: 704 local links, 0 problems.

**Acceptance criteria**

- FR-037: `taking_over` in `cases/sync.rs` (MemoryDb and SQLite), `account_takeovers` in
  `server/link.rs` tests, the `link_exchange` tests in `server/services.rs`, and the `resumes`
  round trips in `services/tokens.rs`. No new HTTP test: the request and response shapes of
  `/link/exchange` are unchanged.
- FR-038: `carrying_over` in `cases/sync.rs` (both backends). With the carry-over switched off,
  16 of them fail; with the old whole-Item cutoff in place of per-account takeover, several
  `taking_over` tests fail too.
- Deviation from step 1: the tests were not run to fail before the code was written. Switching the
  logic off, as above, is what shows they test it.

**Built**

- `TokenEntry.resumes` (`Option` of `{account_id, takes_over}` pairs; left out of the document when
  absent), filled by `link_exchange` from `server/link.rs` `takeovers`; unmatched accounts go in
  `LinkResult.warnings`.
- `sync.rs`: per-account retiring and hiding, then in the same transaction the carry-over of
  hand-chosen categories, manual charge and refund links, and unlinked pairs.

**Added to an interface design.md doesn't name**

- `storage::Tx::link_rejections()`: every rejected pair (both backends, conformance test). The
  plan's step 4 asks for the query; design.md says storage keeps "the same operations".
- `LinkedItem.resumes` (in-process, mirrors the token entry), and the public function
  `server::link::takeovers`.
- Glossary: **Takeover**.

**Decisions** (the user was not asked; design.md is silent or allows both)

- A retired account that matches comes along with the one unretired match, so a bank linked,
  removed, and linked again twice counts nothing twice. Read literally, "more than one" would
  leave the account alone. Left alone: two unretired matches, two matches on one Item, or two new
  accounts that look the same.
- Only new accounts are named, and only when the institution has older accounts to take over (a
  first link names nothing).
- A carried category is recorded as **By hand**, also one that was **Inherited**: a second re-link
  would otherwise drop it.
- A choice "on the copy" that wins is: a hand category; a manual link on the purchase or refund;
  a manual purchase already on the charge; an unlinked pair.
- A copy is matched on `date` (not the authorized date), amount, and `name`.
- An entry without `resumes` behaves exactly as before: nothing moves and no link is deleted.
- `link_exchange` now reads the token store and database before the exchange, so a failure there
  creates nothing. The app and `goldman link` already read the store first
  (`/link/duplicates`).

**Known limits, for Review**

- A renamed account, or one of two alike, is not matched; its history counts twice (the link says
  which).
- Accounts added later with **Fix login** take nothing over (design.md: "when a link is made").
- A copy that arrives only after the sync that hid its original gets nothing; the hidden row keeps
  its category, and its manual links are gone. This assumes a sync brings every
  transaction from its earliest date on; not checked against Plaid.
- An Item linked with Replace before 0.39.0 keeps any links already on hidden rows, so a PayPal
  purchase there can still count twice.
- A retired account's older charges are never matched to details imported later (`reconcile` skips
  retired accounts). Replace did this already; re-linking a removed card now does too.

**Not checked:** no real or sandbox Plaid re-link. The `goldman link` page and the app both
show `warnings`, but neither was seen with the new one (the harness has no Plaid).

**To approve** (wording the design didn't fix; no screenshots, as the harness can't link)

- "Not matched to a removed account, so nothing was hidden: Plaid Checking ··0000"
- "Could not save which accounts this link carries on: {reason}"

**For session 9:** `USER_GUIDE.md`, "Linking a bank again", is current. No screen changed.

## Session 7: New rule dialog

Branch: `feat/rule-dialog`
Read first: sessions 2 and 3 Results; Notes, "New rule layout", "Phase 5", items 73–87,
design.md Prototype findings; `docs/architecture/modules/ui.md`.

### Steps

1. The dialog as "New rule layout", with a labeled-row style and a flask icon.
2. Test here against `POST /rules/test` (add it to the bridge allow-list, drop the GET and
   `draftMatches`).
3. Matches, field errors and the apply confirmation (item 79); request errors first.
4. Rules page: conditions readably, "Added by" and "Budget Category" columns, items 73, 74, 77,
   78.
5. Transactions: `categorize`, `ruleSource`, `makeRule` to the new shape.

### Deliverables and checks

Slice 13 with screenshots of every state; USER_GUIDE and `ui.md`.

### Cut line

Step 4's filters and sort polish may move to session 9.

### Acceptance criteria

Slice 13.

### Branch and commit steps

Shared by every session, Branches.

### Results

Built on `feat/rule-dialog`, all five steps; nothing was cut. Items 73, 74, 77, 78 and 79 are
done. Every state below was looked at in the harness with the made-up month (day, dusk, night,
880 px and 936×961); there is no JavaScript test runner, so the app side is verified by those
screens and `node --check`. `scripts/ci-check.sh` passed (cap 5000M); no Windows check, as
nothing touches paths, files, locks or processes.

What changed:

- `js/rule-dialog.js` (new): the dialog. `js/rules.js` is now the wording (`whenText`,
  `whenList`, `countTiles`, `isPlaidRule`) and the apply confirmation.
- `form.js` took a `check` option (false keeps the dialog open) and `showError(null)`;
  `resultTable` took `row` (class and tooltip), `statTiles` a `wide` tile.
- The bridge allows `POST /rules/test` and no longer `GET /rules/test`.
- Rules page: When as lines joined by "and" and "or"; Budget Category and Added by columns.
  Transactions sends and prefills the new shape.

Decisions and deviations:

- The tile is **Set by hand**, as design.md's Prototype findings say, not "By hand or
  inherited" as the Design notes (Part 3) say; a greyed row's tooltip says which of the two
  ("Set by hand" or "Inherited").
- The server's preview and test need a category in a draft. Before one is chosen the dialog
  sends a stand-in and shows nothing that depends on it: the count and rows, no tiles or
  greying; Test here says **Not chosen** for this rule's category.
- A regex is checked by sending it alone to `POST /rules/test`; the message is shown beside its
  field as `Invalid regex: …`.
- "Required" shows on the rows that were there when you tried to save or test, not on ones
  added afterwards.
- "Set transaction category to" is not a `<label>`: in WebKit a click on one opened the picker
  without the keyboard in it.
- A Rules page narrower than 44rem closes its columns up and wraps headings; narrower than
  37rem (the 880 px window) it leaves out **Added by**. All columns fit at 936×961.

To approve (screenshots in `~/goldman-ui-examples/0.39.0/`):

- `s7-new-rule-empty-night`, `s7-new-rule-required-night`, `s7-new-rule-matches-night`,
  `s7-edit-rule-880-day`, `s7-create-rule-dusk`: the dialog.
- `s7-test-result-night`, `s7-test-depends-night`: Test here.
- `s7-amount-errors-880-day`, `s7-test-errors-880-day`, `s7-regex-error-day`,
  `s7-request-error-day`: errors.
- `s7-apply-night`, `s7-delete-night`, `s7-rules-day`, `s7-rules-night`, `s7-rules-empty-day`.
- Text the design didn't fix: **Added by** values "You", "Correction", "Plaid categories";
  condition words "contains", "does not contain", "is", "is not", "matches the regex",
  "Amount at least $50.00", "Amount at most $80.00", "Amount $100.00 to $5,000.00"; "This rule"
  values "Matches", "Doesn't match", "Unknown"; "Decided by" values "This rule", "Rule N",
  "No rule"; "None", "Not chosen"; "Choose an account…"; placeholder "e.g. FOOD_AND_DRINK";
  row tooltips "Set by hand", "Inherited", "Already there", "Earlier rule"; toast "The rule
  dialog did not open".

For session 9:

- The sample data has no rule with several conditions. For a screenshot, add one in the harness:
  `scripts/ui-harness.sh cli rules add name "CREDIT CRD" credit-card-payments --kind contains
  --and "amount between 50.." --or "account contains Checking"`.
- The dialog is centered, so it moves when its height does; take click positions from a fresh
  screenshot.

## Session 8: Re-categorize

Branch: `feat/recategorize`
Read first: session 3 Results; Notes, "Re-categorize progress dialog", "Phase 6", items 19–24,
Survey notes (Re-categorize), first independent challenge;
`docs/architecture/modules/{domain,server,cli,ui}.md`.

### Steps

1. Domain: `Redo::Between`, `Method`, `by_hand` and `inherited` counts; refuse `until` before
   `since`.
2. Server: the classify bodies and previews; keep the finished run's counts as `last`.
3. CLI: `reclassify --until --method` and the dry run's "won't change".
4. Dialog: method, date range with Custom, the two boxes, button off until the current preview
   arrives, a half-typed date refused.
5. Progress: `form.js` keep-open state, items 23 and 24, the finished dialog, then the moved
   list.

### Deliverables and checks

Slice 14 with screenshots, a model failure produced as the Plan-stage survey says (check it
works); USER_GUIDE and module docs.

### Cut line

The reopened dialog's final counts (`last`) may move to session 9.

### Acceptance criteria

Slice 14.

### Branch and commit steps

Shared by every session, Branches.

### Results

Built on `feat/recategorize`, all five steps; nothing was cut, the reopened dialog's final
counts included. The Rust side is covered by tests in `tests/cases/classify.rs` and the server,
API, CLI and Jev unit tests. There is no JavaScript test runner, so the app side is verified by
screens in the harness with the made-up month (day, dusk, night, 880 px and 936×961) and
`node --check`. `scripts/ci-check.sh` passed (cap 5000M). No Windows check: nothing in the Rust
touches paths, files, locks or processes.

Seen in the harness:

- The dialog: all time; Custom with each date empty, a picked date, a half-typed one and an end
  before the start; Rules only; checked rows. Each box's counts, and **What will not change**
  left out when both are 0.
- A run with a failing decision model: running, complete, the moved list after closing; closed
  and reopened while running; started from the CLI (no moved list).
- The counts before two runs matched what they did: Rules only, 46 included, 2 moved and 11
  unchanged by a rule, then 13 by a rule and 2 moved; both, 1 moved, 12 unchanged and 33 to
  ask, then 13 by a rule, 33 failed and 1 moved.
- The server stopped: a failed preview, and "Progress unavailable" during a run.
- A server with no decision model: "Left alone, no decision model", then a finished run and
  its moved list.

Not seen on screen: "The run did not finish", a successful model answer (the model was only
made to fail), and the rate-limit notice. Model only was not screenshotted (tests cover it).

What changed:

- `Redo` moved from `server::services` into `domain::classify` (`Between { since, until }`,
  `Ids`), with `Method` (`Both`, `Model`, `Rules`), as design.md's Design section says.
  `redo_transactions` and `preview_redo` take the same `which`, sources and method.
- `/classify` and `/classify/preview` take `until` and `method`; `/classify/selected` and its
  preview take `method`; previews add `by_hand` and `inherited`; `GET /classify/progress`
  answers `{progress, last}`.
- `goldman reclassify --until --method`; the dry run adds "Would not change".
- `js/recategorize.js`: the two boxes, Custom dates, the progress and finished views.

Added beyond what design.md names (all inside the app or the repo's tools):

- `Operations::reclassify_progress` answers a new `RedoState { progress, last }`.
- `form.js`: `keepOpen(value)`, which `save` returns to leave the dialog open, finished; and a
  third `init` argument, `setReady`, which keeps submit off.
- `scripts/ui-harness.sh`: `HARNESS_MODEL_PROXY=http://127.0.0.1:PORT` (a made-up model key,
  and the server's HTTPS goes through your proxy), documented in the developer guide.

Decisions and deviations:

- **The classifier's error text changed** in `services/jev.rs` to match item 23: "Request to
  decision model failed: network error (…)" and "…: HTTP 500: …" (were "Decision model request
  failed…" and "(HTTP 500): …"). It shows in the CLI and the logs too.
- An empty date field says **Any**: WebKitGTK draws today's date in one, which reads as set
  while it means any day. In a half-typed date the untyped parts still show today's numbers;
  "Incomplete date" is beside it. Settings' Payday date is the same kind of field and was not
  changed.
- A failed run keeps no final counts. A dialog watching it says "The run did not finish".
- The old message for a server that doesn't report progress is gone (API v2 has it).
- "Close (keeps running)" became **Close**, as the approved mockup has it.
- The dry run's "Would not change" line shows only when there is something to count.
- In the dialog, a row of the preview with a count of 0 is left out.
- A checked row that is struck through (a charge replaced by its order's lines) is counted in
  the title but in neither box: a re-categorize never looked at those.

To approve (screenshots in `~/goldman-ui-examples/0.39.0/`):

- `s8-dialog-{day,dusk,night,narrow}`, `s8-custom-{day,dusk,night,narrow}`: the dialog.
- `s8-how`, `s8-rules-only`, `s8-no-model`, `s8-selected`, `s8-before`, `s8-incomplete-narrow`.
- `s8-running-{day,dusk,night,narrow}`, `s8-complete-{day,dusk,night,narrow}`.
- `s8-reopened-running`, `s8-reopened-done`, `s8-reopened-moves`: a reopened run.
- `s8-preview-error`, `s8-progress-unavailable`.
- Text the design didn't fix: "Transactions included", "Moved by a rule", "Unchanged by a
  rule", "Asked of the decision model", "Left alone, no matching rule", "Left alone, no
  decision model", "Chosen by hand", "Inherited", "Start date", "End date", "Any",
  "Incomplete date", "Before the start date", "The run did not finish", "Progress
  unavailable: …", and the CLI's "Would not change: N chosen by hand, N inherited".

For session 9:

- The harness can show a failing model: run it with `HARNESS_MODEL_PROXY` at a small local
  proxy that answers each request with 502 after a few seconds. This session also ran the
  harness under `unshare --map-current-user --keep-caps --net`, so nothing could leave.
- A replica stub needs `GET /classify/progress` as `{progress, last}`, and `by_hand` and
  `inherited` in the previews.

## Session 9: Screens and docs

Branch: `feat/0.39.0`
Read first: every session's Results; Notes, "Phase 7", Survey notes (Screens), Plan-stage survey
(Harness); `documentation` skill.

### Steps

1. Pick up anything sessions 1–8 moved here.
2. Read every line of text on each screen against NFR-003. Fix clear breaks and leave doubtful
   ones; list both under "To approve". Then gather every session's list into
   `~/goldman-ui-examples/0.39.0/index.html`.
3. `scripts/screenshots.sh`, using `scripts/sample-data.sql`: Budgets in three themes, the ten
   sidebar pages and Connect in night, all at 936×961. Connect must not browse the real LAN.
4. README: the three Budgets images side by side, no "Experimental" line, a link to the gallery
   `docs/user-guide/screenshots.md`; index it in `docs/README.md`.
5. Docs sweep for old names and screens.
6. Replicas in `~/goldman-screens/`: inventory by search, rendered from the real templates, an
   index saying when each appears, day, dusk and night opening in night.

### Deliverables and checks

Slice 15; the script run from a clean tree; `ci-check.sh`.

### Cut line

Replica states left over go to a follow-up session, listed here. Never skip looking at each
image and page for real data.

### Acceptance criteria

Slice 15.

### Branch and commit steps

Commit on `feat/0.39.0`. Replicas are outside the repository.

### Results

Built 2026-12-29: all six steps, slice 15. Nothing moved here from sessions 1–8.

**The combined app, first.** Driven in the harness with the sample data: New rule with Test here,
added and applied; Edit rule; Set category for checked rows; Re-categorize for checked rows and
from the toolbar, through the finished dialog and the moved list; the Columns and Sort by cards;
a budget added, with its save error; the category dialogs; an institution's Remove; Disconnect
(reachable, unreachable and Disconnect anyway) and reconnect; the Change servers warning.

Fixed (no behavior the design describes changed):

- System's Client card stayed **Live** under the disconnected banner. It redraws on a connection
  change now.
- Connect's **On this network** was blank when opened while connected. It searches when the page
  opens, and a typed address survives the redraw.
- The Categories table's **…** column was off the right edge at 936 and 880 px.

**Screenshots and docs (FR-028 to FR-031).**

- `scripts/screenshots.sh` writes 13 images at 936×961 in `docs/images/`, in an empty network
  namespace (Connect can't reach the LAN) and `en_US.UTF-8`.
- Run from a clean tree at `5df15ef`: exit 0, and only `system.png` differed (the throwaway
  server's certificate and the response time).
- Each image was looked at: sample data, `127.0.0.1:24443`, paths under `/tmp/goldman-demo`.
  `system.png` shows the building machine's WebKitGTK version. They show goldman 0.38.0 until
  the version is bumped.
- README: the three Budgets images side by side, seen on a local rendering (not on GitHub); the
  "Experimental" line is gone; the gallery is `docs/user-guide/screenshots.md`.
- `check_links.py` on the README, the guides, `docs/README.md`, `docs/user-guide` and
  `docs/architecture`: 736 local links, 0 problems. No removed wording found in them.

**Checks.** `scripts/capped.sh scripts/ci-check.sh` on `5df15ef`: exit 0, all checks passed
(Rust 1955 passed, 0 failed, 4 sandbox tests ignored; relay 71 passed; release scripts 26).
Later commits change only this file. `windows-check.sh` was not run: no path, file, process or
platform code changed.

**Replicas (FR-027).** `~/goldman-screens/index.html`: 148 states, each saying when it appears,
with a day, dusk and night switch, opening in night. Inventory by search of the UI's toasts,
dialogs, picker cards and empty states. Every page was rendered and looked at; a search of them
for the home folder, this machine's host names and the harness's addresses and paths found
nothing. The About replica names the author and repository, as the app does.

Left over, not in the replicas:

- Plaid's own screens in the Link window, and native tooltips.
- "Incomplete date" is produced by telling the field its input is partial, so the date shown in
  it is the engine's placeholder.
- Charts are pictures, one per theme.

**Text (NFR-003).** Read on every replica. No clear break found in the screens 0.39.0 changed.
Toasts that explain in a sentence are under "To approve"; the inventory named none of them.

**To approve.** Every session's list, with screenshots, is in
`~/goldman-ui-examples/0.39.0/index.html`. From this session:

- At 880 px the checked-row buttons wrap over the Transactions column headings (the design's
  trade-off: no row moves).
- At 936 px the Balances accounts table scrolls sideways (about 190 px over).
- At 936 px the Analytics budgets table cuts off **Pace** (Analytics awaits your review).
- At 936 px a long institution name is cut ("First Platyp…").
- On Settings, the shortcut capture box widens its column, cuts its own text and pushes
  **Actions** off (older than 0.39.0).
- Sentences in toasts: rule disabled, link, refund link, unlink, nothing to apply, archived,
  categories changed.

## Progress

| Session | State |
|---|---|
| Plan | Approved 2026-12-29 |
| 1. Shared pieces | Done 2026-12-29, on `feat/0.39.0` |
| 2. Transactions | Done 2026-12-29, merged; `ci-check.sh` passed on the merge |
| 3. Rules underneath | Done 2026-12-29, merged; `ci-check.sh` passed on the merge |
| 4. System and Disconnect | Done 2026-12-29, merged; `ci-check.sh` and `windows-check.sh` passed on the merge |
| 7. New rule dialog | Done 2026-12-29, merged; `ci-check.sh` passed on the merge |
| 5. Budgets and text pages | Done 2026-12-29, merged; `ci-check.sh` passed on the merge |
| 8. Re-categorize | Done 2026-12-29, merged; `ci-check.sh` passed on the merge |
| 6. Re-linking | Done 2026-12-29, merged; `ci-check.sh` and `windows-check.sh` passed on the merge |
| 9. Screens and docs | Done 2026-12-29, on `feat/0.39.0`; `ci-check.sh` passed on the final code |

## Deviations

Built beyond what design.md names, and approved at Review:

- Session 4: the bridge's `state.server` also returns `version` and `commands`, and `connect`
  returns `old_token`.
- Session 4: a new file, `client-about.json`, holds the device name and server version, tied to
  the token by its SHA-256.
- Session 4: a call refused with 401 is retried once if the saved token has changed.
- Session 8: `Operations::reclassify_progress` returns a new `RedoState {progress, last}`.
- Session 8: `form.js` gains `keepOpen(value)` and a third `init` argument, `setReady`; the UI
  harness gains `HARNESS_MODEL_PROXY`.
- Session 8: the server's decision model error reads "Request to decision model failed: …" and
  "HTTP 500: …", in the app, the CLI and the logs.
- Session 5: the Budgets table leaves out the usage bar at 880 px, to fit the Transactions column.
- Session 6: FR-037 says an account with more than one match is left alone; retired predecessors
  count with the single unretired match, so that linking a bank again twice counts nothing twice.
- Session 6: `storage::Tx::link_rejections()`, `LinkedItem.resumes` and `server::link::takeovers`
  are new, for plan step 4.
- Session 9: views have a new optional hook, `connectionChanged()`, so the System page's Client
  card follows the connection.
- Session 9: Connect searches the LAN every time the page opens, also while connected (before, only
  when not connected).

## Next phase

Released as 0.39.0. No further prompt.
