# Reports

Part of the [goldman user guide](../USER_GUIDE.md).

- [What a report contains](#what-a-report-contains)
- [Preview a report](#preview-a-report)
- [Send a report](#send-a-report)
- [Email setup](#email-setup)

A report is an email summarizing the period that just ended: yesterday, last week, last month, last quarter, or last year. The server sends each report once, however often it is asked to.

## What a report contains

| Section | What it shows |
|---|---|
| Totals | Money in, spent, and the change in spending from the period before. |
| Spending by category | Each category's spend, and for categories with a monthly budget the cap, what is left, and the share used. |
| Top merchants | The five merchants you spent most at. |
| Largest transactions | The five biggest purchases. |
| Review queue | How many transactions still wait for a category (`goldman review`). |
| Needs attention | Linked Items that need a new login. |

Transfers, card payments, and other categories that don't count toward spend are left out of every total. Money in counts deposits and refunds, plus anything categorized as income.

Budgets are monthly. A monthly report shows that month's budgets. A quarterly or annual report adds up the monthly caps and spend over its months. A daily or weekly report shows the budget status for the month so far and says so. Categories with a budget show even when nothing was spent.

Each report arrives as HTML with a plain-text alternative. This is the text part of a monthly report:

```text
Monthly report
2026-10: 2026-10-01 to 2026-10-31

Money in:    $5,000.00
Spent:       $1,200.00
Vs previous: +$200.00

Spending by category
groceries                    $600.00  of $800.00 (75%), $200.00 left
Dining & drinks              $250.00

Top merchants
Trader Joe's                 $400.00  (8)
```

## Preview a report

`--dry-run` builds the report and writes the HTML without sending anything or touching the record of what was sent:

```sh
goldman report monthly --dry-run --out /tmp/m.html
xdg-open /tmp/m.html
```

The file is written on the client, readable only by you. Without `--out` the HTML goes to standard output. `--period-of DATE` picks the period that contains a date, so `goldman report monthly --dry-run --period-of 2026-10-15` previews October.

## Send a report

The server sends reports on its own (see [Schedules](running-on-a-server.md#schedules)). To send one by hand:

```sh
goldman report daily
# Sent daily report for 2026-11-21
goldman report daily
# Daily report for 2026-11-21 already sent; skipping
```

The server records each report it sends, keyed by kind and period, so a second run, scheduled or by hand, sends nothing new.

- **If sending fails** (Bridge is down), nothing is recorded as sent, the command exits 1, and the next run tries again.
- **If a run crashed** between sending and recording, it is retried after 30 minutes, so in that rare case you may get the same report twice.
- **`--force`** sends again even if the report was sent (it asks first on a terminal).

## Email setup

Reports go out from the server through Proton Bridge's SMTP server. Fill in the `[email]` section of the server's config.toml (see [Config keys](configuration.md#config-keys)) and give the server the Bridge password as the `smtp-password` secret (see [Secrets](configuration.md#secrets)). That is Bridge's own password, not your Proton password; Bridge shows it under your account's settings.

Bridge serves STARTTLS with a self-signed certificate. To trust it:

1. In the Bridge app, open Settings, then Advanced, then Export TLS certificates.
2. Copy `cert.pem` to the server.
3. Set `email.ca_file` to it.
4. Restart the server.
5. Check the setup:

   ```sh
   goldman email test
   # Sent a test email to you@proton.me
   ```
