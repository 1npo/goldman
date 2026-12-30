# Categorizing transactions

Part of the [goldman user guide](../USER_GUIDE.md).

- [Two levels: transaction categories and budget categories](#two-levels-transaction-categories-and-budget-categories)
- [How a category is chosen](#how-a-category-is-chosen)
- [Rules](#rules)
- [Run the pipeline again](#run-the-pipeline-again)
- [What is sent to the decision model](#what-is-sent-to-the-decision-model)

## Two levels: transaction categories and budget categories

Goldman sorts each transaction into a **transaction category**, and each transaction category belongs to one **budget category**.

| Level | Used by |
|---|---|
| Budget category | budgets, alerts, and reports |
| Transaction category | the decision model, rules, the review queue, and `goldman categorize` |

That way the decision model can tell apart things that a budget adds up together. To split `utilities` by kind of bill:

```sh
goldman txn-category add utility-electric utilities --description 'Electric company bills'
goldman txn-category add utility-gas utilities
goldman txn-category add utility-phone utilities
goldman txn-category list
# TRANSACTION CATEGORY  BUDGET CATEGORY  DESCRIPTION
# utility-electric      utilities        Electric company bills
# utility-gas           utilities
# utility-phone         utilities
# ...
```

The `utilities` budget now adds up all three.

A database from an earlier release was upgraded by giving every category it had a transaction category of the same name, so spend and budgets came out as before. Archive any of those you don't want the decision model to pick with `goldman txn-category archive` (it is refused while a rule sends transactions there).

The description is a hint for the decision model: it sees the transaction category names and their descriptions, and picks one. The model is the main way transactions are sorted; rules are for tweaks and edge cases.

Moving a transaction category to another budget category (`goldman txn-category assign utility-phone subscriptions`) moves all of its transactions, past ones too, because a transaction's budget category is looked up when spend is counted.

Reports and `v_spend_by_category_month` use the budget category; `v_spend_by_transaction_category_month` has the finer split.

## How a category is chosen

For each transaction, in order:

1. **Your choice.** A transaction category you set by hand is never changed.
2. **A rule.** The first enabled rule that matches wins. Rules are tried by priority, lowest number first.
3. **The decision model.** If no rule matches and the server has the `typesafe-api-key` secret, the decision model (by default Jev, TypeSafe's classifier) is offered every transaction category and picks the most probable one, which goldman keeps.
   - Its confidence is saved alongside (`classification_confidence` in `v_transactions`).
4. **The review queue.** If the call to the model fails, the transaction waits for you with no category.

Without `typesafe-api-key`, only rules run. Transactions no rule matches stay uncategorized, show up in the review queue, and are counted as left for lack of a classifier when something else was classified in the same run.

A posted transaction keeps the transaction category of the pending one it replaces, so you categorize a purchase once.

## Rules

A rule says: when these conditions hold, use this transaction category. Rules are for tweaks and edge cases; the decision model does the bulk of the sorting, and a transaction category with a clear description (`goldman txn-category describe`) is usually all it needs.

Make a rule for what a description can't tell the model. A transfer to your savings account, for example, shows up only as a description that names the account:

```sh
goldman rules add name "to Savings account XXXXXX4751" contribution-savings --kind contains
# Added rule 4: name contains 'to Savings account XXXXXX4751' -> contribution-savings
goldman rules apply 4
# Rule 4 moved 5 transactions to contribution-savings:
#   2026-12-17  Internet transfer to Savings account XXXXXX4751  (was transfers)
#   2026-12-03  Internet transfer to Savings account XXXXXX4751  (none before)
#   ...
```

The other half of the transfer, on the savings account, reads `Internet transfer from Spending account ...`, so the rule doesn't touch it. The desktop app does the same from the [Rules](desktop-app.md#the-rules-view) page, or from a transaction (check it, then **Create rule…**, or press `M`).

```sh
goldman rules init
# Created 14 rules from Plaid categories
goldman rules add merchant "Blue Bottle" dining --kind contains
# Added rule 15: merchant contains 'Blue Bottle' -> dining
goldman rules test "Blue Bottle Coffee"
# Rule 15 matches: merchant contains 'Blue Bottle' -> dining
goldman rules list
# ID  PRIORITY  WHEN                                              CATEGORY  ON
# 15       100  merchant contains 'Blue Bottle'                   dining    yes
# ...
```

A rule can have several conditions, each written `"FIELD KIND VALUE"`. `--and` adds one that must hold too, and `--or` starts another set; the rule matches when every condition of any one set holds. In other words, "and" binds before "or": `A or B and C` is `A or (B and C)`.

```sh
goldman rules add name "CREDIT CRD" credit-card-payments --kind contains --and "amount between 50.." --or "name exact CARD AUTOPAY"
# Added rule 16: name contains 'CREDIT CRD' and amount between $50.00.. or name exact 'CARD AUTOPAY' -> credit-card-payments
```

**Fields:** each condition tests one.

| Field | What it matches |
|---|---|
| `merchant` | Plaid's merchant name, or the transaction name when there is none |
| `name` | The name as the bank shows it |
| `plaid_pfc` | Plaid's own category, primary or detailed, such as `FOOD_AND_DRINK` |
| `account` | The account's name |
| `amount` | What the transaction spends: a purchase is positive, a refund or income negative |

- **Kinds, for text:** `contains`, `not-contains`, `exact`, `not-exact`, and `regex`, all ignoring case.
  - A regex matches anywhere in the text; goldman rejects one that doesn't compile.
  - The two `not-` kinds are the exact opposite of their pair, so `plaid_pfc not-exact TRAVEL` also matches a transaction that has no Plaid category.
- **Kind, for `amount`:** `between MIN..MAX`, both inclusive. Leave either out for any: `50..`, `..20`. `--min` and `--max` are a shorter way to add such a range to the first condition.
- **Priority:** lower is tried first. Rules you add and rules made from corrections get 100. `rules init` makes one rule per Plaid category with priority 900 (detailed, such as groceries) or 1000 (primary, such as food and drink), so yours win and groceries beat dining.
- `goldman rules disable ID` stops using a rule, and `goldman rules delete ID` removes it; classifications it already made stay either way.
- `goldman rules edit ID` changes only what you give it. `--when`, with any `--and` and `--or` after it, replaces all the conditions. `--field`, `--pattern`, `--kind`, `--min` and `--max` change part of a rule that has one text condition, with or without an amount range; goldman refuses them on any other rule.
- `goldman rules test TEXT` shows which rule would decide a transaction with that merchant and description. When that depends on something else, it says which options to add and lists what could happen (see [`goldman rules`](reference.md#goldman-rules)).
- `goldman rules apply ID` runs one rule over the transactions it matches now. Your own choices stay, and so do transactions a rule tried earlier decides. `goldman reclassify` runs every rule and the decision model again instead. When `apply` changes a category, the server sends any alert that became due.

`rules init`:

- only creates rules for transaction categories that exist (the Plaid categories map to the default ones);
- skips any rule that already exists;
- prints the names of the categories it skipped.

A Plaid category rule that you gave other conditions (an amount range aside) no longer counts as existing, so `rules init` makes the plain one again.

Some Plaid categories have no obvious home, so they have no rule and the decision model or you decide: bank fees, general services, personal care, and loan payments other than credit cards.

## Run the pipeline again

After you add rules, apply them to what is already stored:

```sh
goldman reclassify
# Categorized 3: 3 rule, 0 decision model, 0 need a category
```

`reclassify` redoes transactions classified by a rule or the decision model, and those waiting in the queue. It leaves alone manual choices, and categories inherited from a pending transaction or from a refund's purchase. If the model fails on a transaction that has a category, the category stays. These flags narrow what it does:

| Flag | What it does |
|---|---|
| `--since YYYY-MM-DD`, `--until YYYY-MM-DD` | Only transactions from and up to these days, both included; either can be left out. A transaction's day is its authorized date, else its posted date. An end before the start is refused. |
| `--method both\|model\|rules` | `both` (the default) tries your rules and asks the decision model about the rest. `model` asks the decision model about every one and tries no rule. `rules` tries your rules only and leaves alone what none matches. |
| `--source rule\|model` | Only the categories one of them chose (`jev` also means `model`). |

To see what it would do first, add `--dry-run`. The decision model isn't asked, so it can't say where it would put a transaction. A second line counts what stays because you chose its category or it was inherited, when there is any:

```sh
goldman reclassify --dry-run
# Would examine 46: 0 moved by a rule, 10 unchanged by a rule, 36 to ask the decision model, 0 left alone
# Would not change: 14 chosen by hand, 2 inherited
```

In the desktop app, **Re-categorize…** on the Categories page, in the Transactions page's **Actions** menu, or in the command palette does the same, with these choices:

| Field | Choices |
|---|---|
| **How to re-categorize** | **Decision model and rules** (the default), **Decision model only**, **Rules only** |
| **Which categories to redo** | Everything chosen by a rule or the decision model, only what rules chose, or only what the decision model chose |
| **Transactions to include** | **All time**, **The last 30 days**, **The last 90 days**, or **Custom**: a **Start date** and an **End date**, both included, where one left empty (**Any**) leaves that side open. Not asked for checked rows. |

Before you run it, the dialog counts what would happen:

| Count | Includes |
|---|---|
| **What will change** | The transactions included, those a rule would move, and those the decision model would be asked about |
| **What will not change** | Those a rule would leave as they are, those left alone for lack of a matching rule or a decision model, and those you chose by hand or that were inherited |

A count of zero is left out, except the transactions included. **Re-categorize** stays off until those counts are in, and while a date is half typed or the end date is before the start date.

While it runs, the dialog shows:

- a progress bar with the count, the time elapsed and roughly what is left;
- how many a rule or the decision model decided, and how many the model failed on;
- how many the model is being asked about, and which has waited longest;
- the model's last error.

The model is asked about up to 64 transactions at once, at most 4,000 a minute. If the model's service says to slow down, goldman pauses and says so in the dialog; with Jev, your organization's limits are in the [TypeSafe console](https://console.typesafe.ai/rate-limits).

When it finishes, the dialog stays open with the final counts. After you close it, in the window that started the run, the first 20 transactions that moved are listed with the old and new category. Closing the dialog doesn't stop the run; opening **Re-categorize…** again while it runs shows its progress, then its final counts. Only one runs at a time.

## What is sent to the decision model

Data goes to the model only when the server has `typesafe-api-key`, and only about:

- transactions no rule matched;
- every transaction re-categorized with **Decision model only** (`goldman reclassify --method model`), which tries no rule.

For each, the server sends:

- the transaction category names (and descriptions, when one has one);
- the transaction's merchant name;
- its name as the bank shows it;
- whether it is spending or income;
- the amount in whole dollars;
- Plaid's category;
- the account type (such as `depository / checking`).

It sends no ids, dates, account names, or account numbers.
