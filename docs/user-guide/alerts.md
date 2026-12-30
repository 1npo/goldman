# Alerts

Part of the [goldman user guide](../USER_GUIDE.md).

- [Budget alerts](#budget-alerts)
- [Large-charge alerts](#large-charge-alerts)
- [When alerts are checked](#when-alerts-are-checked)
- [Check and list alerts](#check-and-list-alerts)

An alert is a short email sent as soon as goldman sees a transaction that pushes a budget past a threshold, or a single large charge. Each alert is sent once, however often goldman checks. Alerts use the same [email setup](reports.md#email-setup) as reports.

## Budget alerts

A budget alert fires when a category's spend in the current period reaches a threshold of its cap. Thresholds come from `alerts.thresholds` in the config (`[0.5, 0.8, 1.0]` by default), or from the budget's own `--thresholds` ([Set and change a budget](../USER_GUIDE.md#set-and-change-a-budget)). Reaching 80% of $600 means $480.00 or more.

```text
Subject: groceries at 82% of $600 (2026-11)

groceries has used 82% of its monthly budget of $600.00 for 2026-11.

Spent:          $492.00
Budget:         $600.00 monthly (2026-11)
Remaining:      $108.00
Thresholds:     50%, 80% reached
Latest charge:  2026-11-20  Trader Joe's  $84.10 (pending)

Pending charges are included and can still change.
```

- **Pending charges count.** You hear about a purchase when the bank first reports it, not days later when it posts. When it posts at a different amount, goldman alerts only if the new amount reaches a threshold not yet alerted.
- **Contributions never alert.** Their budget is a target ([Budgets](desktop-app.md#the-budgets-view)).
- **One email per jump.** If one purchase takes a budget from 40% to 85%, you get one alert naming 80%, and goldman also records 50% as sent.
- **Once per threshold per period.** A refund that drops spend below a threshold and a later purchase that crosses it again send nothing new. The next period starts fresh.
- **Refunds never alert.** They only lower spend.
- **Only categorized spend counts**, as in `goldman budget status`. A transaction still in the review queue counts once you give it a category, and the alert goes out then.
- **The budget in effect at the period's start applies**, as for `budget status`. A cap changed with `--now` replaces it for the current period; thresholds already alerted this period stay sent.

## Large-charge alerts

A large-charge alert fires for any single charge over `alerts.single_charge_over` (`"250.00"` by default; a charge of exactly the limit doesn't alert):

```text
Subject: Large charge: $312.40 at Best Buy

A charge of $312.40 at Best Buy is over your $250.00 single-charge limit.
```

The body also shows the date, account, and category.

- **Categories that don't count toward spend** (transfers, credit-card-payments, income) never alert.
- **A charge with no category yet** does, since an unusual charge is exactly what you want to hear about early.
- **A pending charge** alerts once; its posted version doesn't alert again, whatever its amount.

To use a different limit for one category, add it to `[alerts.category_limits]`. The name is the category's name, ignoring case; the amount replaces `single_charge_over` for charges in that category, higher or lower:

```toml
[alerts.category_limits]
groceries = "400.00"
dining = "60.00"
```

Charges with no category yet, and categories not listed, use `single_charge_over`. Changing a limit never re-alerts a charge that was already announced, and reclassifying a charge doesn't either.

## When alerts are checked

The server checks alerts after every sync (scheduled, webhook-driven, or `goldman sync`), after every change of category (`goldman categorize`, `goldman review`, `goldman reclassify`, `goldman rules apply`, `goldman txn-category assign`; a new category can push a budget over), and whenever you run `goldman alerts check`.

- **Recent data only.** A charge alerts only if it is dated within the last 7 days, and a budget only for periods that overlap the last 7 days: the current month, and also last month during the first week of a month.

  Linking a new account, which downloads up to two years of history, therefore doesn't flood your inbox.
- **Latency.** An alert can only go out after Plaid has seen the transaction and goldman has synced it.
  - With only the scheduled sync every four hours, that can be hours after Plaid saw it.
  - With [real-time updates](real-time-updates.md#real-time-updates) it is under a minute (see [Latency](real-time-updates.md#latency)).
  - Plaid itself polls most banks a few times a day, so even immediate syncing doesn't make alerts instant.
- **If email fails**, the command prints `error: N alerts not sent: ...` and exits 1; the alerts are sent on the next check. If email isn't configured, it prints a warning and the alerts wait; `goldman sync` still exits 0 then, so a missing email setup doesn't fail every sync.

## Check and list alerts

With the sandbox data and a $50 dining budget:

```sh
goldman budget set dining 50 --period month --now
goldman alerts check --dry-run
# Would send 5 alerts:
#   dining at 1033% of $50 (2026-11)
#   Large charge: $500.00 at KFC
#   ...
goldman alerts check
# Sent 5 alerts:
#   dining at 1033% of $50 (2026-11)
#   Large charge: $500.00 at KFC
#   ...
goldman alerts check
# No new alerts
goldman alerts list
# WHEN              STATUS  KIND              CATEGORY  THRESHOLD  PERIOD      TRANSACTION
# 2026-11-22 16:13  sent    budget_threshold  dining    100%       2026-11-01
# 2026-11-22 16:13  sent    budget_threshold  dining    50%        2026-11-01
# 2026-11-22 16:13  sent    budget_threshold  dining    80%        2026-11-01
# 2026-11-22 16:13  sent    single_charge                                      KFC $500.00
# ...
```

The one dining email covers all three thresholds, so `list` shows each.

`goldman alerts test` sends a sample budget alert so you can see how alerts look in your mail client.
