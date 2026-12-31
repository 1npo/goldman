---
Status: Implemented
---

# server

## Purpose

`goldman server`: the HTTPS API, the scheduled jobs, and the webhook loop. It is the only process that uses the database and the secrets.

## Responsibilities

### Owns

- The API, its events, and device tokens
- The certificate clients pin
- The schedule, jobs, job history, and the server's log
- The webhook loop and Item status emails
- The work that needs a secret or the network, behind `Operations` and `Backend`
- The `doctor` checks

### Does not own

- What the rules decide: [domain](domain.md)
- Calling external services: [services](services.md)
- What a client shows: [cli](cli.md), [ui](ui.md)

## Interface

`goldman server` (hidden alias `listen`) serves HTTPS on `[server] bind` and `port`, by default `0.0.0.0:24443`.

Files are in [`src/server/`](../../../crates/goldman/src/server/mod.rs):

- `mod.rs`: `RunningServer`, `run`
- `api/`: the router, one file per group of endpoints
- `devices.rs`, `tls.rs`, `schedule.rs`, `listener.rs`
- `services/`: the jobs, `Operations`, and `Backend`
- `runtime.rs`: job history, log book, schedule control, webhook health
- `clients.rs`, `link.rs`

The `doctor` checks are in [`doctor.rs`](../../../crates/goldman/src/doctor.rs).

### Files and identity

Defined in: [`server/tls.rs`](../../../crates/goldman/src/server/tls.rs) and [`server/devices.rs`](../../../crates/goldman/src/server/devices.rs)

The files are in the data directory (`~/.local/share/goldman`).

| File | What |
|---|---|
| `server-cert.pem`, `server-key.pem` | A self-signed certificate and its key, mode 0600 |
| `devices.json`, `devices.lock` | The device tokens: name, SHA-256 hash of the token, creation time. Mode 0600. |

The certificate and key:

- **Contents:** ECDSA P-256, naming `localhost`, the hostname, and the machine's addresses when it was made.
- **When it is made:** on start, only when nothing is at either path (a directory or a broken symlink counts as something). Otherwise it is reused, because clients pin its SHA-256 fingerprint.
- **If the two can't be used** (one missing, unreadable, or damaged, or the key isn't the certificate's): the server doesn't start and writes neither file. The error names the file, or both when they disagree.
- **To change it:** delete both files and re-connect every client.

The device tokens:

- They are read on every request, so `server token revoke` works on a running server.
- The database isn't used, so the Python build, which refuses a newer schema, still works on it.

Unless it is bound to a loopback address, the server advertises itself with multicast DNS as `_goldman._tcp.local.` (instance name: the hostname; TXT `version`), so `goldman connect` can find it. A failure to advertise is a warning; clients can still be given the URL.

TLS is 1.3 only, with no client certificates. `goldman server token add NAME` prints a token (64 hex digits, 256 random bits) once; clients send it as `Authorization: Bearer <token>`. `token list` and `token revoke NAME` manage them. `SIGTERM` or Ctrl-C stops the server after in-flight requests finish (10 s at most).

### What clients share with the server

Defined in: [`protocol.rs`](../../../crates/goldman/src/protocol.rs)

What both sides of the HTTP API have to know, outside the server so that clients don't import it: the header names, the default port, the `User-Agent` wording, and the Link answers the desktop app reads by type (`LinkedView`, `LinkResult`).

### HTTP API

Defined in: [`server/api/`](../../../crates/goldman/src/server/api/mod.rs)

JSON under `/api/v2`. Every response, errors included, carries these headers:

- `X-Goldman-Version`: the app version.
- `X-Goldman-Api-Version`.
- `X-Goldman-Warning`: the reason, only while the webhook loop is failing (3 or more failed pulls in a row, or stopped; `Health::warning` in `server/runtime.rs`). The client prints it after each command.

Every path needs a token, so an unknown path without one is a 401.

The code is in `crates/goldman/src/server/api/`, one file per group of endpoints. `tests/unit/server/api.rs` calls each in-process, and `tests/integration/api.rs` covers TLS, tokens, and the event stream.

#### Errors

*Errors* are `{"error": {"code": "...", "message": "..."}}` with the matching status:

| Status | `code` | When |
|---|---|---|
| 400 | `bad_request` | A query parameter or JSON body that doesn't parse (`since=yesterday`, a missing field, an unknown period kind). |
| 401 | `unauthorized` | No token, or one that isn't a device's. |
| 404 | `not_found` | A transaction, category, or rule that doesn't exist, or an unknown path. |
| 409 | `duplicate` | A name that is already taken (names are unique ignoring case). |
| 422 | `invalid` | The request is well formed but the change is refused: a cap that isn't positive, an unknown budget category, an archived one, a bad rule, an upload that isn't Amazon orders. The message is the same text the CLI prints. |
| 500 | `internal` | Anything else; the cause is in the server log, not the response. |

#### Conventions

