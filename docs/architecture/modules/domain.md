---
Status: Implemented
---

# domain

## Purpose

The rules about money and records: what a transaction, budget, or rule is, and what happens to them.

## Responsibilities

### Owns

- Money, calendar periods, and the clock
- The records goldman stores
- Classification, budgets, alerts, reports, reconciliation, refunds, paydays, the budget plan, insights, and the Amazon import's storage
- Parsing Plaid webhooks and deciding what each asks for
- The send-once protocol for notifications

### Does not own

- Persistence: [storage](storage.md)
- Talking to Plaid, the decision model, mail, or files: [services](services.md)
- Fetching and applying a sync: [sync](sync.md)

## Interface

Operations take a `&mut impl Tx`, or `&impl Database` when they must call a service between two transactions, so the caller commits unless the operation says otherwise.

### Money, periods, and records

Defined in: [`domain/money.rs`](../../../crates/goldman/src/domain/money.rs)

`money.rs`, `period.rs`, `clock.rs`, and `model.rs`. Money is integer cents with a currency; adding or subtracting across currencies panics, and `Money` has no total order. Records with a local id carry it in `id`; inserting assigns it and ignores the one given.

### `Classifier` and `Notifier`

Defined in: [`domain/classify.rs`](../../../crates/goldman/src/domain/classify.rs)

The two seams implemented in [services](services.md): the decision model, and email (`notify.rs`). A failed send is `Error::Notifier`, so a caller can stop at a mail outage yet still return storage errors.

### Categories and budgets

Defined in: [`domain/categories.rs`](../../../crates/goldman/src/domain/categories.rs)

