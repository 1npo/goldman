# Phase 2 checklist: domain behaviours the Python tests pin down

Step 1 of [phase 2](003-rust-rewrite-plan.md#phase-2-domain-core-and-repositories). Each line is a behaviour to port, or a Python detail skipped with the reason. `[x]` has a passing Rust test (file in brackets); `[ ]` is open.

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
- `backup_database` (refuses an existing destination, 0600 copy): moved to phase 4 with `db backup`.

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

- Done in phase 3a (`sync.rs`, `tests/sync.rs`): lineage inheritance on sync (posted inherits the pending's category and confidence; a queued pending passes nothing; lineage id rules), from `core/sync.py`.
- Done in phase 3b (`domain/orders.rs`, `tests/orders.rs`): `inherit_refund_categories` and the Amazon import's domain logic (line and refund ids, the Amazon Item and account, idempotent re-import, `default_since`), from `core/orders.py`.

## Notifications ([notify.rs], both backends)

- [x] `send_once`: claim, send with no transaction open, mark sent; `already sent`; `in progress` while a claim is younger than 30 minutes; a claim older than that is taken over and sent again; a failed send leaves the key claimed and is retried once the claim is stale.
- [x] Covered keys are marked sent with the message (an absent one claimed first, a sent one keeps its time) and left unlogged when the send fails.
- [x] `force_send` sends whatever the log says, then marks the key and its covers sent; a failed one logs nothing.
- [x] A failed send is `Error::Notifier`, apart from storage errors.

## Alerts ([alerts.rs], both backends)

- [x] `crossed_thresholds`: thresholds reached, lowest first, deduped and sorted; compared as exact decimals (0.07 of $100 at $7, 1.1 of $1 at $1.10, where floating point overshoots); refunds reach nothing.
- [x] `is_large_charge`: strictly over the limit; refunds, other currencies, removed charges, and categories that don't count never are.
- [x] `limit_for`: the category's own limit by lowercased name, else the default; uncategorized uses the default.
- [x] `recent_periods`: the periods overlapping the last 7 days and today.
- [x] `evaluate_alerts` thresholds: one alert per budget and period naming the highest crossed and covering the rest; budget thresholds replace the defaults; the version in effect at the period start; previous month checked early in the month, older periods not; weekly budgets for their week; pending spend counts, unclassified doesn't; transaction categories roll up; the trigger is the newest charge in the category.
- [x] Links: a linked charge alerts once, not also for its detail; an unlinked detail alerts; a superseded charge doesn't count toward a threshold.
- [x] Sequences against the sent log: sent stays quiet; pending then posted higher alerts only the new threshold, lower sends nothing; a refund doesn't repeat a covered threshold; recategorizing away clears, into a budget alerts.
- [x] Charges: keyed by lineage (the posted version shares the pending's key and names the newest member, in the first member's place); unclassified alert; transfers don't; the 7-day window, edge included; category limits lower or raise the limit without changing the key; thresholds come first, then charges oldest first.
- [x] `unsent`: drops sent keys and fresh claims, keeps stale claims.
- [x] `send_alerts`: sends each once and logs every key and cover; a second run sends nothing; the first failure stops the run and counts the rest; storage errors are returned.

## Reports ([reports.rs], both backends)

- [x] `REPORT_KINDS` and `due_report` (yesterday, last full week with the week start, last month, quarter, year).
- [x] `build_report`: money in (deposits and income, gross), money out (purchases, gross), net spend, previous period and change, leaving out transfers; a linked charge counts once; transaction categories roll up into one line; category lines largest first with budget lines; budgeted categories without spend appended; monthly budgets month to date for a day or week, summed months otherwise; top 5 merchants (ties by name ignoring case) and largest 5 transactions; review count; Items needing attention (`Bank: login_required`, the id when unnamed, removed ones left out); an empty period.
- [x] Not in Python: amounts are added as cents in dollars, as the analytics are, so a transaction in another currency can't stop a report.

## Reconciliation ([reconcile.rs], both backends)

- [x] Claims: Amazon lines by (order, ship day) on the card they name, else unique-only; refunds unique-only with the refund window; free shipments, unshipped lines, pending and zero-amount details make none; PayPal payments on any card.
- [x] Matching: exact amount, window edges inclusive (the authorized date decides), the claim's card; pending charges, retired accounts, detail accounts, and linked charges are never settlements; nearest date, then a merchant or PayPal marker (also the payment processor) breaks a tie; an unbroken tie is reported and its charges held from other claims; one charge per claim; confidence 1.0 unique, 0.9 ranked.
- [x] One order's shipments charged as one lump link together; one shipment's lines sum to the charge.
- [x] Stale links: auto ones dropped when the charge changes or goes, then re-evaluated in the same run; manual ones kept and reported; a link whose details were all removed is left alone.
- [x] Rejections skip the pair, not other charges; dry run writes nothing; `since`; a second run changes nothing; a charge both sources could explain links once; spend, budget status, and trend count a purchase once, and unlinking restores the double count.
- [x] Python's pluggable `ClaimSource` protocol is a closed enum (Amazon, PayPal); nothing else implemented it.

## Recurring streams ([recurring.rs])

- [x] Monthly amount per frequency, rounded half to even, currency kept; unknown frequency none; unknown Plaid names parse as unknown; the name is the merchant, else the description; `is_current`; `select` (largest monthly first, unknown last, ties by name; outflows or inflows; ended only when asked); `monthly_total` in one currency.

## The fixture database and parity ([parity.rs])

- [x] The fixture database is built through the Python repositories with rows in every table (`scripts/make-fixture-db.py`), committed as a SQL dump.
- [x] The Python domain results on it (`scripts/domain-snapshot.py`) are committed as `expected.json`, and the Rust domain code gives the same: review queue, current budgets, spend, budget status, trend, the five reports due and so far, alerts, and a reconciliation dry run.
- [x] The same comparison on a copy of the real database (opt-in, `GOLDMAN_PARITY_DB`) matched on 2026-12-06.
- The CLI harness (`tests/diff.rs`) gains database cases in phase 5, when the CLI reads the database.

## Moved to phase 4

- Insights (`test_insights.py`), as the cut line allows: `Entry`; totals, savings rate, elapsed fraction, pace levels; cash flow and running net; category trends (Python's half-even `round`); spend split buckets; recurring detection (cadences, steady amounts, month-end clamping, stopped series); anomalies; weekday and day-of-month spend; merchant stats; projection; year over year; worth, net worth, net-worth series; trend anchor and history start; `build_insights`.
