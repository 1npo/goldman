# Reference

Part of the [goldman user guide](../USER_GUIDE.md).

- [`goldman`](#goldman)
- [`goldman server`](#goldman-server)
- [`goldman server fingerprint`](#goldman-server-fingerprint)
- [`goldman server token add`](#goldman-server-token-add)
- [`goldman server token list`](#goldman-server-token-list)
- [`goldman server token revoke`](#goldman-server-token-revoke)
- [`goldman connect`](#goldman-connect)
- [`goldman ui`](#goldman-ui)
- [`goldman config show`](#goldman-config-show)
- [`goldman link`](#goldman-link)
- [`goldman link list`](#goldman-link-list)
- [`goldman link import`](#goldman-link-import)
- [`goldman link remove`](#goldman-link-remove)
- [`goldman link reset-login`](#goldman-link-reset-login)
- [`goldman accounts`](#goldman-accounts)
- [`goldman sync`](#goldman-sync)
- [`goldman transactions`](#goldman-transactions)
- [`goldman recurring`](#goldman-recurring)
- [`goldman reconcile`](#goldman-reconcile)
- [`goldman import amazon`](#goldman-import-amazon)
- [`goldman rules`](#goldman-rules)
- [`goldman categorize`](#goldman-categorize)
- [`goldman txn-category`](#goldman-txn-category)
- [`goldman review`](#goldman-review)
- [`goldman reclassify`](#goldman-reclassify)
- [`goldman budget init`](#goldman-budget-init)
- [`goldman budget category`](#goldman-budget-category)
- [`goldman budget set`](#goldman-budget-set)
- [`goldman budget end`](#goldman-budget-end)
- [`goldman budget list`](#goldman-budget-list)
- [`goldman budget history`](#goldman-budget-history)
- [`goldman budget status`](#goldman-budget-status)
- [`goldman report`](#goldman-report)
- [`goldman email test`](#goldman-email-test)
- [`goldman alerts check`](#goldman-alerts-check)
- [`goldman alerts list`](#goldman-alerts-list)
- [`goldman alerts test`](#goldman-alerts-test)
- [`goldman items set-webhook`](#goldman-items-set-webhook)
- [`goldman items fire-webhook`](#goldman-items-fire-webhook)
- [`goldman doctor`](#goldman-doctor)
- [`goldman jobs`](#goldman-jobs)
- [`goldman logs`](#goldman-logs)
- [`goldman schedule`](#goldman-schedule)
- [`goldman db migrate`](#goldman-db-migrate)
- [`goldman db backup`](#goldman-db-backup)
- [`goldman db path`](#goldman-db-path)
- [`goldman db shell`](#goldman-db-shell)
- [Environment variables](#environment-variables)

## `goldman`

```sh
goldman [OPTIONS] [COMMAND]
```

With no command, goldman opens the [desktop app](../USER_GUIDE.md#open-it) where there is a desktop (and the build has the app), and otherwise prints its help and exits 0.

| Option | Default | Description |
|---|---|---|
| `-V`, `--version` | | Print `goldman <version> (api v<N>)`, such as `goldman X.Y.Z (api v2)`, and exit. |
| `--config PATH` | `$GOLDMAN_CONFIG`, else `~/.config/goldman/config.toml` | Config file to read. A missing file means all defaults. |
| `--log-level LEVEL` | `INFO` for `goldman server`, `WARNING` for every other command (or `$GOLDMAN_LOG_LEVEL`) | One of `debug`, `info`, `warning`, `error`, any case. |
| `-h`, `--help` | | Show usage and the list of commands, then exit. |

`--config` and `--log-level` go before or after the command: `goldman --config ./test.toml config show`.

Logs:

- They go to stderr. The server also keeps its own for [`goldman logs`](#goldman-logs).
- Lines start with a timestamp, except under systemd (when `JOURNAL_STREAM` is set), where the journal adds its own.

Every command except `server`, `ui`, `connect`, and `config show` (and `db shell` on the server machine) needs a [connection to a server](server-and-clients.md#connect-a-client); without one it exits 1 with `error: This machine is not connected to a goldman server. Run goldman connect.`

Exit codes: `0` success, `1` a goldman error (printed to stderr as `error: ...`), `2` a usage error such as an unknown option.

## `goldman server`

```sh
goldman server
```

Runs the server until stopped with Ctrl-C or SIGTERM (then exits 0). It runs:

- the HTTPS API on `[server] bind` and `port` (default `0.0.0.0:24443`);
- the [scheduled jobs](running-on-a-server.md#schedules);
- the [webhook loop](real-time-updates.md#real-time-updates).

At start:

- It makes the certificate on first start.
- It prints the address and the certificate's SHA-256 fingerprint.
- It announces itself on the LAN with multicast DNS unless bound to a loopback address. If that fails, it logs a warning and carries on.

See [Set up the server](server-and-clients.md#set-up-the-server). `goldman listen` is the same command.

On stop it lets requests in flight finish, finishes a sync in progress, and hands held webhooks back to the queue.

Exits 1 at start if the configuration or `[schedule]` is invalid, the database is from a newer goldman, or the port can't be used.

## `goldman server fingerprint`

```sh
goldman server fingerprint
```

Prints the SHA-256 fingerprint of the server's certificate, in the line the server prints at start-up (`Certificate fingerprint (SHA-256): 3f9c0a…`). It is the value a client confirms when it connects. It never makes a certificate: when the server has not run yet it exits 1 and says to start the server once. See [Connect a client](server-and-clients.md#connect-a-client).

## `goldman server token add`

```sh
goldman server token add DEVICE
```

Run on the server. Makes a token (64 hex digits) for `DEVICE`, such as `laptop`, prints `Token for 'DEVICE' (shown only once):` on stderr and the token on stdout. Only a hash is stored. Exits 1 if `DEVICE` already has a token (`Device 'DEVICE' already has a token`; revoke it first) or is empty.

## `goldman server token list`

```sh
goldman server token list
```

Run on the server. Lists each device with a token and when it was made (`laptop 2026-12-16 20:19 UTC`), or `No devices have a token`.

## `goldman server token revoke`

```sh
goldman server token revoke DEVICE
```

Run on the server. Ends `DEVICE`'s token at once, even while the server runs, and prints `Revoked 'DEVICE'`. Exits 1 with `No device named 'DEVICE'` if there is none.

## `goldman connect`

```sh
goldman connect [URL]
```

Connects this machine to a server. `URL` is `https://HOST:PORT`, `HOST:PORT`, or `HOST`; the port defaults to 24443.

1. Without `URL`, it looks for servers on the LAN for about 3 seconds, and asks which when it finds several.
2. It shows the server certificate's SHA-256 fingerprint and asks `Trust this server? [y/N]`.
3. It asks for the device token (masked on a terminal; Tab shows it) and checks it with the server.
4. On success it writes `[client] url` and `fingerprint` to `config.toml` and the token to `client-token` (owner-only), and prints `Connected to URL as 'DEVICE' (server goldman X.Y.Z, API v2).`
5. Then it deletes the token this machine had before on the server that issued it, if it differs. If it can't, it says so on stderr, with the command that revokes it, and still exits 0.

See [Connect a client](server-and-clients.md#connect-a-client) and [Switch servers or replace the token](server-and-clients.md#switch-servers-or-replace-the-token).

Exits 1 when:

- no server answers (`No goldman server answered on the LAN. Give its URL: goldman connect https://HOST:24443`);
- you don't trust it (`Not connected.`);
- no token is given;
- the server refuses the token (`The server refused the token. Make one with goldman server token add DEVICE on the server.`);
- `[client]` in `config.toml` is written in a way goldman can't edit (dotted keys or an inline table; set `url` and `fingerprint` by hand then).

## `goldman ui`

```sh
goldman ui
```

Opens the [desktop app](../USER_GUIDE.md#the-desktop-app) and returns when its window closes. Plain `goldman` does the same where there is a desktop. In a build without the app it exits 1 with `error: This build of goldman has no UI; install the goldman build with the UI (the goldman package, not goldman-headless).`

## `goldman config show`

Prints the effective configuration as TOML. What it prints depends on whether this machine is connected.

Without `[client] url`, it is this machine's file:

- the file found (or not);
- every setting after defaults and overrides, with unset values as comments (`# host is unset`);
- `[secrets]`, if set;
- one comment per secret saying where it comes from: `*** (env VAR)`, `pass entry ENTRY (env VAR unset)`, or `unset (env VAR)`.

Secret values are never shown. `[server]`, `[client]`, and `[schedule]` are not printed.

When connected, it prints, in this order:

1. `# Server: URL`;
2. the server's configuration as above (as the server read it when it started);
3. `# Client: PATH`, then this machine's `[client]` table;
4. `# device token: *** (PATH)` or `missing`.

See [Checking your configuration](configuration.md#checking-your-configuration).

## `goldman link`

```sh
goldman link [--open]
```

Starts the Link page on `http://127.0.0.1:<link.port>/` on this machine and prints its URL, including the per-run key, and an SSH tunnel command. Runs until Ctrl-C, then prints `Stopped.` See [Linking accounts](../USER_GUIDE.md#linking-accounts).

| Option | Description |
|---|---|
| `--open` | Also open the URL in a browser on this machine. |

The server needs the `plaid-client-id` and `plaid-secret` secrets (see [Secrets](configuration.md#secrets)). Exits 1 if the port is in use (`Cannot listen on 127.0.0.1:8765: ...`).

## `goldman link list`

Prints the Items for the server's Plaid environment: Item id, institution, accounts (name and mask), and link date (in the server's time zone). Never prints tokens.

```text
ITEM    INSTITUTION          ACCOUNTS                LINKED
8RqXyz  First Platypus Bank  Plaid Checking (0000)   2026-11-22
```

With nothing linked it prints `No sandbox Items are linked. Run goldman link.`

## `goldman link import`

```sh
goldman link import PATH [--yes]
```

Reads a Plaid Quickstart `tokens.json` (or a goldman token document) on this machine, shows the Items the server's token entry doesn't hold yet, asks to confirm, and imports them. Skips Items already present. See [Import Items from the Plaid Quickstart](linking-accounts.md#import-items-from-the-plaid-quickstart).

| Option | Description |
|---|---|
| `--yes`, `-y` | Don't ask to confirm. |

Prints `Nothing to import.` when every Item is already there. Exits 1 if `PATH` can't be read or isn't a valid tokens file, or if you answer no.

## `goldman link remove`

```sh
goldman link remove ITEM_ID [--yes]
```

Removes the Item at Plaid and deletes it from the token entry, after asking to confirm, and prints `Removed NAME (ITEM_ID).` Exits 1 if the Item isn't in the token entry for the server's environment, if Plaid refuses (the entry is kept), or if you answer no.

| Option | Description |
|---|---|
| `--yes`, `-y` | Don't ask to confirm. |

## `goldman link reset-login`

```sh
goldman link reset-login ITEM_ID
```

Sandbox only: makes a sandbox Item need a new login, so you can try **Fix login**. Exits 1 when the server's environment is production.

## `goldman accounts`

Lists every account goldman has stored for the server's Plaid environment, one per line, with the id that `--account` accepts. Accounts appear after the first sync; accounts retired when a bank is [linked again](syncing.md#linking-a-bank-again) or by a replaced Item are left out.

```text
ACCOUNT ID  INSTITUTION          NAME           MASK  TYPE      ITEM
acct-1      First Platypus Bank  Plaid Checking  0000  checking  8RqXyz
acct-2      First Platypus Bank  Plaid Saving    1111  savings   8RqXyz
```

With none stored it prints `No accounts. Run goldman sync.`

## `goldman sync`

```sh
goldman sync [--item ITEM_ID] [--refresh]
```

Asks the server to sync every Item of its Plaid environment:

1. It downloads new, changed, and removed transactions and prints `<institution>: +added ~changed -removed` per Item.
2. It categorizes the new and changed transactions and prints `Categorized N: ...` when it did (see [Categorizing transactions](../USER_GUIDE.md#categorizing-transactions)).
3. It sends any due alerts and prints `Sent N alerts:` with their subjects (see [Alerts](alerts.md#alerts)).

See [Syncing transactions](../USER_GUIDE.md#syncing-transactions).

| Option | Description |
|---|---|
| `--item ITEM_ID` | Sync only this Item. Exits 1 if it isn't linked in this environment. |
| `--refresh` | Ask Plaid to check the banks first. Exits 1 unless `plaid.refresh_enabled` is true. |

With nothing linked it prints `No linked Items for the sandbox environment; run goldman link to add one.` and exits 0.

Exits 1:

- if any Item failed (after trying every Item);
- if the server's Plaid secrets are unset or its password store is locked;
- if sending an alert failed.

Alerts that can't be sent because email isn't configured print a warning but don't change the exit status.

## `goldman transactions`

```sh
goldman transactions [--since YYYY-MM-DD] [--account NAME] [--limit N]
```

Lists stored transactions, newest first: date, account, amount (purchases negative), merchant or description, category, and whether it is still pending. `--limit` defaults to 20. `--account` takes an account name (any case) or account id, and exits 1 if none matches. Prints `No transactions` when there are none.

## `goldman recurring`

```sh
goldman recurring [--inflows] [--all] [--json]
```

Asks Plaid, through the server, for the repeating charges (or, with `--inflows`, deposits) on every linked account. See [Subscriptions and repeating charges](syncing.md#subscriptions-and-repeating-charges).

It prints one row per stream, then a count and a monthly total. Each row shows the name, account, how often, average amount, average per month, last date, and predicted next date.

| Option | Description |
|---|---|
| `--inflows` | Repeating deposits instead of charges. |
| `--all` | Include inactive streams. |
| `--json` | Print a list of objects with the same fields (amounts as decimal strings). |

Prints `No repeating charges` (or `deposits`) when there are none. An Item that Plaid rejects is reported on stderr and the rest still print; the exit code is then 1.

## `goldman reconcile`

```sh
goldman reconcile [--dry-run] [--since YYYY-MM-DD] [--verbose]
goldman reconcile link LINE-ID CHARGE-ID
goldman reconcile unlink LINE-ID
```

Links order lines and PayPal payments to the card or bank charges that paid for them so each purchase counts once. See [How Amazon and PayPal purchases are reconciled](amazon-and-paypal.md#how-amazon-and-paypal-purchases-are-reconciled).

Prints one summary line, for example `Reconciled: 388 purchases linked ($14,057.83), 5 ambiguous, 16 order shipments without a charge, 5 Amazon-looking charges without an order`.

| Option or subcommand | Effect |
|---|---|
| `--dry-run` | Writes nothing. |
| `--since YYYY-MM-DD` | Ignores order shipments before that day. |
| `--verbose` | Lists the ambiguous and unmatched rows with their ids. |
| `link LINE-ID CHARGE-ID` | Links by hand. |
| `unlink LINE-ID` | Unlinks by hand. Unlinking an automatic link is remembered, so it stays unlinked. |

`link` and `unlink` are under `reconcile` because `goldman link` is already Plaid linking.

## `goldman import amazon`

```sh
goldman import amazon ZIP [--since YYYY-MM-DD | --all] [--dry-run]
```

Reads an Amazon "Your Orders" export and sends the orders in it to the server, which imports them. See [Importing Amazon orders](amazon-and-paypal.md#importing-amazon-orders). Prints the rows read, the order lines and refunds added, updated, and unchanged, what was skipped and why, and how many Amazon transactions still wait for a category, then runs [`goldman reconcile`](#goldman-reconcile) and prints its summary line.

Classifying asks the decision model about each new or changed order line, so a large export takes a while. The server logs each step; the command prints only the summary.

| Option | Description |
|---|---|
| `--since YYYY-MM-DD` | Skip orders before this day. Default: the oldest transaction from any other account. |
| `--all` | Import every order. Not allowed with `--since`. |
| `--dry-run` | Report what would change; write nothing. |

Errors (a file that isn't a zip, a zip without `Order History.csv` or `Refund Details.csv`, or a spreadsheet missing a column) say what is missing and exit 1.

## `goldman rules`

```sh
goldman rules init
goldman rules list [--all]
goldman rules add FIELD PATTERN CATEGORY [--kind KIND] [--min AMOUNT] [--max AMOUNT] [--and "FIELD KIND VALUE"]... [--or "FIELD KIND VALUE"]... [--priority N]
goldman rules edit ID [--when "FIELD KIND VALUE" [--and "FIELD KIND VALUE"]... [--or "FIELD KIND VALUE"]...] [--category CATEGORY] [--priority N]
goldman rules edit ID [--field FIELD] [--pattern TEXT] [--kind KIND] [--min AMOUNT | --no-min] [--max AMOUNT | --no-max] [--category CATEGORY] [--priority N]
goldman rules apply ID
goldman rules disable ID
goldman rules enable ID
goldman rules delete ID
goldman rules test TEXT [--amount AMOUNT] [--account NAME] [--pfc PLAID_CATEGORY]
```

Manage classification rules; see [Rules](categorizing.md#rules). CATEGORY is a transaction category.

- **`init`** creates a rule per Plaid category that maps to an existing default transaction category (idempotent).
- **`list`** shows rules in the order they are tried, without disabled ones unless `--all`.
- **`add`** adds a rule:
  - FIELD is `merchant`, `name`, `plaid_pfc`, `account`, or `amount`.
  - KIND is `contains`, `not-contains`, `exact`, `not-exact`, or `regex`. `amount` takes only `between`, with PATTERN `MIN..MAX`.
  - `--kind` defaults to `exact` (`between` for `amount`) and `--priority` to 100.
  - `--and` and `--or` apply in the order given.
- **`edit`** changes only the settings given (at least one):
  - `--when` replaces every condition and doesn't go with the flags that change one.
  - `--no-min` and `--no-max` drop a limit.
- **`apply`** gives the transactions the rule matches now its category and lists what moved:
  - It leaves those you categorized by hand and those a rule tried earlier decides.
  - It refuses a disabled rule.
- **`delete`** removes a rule; transactions it categorized keep their category.

Exits 1 for an unknown category, rule, or an invalid rule (such as a regex that doesn't compile), and 2 for a bad amount, condition, or option value.

`test` shows the rule that would decide a transaction whose merchant and description are TEXT. When the answer depends on something you didn't give, it names the options to add and lists every rule that could decide, in the order they are tried:

```sh
goldman rules test "CHASE CREDIT CRD AUTOPAY"
# Depends on --amount, --pfc:
#   Rule 16: name contains 'CREDIT CRD' and amount between $50.00.. or name exact 'CARD AUTOPAY' -> credit-card-payments
#   Rule 1: plaid_pfc exact 'FOOD_AND_DRINK_GROCERIES' -> groceries
#   ...
#   No rule
goldman rules test "CHASE CREDIT CRD AUTOPAY" --amount 75
# Rule 16 matches: name contains 'CREDIT CRD' and amount between $50.00.. or name exact 'CARD AUTOPAY' -> credit-card-payments
```

## `goldman categorize`

```sh
goldman categorize TRANSACTION_ID... CATEGORY [--rule]
```

Sets the category (a transaction category) of one or more transactions by hand; rules and the decision model never replace it. `--rule` also adds a rule for the transaction's merchant (or name), and takes one transaction only. Several ids (at most 500) change together, all or none:

```sh
goldman categorize xfer-1 xfer-2 xfer-3 contribution-savings
# 2 transactions -> contribution-savings
# Already contribution-savings: xfer-3
```

The server then sends any alert the new category made due (`categorize`, `review`, and `reclassify` all do; a failure to send is printed but doesn't fail the command). Exits 1 for an unknown transaction, or a transaction category that is unknown or archived.

## `goldman txn-category`

```sh
goldman txn-category list [--all]
goldman txn-category add NAME BUDGET_CATEGORY [--description TEXT]
goldman txn-category rename OLD NEW
goldman txn-category assign NAME BUDGET_CATEGORY
goldman txn-category describe NAME [TEXT]
goldman txn-category archive NAME
goldman txn-category restore NAME
```

Manage transaction categories; see [Two levels](categorizing.md#two-levels-transaction-categories-and-budget-categories). Names are unique ignoring case.

| Subcommand | Effect |
|---|---|
| `list` | Shows each with its budget category and description. `--all` adds archived ones. |
| `add` | Puts a new one under an existing budget category. |
| `assign` | Moves one to another budget category, with its past transactions, and sends any alert that made due. |
| `describe` | Sets the hint the decision model reads (empty clears it). |
| `archive` | Stops new transactions going to it. Refused while a rule uses it. |
| `restore` | Undoes `archive`. Refused while its budget category is archived. |

Exits 1 for an unknown or duplicate name, or an unknown or archived budget category.

## `goldman review`

```sh
goldman review [--interactive | --list]
```

Walks the transactions that have no category, oldest first; see [Review what is left](../USER_GUIDE.md#review-what-is-left). Prints `Nothing to review` when the queue is empty. On a terminal it is interactive; otherwise it prints the queue. Ending the input (Ctrl-D) quits. The alerts your picks caused are printed after the summary.

## `goldman reclassify`

```sh
goldman reclassify [--since YYYY-MM-DD] [--until YYYY-MM-DD] [--method both|model|rules]
                   [--source rule|model] [--dry-run]
```

Runs rules and the decision model again; see [Run the pipeline again](categorizing.md#run-the-pipeline-again). Prints the same `Categorized N: ...` line as `sync`, or with `--dry-run` what it would examine and what it would not change. Exits 2 for a bad date or method, and 1 for an end date before the start date.

## `goldman budget init`

```sh
goldman budget init [--with-txn-categories]
```

Creates the default budget categories that don't exist yet. `--with-txn-categories` also adds a transaction category of the same name under each budget category that has none. Prints `Created N categories` or `Categories already exist`.

## `goldman budget category`

| Command | Effect |
|---|---|
| `category list [--all]` | Lists budget categories by name with whether they count toward spending. `--all` adds archived ones and an `ARCHIVED` column. |
| `category add NAME [--no-spend] [--with-txn-category]` | Adds a budget category. `--no-spend` leaves it out of spending (like income). `--with-txn-category` also adds a transaction category of the same name under it. Exits 1 if the name exists. |
| `category rename OLD NEW` | Renames a category. Its budgets and transactions follow it. |
| `category archive NAME [--force]` | Archives a category. Exits 1 if it has a budget, unless `--force` ends the budget first, or if transaction categories still belong to it. |
| `category contribution NAME [--off]` | Makes the category's budget a target to reach (savings, donations) instead of a limit: past it is good, and it sends no budget alerts. `--off` makes it a limit again. Exits 1 if the category doesn't count toward spending. |
| `category restore NAME` | Restores an archived category. A budget that archiving ended stays ended; set a new one. Its archived transaction categories stay archived. |

## `goldman budget set`

```sh
goldman budget set CATEGORY AMOUNT [--period week|month|quarter|year] [--effective YYYY-MM-DD | --now] [--thresholds 0.5,0.8,1]
```

Adds a budget version. `--period` defaults to `month`. Without `--effective` or `--now`, the version starts with the next period. `--thresholds` lists positive fractions of the cap. Exits 2 for a bad amount, date, period, or threshold list, or for `--effective` with `--now`; exits 1 for an unknown or archived category or a cap of zero.

## `goldman budget end`

```sh
goldman budget end CATEGORY [--effective YYYY-MM-DD]
```

Ends the category's budget, by default at the start of the next period. Exits 1 if it has no budget.

## `goldman budget list`

```sh
goldman budget list [--json]
```

The budget version in effect today for each category.

## `goldman budget history`

```sh
goldman budget history CATEGORY [--json]
```

Every version, oldest first. An ended budget shows `ended` as its amount.

## `goldman budget status`

```sh
goldman budget status [--period week|month|quarter|year] [--date YYYY-MM-DD] [--json]
```

Budget, spent, remaining, and share used for each budget of that period kind. With `--json`: `category`, `cap_cents`, `spent_cents`, `remaining_cents`, and `fraction`.

## `goldman report`

```sh
goldman report KIND [--period-of DATE] [--dry-run [--out FILE]] [--force]
```

Has the server email the `daily`, `weekly`, `monthly`, `quarterly`, or `annual` report for the period that just ended (a week starts on `week_start`), once per period. Prints `Sent daily report for 2026-11-21`, or `Daily report for 2026-11-21 already sent; skipping`. See [Reports](reports.md#reports).

| Option | Description |
|---|---|
| `--period-of DATE` | Report the period that contains `DATE` (`YYYY-MM-DD`) instead. |
| `--dry-run` | Write the HTML to standard output instead of sending. Sends nothing and records nothing. |
| `--out FILE` | With `--dry-run`, write the HTML to `FILE` on this machine (owner-only). |
| `--force` | Send even if already sent, and record it. Asks first on a terminal. Can't be combined with `--dry-run`. |

Exits 1 for an unknown kind, a bad date, a missing `smtp-password` on the server, an incomplete `[email]` section, or a send failure.

## `goldman email test`

```sh
goldman email test
```

Has the server send a one-line message to the `email.to` addresses and prints `Sent a test email to ...`. Exits 1 if email isn't configured or sending fails.

## `goldman alerts check`

```sh
goldman alerts check [--dry-run]
```

Sends every alert that is due and not sent yet, and prints `Sent N alerts:` with their subjects, or `No new alerts`. `--dry-run` prints `Would send N alerts:` and sends and records nothing. Exits 1 if alerts are due but email isn't configured, or sending fails; unsent alerts go out on the next check. See [Alerts](alerts.md#alerts).

## `goldman alerts list`

```sh
goldman alerts list [--since YYYY-MM-DD]
```

Lists the alerts goldman has recorded, oldest first. Each row shows the time, status (`sent`, or `claimed` while being sent), kind, category, threshold, period start, and the charge.

- A budget email that covered several thresholds shows one row per threshold.
- `--since` keeps alerts from that day on.
- Times are in this machine's configured time zone.

Prints `No alerts` when there are none; exits 2 for a bad date.

## `goldman alerts test`

```sh
goldman alerts test
```

Sends a sample budget alert (subject ending in `[test]`) to the `email.to` addresses and prints `Sent a sample alert to ...`. It isn't recorded. Exits 1 if email isn't configured or sending fails.

## `goldman items set-webhook`

```sh
goldman items set-webhook --all
goldman items set-webhook --item ITEM_ID [--item ITEM_ID ...]
```

Sends the webhooks of every Item in the server's Plaid environment (`--all`), or of the given Items, to `plaid.webhook_url` (Plaid's `/item/webhook/update`). Give exactly one of `--all` and `--item`. Exits 1 if `plaid.webhook_url` is unset, an Item isn't linked in this environment (before calling Plaid), or Plaid refuses any Item; the others are still updated.

## `goldman items fire-webhook`

```sh
goldman items fire-webhook ITEM_ID [--code SYNC_UPDATES_AVAILABLE|DEFAULT_UPDATE]
```

Sandbox only: asks Plaid to send the Item a `TRANSACTIONS` webhook (default code `SYNC_UPDATES_AVAILABLE`), to test the relay. Exits 1 when the server's environment is production.

## `goldman doctor`

```sh
goldman doctor
```

Prints `OK`, `WARN`, `FAIL`, or `SKIP`, a name, and a detail for each check, and exits 1 if any fails. First the server's checks:

| Check | Fails when | Warns when |
|---|---|---|
| `config` | never (an invalid file stops the server before any check) | the file doesn't exist and defaults are used |
| `plaid-client-id`, `plaid-secret` | the server can't find the secret (environment or `[secrets]`) | never |
| `smtp-password`, `typesafe-api-key`, `gcp-home-key` | never | the server can't find the secret (the feature that needs it won't work) |
| `token store` | the `pass` entry can't be read (locked store, damaged entry) | it holds no Items for the server's environment |
| `database` | the database can't be read | never |
| `items` | never | there are no Items, or one needs attention |
| `smtp` | the server can't be reached, or refuses the login (nothing is sent) | never |
| `pubsub` | the subscription doesn't exist or can't be pulled (nothing is pulled) | never |
| `webhook loop` | the loop stopped, or 3 or more pulls in a row failed | 1 or 2 pulls in a row failed |

`smtp` is skipped when `[email] host` is unset, and `pubsub` when the server has no `gcp-home-key`. Then the client's:

| Check | Fails when | Warns when |
|---|---|---|
| `connection` | this machine isn't connected, or the server doesn't answer | never |
| `device token` | there is no `client-token`, or the server refuses it | never |
| `versions` | never | the client and server run different versions of goldman |

Without a connection, or with a refused token, only the client's checks print. Secret values never print.

## `goldman jobs`

```sh
goldman jobs [--limit N]
```

Prints the server's newest scheduled job runs, newest first: when each started, the job, `ok`, `failed`, or `retrying`, how long it took, and its message. `--limit` defaults to 20. Prints `No scheduled job has run yet` when there are none. See [See what ran](running-on-a-server.md#see-what-ran).

## `goldman logs`

```sh
goldman logs [--limit N] [--level LEVEL] [--since INSTANT]
```

Prints the server's kept log, oldest first, one entry per line: the time in your `timezone`, the level, and the message.

| Option | Default | Description |
|---|---|---|
| `--limit N` | `50` | The newest N entries (the server caps it at 5000). |
| `--level LEVEL` | `info` | This level and worse: `debug`, `info`, `warning`, `error`, any case. |
| `--since INSTANT` | | Only entries from this instant on, in RFC 3339: `2026-12-16T07:00:00Z`. |

See [Day to day](running-on-a-server.md#day-to-day).

## `goldman schedule`

```sh
goldman schedule
goldman schedule set KEY VALUE
goldman schedule reset KEY
```

| Command | Effect |
|---|---|
| `schedule` | Prints each [schedule key](configuration.md#schedule-keys), its value (marked `(default)` when not set), and when its job next runs (`off` for none). |
| `schedule set KEY VALUE` | Changes a key on the server, which saves it in its `config.toml` and uses it at once. |
| `schedule reset KEY` | Removes the key so the default applies. |

`set` and `reset` print the key's new value and next run. Exits 1 for an unknown key or a bad value, changing nothing. See [See and change the schedule](running-on-a-server.md#see-and-change-the-schedule).

## `goldman db migrate`

```sh
goldman db migrate
```

Has the server:

- create the production and sandbox databases (and their directory, mode `700`) if they don't exist;
- apply any schema updates, after copying an existing database to `backups/pre-vN-<name>.db` beside it (see [Back up the database](running-on-a-server.md#back-up-the-database)).

Prints one line per database: `Migrated <path> to version N (<environment>)`, or `<path> is up to date (version N, <environment>)`. Safe to run any time. Exits 1 if the database is from a newer goldman (see [Troubleshooting](../USER_GUIDE.md#troubleshooting)).

## `goldman db backup`

```sh
goldman db backup [--to DIR] [--keep N] [--download FILE]
```

Has the server:

1. copy each existing database (production and sandbox) to `<name>-YYYYMMDD-HHMMSS.db` in `DIR` (default `backups/` beside the database, mode `700`; the copies are mode `600`);
2. then delete all but the newest `N` copies of each (default 14). Only files with that exact name pattern are ever deleted.

Prints `Backed up <database> to <copy>` per database and `Deleted old backup <copy>` for each one removed. Safe while goldman is running. Exits 1 if there is no database to back up.

| Option | Description |
|---|---|
| `--to DIR` | Folder for the copies, on the server. `~` is not expanded. |
| `--keep N` | Copies to keep per database (default 14). |
| `--download FILE` | After the backup, also download a fresh copy of the server's active database to `FILE` on this machine (owner-only) and print `Downloaded a copy of <database> to FILE`. Refused before anything is backed up if `FILE` exists. |

## `goldman db path`

Prints the path, on the server, of the database for the server's Plaid environment (see [The database](querying-your-data.md#the-database)). Doesn't create the file.

## `goldman db shell`

When the configured environment's database file is on this machine (the server), migrates both databases, then runs `sqlite3 <path>` on it, and exits with its status. Exits 1 with `sqlite3 is not installed (on Debian: sudo apt install sqlite3)` if `sqlite3` isn't on `PATH`.

Elsewhere, opens a read-only SQL prompt on the server's database: statements end with `;`, and `.tables`, `.schema [TABLE]`, `.help`, and `.quit` are understood. See [With goldman db shell](querying-your-data.md#with-goldman-db-shell).

## Environment variables

| Variable | Effect |
|---|---|
| `GOLDMAN_CONFIG` | Config file path, when `--config` is not given. |
| `GOLDMAN_LOG_LEVEL` | Default for `--log-level`. |
| `GOLDMAN_DATABASE` | Overrides `database` (the production path; the sandbox path follows it). Read by the server. |
| `GOLDMAN_TOKEN_ENTRY` | Overrides `token_entry`. Read by the server. |
| `PLAID_ENV` | Overrides `plaid.environment` (`sandbox` or `production`, any case). Read by the server. |
| `PLAID_CLIENT_ID`, `PLAID_SECRET`, `SMTP_PASSWORD`, `TYPESAFE_API_KEY`, `GCP_HOME_KEY` | Secret values, which beat `[secrets]` (see [Secrets](configuration.md#secrets)). Read by the server. |
| `GOOGLE_CLOUD_PROJECT`, `GCLOUD_PROJECT` | The project for Application Default Credentials, when `gcp-home-key` isn't set; the first one set wins. |
| `GOOGLE_APPLICATION_CREDENTIALS`, `CLOUDSDK_CONFIG` | Where Application Default Credentials are looked for, as gcloud uses them. |
| `PASSWORD_STORE_DIR`, `PASSWORD_STORE_KEY`, `PASSWORD_STORE_GPG_OPTS` | Used as `pass` uses them, for the token entry and `[secrets]`. |
| `XDG_RUNTIME_DIR` | Where the token lock lives (`goldman/token.lock`); else `~/.local/state/goldman/`. |
| `XDG_CONFIG_HOME`, `XDG_DATA_HOME` | Move the default config and data directories. Ignored unless absolute. Not used on Windows, which uses `APPDATA`. |
| `TZ` | Default `timezone`, when it names a zone. |

Empty environment variables are ignored.