`categories.rs` and `budgets.rs`; `plan.rs`, `paydays.rs`, and `insights.rs` work out what the views show ([Budget plan, paydays, and refunds](#budget-plan-paydays-and-refunds)).

### Classification and rules

Defined in: [`domain/classify.rs`](../../../crates/goldman/src/domain/classify.rs)

Classifying, re-categorizing and its preview, the review queue, and the rule operations, with matching in `matching.rs` ([Classification](#classification)).

### Amazon import

Defined in: [`domain/orders.rs`](../../../crates/goldman/src/domain/orders.rs)

Stores an export in one transaction, then reconciles and classifies it ([Amazon import](#amazon-import)).

### Reconciliation and refunds

Defined in: [`domain/reconcile.rs`](../../../crates/goldman/src/domain/reconcile.rs)

Links detail transactions to the charges that paid for them ([Reconciliation](#reconciliation)), and `refunds.rs` links refunds to purchases.

### Reports, alerts, and sending once

Defined in: [`domain/reports.rs`](../../../crates/goldman/src/domain/reports.rs)

`reports.rs` decides what a report says, `alerts.rs` which alerts apply ([Alerts](#alerts)), and `notify.rs` sends a message once ([Sending once](#sending-once)).

### Webhooks

Defined in: [`domain/webhooks.rs`](../../../crates/goldman/src/domain/webhooks.rs)

Parses a Plaid webhook and says what it asks for.

## Behavior and guarantees

### DOMAIN-B001: A manual category is never replaced

Classifying again, with any `redo` sources, leaves a manual classification, one made while the classifier was being asked included. Tests: `a_manual_classification_sticks_even_when_redoing_everything`, `a_manual_classification_made_meanwhile_is_not_overwritten` in [`cases/classify.rs`](../../../crates/goldman/tests/cases/classify.rs).

### DOMAIN-B002: A classifier failure queues the transaction

It is left for review, and a transaction that already had a category keeps it. Tests: `a_classifier_error_queues_for_review`, `a_classifier_failure_does_not_take_a_category_away`.

### DOMAIN-B003: A purchase counts once

A charge explained by live linked details is left out of lists, spend, budgets, and alerts. Unlinking restores it. Tests: `a_purchase_counts_once_and_unlinking_restores_the_double_count` in [`cases/reconcile.rs`](../../../crates/goldman/tests/cases/reconcile.rs), `a_linked_charge_alerts_once_not_also_for_its_detail` in [`cases/alerts.rs`](../../../crates/goldman/tests/cases/alerts.rs).

### DOMAIN-B004: An undone link stays undone

A pair unlinked by hand is not offered again; a manual link of the pair clears that. Test: `a_rejected_pair_is_not_offered_again`.

### DOMAIN-B005: A sent notification is not sent again

`send_once` answers already sent for a key marked sent; a claim older than 30 minutes that was never marked sent is retried, so delivery is at least once. Tests: `second_send_is_skipped`, `a_claim_never_marked_sent_is_retried_after_the_ttl` in [`cases/notify.rs`](../../../crates/goldman/tests/cases/notify.rs).

### DOMAIN-B006: A mail failure stops an alert run

The rest are reported as not sent and are found again by a later check. The one whose send failed keeps its claim, so checks within 30 minutes leave it out ([DOMAIN-B005](#domain-b005-a-sent-notification-is-not-sent-again)). Tests: `a_failure_stops_the_run_and_counts_the_rest`, `what_a_mail_failure_left_is_sent_by_a_later_check`.

### DOMAIN-B007: Re-importing an export changes nothing

Identical lines are untouched. Test: `importing_again_changes_nothing` in [`cases/orders.rs`](../../../crates/goldman/tests/cases/orders.rs).

### DOMAIN-B008: "And" binds before "or"

A rule matches when every condition of any one of its groups holds. Test: `and_binds_before_or` in [`cases/classify.rs`](../../../crates/goldman/tests/cases/classify.rs).

### DOMAIN-B009: A "not" condition is the exact opposite of its pair

So "Plaid category is not X" means that neither of a transaction's two codes is X, and it holds for a transaction with no Plaid category. Tests: `a_not_condition_is_the_opposite_of_its_pair`, `plaid_category_is_not_means_neither_of_the_two_and_holds_with_none`.

### DOMAIN-B010: A rule that can't be read in full matches nothing

A rule with no conditions, or an empty group, doesn't match through it. One pattern that doesn't compile takes the whole rule out, whatever its other conditions say. Tests: `a_rule_with_no_conditions_matches_nothing`, `one_bad_pattern_makes_the_whole_rule_unusable`.

### DOMAIN-B011: Merchant conditions read the item's name on Amazon lines

Each one does, wherever it is in the rule. Test: `each_merchant_condition_reads_the_item_name_on_the_amazon_account`.

### DOMAIN-B012: `rules init` makes a seeded rule again once it has other conditions

A rule counts as the seed while it asks for that Plaid category alone, with or without an amount range, disabled or not. Tests: `init_rules_seeds_existing_categories_once`, `init_rules_makes_again_a_rule_that_was_given_other_conditions`.

### DOMAIN-B013: A tested sample says what its answer depends on

A sample is judged by the code that judges transactions. A condition on a field the sample lacks is unknown, a "not" one included, and only the unknown fields that could change the answer are named.

Tests: `a_sample_depends_only_on_the_unknown_fields_that_could_change_the_answer`, `an_or_that_already_holds_makes_unknown_conditions_moot`, `a_not_condition_on_an_unknown_field_is_unknown_too`, `a_complete_sample_agrees_with_classifying`.

### DOMAIN-B014: A re-categorize covers what was asked and no more

- A range covers the days from `since` to `until`, both included, by authorized date, else posted.
- An end before the start is refused.
- "Rules only" never asks the classifier, and "model only" tries no rule.

Tests: `a_range_covers_both_of_its_ends_and_nothing_outside_them`, `a_range_goes_by_the_authorized_day_and_else_the_posted_one`, `a_range_that_ends_before_it_starts_is_refused`, `rules_only_leaves_what_no_rule_matches_alone`, `the_model_alone_is_asked_about_every_one_and_no_rule_is_tried`.

### DOMAIN-B015: A preview counts what the run would decide

`preview_redo` and `redo_transactions` take the same `Redo`, sources and `Method` and pick transactions with the same code; the preview also counts those it leaves for a manual or inherited category. Tests: `a_preview_counts_the_hand_chosen_and_inherited_it_leaves`, and the other preview cases in [`cases/classify.rs`](../../../crates/goldman/tests/cases/classify.rs).

## How it works

### Amazon import

Amazon is an Item with one account, and each order line is a `Transaction` in it.

| Record | Values |
|---|---|
| Item | `AMAZON_ITEM_ID`, `amazon`, `source = 'amazon'` |
| Account | `AMAZON_ACCOUNT_ID`, `amazon-orders`, named "Amazon orders", type `other`, subtype `amazon` |

Plaid-only paths never see it: sync reads the token store, and `GET /balances` (balances and net worth), `GET /status`, and `goldman doctor` skip Items whose source isn't Plaid.

The client reads the zip ([services](services.md#amazon-export)) and sends what it read, or the part chosen in the [app](ui.md#amazon-import), to `POST /import/amazon` as an `OrderExport`:

```json
{"lines": [{"order_id", "asin", "n", "product_name", "order_date", "ship_date"?, "total", "card_last4"?, "raw"}],
 "refunds": [{"order_id", "n", "amount", "date", "product"?}],
 "rows_read": 0, "skipped": {"reason": 1}}
```

- **Numbering is over the whole export.** `OrderExport::number` sets each `n`, and each refund's `product` (its order's first line), before anything is chosen. So importing in pieces gives the same transactions as importing everything.
- **Choosing.** `OrderExport::select(kinds, from, to)` keeps the lines of the chosen kinds (orders, digital) by ship date, or order date until shipped, and the refunds by refund date, both ends included.
- **The server trusts no id.** `OrderExport::check` refuses an empty order id, `n` of 0, and an id given twice.

`domain::orders::import_orders` ([`domain/orders.rs`](../../../crates/goldman/src/domain/orders.rs)) then:

1. Stores it with `apply_export` in one transaction (a dry run stops here and rolls back).
2. Runs `reconcile_database`.
3. Classifies the added and changed order lines.
4. Gives each new refund the category of its order's lines when they all have the same one (`inherit_refund_categories`, classification source `inherited`).
5. Classifies the refunds that are left.

It classifies with the decision model when the server has the key.

| Rule | Value |
|---|---|
| Line id | `amazon:<order id>:<asin>:<n>`; `n` numbers repeats of one ASIN in an order, in file order |
| Refund id | `amazon:refund:<order id>:<date>:<n>`; `n` numbers one order's refunds of a day |
| Amount | `-Total Amount` (per line, tax included); refunds are positive |
| Date | ship date; the order date and `pending` until it ships |
| `merchant_name` / `name` | `Amazon` / the product name (`Amazon item` when it is blank); a refund: `Refund: <product>` (the `product` sent with it; `Amazon refund` without one) |
| `raw_json` | the kept columns (no names or addresses) plus `card_last4`, which reconciliation matches on |
| Re-import | an identical row is untouched (`updated_at` stays), a changed one is updated, nothing is removed |
| Default start | the oldest `period_date` on any non-Amazon account (`orders::default_since`); `--since DAY` or `--all` overrides it |

A merchant condition never matches an Amazon account's transactions by merchant: `matching.rs` tries it against the product name, so lines reach the decision model instead of one rule swallowing them all.

### Budget plan, paydays, and refunds

**Plan.** [`domain/plan.rs`](../../../crates/goldman/src/domain/plan.rs) is the Budgets view's model.

- `BudgetStatus::standing` judges a budget: over only past its cap, and for a category with `is_contribution` (migration 010) short under its target and met from it on.
- `upcoming_income` finds each income stream's cadence (an account and merchant: weekly, biweekly, or monthly) and projects it into a period. A late paycheck doesn't shift the ones after it.
- `sources` splits income into paychecks and the rest.
- `unallocated` is expected income and interest less every budget (the view's Surplus, when positive).
- Each line carries `payments`, from `Tx::spend_by_category`: the distinct settlement, else transaction, ids of the category's counted rows with money going out (`amount` below zero), so refunds and earned interest count none.
- `CategorySpend::count` stays the row count.

**Paydays.** [`domain/paydays.rs`](../../../crates/goldman/src/domain/paydays.rs) holds the schedule (`Paydays`, in `settings`).

- `count_on_paydays` finds the income streams that arrive on it and moves their entries to their payday, in memory only.
- A stream arrives on it within `Paydays::window`: `early_days` weekdays before, 0 when early deposits are off, to `LATE_DAYS` after.
- The plan and `/analytics` call it, so they fetch `LATE_DAYS` past the period. The emailed report doesn't.
- Tests: `tests/unit/domain/paydays.rs`, `tests/cases/plan.rs`.

**Interest on contributions.** In a category with `is_contribution`, a transaction whose Plaid primary category is `INCOME` adds to contributions instead of reducing them. The rule is in two places that must agree: `Transaction::spend_in` (`MemoryDb`, `Entry::spend_cents`) and the `v_spend` view (migration 011).

**Refunds.** [`domain/refunds.rs`](../../../crates/goldman/src/domain/refunds.rs) links refunds to purchases.

- A linked refund counts under the purchase's category and day everywhere: the `v_spend` view and `MemoryDb::counted` for the storage totals, `counted_transactions` for reports and insights.
- A new total must read one of these, not `v_transactions`.
- `link_refunds` runs after classifying (`classify_synced`, `import_orders`) and in `POST /reconcile`.
- Tests: `tests/cases/plan.rs`.

### Links between transactions

**Links.** `transaction_links` says a settlement (a bank or card charge) is explained by detail transactions (order lines, PayPal payments).

- A settlement with a link whose detail is not removed is superseded: `v_transactions` and `Tx::transactions` leave it out unless `TransactionFilter { include_superseded: true, .. }`.
- A link to a removed detail is ignored, and removing the link restores the settlement.
- The `Tx` methods are `add_link` (replaces the detail's link; a manual one also clears a rejection of the pair), `remove_link`, `link_for_detail`, `links_for_settlement`, `settlements_with_links`, `reject_link`, `rejected_for`, `link_rejections`, and `is_superseded`.
- [Sync](sync.md#taking-over-accounts) moves links off the transactions it hides when a bank is linked again.
- `domain::reconcile` creates links (next section). The plumbing is also tested with hand-made ones in `tests/cases/conformance.rs`.

### Reconciliation

[`domain/reconcile.rs`](../../../crates/goldman/src/domain/reconcile.rs) links details to the settlement that paid for them.

A `Claim` is a set of details that one charge should cover. It has:

- the detail ids;
- a signed `total`;
- an `on` date;
- a `window` (`Window { earliest, latest }`, day offsets);
- an optional `card_last4`;
- an optional `group` (an order);
- `unique_only`.

The sources are the `ClaimSource` enum, `Amazon` and `PayPal` (`ClaimSource::ALL`), each with `handles(account)`, `claims_from(details)`, and `looks_like(txn)`. The matcher doesn't care which source a claim came from, so a new source is a new variant with those three arms.

- `Amazon` handles the `amazon-orders` account. Order lines are grouped by (order, ship day) into one claim, on the card the lines name if they all name the same one. Each refund is its own `unique_only` claim.
- `PayPal.handles` is the Plaid subtype check (`account.subtype == "paypal"`): each transaction on such an account is its own claim with no card, so any non-detail account can match it.
- `looks_like` is a merchant check on the settlement (`amazon` or `amzn`; for PayPal, `paypal` in the merchant or name, or a `payment_meta.payment_processor` of PayPal in `raw_json`), and breaks date ties.
- Pending, removed, and zero-total details make no claim.

`reconcile` writes `auto` links into the `Tx` it is given (the caller commits); `reconcile_database` runs it in its own transaction and commits unless it is a dry run. Both return a `ReconcileResult`, which holds ids, amounts, and dates only.

| Rule | Value |
|---|---|
| Candidate settlement | a posted, live transaction on an unretired account that is not a detail account (`is_detail_account`: the Amazon account, or Plaid subtype `paypal`), not already a settlement or a detail |
| Match | `amount == claim.total` (exact, same currency), on the account whose `mask` is the claim's `card_last4` when it has one, `window.earliest <= period_date - claim.on <= window.latest` |
| Windows (named constants) | `AMAZON_WINDOW` (-5, 3), `AMAZON_REFUND_WINDOW` (-3, 10), `PAYPAL_WINDOW` (-2, 5) |
| Rejections | a pair in `transaction_link_rejections` is never offered for a claim containing that detail; the claim is still reported unmatched |
| Ranking of several candidates | nearest date, then `looks_like`; a tie that remains is reported as ambiguous and links nothing. `unique_only` claims (an Amazon shipment with no card, a refund) never rank: several candidates are ambiguous |
| One charge, one claim | claims run oldest first; a charge that a claim took, or that tied for one, is not offered to another claim (that claim is reported ambiguous) |
| Lump | two or more unmatched claims of one order are retried together as one claim, dated at the earliest, with a window that covers each member's; only an exact sum links |
| Confidence | 1.0 for a single candidate, 0.9 when ranking decided |
| Stale | each run first removes `auto` links whose settlement is gone or no longer equals the sum of its live details; `manual` links are kept and listed in `stale_manual` |
| Free shipments | a claim whose total is 0 is not made |
| `since` | claims dated before it are left alone |

`Tx::is_superseded(id)` answers "does a live detail link here". So that one purchase alerts once:

- `classify_transactions` skips such transactions (no decision-model call).
- `evaluate_alerts` evaluates large charges over the settlements, skipping their linked details.
- Threshold alerts and budgets use the analytics methods, which already leave settlements out.

**Where it runs:**

- the end of `goldman import amazon` (`import_orders`);
- `sync::classify_synced` (so after every sync, scheduled, requested, or webhook-driven, before classifying);
- `goldman reconcile` (`POST /reconcile`).

**Linking by hand:**

- The manual commands are `goldman reconcile link|unlink` (`PUT` and `DELETE /transactions/{id}/link`, in [`server/api/links.rs`](../../../crates/goldman/src/server/api/links.rs)), because `goldman link` is Plaid linking.
- Undoing an `auto` link records a rejection (`Tx::reject_link`; migration 007), so the next run does not remake it.
- `DELETE` on a charge undoes the links of all its details.
- A manual link of the pair clears the rejection.

**What callers see:**

- `ReconcileResult` splits unmatched claims and charges by `source`. The CLI (`describe_reconcile` in [`cli/write.rs`](../../../crates/goldman/src/cli/write.rs)) reports PayPal ones as a count and dollar total.
- `GET /transactions` marks superseded charges (`covers`) and details (`is_detail`, `linked_to`).
- `GET /transactions/{id}/linked` and `link-candidates` serve the link picker.

### Classification

[`domain/classify.rs`](../../../crates/goldman/src/domain/classify.rs) holds the pipeline, the rule operations, and the review queue, and [`domain/matching.rs`](../../../crates/goldman/src/domain/matching.rs) what a rule matches. The API calls it:

| What | Where |
|---|---|
| Rules | [`server/api/manage.rs`](../../../crates/goldman/src/server/api/manage.rs) |
| Corrections | `server/api/links.rs`: `PUT /transactions/{id}/category`, and for many `PUT /transactions/category` with its undo |
| Reclassifying | `Operations::reclassify` and `preview_reclassify` (`POST /classify` and `/classify/preview`) |

#### Rules and conditions

- A `Rule`'s `when` is `Conditions`: groups joined by "or", each of conditions joined by "and".
- A `Condition` is `Text` (a `RuleField`, a `TextOp`, a value) or `Amount` (a range on the spend, either end open).
- `Conditions::simple` gives the parts of a rule that has one text condition, with or without an amount range, which is all a rule was before migration 012. `goldman rules edit`'s flags and `init_rules` use it.

As JSON, a condition is:

| Condition | JSON |
|---|---|
| `Text` | `{"field", "op", "value"}` |
| `Amount` | `{"field": "amount", "op": "between", "min"?, "max"?}` |

Amounts are decimal text in US dollars, and an unknown key is refused. No interface can make an amount in another currency, and the JSON doesn't show one's currency.

#### Matching

`rule_matches(rule, txn, account_name)` applies case-insensitive `contains`/`exact`, their opposites, and `regex` (which may match anywhere) against the field's text:

| Field | Text it is matched against |
|---|---|
| `merchant` | The merchant, falling back to `name`; on the Amazon account, the name |
| `plaid_pfc` | Tries primary and detailed |
| `account` | The account name |

- A disabled rule never matches.
- Amounts are inclusive and don't match across currencies.
- Regexes use the `regex` crate, which lacks the look-around and backreferences Python's `re` allowed.

`validate_rule` refuses these (`Error::Rule`):

- a rule with no condition or an empty group;
- a blank value;
- a regex that doesn't compile;
- an amount range with no end or with ends that disagree.

`add_rule` validates before `Tx::insert_rule`, which doesn't.

#### Testing a sample

`test_sample` answers what the enabled rules, with a draft among them, would make of a `Sample`.

- The sample's text stands for the merchant and the description, and the amount, account and Plaid category may be missing.
- The verdict lists every rule that could decide, in order, ending with "no rule" when that is possible.
- Rules are judged one at a time, so it can list two that exclude each other.
- A detailed Plaid category given matches its primary too, as it would on a transaction.

#### The pipeline

`classify` (given every non-archived transaction category) decides one transaction and touches nothing. `rules` must be in `Tx::rules` order (priority, then id). It returns None only when no rule matched and there is no classifier.

| Decided by | Classification |
|---|---|
| A rule | Confidence 1.0 and its `rule_id` |
| The classifier | Its answer, always kept, whatever its confidence |
| A classifier error | Queued (`transaction_category_id: None`, source `jev`), so a transaction isn't asked about again on every sync |

`classify_transactions` runs it over many:

1. Reads in one transaction.
2. Applies the rules first.
3. Asks the classifier about the rest, with no transaction open, `Classifier::concurrency` at a time on scoped threads (1 by default, 64 for Jev).
4. Writes in a second transaction that re-checks for a `manual` classification made meanwhile.

- Only the calling thread writes and reports progress.
- It skips removed transactions, superseded settlements, and ones with a current classification, unless that classification's source is in `redo`. `manual` is never replaced.
- It compiles each rule once per run and skips, with a warning, a stored rule that doesn't compile, rather than stopping every sync.
- The `Categorized N: ...` line of the `ClassifySummary` it returns says why `unclassified` were left, which with `rules_only` is that no rule matched.
- How `JevClient` handles the service's rate limit is in [services](services.md#decision-model).

`Classifier` is a trait. `services::jev::JevClient` is the real one, which `Backend::classifier` builds when `TYPESAFE_API_KEY` resolves. Without it the server classifies by rules only.

#### After a sync

- `classify_synced` classifies `new_transaction_ids` and `modified_transaction_ids` with an empty `redo`, so a modified transaction that already has a classification keeps it.
- Reclassifying is `goldman reclassify` (`redo` of rule, jev, or both), by `Method::Both`, `Model` or `Rules`.
- Pending-to-posted inheritance stays in `sync.rs` (`inherited`), so the pipeline never asks the decision model about it.

#### Re-categorizing

- `redo_transactions` is `classify_transactions` over what a `Redo` means (`Between { since, until }` or `Ids`), deciding by a `Method`, plus a report of what moved (`Redone`: examined, changed, without a category, and the first `MOVES_LISTED` changes by category name).
- `preview_redo` counts what it would do by trying the rules only, never the classifier. The preview is a route of its own rather than a flag on `/classify`.
- When the classifier fails on a transaction that already has a category, `classify_transactions` writes nothing, so a redo can't empty it.
- `POST /classify/selected` and its `/preview` are routes of their own and take `ids` in place of `since` and `until` (at most `BULK_LIMIT`).
- The client's one dialog for it is [`ui/js/recategorize.js`](../../../crates/goldman/ui/js/recategorize.js), which also holds `suggestRecategorize`, the debounced offer the Categories view makes after a change.

Progress:

- A run reports `RedoProgress` through a callback before and after each transaction.
- `Services` keeps the running one in memory (a second run is refused while it is there), and the final counts of the last one that finished until the next starts.
- `GET /classify/progress` answers both, and the dialog polls it twice a second.
- A run that fails leaves no final counts.

#### Review queue and corrections

- The review queue is `review_queue(tx)`: current, unsuperseded transactions whose current classification is missing or has no category, oldest first.
- It is not the `v_review_queue` view, which exists for outside tools and has the same rows.
- `categorize` and `review` send `PUT /transactions/{id}/category`, which records `correct` (a `manual` classification with confidence 1.0) and can add a rule, such as `rule_for_correction` (exact merchant, else exact name).

#### Changing and applying rules

- `update_rule` validates and replaces a stored rule (keeping `created_from`).
- `delete_rule` deletes one, and the classifications it made stay with no `rule_id`.
- `init_rules` seeds the `DEFAULT_PFC_SEEDS` as exact `plaid_pfc` rules (detailed categories at priority 900, primaries at 1000). It skips transaction categories that don't exist (returned as missing) and rules that already exist, disabled ones included (DOMAIN-B012).

`preview_rule` and `apply_rule` share `rule_effect`, which judges every current transaction the rule's conditions match:

| Transaction | Effect |
|---|---|
| Has a manual or inherited choice | Stays |
| Already in the rule's category | Stays |
| Also matched by an earlier enabled rule (by priority, then id) | Stays |
| Any other | Would change |

The client's Rules page loads its Matches column from `POST /rules/preview` with `{id}`, four rules at a time.

Tests: `tests/cases/classify.rs`; the Jev client in `tests/unit/services/jev.rs`.

### Reports and email

[`domain/reports.rs`](../../../crates/goldman/src/domain/reports.rs):

- `build_report` reads through the `Tx` and decides what a report says; it renders nothing.
- `due_report(kind, today, week_start)` is the period that just ended.
- Budget lines come from `Tx::budget_status` per calendar month and are summed, so a quarterly report adds up its months' caps (and a daily or weekly one shows the month it ends in, so far).
- Money in and out are gross sums from transactions, leaving out categories that don't count toward spend (but keeping `income` for money in).
- `spend` is the net figure, the sum of the category lines, so it can differ from money out when refunds exist.

Tests:

| Where | What it does |
|---|---|
| `tests/support/` | `FakeNotifier` records notifications |
| `tests/unit/services/email.rs` | Drives `SmtpNotifier` with fakes and checks the keys |
| `tests/integration/email.rs` | Sends to a loopback SMTP server |
| `tests/golden/email.rs` | Compares every rendered email with the Python build's, byte for byte |
| `tests/cases/reports.rs`, `tests/cases/notify.rs` | Cover the data and the sent log |

Rendering and sending are in [services](services.md#email); [notifications are sent once](#sending-once).

### Sending once

`send_once`, in [`domain/notify.rs`](../../../crates/goldman/src/domain/notify.rs):

1. Claims the key (commit).
2. Sends with no transaction open.
3. Marks it sent (commit).

| The key | What happens |
|---|---|
| Already `sent` | `AlreadySent` |
| Claimed, older than `CLAIM_TTL` (30 minutes) | Taken over with `Tx::reclaim` and sent again (at-least-once) |
| Claimed, younger | Left (`InProgress`) |

- A failed send (`Error::Notifier`) leaves the claim in place.
- `force_send` backs `--force`.
- `Notification.covers` lists extra keys a message stands for. After a successful send, `send_once` and `force_send` mark the key and every covered key sent (claiming any that aren't in the log; one already sent keeps its `sent_at`). A failed send logs no covered key.

### Alerts

[`domain/alerts.rs`](../../../crates/goldman/src/domain/alerts.rs) decides; `services::email::render_alert` renders (`alert.txt.j2`, `alert.html.j2`); `sync::check_alerts` wires them. The server checks after every sync and after a change that moves spending (`Services::alerts_after`, `Services::alerts_after_change`).

- **Stateless evaluation.** `evaluate_alerts`, given the `[alerts]` settings and `week_start`, returns every alert that applies to committed data, sent or not.
  - `unsent` drops those whose key is sent or claimed within `CLAIM_TTL`.
  - `send_alerts` calls `send_once` for each and stops at the first `Error::Notifier` (an `AlertRun` of what was and wasn't sent), since the mail server is then probably down. Other errors are returned.
  - Because evaluation reads the current state, anything not sent is found again by a later check (once its claim, if it has one, has expired): no queue, no retry bookkeeping.
- **Keys** (`sent_log` columns `kind, period_start, category_id, threshold, subject_id`):

  | Alert | Key | Covers |
  |---|---|---|
  | `Alert::Threshold(ThresholdAlert)` | `("budget_threshold", period.start, category_id, highest crossed, none)` | the same key for each lower crossed threshold |
  | `Alert::Charge(ChargeAlert)` | `("single_charge", none, none, none, lineage_id)` | none |

  Covering the lower thresholds is what stops a refund-then-spend from re-announcing 50% after 80% went out. The charge key has no limit or category, so:

  - reclassifying a charge or changing `single_charge_over` or `alerts.category_limits` never re-alerts it (`limit_for` picks the limit by lowercased category name; `ChargeAlert.limit` records the one that applied);
  - the posted version of a pending charge shares its lineage key.
- **Threshold math.**
  - `crossed_thresholds` compares each threshold as the decimal it is written as (`threshold * cap <= spent` in exact integer arithmetic), so 0.7 of $100 is exactly $70.
  - A budget's own thresholds replace `[alerts] thresholds`.
  - Spend and the budget come from `Tx::budget_status(period)` (pending included, refunds subtracted, the version in effect at the period's start), queried for each `PeriodKind` and each period from `recent_periods`.
- **Recent only.** `RECENT_DAYS = 7`: periods overlapping `[today - 7, today]` and charges with `period_date` in that range. This keeps a new Item's two years of history from alerting.
- **Large charges** (`is_large_charge`): current, same currency as the limit, spend strictly over it, and a category that counts toward spend (no category counts). A lineage alerts once, naming its newest member.
- **`check_alerts`** asks for the notifier only when something is due, so a server without email still syncs.
  - It returns `AlertCheck::Quiet`, `NotSent { due, why }` (no notifier: email isn't configured), or `Sent(AlertRun)`.
  - The API answers with an `AlertReport` (`subjects`, `not_sent`, `not_configured`, `error`), which the CLI prints with `print_alerts`.

  | Command | Alerts and exit status |
  |---|---|
  | `goldman sync` | Exits 1 for a failed send; only warns when email isn't configured |
  | `alerts check` | Exits 1 for both |
  | `categorize`, `review`, `reclassify`, `txn-category assign` | Prints the alerts its change sent, without changing the exit status |
- Tests: `tests/cases/alerts.rs` (evaluation, keys, and sending, on both backends), the rendered alerts in `tests/unit/services/email.rs` and `tests/golden/email.rs`, the alerts of the fixture database in `tests/golden/domain.rs`, and the wiring in `tests/unit/server/services.rs` and `tests/unit/cli/write.rs`.

## Data and state

No state of its own: everything it decides comes from what it reads through the `Tx`.

## Failure, security, and observability

Errors are `goldman::Error`. A broken stored rule is skipped with a warning, so it can't stop every sync.

## Dependencies

- [storage](storage.md) (`Database`, `Tx`), which in turn depends on domain's records
- `error`, which in turn depends on domain's `NotifierError`
- `regex`, `jiff`

## Testing

### Test seams

`Database`, `Classifier`, `Notifier`, `Clock`.

### Required scenarios

The behaviors above, on both storage backends. Shared cases are in [`tests/cases/`](../../../crates/goldman/tests/cases/mod.rs), pure ones in `tests/unit/domain/`, and results that must equal the Python build's in `tests/golden/`. Reconciliation also has a dry run in `tests/golden/domain.rs`.