- **Money** is `{"amount": "-12.34", "currency": "USD"}`: exact decimal text, never a float.
- **Dates** are `YYYY-MM-DD`, and instants are RFC 3339 in UTC.
- **A period** is `{"kind", "start", "end"}` with `end` exclusive.
- **Enums** are lowercase text (`"login_required"`, `"manual"`).
- **A dollar amount in a request** is taken as typed (`"250"`, `"$1,250.50"`).
- **`kind`** is `day`, `week`, `month`, `quarter`, or `year`.
- **`date`** picks the period that holds a day; without `date`, the period holding today.
- **A transaction's `raw_json`** is never sent.
- **A write** returns what it stored, and announces itself on the [event stream](#events).

#### Reads

| Endpoint | Answer |
|---|---|
| `GET /about` | `{"app_version", "api_version", "device"}` |
| `GET /server` | The machine and files: `{"hostname", "os", "arch", "pid", "started_at", "time_zone", "address", "data_dir", "log_file", "database": {"path", "bytes"}}`. |
| `GET /clients` | Who has called since the server started, and every device with a token ([details](#get-clients)) |
| `GET /status` | The last syncs, what needs attention, and the webhook loop's state ([details](#get-status)) |
| `GET /jobs?limit=` | The job runs, newest first ([details](#get-jobs)) |
| `GET /logs?limit=&level=&since=&until=` | The log's entries, oldest first ([details](#get-logs)) |
| `GET /logs/stream?limit=&level=` | The log as it is written, as Server-Sent Events (see *Server log* below). |
| `GET /schedule` | `{"entries": [{"key", "value", "default", "next"}]}`: every `[schedule]` key, its value as text, whether that is the default, and the next run (`null` when off). |
| `GET /items` | Every Item, removed ones too. |
| `GET /accounts?include_retired=` | Accounts by id. |
| `GET /categories?include_archived=` | Budget categories by name. |
| `GET /transaction-categories?include_archived=&counts=` | Transaction categories by name; each names its `budget_category_id`. With `counts=true` each also has `transactions`: how many `/transactions?txn_category_id=` lists without a limit. |
| `GET /budgets?kind=&date=` | `[{"category", "budget", "spent", "remaining", "fraction"}]` for the budgets of one kind. |
| `GET /budgets/plan?date=` | The plan of the month holding the day ([details](#get-budgetsplan)) |
| `GET /paydays`, `PUT /paydays` | The pay schedule and the next paydays ([details](#get-paydays-put-paydays)) |
| `GET /budgets/history?category=` | Every version of the category's budget, oldest first. |
| `GET /period?kind=&date=` | `{"kind", "start", "end"}`: the period holding the day, so a client can name it and step to the next (`end`) or previous (`start` − 1 day) without knowing `week_start`. |
| `GET /transactions` | Transaction rows, newest first, with filters ([details](#get-transactions)) |
| `GET /transactions/{id}/linked` | The transaction, its charge, and that charge's other details. |
| `GET /transactions/{id}/refund-candidates?limit=` | Purchases a refund could be for, likeliest first, each with its `likeness`. |
| `GET /transactions/{id}/link-candidates?limit=` | Charges within 10 days that a detail could be linked to: same amount first, then nearest. |
| `GET /transactions/{id}/rule-options?category_id=` | `[{"label", "rule"}]`, "No rule" (`null`) first: the rules worth offering after a correction, each as its one condition, `{"field", "op", "value"}`. |
| `GET /analytics?kind=&date=` | The data of the Analytics view ([details](#get-analytics)) |
| `GET /balances` | `{"rows", "net_worth", "series"}`: each live account with its newest balance, what it adds to net worth (`worth`), and whether it is a liability; net worth now and per day (`{assets, liabilities, net}`). |
| `GET /reports?kind=&date=` | The data of a report. Without `date`, the report that is due (the period that just ended). |
| `GET /rules?include_disabled=` | Rules in the order they are tried: `{"id", "priority", "when", "transaction_category_id", "created_from", "enabled"}`, `when` as in [`POST /rules`](#post-rules). |
| `GET /review` | `[{"transaction", "account_name"}]`: the transactions waiting for a transaction category, oldest first. |
| `GET /budgets/current` | `[{"category", "budget"}]`: each budget in effect today. |
| `GET /reports/preview?kind=&date=` | `{"period", "subject", "text", "html"}`: a report as the email would show it. Without `date`, the report that is due. |
| `GET /alerts?since=` | The alerts sent so far, from the sent log. |
| `GET /db/path` | `{"path"}` of the database. |
| `GET /config` | `{"text"}`: the server's configuration as `config show` prints it, secrets redacted, rendered when the server started. |

##### `GET /clients`

`{"clients": [{"device", "address", "program", "version", "platform", "connected_since", "connected_since_known", "first_seen", "last_seen", "requests"}], "devices": [{"name", "created_at"}]}`

- `clients` is who has called since the server started, connected ones first.
- `connected_since` is null for the others.
- `connected_since_known` says whether `connected_since` is the client's word or only when its stream opened.
- `devices` is every device with a token.

##### `GET /status`

`{"last_sync": [{"item_id", "institution", "status", "last_synced_at"}], "attention": [Item], "review_count", "webhooks"}`

`webhooks` is the webhook loop's state, one of:

- `{"state": "off"}`
- `{"state": "starting"}`
- `{"state": "running", "since"}`
- `{"state": "retrying", "message", "failures", "since"}` (`since` is the first failure)
- `{"state": "stopped", "message", "since"}`

##### `GET /jobs`

`{"runs": [{"job", "started_at", "finished_at", "status", "message", "detail"?}]}`, newest first.

- `status` is `ok`, `failed`, or `retrying`.
- `detail` is on a sync run only; it is absent on other jobs and on runs from before it existed. It lists each Item as in `item_results` [below](#operations-that-need-secrets).

##### `GET /logs`

`{"entries": [{"time", "level", "message"}]}`, oldest first. It is empty on a server that keeps no log.

| Parameter | Meaning |
|---|---|
| `limit` | The newest this many; default 100, at most 5000 |
| `level` | `ERROR`, `WARNING`, `INFO` (default), or `DEBUG`: that level and worse |
| `since`, `until` | From `since` on and up to `until` |

##### `GET /budgets/plan`

The month holding the day:

- `income`, `expected_income`, `upcoming`, `allocated`, `unallocated`, `spent`
- `spending_cap`, `contributed`, `contribution_target`, `left`
- `interest` (`received`, `expected`)
- `sources`: each a `kind`, `paychecks` or `other`, with `received` and `expected`
- `budgets`: as `GET /budgets`, each with a `standing`: `ok`, `near`, `over`, `short`, `met`
- `unbudgeted`

Each entry of `unbudgeted` and of `budgets` has `payments`: money paid out, a charge and the purchases it paid for counted once.

##### `GET /paydays`, `PUT /paydays`

The schedule is `{"every": "week"|"two_weeks"|"month", "day": "YYYY-MM-DD", "early_days": 0-5}`. `early_days` is 2 when left out; 0 turns early deposits off.

Both answer with the schedule and:

- `next`: the next three paydays.
- `windows`: `{"payday", "from", "until"}` for each, the days its paycheck may arrive.

##### `GET /transactions`

Rows `{"transaction", "account_name", "category", "source", "budget_category", "is_detail", "linked_to", "linked", "covers", "covered", "covered_more"}`, newest first.

- `linked` is the charge that paid for a detail (`{"transaction_id", "name", "merchant_name", "amount", "date", "account_name"}`, else null).
- `covered` lists a charge's live details, up to 20, in the same shape plus `category`, `budget_category`, and `source` (as the row's own).
- `covered_more` counts the rest.
- `covers` > 0 means live details pay for the charge: it is superseded, and `review_only` leaves it out.

Filters:

| Filter | Takes |
|---|---|
| `text` | Merchant, description, or the name of a category the row shows, ignoring case; a charge with live details shows theirs |
| `category_id` | A budget category |
| `txn_category_id` | A transaction category |
| `linked` | `true`: with a link; `false`: without |
| `account_id` | An account |
| `since`, `until` | Days, inclusive |
| `review_only` | Only what waits for review |
| `only_ids` | Ids, comma-separated |
| `limit` | Default 500 |

##### `GET /analytics`

`{"period", "by_category", "trend", "merchants", "insights"}`. `insights` is `domain::insights::Insights` plus what its methods derive (`api::analytics::insights_json`):

- `pace[].gap`
- `projection.total`
- `trends[].delta`
- `recurring[].annual` and `.increase`
- `anomalies[].merchant` and `.flagged`
- `merchants[].average` and `.change`
- `year_over_year.change` and `.ytd_change`

#### Writes

JSON bodies; each answers with the record it made or changed unless noted.

| Endpoint | Body |
|---|---|
| `DELETE /devices/self` | none; ends the token that sent the request ([details](#delete-devicesself)) |
| `PUT /budgets` | `{"category", "kind", "cap", "effective"?, "thresholds"?}`. `effective` is `"next"` (the default: the next period), `"now"`, or a day. |
| `POST /budgets/end` | `{"category", "effective"?}` |
| `POST /categories` | `{"name", "counts_toward_spend"?, "with_transaction_category"?}` |
| `POST /categories/init` | `{"with_transaction_categories"?}`; answers with the categories it created, none when run again. |
| `POST /categories/rename` | `{"old", "new"}` |
| `POST /categories/archive` | `{"name", "force"?}`; `force` ends its budget first. |
| `POST /categories/contribution` | `{"name", "contribution"}`: whether the budget is a target. 422 for a category that doesn't count toward spending. |
| `POST /categories/restore` | `{"name"}`; undoes the archive. A budget the archive ended stays ended. |
| `POST /transaction-categories` | `{"name", "budget_category", "hint"?}` |
| `POST /transaction-categories/rename` | `{"old", "new"}` |
| `POST /transaction-categories/assign` | `{"name", "budget_category"}` ([details](#post-transaction-categoriesassign-and-restore)) |
| `POST /transaction-categories/describe` | `{"name", "hint"?}` |
| `POST /transaction-categories/archive` | `{"name"}` |
| `POST /transaction-categories/restore` | `{"name"}` ([details](#post-transaction-categoriesassign-and-restore)) |
| `POST /rules` | A rule: its conditions and category ([details](#post-rules)) |
| `POST /rules/{id}/enable`, `/disable` | none |
| `PUT /rules/{id}` | The same body as `POST /rules`; replaces every setting ([details](#put-rulesid)) |
| `DELETE /rules/{id}` | none; `{"deleted": id}`. The classifications the rule made stay, with `rule_id` cleared (`Tx::delete_rule`; the column is a foreign key). |
| `POST /rules/preview` | `{"rule"?, "id"?}`; what a rule would do to current transactions ([details](#post-rulespreview)) |
| `POST /rules/test` | A sample transaction; what the enabled rules would make of it ([details](#post-rulestest)) |
| `POST /rules/{id}/apply` | none; runs the stored rule over existing transactions ([details](#post-rulesidapply)) |
| `PUT /schedule` | `{"key", "value"}`; changes the schedule ([details](#put-schedule)) |
| `PUT /transactions/{id}/category` | A manual category, optionally with a rule ([details](#put-transactionsidcategory)) |
| `PUT /transactions/category` | `{"ids", "category_id" or "category"}`; a manual category for many ([details](#put-transactionscategory)) |
| `POST /transactions/category/undo` | `{"changes"}`; undoes a bulk change ([details](#post-transactionscategoryundo)) |
| `PUT /transactions/{id}/link` | `{"settlement_id"}`: a manual link, whatever the amounts. Both transactions must exist (404). |
| `POST /rules/init` | none; a rule for each Plaid category that maps to an existing default transaction category: `{"created": [Rule], "missing": [name]}`. |
| `PUT /transactions/{id}/refund` | `{"purchase_id"}`: links a refund to its purchase by hand. Both must be posted (422). |
| `DELETE /transactions/{id}/refund` | Undoes a refund's link, or every refund link of a purchase: `{"removed"}`. |
| `DELETE /transactions/{id}/link` | Undoes the links of a detail, or of every detail of a charge: `{"removed"}`. An automatic link that is undone is remembered. |
| `POST /reconcile` | `{"since"?, "dry_run"?}`; answers what it linked and what it could not. |
| `POST /import/amazon?since=&all=&dry_run=` | An [`OrderExport`](domain.md#amazon-import) as JSON (up to 32 MiB), read out of the zip by the client. A zip, or ids that aren't sound, is 422; a larger upload is 413. Either way nothing is written. Answers `{"rows_read", "skipped": {reason: count}, "since", "applied", "reconciled", "waiting"}`; classifies with the decision model when the server has it. |
| `POST /db/migrate` | none; creates every environment's database if needed and migrates it: `{"databases": [{"environment", "path", "before", "after"}]}`. |
| `POST /db/backup` | `{"keep"?, "to"?}` (default 14; `to` is a folder on the server, default `backups/` beside each database); copies each database that exists: `{"backups": [{"path", "copy", "deleted"}]}`. |
| `POST /db/query` | `{"sql"}`: one statement that changes nothing ([details](#post-dbquery)) |
| `GET /db/download` | The active database as `application/octet-stream`: a consistent copy made with SQLite's online backup. `db backup --download FILE` uses it. |

##### `DELETE /devices/self`

- Ends the token that sent the request and no other (`DeviceStore::revoke_token`, by its hash, so a newer token of the same name stays).
- Answers `{"device"}` and sends `clients_changed`.
- It is how a client [disconnects](../../GLOSSARY.md#server-and-clients). A token already gone gets 401 before it gets here.

##### `POST /transaction-categories/assign` and `/restore`

- `/assign` answers `{"category", "alerts"}`. Moving a category moves its spending, so the server sends the alerts that came due (`alerts` as `/alerts/check` answers; `null` on a server without mail).
- `/restore` is refused while its budget category is archived.

##### `POST /rules`

Body: `{"when", "category_id" or "category", "priority"?, "enabled"?}`.

`when` is `{"any": [{"all": [condition, …]}, …]}`: the rule matches when every condition of any one group holds. A condition is one of:

- **Text:** `{"field": "merchant" | "name" | "plaid_pfc" | "account", "op": "contains" | "not_contains" | "exact" | "not_exact" | "regex", "value"}`
- **Amount:** `{"field": "amount", "op": "between", "min"?, "max"?}` with at least one end, in dollars as text (`"50.00"`), positive for a purchase

A missing `priority` is 100, a missing `enabled` true. Conditions that make no sense are refused (422 `invalid`), as is an archived category.

##### `PUT /rules/{id}`

- Replaces every setting, all the conditions included (`update_rule`, validated like a new rule).
- A missing `enabled` stays as it was.
- The id and `created_from` stay.
- Sends `rules_changed`.

##### `POST /rules/preview`

The body picks what to preview:

| Body | Previews |
|---|---|
| `rule` | A draft, shaped as for `POST /rules` |
| `id` | A stored rule |
| Both | A stored rule as edited |

It answers `preview_rule`: `{"matches", "change", "manual", "already", "earlier", "recent"}`. These count the current transactions the rule's conditions match, by what the rule would do (`PreviewOutcome`):

- `change`
- `manual`: a manual or inherited choice
- `already`: already in its category
- `earlier`: an enabled rule tried before it matches too

`recent` is the newest 20 as `{"transaction", "account_name", "transaction_category_id", "source", "outcome"}`.

A disabled rule is judged as if on; a draft is placed after the rules of its priority. The preview changes nothing.

##### `POST /rules/test`

Body: `{"text", "amount"?, "account"?, "plaid_category"?, "draft"?, "id"?}`. It asks what the enabled rules would make of a sample whose merchant and description are `text` (`test_sample`).

- `amount` is dollars as text, positive for a purchase.
- `account` is the account's name; a missing or blank one is unknown.
- `draft` is shaped as for `POST /rules` and judged as if on, in place of the stored rule `id` when that is given.
- `id` alone asks about that stored rule.

It answers `{"depends_on", "outcomes", "draft_matches"}` and changes nothing:

- `outcomes` is every way it could go, in the order rules are tried, as `{"category", "rule", "draft"}`. `category` and `rule` are whole records, both `null` when no rule decides. `draft` says the rule is the draft (its `id` is 0 when new).
- `depends_on` holds the `field`s of the conditions that leave it open (`amount`, `account`, `plaid_pfc`), and is empty exactly when there is one outcome.
- `draft_matches` is whether the draft's conditions match, whichever rule decides: `null` when that is open or there is no draft.

##### `POST /rules/{id}/apply`

- `apply_rule` runs the stored, enabled rule over the transactions whose outcome is `change`.
- It goes through `classify_transactions` with `redo` of rule and jev, and no classifier, so the first matching rule decides as in a sync.
- It answers `{"changed": [{"transaction_id", "name", "date", "amount", "from"}], "alerts"}`, newest first, `from` the transaction category before.
- A disabled rule is refused (422).
- It sends `categorized` when something moved.

##### `PUT /schedule`

- Body: `{"key", "value"}`, `value` text as `goldman schedule set` takes it, or `null` for the default.
- Checked as at start (422 `invalid` for a bad key or value).
- Saved in the server's `config.toml` by `config::edit::set_key` (line by line, so comments stay).
- Handed to the scheduler, which uses it at its next tick.
- Answers as `GET /schedule`, and sends `schedule_changed`.

##### `PUT /transactions/{id}/category`

Body: `{"category_id" or "category" (an active one, by name), "rule"?, "suggested_rule"?, "classify"?}`.

- `rule` is one text condition, `{"field", "op", "value"}`, as an entry of `rule-options` has it.
- `suggested_rule: true` adds the rule the correction suggests (exact merchant, else exact name) instead.
- A new rule runs over `classify` (transaction ids), or over the review queue when that is left out.
- A suggested rule runs over nothing.

It answers `{"category", "rule", "also_classified", "alerts"}`: the server sends the alerts the change caused.

##### `PUT /transactions/category`

The same manual choice for many (`correct_many`), at most 500 (`BULK_LIMIT`), in one database transaction.

- **All or nothing:** an empty list, too many, an archived category (422), or any unknown id (404, all named) changes none.
- A transaction already manually in that category is skipped.
- It answers `{"category", "changed", "skipped", "alerts"}`. Each of `changed` is `{"transaction_id", "classification_id", "previous"}`, `previous` being the classification it replaced (or `null`).
- It sends `categorized`.

##### `POST /transactions/category/undo`

- `changes` is the `changed` list as the bulk change answered it. Only `transaction_id`, `classification_id`, and `previous.id` are read.
- `undo_corrections` makes each `previous` current again (`Tx::restore_classification`: no row is deleted).
- With no previous, the transaction has no current classification, as before.
- A transaction is left alone when its current classification is no longer the one the change made.
- It answers `{"restored", "skipped", "alerts"}`.

##### `POST /db/query`

The statement runs on the active database, opened read-only (`query_only`, no `ATTACH`, stopped after 30 seconds). `db shell` from a client uses it.

- It answers `{"columns", "rows", "truncated"}`, at most 10,000 rows.
- Values are JSON numbers, strings, and nulls; a blob is `"X'hex'"` text.
- A statement that would change something, more than one statement, or a mistake is 422 with SQLite's words.

#### Operations that need secrets

##### Sync, email, reports, and alerts

| Endpoint | Body | Answer |
|---|---|---|
| `POST /sync` | `{"item_id"?, "refresh": bool}` | Below |
| `POST /email/test` | | `{"to": [address]}` |
| `POST /reports/send` | `{"kind", "period_of", "force"}` | `{"outcome": "sent"\|"already_sent"\|"in_progress", "period"}` |
| `POST /alerts/check` | `{"dry_run": bool}` | `{"dry_run", "subjects", "not_sent", "not_configured", "error"}`: what was sent (or would be), and why the rest was not |

`POST /sync` answers `{"environment", "items": [line], "item_results": [{"item_id", "institution", "added", "modified", "removed", "outcome": "ok"|"needs_login"|"failed", "error"?}], "refresh_errors", "classified", "alerts", "error", "ok"}`. No `items` means nothing is linked, and an unknown `item_id` is 404.

The CLI prints all of these as the Python build printed them. They fail with:

| Status | `code` | When |
|---|---|---|
| 503 | `unavailable` | A locked store or token store |
| 422 | `not_configured` | An unconfigured mailer |
| 502 | `plaid` | A Plaid failure |
| 502 | `email` | A mail failure |

Without secrets at all (a test server) they are 503.

`POST /alerts/test` sends a sample alert, tagged `[test]`, not logged, and answers `{"to"}`.

##### Classification

`POST /classify` (`{"since"?: date, "until"?: date, "method"?: "both"|"model"|"rules", "source"?: "rule"|"jev"}`) runs the rules, the decision model, or both (the default) again over automatic classifications of those days, both included.

- It then sends the alerts that came due.
- It answers `{"summary", "alerts", "examined", "changed", "waiting", "failed", "moves"}`.
- Manual and inherited choices stay.

Related endpoints:

- `POST /classify/selected` takes `ids` in place of the dates.
- Each of the two has a `/preview` that changes nothing and answers `{"examined", "rule_changes", "rule_same", "classifier", "left", "by_hand", "inherited"}`.
- `GET /classify/progress` answers `{"progress", "last"}`: the run going now, and the final counts of the last one that finished, each null when there is none ([domain](domain.md#classification)).

##### Link

`POST /link/token` (`{"item_id"}` for update mode) returns `{"link_token"}`.

`POST /link/exchange` (`{"public_token", "metadata", "replaces": [item ids]}`):

- Stores the Item, fills in the institution and accounts from Plaid, and removes the Items it replaces.
- A lookup that fails is a `warnings` entry and the link stays.
- The entry records, as `resumes`, which accounts it [takes over](sync.md#taking-over-accounts) (`link::takeovers`): accounts at the same institution, of replaced Items or of Items no longer in the token store, that match a new one in type, subtype, mask, and name.
- When there are such older accounts, a new account no single one matches is named in `warnings`.
- If the token store cannot be written, the answer is 503 naming the Item (never the access token). Remove that Item at Plaid and link again.

##### Webhooks, recurring, and doctor

- `POST /items/webhook` (`{"item_ids": [...]}`, all Items when left out) points webhooks at `plaid.webhook_url`: `{"url", "environment", "items": [{"name", "error"}]}`.
- `POST /items/{id}/fire-webhook` (`{"code"}`, sandbox only).
- `GET /recurring?inflows=&all=` asks Plaid on every call and stores nothing. An Item Plaid cannot answer for is an `errors` line, not a failure.
- `GET /doctor` returns `{"ok", "checks": [{"name", "status", "detail"}]}`. The checks are pure functions in `doctor.rs` over facts the server gathers through the `Backend`.

##### Linked Items

Linked Items come from the token store; no answer holds an access token.

- `GET /link/items` answers `{"environment", "location", "items": [item]}`. `linked` in an item is the day in the server's time zone. Each item is:
  `{"item_id", "environment", "institution_id", "institution_name", "accounts": [{"account_id", "name", "official_name", "mask", "subtype", "kind"}], "linked"}`
- `POST /link/duplicates` (`{"metadata"}` as Link reports it) answers `{"duplicates": [item]}`: Items at the same institution that share an account mask, or where either side has no masks.
- `POST /link/update-done` (`{"item_id"}`) refreshes an Item's accounts after Link's update mode: `{"item_id", "warnings"}`.
- `GET /link/status` asks Plaid about each Item: `{"items": [{"item_id", "status"}]}`, `status` being `ok` or an error code. The Link page groups the codes into Connected, Needs your login, Bank unavailable, and broken.
- `DELETE /link/items/{id}` removes the Item at Plaid (one Plaid no longer knows is fine) and from the token store.
- `POST /link/items/{id}/reset-login` is sandbox only.
- `POST /link/import?dry_run=` takes a token document (goldman's or the Plaid Quickstart's `tokens.json`) as the raw body.
  - It imports the Items the store doesn't hold: `{"location", "skipped", "new": [item], "lookup_skipped", "warnings"}`.
  - It then looks up the details of the new Items of the server's environment. A lookup that fails is a warning, and a locked Plaid secret is `lookup_skipped`.

### Events

Defined in: [`server/api/events.rs`](../../../crates/goldman/src/server/api/events.rs)

`GET /events` is a Server-Sent Events stream. It starts with `hello`, then sends one event per change, with the type as the SSE event name and `{"type": "..."}` as the data. The events carry no data; a client refetches what it shows.

The event types:

- `budget_changed`, `categories_changed`, `rules_changed`, `categorized`, `link_changed`, `schedule_changed`
- `job_finished`: sent when a scheduled job, a requested sync, or a webhook-driven sync finishes
- `clients_changed`: another client opened or closed its event stream, or a device disconnected

**Connected clients:**

- A client counts as connected while its stream is open (`Clients` in `server/clients.rs`, in memory, at most 100).
- Its program, version, and platform come from its `User-Agent`, `goldman/VERSION (app; linux x86_64)`. Clients from before 0.36 send only the version, and are the app if they ever opened a stream.
- `?connected_for=SECONDS` says how long the client has been connected over earlier streams, so that `connected_since` survives a restart of the server. `ui::session::Session` keeps it, through breaks of up to 5 minutes.

**Delivery:**

- A client that falls more than 64 events behind skips ahead.
- A stream sends a keep-alive comment while idle.
- The token is checked again before each event and every second without one; a stream whose token no longer works ends.

### Scheduler

Defined in: [`server/schedule.rs`](../../../crates/goldman/src/server/schedule.rs)

`server::schedule` replaces the systemd timers. These are the keys of `[schedule]` in `config.toml`. Times are local, `"HH:MM"` or `"off"`.

| Key | Default | Value and when it runs |
|---|---|---|
| `sync-every-hours` | 4 | Syncs at hours 0, N, 2N, ... |
| `sync-minute` | 15 | The minute of those syncs |
| `refresh` | 06:45 | A time |
| `report-daily` | 07:00 | A time |
| `report-weekly` | `"mon 07:05"` | `"DAY HH:MM"`; a bare `"HH:MM"` means Monday |
| `report-monthly` | 07:10 | A time, on the 1st |
| `report-quarterly` | 07:15 | A time, on 1 Jan/Apr/Jul/Oct |
| `report-annual` | 07:20 | A time, on 1 Jan |
| `backup` | 03:30 | A time |

Unknown keys and bad values are errors, all reported together.

**Running jobs:**

- The server looks at the clock every 5 seconds and runs what is due, one job at a time, on a blocking thread.
- A run missed while the server was down is not made up.
- A job that fails in a way that may pass (a locked password store, an unreadable token store, a transient Plaid error) is retried after 1 minute, doubling to 30 minutes, until its next regular time replaces it.
- Each run is logged when it starts and ends, and recorded in `History`. It keeps the newest 500 and, in `goldman server`, saves them to `jobs.json` in the data directory after each run.
- Each tick also calls `JobRunner::poll`, which `Services` uses to send status emails again (see [Webhook loop](#webhook-loop)).

`PUT /schedule` changes the schedule while the server runs. `ScheduleControl` holds the pending `Schedule`, and the scheduler thread takes it at its next tick (`Scheduler::replace` keeps the state of jobs whose times didn't change).

### Server log

Defined in: [`logging.rs`](../../../crates/goldman/src/logging.rs) and [`logging/book.rs`](../../../crates/goldman/src/logging/book.rs) (the log book)

`logging::Capture` copies every event the stderr subscriber lets through (`--log-level`; `INFO` by default for `goldman server`), redacted, into the `LogBook` that `logging::keep_in` installs.

`goldman server` keeps it in `logs/server.jsonl` in the data directory (`FileLog`: one JSON object per line, mode 0600, rotated to `server.1.jsonl` at 4 MiB). `GET /logs` reads it.

`GET /logs/stream` follows it:

- A `start` event carries the newest `limit` entries, then `lines` events carry new ones, each `{"entries": [...], "missed": 0}`.
- `LogBook::follow` starts a follower between two entries, so none is lost or repeated.
- New entries are collected every 100 ms and sent as one event, so a busy log costs ten events a second at most.
- A follower more than 2048 entries behind skips some, and `missed` counts them.
- After 5 s without entries an empty `lines` goes out, which is how a client that left is noticed.
- The token is checked before each `lines`; a stream whose token no longer works ends instead of sending it.
- This stream doesn't count its client as connected.

Two rules for code that writes log lines:

- **What a client asks for must be in the log too,** or following it shows nothing: `sync_now` logs its start, each Item, and its end, as a scheduled sync does.
- **Sending must not write log lines,** or a followed log would feed itself.

### Secrets at job time

Defined in: [`server/services/`](../../../crates/goldman/src/server/services/mod.rs): `mod.rs` (`Services`, `Backend`, `Settings`), `operations.rs` (the `Operations` trait and its implementation), `types.rs` (what it answers with), `jobs.rs` (running a job, reports, backup), `syncing.rs` (sync, Item status, webhooks), `linking.rs`, `mail.rs` (alerts and email), `reclassify.rs`, and `system.rs` (`SystemBackend`, `LazyPubSub`).

`server::services` holds the work behind the jobs and the API (`Services`). `Backend` is everything that needs a secret or the network: the Plaid client, the token store, the classifier, the mailer.

`SystemBackend` resolves secrets each time it is asked, so the server starts with the password store locked and the jobs retry until it opens. Tests use a fake `Backend` (`tests/unit/server/services.rs`).

The jobs:

| Job | Does |
|---|---|
| `sync` | Sync, classify, check alerts |
| `refresh` | Ask Plaid, wait 2 minutes, sync |
| The five reports | Send each once per period |
| `backup` | Back up into `backups/` beside the database, keeping 14 |

### Webhook loop

Defined in: [`server/listener.rs`](../../../crates/goldman/src/server/listener.rs)

`goldman server` runs the webhook loop on a thread of its own (`goldman-webhooks`): `Listener::run` in [`server/listener.rs`](../../../crates/goldman/src/server/listener.rs) calls `step()` until its `StopFlag` is set.

Messages come from a `MessageSource`. The server's is `LazyPubSub` ([`server/services/system.rs`](../../../crates/goldman/src/server/services/system.rs)) over `services::pubsub::PubSubClient`, which connects on first use, so a locked password store is a transient error the loop retries instead of a server that won't start.

Each step:

1. **Pull** up to `PULL_MAX_MESSAGES` (50), waiting at most `PULL_TIMEOUT` (10 s), less when an Item is due or a deadline needs extending sooner (never under 0.5 s).
   - A transient `SourceError` backs off (5 s, doubling to 60 s).
   - A permanent one ends the loop with an error in the log, while the API and the scheduled jobs go on.
   - Every pull's outcome goes to `runtime::Health` (`pulled`, `pull_failed`), and the loop's end to `Health::set`. Clients see it through `X-Goldman-Warning`, `GET /status`, and the doctor's `webhook loop` check.
2. **Receive** each message: `domain::webhooks::parse_webhook` (the attributes first, the JSON body as a fallback), drop other environments (a message that names none is used), then `action_for`:

   | Action | For | Then |
   |---|---|---|
   | `Action::SyncItem` | Every `TRANSACTIONS` webhook | The ack id joins the Item's held group (`first_seen`, `last_seen`, `deadline`) |
   | `Action::SetItemStatus` | The `ITEM` codes `ERROR` with `ITEM_LOGIN_REQUIRED`, `PENDING_DISCONNECT`, `PENDING_EXPIRATION`, and `LOGIN_REPAIRED` | Calls `ListenHandler::set_item_status` at once and acks if it returns true |
   | `Action::Ignore` | Everything else, a message that isn't a Plaid webhook, one that names no Item | Logged and acked at once |

3. **Extend** groups whose deadline is within 20 s, by 60 s (the subscription's ack deadline).
4. **Sync** each due group: `now ≥ min(last_seen + debounce, first_seen + max_wait)` (`[pubsub] debounce_seconds` and `max_wait_seconds`), and not before its retry time. Before each sync, held groups are leased for 300 s, so a slow sync doesn't let any message redeliver. Then `ListenHandler::sync(item_id)`:

   | `SyncAttempt` | Ack | Then |
   |---|---|---|
   | `Synced(result)` | yes, after the handler returns (the sync has committed) | the step's results go to `after_sync` together: reconcile and classify, check alerts, then the `job_finished` event |
   | `Skipped` (not linked here, needs a new login) | yes | nothing; a retry wouldn't help |
   | `Failed` | no | the group stays held, retried after 60 s × 2^(failures−1), at most 30 min |

5. **Idle sync**: with nothing held and no message for 6 hours (`IDLE_SYNC_AFTER`), sync every Item `linked_items()` returns.

Stopping the server sets the flag before the API stops. The current sync finishes and acks, no other starts, and `run` then releases every held message with `extend(ids, 0)` so the next server gets it at once. Pull backoffs sleep through `sleep_unless_stopped`, so a stop doesn't wait one out.

Why failures hold instead of letting messages redeliver: the usual failures (a locked password store, a Plaid outage) last longer than the 5 deliveries Pub/Sub allows before dead-lettering, which would be about 5 minutes.

Held, the webhooks wait as long as needed and the dead-letter queue only collects messages from a server that crashed repeatedly. A webhook carries no data, so even a lost one costs only latency: the next sync of the Item fetches everything since its cursor.

Ack rules, in short: never before the Item's sync commit; always for messages that need no sync; never on shutdown. An ack that fails is logged and the group dropped; Pub/Sub redelivers, and the next sync is a harmless no-op.

`Services` is the `ListenHandler`.

- `sync` reads the token store on every call (`Backend::linked`), so new Items need no restart; a store it can't read is `Failed`, which keeps the messages.
- A Plaid error that needs a new login records the status (below) and is `Skipped`.

**Item status** (`record_status`):

- It does nothing for a `removed` Item or an unchanged status and error code.
- For `login_required` and `pending_disconnect`, it emails first (`services::email::render_item_status`, key `("item_status", today, none, none, "<item_id>:<status>")` through `send_once`) and only then stores the status, adding the Item to the database if it isn't there yet.
- `ok` is stored without an email.
- A failed send is queued in `Services` (`MailRetry`, in memory) and the status stored anyway.
- `retry_mail`, called from `JobRunner::poll` on each scheduler tick, sends it again with `force_send` after 1, 2, 4, 8, 16, and 32 minutes, and after `MAIL_ATTEMPTS` (7) tries in all drops it with an error.
- Email that isn't configured logs a warning and stores the status anyway.
- A status webhook for an Item that isn't linked in this environment is acked and ignored.

## Behavior and guarantees

### SERVER-B001: Every request needs a device token

A missing or wrong one is a 401, and a revoked one stops working while the server runs. Tests: `a_missing_or_wrong_token_is_refused_with_a_json_error`, `a_token_revoked_while_the_server_runs_stops_working` in [`integration/server.rs`](../../../crates/goldman/tests/integration/server.rs).

### SERVER-B002: Only a token's hash is stored

Test: `the_token_is_never_stored_only_its_hash` in `unit/server/devices.rs`.

### SERVER-B003: The certificate is never replaced by the server

It is made when neither file exists and reused afterward. In any other state the server refuses to start and leaves the files as they are.

Tests: `the_certificate_is_made_once_and_reused`, `a_missing_key_is_not_replaced`, `a_directory_at_the_certificate_path_keeps_the_key`, `a_key_of_another_certificate_is_refused`, and their neighbours in [`integration/server.rs`](../../../crates/goldman/tests/integration/server.rs).

### SERVER-B004: Webhooks are acknowledged only after the sync commits

A failed sync acknowledges nothing and is retried. Test: `a_failed_sync_acks_nothing_and_retries_later` in [`unit/server/listener.rs`](../../../crates/goldman/tests/unit/server/listener.rs).

### SERVER-B005: Stopping hands held messages back

Test: `stopping_while_waiting_leaves_messages_unacked_and_hands_them_back`.

### SERVER-B006: A job that fails in a passing way is retried

Until its next regular time. Tests: `a_retryable_failure_is_tried_again_with_backoff_until_it_works`, `the_next_regular_run_replaces_a_pending_retry` in `unit/server/schedule.rs`.

### SERVER-B007: A repeated Item status is not emailed again

Test: `a_repeated_status_is_not_emailed_again` in `unit/server/services.rs`.

## Data and state

Besides the database: the certificate and key, `devices.json`, `jobs.json`, and `logs/server.jsonl`, all in the data directory. Connected clients, held webhooks, and status emails waiting to be sent again are in memory only.

## Failure, security, and observability

TLS 1.3 only. The webhook loop's failures reach clients through `X-Goldman-Warning`, `GET /status`, and the doctor. The scheduled backup's `backups/` folder (mode 0700) and copies are private, as [storage](storage.md) makes them; an existing folder keeps its permissions.

## Dependencies

- [domain](domain.md), [storage](storage.md), [services](services.md), [sync](sync.md), [config](config.md), [system](system.md)
- `mdns`, `logging`, `secrets`, `error`, `protocol`, `doctor.rs`
- `axum`, `tokio`, `tokio-rustls`, `rcgen`

## Testing

### Test seams

`Backend`, `MessageSource`, `ListenHandler`, `JobRunner`, `Database`, `Clock`.

### Required scenarios

The behaviors above.

| Tests | Cover |
|---|---|
| `tests/unit/server/api.rs` | Each endpoint, called in-process |
| `tests/integration/listener.rs` | The webhook loop's real sleep |
| `tests/integration/api.rs` and `server.rs` | TLS, tokens, and the event stream |
| `tests/unit/server/listener.rs` | The loop with a fake source and handler: bursts, debounce, max wait, backoff, extensions, leases, failures, status webhooks, idle sync, stopping |
| `tests/unit/domain/webhooks.rs` | Parsing and actions |
| `tests/unit/server/services.rs` | The handler, and `Services` |
| `tests/unit/services/pubsub.rs` | The Pub/Sub client |
| `tests/integration/webhook.rs` | A webhook at a running server through to the `job_finished` event |
| `tests/sandbox.rs` | One opt-in pull from the real subscription (`pubsub_reaches_the_subscription`; needs `GCP_HOME_KEY`, acks nothing) |

`Services` is generic over the database, and every outside effect (token store, secrets, mail, Pub/Sub, Plaid, the database backup, sleeping) is a `Backend` method. So `tests/unit/server/services.rs` runs on `MemoryDb` and a fake backend with no disk or network.
