# Phase 2 checklist: domain behaviours the Python tests pin down

Step 1 of [phase 2](003-rust-rewrite-plan.md#phase-2-domain-core-and-repositories). Each line is a behaviour to port, or a Python detail skipped with the reason. `[x]` has a passing Rust test (file in brackets); `[ ]` is open; `2b` marks session 2b's areas.

Sources: `tests/unit/goldman/core/`, `tests/unit/goldman/adapters/sqlite/`, `tests/integration/conformance/`.

## Skipped everywhere (Python implementation details)

- Frozen dataclasses, `Protocol` shapes, `dataclasses.replace`, docstrings.
- Naive-datetime checks (`X.field must be timezone-aware`, `Refusing to store a naive datetime`): `jiff::Timestamp` is always an instant.
- The conformance conftest's parametrization over backends (replaced by `both_backends!`) and `translate_errors` message wording (only the error kinds are kept).
- Use after commit, use after exit, and commit twice raising `RepositoryError`: `Tx::commit(self)` consumes the transaction, so the compiler refuses these.
- Logging formats and test-spy plumbing.
- Migration-file name parsing (`TestParseMigrationNames`): migrations are listed in `MIGRATIONS` at compile time, and phase 1's tests check the list against the files.

## Storage contracts ([conformance.rs], both backends)

- [x] Items: upsert replaces every field; list by id, removed ones included; `set_item_status` sets status, error code, `updated_at`; missing Item → `No Item {id}`; `source` round-trips, default plaid.
- [x] Accounts: round-trip with nulls; missing Item → not found; list by Item, ordered by id; `retire_accounts` counts (2, then 0), keeps the first `retired_at`, hides retired unless asked.
- [x] Balances: all three round-trip; missing stay missing; currency kept; latest is newest `taken_at`, last added wins a tie (in `latest` and `latest_all`); `latest_all` one per account by id; history oldest first with account and inclusive `since` filters; uncommitted discarded; unknown account → not found.
- [x] Transactions: round-trip every field; upsert idempotent; second upsert keeps `first_seen_at`; unknown account → not found; `mark_removed` sets `removed_at = updated_at = at`, true then false (no change), missing → `No transaction {id}`; lineage oldest `first_seen_at` first, ties by id, removed included; list newest `period_date` first, ties by id, `since` inclusive, `until` exclusive, account filter, limit, limit 0 → empty.
- [x] Links: round-trip; a detail's new link replaces the old; `for_settlement` ordered by detail; `settlements_with_links` once each; `remove` true/false; missing end → not found; link to itself → `A transaction cannot be linked to itself`.
- [x] Superseded settlements: hidden from the list unless `include_superseded`; unlinking restores; a removed detail doesn't hide; hidden while any detail is live; `is_superseded` false for the detail.
- [x] Rejections: idempotent; union over details; others unaffected; unknown transaction → not found; a manual link clears the pair's rejection, an auto link doesn't.
- [x] Categories: id assigned, round-trip; names unique ignoring ASCII case; `by_name` ignores case and finds archived; list by name (NOCASE, then id) without archived unless asked; update renames, archives, changes counting; rename onto another → duplicate; changing only case allowed; missing → `No category {id}`; blank name → `Category name must not be empty`.
- [x] Transaction categories: the same rules (`No transaction category {id}`, `Transaction category name must not be empty`); missing budget category → not found; `list_for_budget` only its unarchived members by name.
- [x] Budgets: id assigned, thresholds round-trip; unknown category → not found; `in_effect` none without versions, a version effective on the period start applies, mid-period applies next period, ended → none, later id wins a tie, another kind is returned; history by date then id, only that category; cap ≤ 0 → `A budget cap must be positive (use None to end it)`; threshold ≤ 0 → `Budget thresholds must be positive fractions`.
- [x] Classifications: first becomes current; a new one replaces it, history ordered by id; `is_current: false` on input ignored; rule id stored; missing transaction, category or rule → not found and nothing changes; queued (no category, model set) round-trips; unclassified → none and empty history.
- [x] Rules: round-trip every field (bounds' currency from the bound); list by priority then id, disabled hidden unless asked; `set_enabled` toggles, missing → `No rule {id}`; unknown transaction category → not found.
- [x] Sync cursors: set, get, replace; missing → none; unknown Item → not found.
- [x] Sent log: first claim wins, later claim loses, claim after sent loses; keys differing in one part independent; empty subject = none and 250 = 250.0; entry round-trips (bare and full keys); `mark_sent` sets status and time, keeps `claimed_at`, unclaimed → `Sent-log key was never claimed: …`; `reclaim` only a claimed entry older than the cutoff (strict), false for fresh, sent, unknown; `stale_claims` strict, oldest first; `list(since)` inclusive; empty kind → `SentLogKey.kind must not be empty`.
- [x] Transactions of the database: commit makes changes visible later; visible inside at once; drop without commit rolls back; an error rolls back and reaches the caller; committed data survives a later rollback.
- [x] Analytics `spend_by_category`: largest first, ties by name ignoring case; archived categories still appear; removed don't count; current classification wins; authorized date decides the period; refunds reduce; non-counting categories left out; unclassified under `unclassified`; empty period → none.
- [x] Analytics `budget_status`: budgets of the period's kind in effect at its start; mid-month version applies next month; weekly period shows only weekly budgets; archived categories left out; spent, remaining (can be negative), fraction.
- [x] Analytics `monthly_trend`: months oldest first, zero-filled; 0 months → `months must be at least 1, got 0`.
- [x] Spend rolls up from transaction categories to their budget category, and moves when one is reassigned (spend and budget status).
- [x] A superseded settlement is left out of spend and budget status; unlinking restores the double count.
- [x] Row formats: timestamps `2026-11-21T12:00:00.000000+00:00` from any zone and read back; dates `YYYY-MM-DD`; money as cents plus currency; flags 0/1; thresholds `[0.5, 1.0]`; sent-log key parts as text with `''` for none and `repr(float)` thresholds; an empty `pending_transaction_id` reads as none; ended budget stores USD. (`storage::sqlite` unit tests, [storage.rs] for rows written by the Python build.)
- [ ] `backup_database` (refuses an existing destination, 0600 copy): moves to phase 4 with `db backup`.

## Budget categories and budgets ([budgets.rs], both backends)

- [x] `init_categories`: the 14 defaults in order; only income, transfers, credit-card-payments don't count; second run creates nothing; an existing default name is kept as it is; no transaction categories unless asked, then one per category of its name.
- [x] `add_category`: trims, keeps counting, returns the stored row; duplicate ignoring case; optional transaction category of the same name, unless one exists (it stays where it is).
- [x] `rename_category`: finds ignoring case, trims, keeps the id; unknown → `No category named "Nope"`; taken name → duplicate.
- [x] `archive_category`: archives one without a budget; refused while a budget exists (`… has a budget; end it first or use --force`); `force` ends it at max(current period start, newest version's date) then archives; already archived → `Category "{name}" is already archived`; refused while it has unarchived transaction categories (`… still has transaction categories ({names}); assign them to another category or archive them first`); allowed once they're reassigned.
- [x] `set_budget`: default from the next period's start; `--now` from the current period's start; an explicit date kept; thresholds stored, default none; weekly follows the week start; unknown category, archived category (`Category "{name}" is archived`), cap ≤ 0 (`A budget cap must be positive`) refused. Both a date and `--now` → `Give either an effective date or --now, not both` (now `Effective::from_flags`, called by the CLI before anything else).
- [x] `end_budget`: default at the next period's start of the budget's kind, keeping kind and thresholds; explicit date kept; never had one or already ended → `Category "{name}" has no budget`.
- [x] `current_budgets`: the version in effect on the exact day, by category name; future-only and ended budgets left out.
- [x] `budget_history`: oldest first; unknown category → budget error.
- [x] `budget_status`: the period of the kind holding the day; zero spend leaves the whole cap; a version effective on the 15th applies next month; other kinds not shown.

## Transaction categories ([budgets.rs], both backends)

- [x] `init_transaction_categories`: one per budget category of its name, by name; second run none; an existing one of that name stays where it is.
- [x] `add`: trims name and hint (blank hint → none); missing budget category → `No budget category named "{name}"`; archived → `Budget category "{name}" is archived`; duplicate ignoring case, whatever the budget category.
- [x] `rename`: finds ignoring case, trims, keeps id and budget category; unknown → `No transaction category named "{name}"` (not found); taken → duplicate.
- [x] `describe`: trims; blank clears.
- [x] `assign`: moves past spend; missing or archived budget category refused (checked first); unknown transaction category → not found.
- [x] `archive`: sets `archived_at`, drops out of the list, still found by name; refused while an enabled rule uses it (`… is used by rule {ids}; disable the rule first`), allowed once disabled; twice → `… is already archived`; archived ones aren't offered to the classifier ([classify.rs]).
- [x] `find_active`: missing or archived → not found.
- [x] `budget_categories_by_transaction_category`: every transaction category, archived ones too, to its budget category, archived ones too.

## Classification ([classify.rs])

- [x] Matching: disabled never matches; exact ignores case, not longer text; contains is a case-insensitive substring; regex is case-insensitive and searches; merchant falls back to the name (also when empty); on the Amazon account a merchant rule reads only the product name, while a card charge from Amazon still matches; name reads the raw name; PFC tries primary and detailed, none → no match; account matches the account name; spend bounds inclusive (9.99/10.00/50.00/50.01); refunds have negative spend; bounds in another currency never match; `check_spend: false` ignores bounds.
- [x] Validation: blank pattern → `A rule needs a pattern`; bad regex → `'{pattern}' is not a valid regular expression: …` (only regex patterns compiled); min > max → `A rule's minimum spend is above its maximum`, min = max allowed; mixed currencies → `A rule's minimum and maximum must use one currency`; `add_rule` refuses an invalid rule and stores nothing.
- [x] `rule_for_correction`: merchant/exact/priority 100/manual_correction, else the name.
- [x] `init_rules` and `DEFAULT_PFC_SEEDS` (detailed 900, primary 1000): only for existing transaction categories, missing names once each in order; idempotent, disabled rules included; with the defaults a grocery beats the dining primary and a PayPal top-up goes to transfers with one classification.
- [x] `classify`: first rule in order wins (rule source, confidence 1.0, rule id, now) without asking the classifier; no rule, no classifier → none; the answer is kept however unsure (jev, its confidence and model); a classifier error queues (no category, jev, no confidence or model).
- [x] `classify_transactions`: rules, then classifier, then queue, with counts and the summary text (`Classified 3: 1 rule, 1 jev, 1 queued for review`, `…, 2 left for lack of a classifier`); the classifier asked in input order for unmatched ones only; removed, unknown, and repeated ids skipped; superseded settlements not classified, their details are; already classified left alone unless redone; `redo` replaces only the chosen sources; manual never replaced, even with every source; the classifier offered unarchived transaction categories by name; fine categories roll up into one budget category.
- [x] Not in Python: a stored rule whose regex the `regex` crate can't compile is skipped with a warning instead of failing the run.
- [x] A manual classification made between the read and the write is not overwritten, and no transaction is open while the classifier runs (no Python test for the first).
- [x] `correct`: manual, confidence 1.0, given time, current; unknown transaction → `No transaction {id}`.
- [x] `review_queue`: unclassified and queued current transactions, oldest first (period date, id), with account names (retired accounts included, else the id) and the queued classification.

## Moved to phase 3 (they live in sync and import)

- Lineage inheritance on sync (posted inherits the pending's category and confidence; a queued pending passes nothing; lineage id rules), from `core/sync.py`.
- `inherit_refund_categories` and the Amazon import's domain logic (line and refund ids, the Amazon Item and account, idempotent re-import, `default_since`), from `core/orders.py`: they arrive with the export parser.

## 2b: alerts, notifications, reports, insights, reconciliation, recurring

Session 2b ports these from the Python tests listed; the behaviours to keep, in short:

- [ ] Notifications (`test_notifications.py`): `send_once` claim → send outside a transaction → mark sent; `ALREADY_SENT`, `IN_PROGRESS` (claim younger than 30 min), reclaim after the TTL; covered keys marked sent (an absent one claimed first, a sent one keeps its time), left alone on failure; `force_send`.
- [ ] Alerts (`test_alerts.py`): `crossed_thresholds` with exact decimal comparison, deduped and sorted; `is_large_charge` (strictly over the limit, same currency, counting or unclassified category, not removed); `limit_for` by casefolded category name; `recent_periods` (7 days); `evaluate_alerts` (every kind's recent periods, budget thresholds replace the defaults, one alert per budget and period naming the highest crossed and covering the rest, newest trigger transaction, pending spend counts, unclassified spend doesn't count toward thresholds, links counted once, sequences against the sent log, one large-charge alert per lineage with the newest member, category limits, output order); `unsent`; `send_alerts` stops at the first error and counts the rest.
- [ ] Reports (`test_reports.py`): kinds and `due_report`; money in/out, net spend, previous period and change; category lines; monthly budget lines (month to date for day/week, summed months otherwise, budgeted categories without spend appended); top 5 merchants and largest transactions; review count; Items needing attention; empty period.
- [ ] Insights (`test_insights.py`): `Entry`; totals, savings rate, elapsed fraction, pace levels; cash flow and running net; category trends (Python's half-even `round`); spend split buckets; recurring detection (cadences, steady amounts, month-end clamping, stopped series); anomalies; weekday and day-of-month spend; merchant stats; projection; year over year; worth, net worth, net-worth series; trend anchor and history start; `build_insights`. The plan's cut line allows moving these to phase 4.
- [ ] Reconciliation (`test_reconcile.py`, `test_links.py`): Amazon and PayPal claims, windows, eligibility, candidate pool, choosing and confidence (1.0 unique, 0.9 ranked), ties reported and held, one claim per settlement, lump matching per order, stale links (auto dropped, manual kept and reported), rejections, dry run, second run changes nothing, counting once end to end.
- [ ] Recurring streams (`test_recurring.py`): monthly amount per frequency (half-even), unknown frequency, `is_current`, `select` order, `monthly_total`.
- [ ] The fixture database (moved from phase 1): built through the Python repositories with rows in every area, committed as a SQL dump, and the harness run against it and against a copy of the real database.
