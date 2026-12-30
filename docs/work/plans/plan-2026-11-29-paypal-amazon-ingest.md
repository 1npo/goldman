---
Status: Done
Date: 2026-11-29
Request: "Add Amazon order history and reconcile Amazon and PayPal with the bank transactions"
---

# goldman: Amazon ingest and PayPal/Amazon reconciliation

goldman gets one new data source, Amazon (a monthly order-history export), and learns to reconcile both Amazon and PayPal with the bank and card transactions Plaid already provides, so one purchase is counted once in budgets, reports, and alerts.

PayPal is **not** a new source: the user's PayPal account is already linked through Plaid (563 transactions), and the PayPal REST API is deliberately not used (see [Decision: no PayPal API](#decision-no-paypal-api)).

Four implementation sessions (phase 4 added 2026-11-29). Each phase below is self-contained: a session told "Start phase N as outlined in docs/work/2026-11-29-paypal-amazon-ingest/plan.md" reads [Shared context](#shared-context), then its own phase section, and nothing else.

Revision 2026-11-29: the PayPal API work (gateway, credentials, sync, CSV fallback) was dropped at the user's request. Phase 3 is now PayPal reconciliation over Plaid's data plus the TUI work.

## Contents

- [Why this exists](#why-this-exists)
- [Decision: no PayPal API](#decision-no-paypal-api)
- [Findings](#findings)
- [Shared context](#shared-context)
- [Phase 1: Source model, link plumbing, and the Amazon import](#phase-1-source-model-link-plumbing-and-the-amazon-import)
- [Phase 2: The reconciliation engine, with Amazon](#phase-2-the-reconciliation-engine-with-amazon)
- [Phase 3: PayPal reconciliation and the TUI](#phase-3-paypal-reconciliation-and-the-tui)
- [Phase 4: The approved extras](#phase-4-the-approved-extras)
- [Risks](#risks)
- [Open decisions](#open-decisions) (all decided; they became phase 4)

---

## Why this exists

A purchase shows up in more than one place. A $25 Amazon order is an order line in the Amazon export and a charge on a card. A $23.35 Etsy purchase paid through PayPal is a transaction on the Plaid-linked PayPal account and a charge on the Chase card that funded it (`Payment to ETSY INC` on 11/17 and `ETSY INC` on 11/18, same amount). Both records are useful, but only one may count toward spend. Today both count.

## Decision: no PayPal API

The user will not open a PayPal Business account or fight PayPal for API access. Do not build, probe, or propose PayPal REST API, OAuth, or PayPal credentials work, and do not add `PAYPAL_*` secrets. For the record, why it was ruled out: PayPal's Transaction Search API (`GET /v1/reporting/transactions`, <https://github.com/paypal/paypal-rest-api-specifications/blob/main/openapi/reporting_transactions_v1.json>) would return item names, but PayPal's docs say a Business account is required to go live, and item detail depends on what each merchant sent.

What this means for the user, said plainly in the user guide: **PayPal purchases stay vendor-level** (`Payment to DoorDash, Inc.`). Plaid has no item descriptions for them, and goldman will not get any. The gain from PayPal work is correct totals, not richer descriptions.

## Findings

Gathered in the planning session on 2026-11-29 against the real data in `~/.local/share/goldman/goldman.db` and `~/Your Orders.zip`. Aggregates only.

### What Plaid returns for a PayPal purchase

Looked at the $23.35 Etsy payment of 2026-11-17. Plaid returns it **twice**:

- On the PayPal account (Plaid institution `PayPal`, account type `depository`, subtype `paypal`): `name` `Payment to ETSY INC`, merchant `Etsy`, `transaction_type` `digital`, PFC `GENERAL_MERCHANDISE_ONLINE_MARKETPLACES`, counterparty Etsy only, `payment_meta` all null.
- On the Chase card (last four 6526) that funded it: `name` `ETSY INC`, merchant `Etsy`, authorized 11/17 and posted 11/18, MCC 5331, counterparties Etsy and PayPal, `payment_meta.payment_processor` `PayPal`.

Neither has any description of what was bought.

### The PayPal account against its funding charges

563 transactions (2024-11-29 to 2026-11-28; 557 outflows, 6 inflows). Names are mostly `Payment to DoorDash, Inc.` (289), `Uber` (130), `Payment to Valve Corp.` (45), `Payment to Google` (24), `Payment to The New York Times` (12), `Payment to ETSY INC` (8).

Matching each PayPal-account transaction to a transaction on a *different* account with exactly the same amount, from 1 day before to 5 days after:

- **235 matched** (128 funded by a credit card, 107 by a bank account). 12 of them had more than one candidate. These 235 are double counted today. The days from the PayPal date to the funding date: -1: 57, 0: 76, +1: 69, +2: 17, +3: 9, +4: 5, +5: 2.
- **328 did not match anything**, mostly DoorDash (219 of 289) and Uber (92 of 130). They have no funding record in the data (the six PayPal inflows cannot be balance top-ups for them). They are the only record of the spend, so they are already counted once and must stay counted.
- Of 244 non-PayPal transactions that look PayPal-funded (name contains PayPal, or `payment_processor` is PayPal), **only 10 had no PayPal-account partner** (Blizzard, L.L.Bean, JetPens, Nike and similar). They stay counted.
- No batching evidence: no bank debit looked like the sum of several PayPal payments, so no subset-sum matching is planned.

### Amazon export: the shape of `Your Orders.zip`

- 36 MB, mostly delivery photos. goldman needs two CSVs and must read them from inside the zip without extracting it: `Your Amazon Orders/Order History.csv` and `Your Returns & Refunds/Refund Details.csv`. Files have a UTF-8 BOM.
- `Order History.csv` (1,808 rows, 1,587 orders, back to 2015-05). **One row per order line, not per order.** Columns that matter: `Order ID`, `Order Date`, `Ship Date`, `Order Status`, `Shipment Status`, `ASIN`, `Product Name`, `Original Quantity`, `Unit Price`, `Total Amount`, `Shipment Item Subtotal` (the whole shipment, repeated on each of its lines), `Shipment Item Subtotal Tax`, `Shipping Charge`, `Total Discounts`, `Payment Method Type` (for example `Visa - 6526`: the card's last four digits), `Currency`, `Website`.
- **`Total Amount` is per line and includes tax.** Lines of one shipment sum to what the card is charged.
- Quirks seen in the real file: `Shipped and Shipped` with two timestamps joined by ` and ` in `Ship Date` on 6 rows; 76 rows with `Not Available` instead of a ship date (cancelled or unshipped); `Total Discounts` that can look like `'-0.65'` (quoted); one GBP row and one `Amazon.co.uk` row; 3 `wholefoods.com` rows; a blank `Payment Method Type` on 11 rows; `Order Status` `Closed` or `Cancelled` (74 cancelled).
- `Refund Details.csv` (94 rows): `Order ID`, `Refund Amount`, `Refund Date`, `Currency`. Every refund's order is in Order History.
- `Digital Content Orders.csv` (34 rows, none shared with Order History): the sample row has `Transaction Amount` 0.0. Its charge semantics are unknown, so it is out of scope unless phase 1 finds rows with a positive `Transaction Amount`.

### Amazon against Plaid card charges

Grouping order lines by (Order ID, ship day), summing `Total Amount`, and looking for a Plaid charge of exactly that amount:

- Plaid history starts 2024-11-28. 395 shipments fall inside it; **374 (95%) matched a charge on exact amount, and the card's last four digits agreed on all 374.** Every matching charge had an Amazon-looking merchant.
- The charge posted **0 to 2 days before the ship date** (-2: 16, -1: 253, 0: 105).
- 13 of the 374 had more than one candidate charge. Card last four and date closeness break those ties.
- 21 shipments had no matching charge (gift-card payments, split payments, a card not linked, a charge not yet posted). 25 of 399 Amazon-looking Plaid charges had no shipment (Prime fees, digital items).
- Of 3 multi-shipment orders, 2 were charged as one lump. Rare, so it is a fallback match, not the main one.

Exact-amount matching with the card's last four and a date window is reliable. The risk is not wrong matches, it is the unmatched remainder, which the design must leave counted rather than drop.

### Where double counting would happen

Everything that sums transactions reads `v_transactions` (migration `002_views.sql`, redefined by 003 and 004) or `TransactionRepository.list`: `adapters/sqlite/analytics.py`, `core/reports.py`, `core/alerts.py`, `core/classification.py`, `core/sync.py`, `app/sync_cli.py`, `app/classify_cli.py`, and `app/tui/service.py` (which feeds `core/insights.py`). Making the view and `list` skip "superseded" transactions fixes all of them at once.

---

## Shared context

Every phase reads this whole section before starting.

### Skills every phase loads

`py-projects`, `py-unit-tests`, `git-workflow`, `git-commit`, `git-release`, `docs-project` (and through it `docs-readme`, `docs-user-guide`, `docs-dev-guide`), `claude-planning-docs`. Do **not** load the `tdd` skill. Write tests alongside the code.

### Working rules (from the project's CLAUDE.md and the user's standing preferences)

- Run every step yourself. Ask the user only for what only they can do.
- Secrets and IDs come only from environment variables: never in config.toml, never in a command, never in a file. (No new secrets are planned.)
- Write file content with Edit or Write, never Bash heredocs.
- Never create or enable a systemd unit without telling the user and offering a selection dialog.
- Before any `git push`, run `scripts/ci-check.sh` (Python 3.14, `TZ=UTC`, locked dependencies). The hook enforces it; do not work around it. After the push, watch the run with `gh run watch ...` and report the result. If a CI step is added, add it to `scripts/ci-check.sh` too.
- A test that depends on the machine (time zone, locale, file order) is a bug in the test. Pin it. A test that fails only sometimes: find the cause before pushing. Never regenerate a snapshot to make a failure go away; regenerate one only for an intended change, after checking the diff.
- Bump the version when shipping (`py-projects` has the bump tool): phase 1 → 0.14.0, phase 2 → 0.15.0, phase 3 → 0.16.0. Merge to main per `git-workflow`; CI tags the release.
- The layer rule holds: `core` imports nothing from `adapters` or `app` and has no SQL, HTTP, `zipfile`, or CSV types. Verify with the grep in `docs/developer-guide.md`.

### Personal data

The real Amazon export, and the real database, hold names, addresses, and purchase history.

- Never commit them, never copy them into `tests/fixtures/`, never print row contents into logs, plan notes, or commit messages. Aggregate counts are fine.
- Test fixtures are synthetic, built in code (a `tests/builders.py` helper that writes a small zip into `tmp_path`) with invented names and amounts. Reproduce the quirks listed in [Findings](#amazon-export-the-shape-of-your-orderszip) in the synthetic data.
- Scratch analysis goes in the session's scratchpad directory, not the repo, and extracted export files are deleted when the session ends.
- Real-data checks run on a **copy** of the production database (`goldman db` has the backup command), never the live one, unless the user says otherwise.

### Design decisions (made in the planning session; change them only with a note in the plan)

1. **Amazon is an Item with an Account, and every record is a `Transaction`.** A new `items.source` column (`plaid`, `amazon`; default `plaid`) tells them apart. Item `amazon`, Account `amazon-orders`. Transaction ids are namespaced (`amazon:<order>:<asin>:<n>`) so they cannot collide with Plaid's. Plaid-only code paths (token store, `/transactions/sync`, webhooks) never see the Amazon Item. The PayPal account is an ordinary Plaid Item and needs no model change.
2. **Amazon is ingested at order-line level**, one Transaction per line: `amount` is `-Total Amount` (tax included), `merchant_name` is `Amazon`, `name` is the product name, `date` is the ship date (the order date while unshipped, with `pending` true until it ships). Lines classify individually, so one card charge can spread across several budget categories.
3. **Links, not deletion.** A new `transaction_links` table records "this settlement transaction (a bank or card charge) is explained by these detail transactions". Many details to one settlement. A settlement with at least one link is **superseded**: `v_transactions` and `TransactionRepository.list` leave it out by default, so the detail transactions carry the spend. The superseded row is kept, shown marked as matched, and unlinking restores it. A settlement with no link, and a detail with no link, both still count. Nothing is dropped unless a match is certain.
4. **What is a detail and what is a settlement.** Details: Amazon lines and refunds, and transactions on a PayPal account (Plaid account subtype `paypal`). Settlements: transactions on every other account (cards and banks). A PayPal-account purchase is the detail of the card or bank charge that funded it. Details are never settlements of each other.
5. **Auto-link only on an exact total.** The detail amounts must sum to the settlement to the cent, on the same card where the source says which card (Amazon does), inside a date window. Anything inexact is reported, never linked. The user can link and unlink by hand.
6. **Refunds are details too.** An Amazon refund, or a PayPal-account inflow such as `Refund from Valve Corp.`, links to the card or bank credit the same way.
7. **Where it lands.** Data goes in the database for the configured Plaid environment, like everything else.

### Testing conventions

Unit tests mirror `src/` under `tests/unit/`. The repository conformance suite (`tests/integration/conformance/`) runs against both `InMemoryDatabase` and SQLite, so every new repository method gets conformance tests and an in-memory implementation in `tests/fakes/repositories.py`. TUI behaviour is tested with Textual's pilot; an intended table change regenerates its snapshot after a diff check. Use `FixedClock`.

### Documentation

Each phase updates what its change touches: `README.md` (feature list and one example), `docs/user-guide.md` (commands, with real output shapes), `docs/developer-guide.md` (layout, architecture, and a "Gotchas" entry for each quirk found), and the data-model description. Follow `docs-project`.

---

## Phase 1: Source model, link plumbing, and the Amazon import

Goal: goldman can import `Your Orders.zip`, the Amazon lines show up as transactions in their own account, and the plumbing that will keep a purchase from being counted twice exists and is tested, but nothing is linked yet. Behaviour for existing Plaid data does not change.

**Start by reading:** this plan's Findings and Shared context; `docs/developer-guide.md` (Architecture, Database, Sync, Classification); `src/goldman/core/models.py`, `core/repositories.py`, `core/sync.py`; `adapters/sqlite/{repositories,mappers,connection}.py`, `migrations/001`–`005`; `app/sync_cli.py`, `app/items_cli.py`, `app/accounts_cli.py`, `app/cli.py`, `app/config.py`. Check `git log` and this plan for anything an earlier session recorded (nothing, for phase 1).

### Steps

1. **Branch** `feat/amazon-import` per `git-workflow`.
2. **Migration `006_sources.sql`:**
   - `items.source TEXT NOT NULL DEFAULT 'plaid' CHECK (source IN ('plaid','amazon'))`.
   - `transaction_links(detail_id TEXT PRIMARY KEY REFERENCES transactions, settlement_id TEXT NOT NULL REFERENCES transactions, method TEXT NOT NULL CHECK (method IN ('auto','manual')), confidence REAL, created_at TEXT NOT NULL)` with an index on `settlement_id`. A detail has at most one settlement; a settlement has many details.
   - Recreate `v_transactions` (and, since views depend on it, the views redefined in 003 and 004) so that a transaction that is a `settlement_id` in `transaction_links` is excluded, and add a `linked_settlement_id` column. Keep every existing column name and meaning; the view names and columns are a contract (see the header of `002_views.sql`). Add `v_transaction_links` for ad-hoc queries.
3. **Core model and repositories:** `Item.source`; a `TransactionLink` record; a `TransactionLinkRepository` protocol (`add`, `remove`, `for_settlement`, `for_detail`, `settlements_with_links`) on `UnitOfWork`; `TransactionFilter.include_superseded: bool = False` honoured by `TransactionRepository.list` (so every consumer listed in [Findings](#where-double-counting-would-happen) is covered without being edited). SQLite and in-memory implementations, with conformance tests, including: a superseded transaction vanishes from `list`, `v_transactions`, `analytics.spend_by_category`, and `budget_status`; `include_superseded=True` shows it; removing the link brings it back; a soft-removed detail does not hide its settlement (a link to a removed detail is ignored).
4. **Audit every consumer for Plaid-only assumptions** about items and accounts: `goldman items`, `goldman accounts`, `goldman doctor`, the TUI Balances tab and net worth (an `amazon-orders` account has no balance snapshots and must not appear as a zero-dollar asset), `sync_cli` (token-store items only), and the review queue. Fix any that break; record the list in the Record section below.
5. **Parser, `adapters/amazon_export.py`:** open the zip with `zipfile` and read the two CSVs in place (never extract; the zip is mostly photos). Decode `utf-8-sig`. Produce core dataclasses (`ExportOrderLine`, `ExportRefund`, defined in `core/ports.py`) and a count of rows skipped, with reasons. Handle every quirk in [Findings](#amazon-export-the-shape-of-your-orderszip): two ship dates joined by ` and ` (use the first), `Not Available`, the quoted `'-0.65'` form, blank payment method, non-USD currency (keep the row with its own currency; do not convert), cancelled orders (skip), a zip missing an expected CSV (a clear `GoldmanError`, not a traceback), and a CSV whose header changed (name the missing column).
6. **Ingest, `core/orders.py`:** `apply_amazon_export(uow, lines, refunds, clock, since)` upserts the `amazon` Item, the `amazon-orders` Account, and the Transactions from decision 2. Ids are stable across exports: `amazon:<order id>:<asin>:<n>`, where `n` numbers repeats of one ASIN within an order. Refunds become money-in transactions `amazon:refund:<order id>:<refund date>:<n>`. Keep the original row in `raw_json` (including the payment method's card last four, which phase 2 matches on). Re-importing the same or an overlapping export is a no-op for unchanged rows and an update for changed ones (an order that has since shipped). Default `since` is the date of the oldest non-Amazon transaction in the database, so years of pre-Plaid history do not flood the review queue; `--all` imports everything.
7. **Classification:** new Amazon transactions go through the existing pipeline (rules, then Jev, then the review queue), with the product name as the text. They carry no Plaid category, so Jev sees only `merchant: Amazon`, the product name, and the amount (see `build_state` in `adapters/jev.py`). Check that a rule on `merchant = Amazon` does not swallow every line into one category: lines should reach Jev. If the classification code needs a hint to prefer `name` over `merchant_name` for this source, add it narrowly.
8. **Command `goldman import amazon <zip>`** (a new `import` group in `app/import_cli.py`, wired in `cli.py`; `--since DATE`, `--all`, `--dry-run`). Output: rows read, lines added, updated, unchanged, skipped (with reasons), refunds, and how many are waiting for classification.
9. **Docs** per Shared context, including an "Importing Amazon orders" section in the user guide explaining how to request the export and that `goldman import amazon` is safe to run on every new export.
10. **Real-data check (aggregates only, on a database copy):** run `goldman import amazon ~/"Your Orders.zip" --dry-run`, then a real import into a copy of the production database. Report the counts. Do not import into the live database unless the user says so.
11. **Ship:** bump to 0.14.0, `scripts/ci-check.sh`, merge, push, watch CI, report.

### Deliverables and how each is checked

| Deliverable | Check |
|---|---|
| Migration 006 and the link repository | Conformance suite green on both backends; a migration test from a 005 database with data keeps every existing view's output identical |
| Superseded exclusion everywhere | A test hand-inserts a link, then asserts the spend totals, budget status, report data, and alert inputs no longer include the settlement |
| Amazon parser | Synthetic-zip tests for each quirk; a test that the parser never writes to disk |
| Idempotent import | Importing the same zip twice leaves row counts and `updated_at` unchanged on the second run |
| `goldman import amazon` | CLI tests (`--dry-run` writes nothing); the real-data dry run reports plausible counts |
| Docs | The user guide's example output matches the real command output |

### Cut line

Must ship: steps 1–3, 5, 6, 8, 10, 11 (the import and the tested exclusion plumbing). If time runs short, cut in this order: `--dry-run`, the Jev hint in step 7 (lines then land in the review queue), the `v_transaction_links` view. Record anything cut under "Moved to phase 2".

### Acceptance criteria

- `goldman import amazon "Your Orders.zip"` imports the real export into a database copy without error and the second run changes nothing.
- No existing report, budget, alert, or TUI number changes for a database with no links.
- A hand-made link removes exactly the settlement's amount from the budget totals.
- `scripts/ci-check.sh` is green, and the CI run after the push is green.

### Record (the session fills this in)

- Date, branch, version shipped: 2026-11-29, `feat/amazon-import`, 0.14.0.
- Consumers audited and what each needed (step 4):
  - TUI Balances and net worth (`TuiService.balances`): needed a fix. Items whose source is not Plaid are skipped, so `amazon-orders` is not a zero-dollar asset and not in the net-worth series.
  - TUI status bar (`TuiService.status`): needed a fix. The Amazon Item has no sync cursor and would have read as "never synced".
  - `goldman doctor` (`check_items`): needed a fix. The Amazon Item no longer counts as a linked Item.
  - Classification (`_texts` for merchant rules): needed a fix, see step 7 below.
  - `core/sync._item_transactions` (replaced-Item cleanup): now passes `include_superseded=True`, so a superseded transaction on a replaced Item is still found and soft-removed.
  - Fine as is: `goldman items` (reads the token store only), `goldman accounts` (lists `amazon-orders`, which is wanted), `sync_cli` (token-store Items only), `goldman link`, the review queue (Amazon lines belong in it), webhooks and `listen` (Plaid Item ids only).
  - Still to decide in phase 2: `core/alerts.py` (large-charge and budget alerts go through `transactions.list`, so superseded charges are skipped; phase 2 step 5 checks the double-alert case).
- Real-export dry run: counts only: 1,902 rows read (1,808 order lines + 94 refunds). With the default start of 2024-11-28 (the oldest non-Amazon transaction): 414 order lines and 16 refunds imported, 1,398 skipped as older, 74 skipped as cancelled. A real import into a copy of the production database gave the same counts, and a second run gave 0 added, 0 updated, 414 + 16 unchanged. The copy migrated 005 to 006 without error and `goldman doctor` was green on it. The live database was not touched.
- Cut or moved to phase 2: nothing from the must-ship list was cut. Not done: the Jev hint for Amazon lines (step 7) was done instead as a narrow classification change (a `merchant` rule never matches a transaction in the Amazon account; it matches the product name), so lines reach Jev. Jev was not run on the copy (the API key was unset, so the 430 transactions stayed queued), so real-data category quality is unchecked.
- Surprises worth a Gotchas entry:
  - `Digital Content Orders.csv` has 14 of 34 rows with a positive `Transaction Amount`, so by the plan's own test it is in scope. It is not imported. Decision for the user: import it as a later step (a third CSV, same `amazon:` id scheme)?
  - `raw_json` keeps only a whitelist of columns, so shipping and billing addresses never reach the database.
  - Amazon quirks (see the developer guide's Gotchas): quoted negative amounts, joined ship dates, `Not Available`, BOM.
  - `uv lock` makes no change on a version bump here (the version is dynamic), so the bump touches only `_version.py`.

---

## Phase 2: The reconciliation engine, with Amazon

Goal: goldman links Amazon order lines to the card charges that paid for them, automatically and conservatively, so a $25 order counts once. Phase 3 reuses the engine for PayPal, so it must not be Amazon-specific: sources describe their claims, the engine matches them.

**Start by reading:** this plan's Findings (the Amazon-against-Plaid results especially) and Shared context; the Phase 1 Record above and `git log` since the plan was written, and pick up anything phase 1 moved here; `core/orders.py`, the link repository, `core/sync.py` (`sync_item` is where Plaid transactions arrive), `core/classification.py`, `core/alerts.py`, `app/sync_cli.py`, `app/listen.py`, `core/insights.py`.

### Steps

1. **Branch** `feat/reconcile`.
2. **The matching rule, `core/reconcile.py`** (pure functions over models; no I/O). Inputs: unlinked detail transactions (grouped into *claims*) and settlement candidates (transactions on accounts that are not the Amazon account and not a PayPal account, that are not already a settlement or a detail, are not removed, and are not pending).
   - A **claim** is a set of detail transactions that one charge should cover, with an expected total, a date, a direction (charge or credit), and an optional card last four. Sources build claims through a small interface (`claims_from(details) -> list[Claim]`), so phase 3 adds PayPal without touching the matcher. For Amazon: lines grouped by (order id, ship day), expected total = sum of line amounts, card = the last four in the line's `raw_json`. For a refund: the single refund, expected positive total.
   - A **candidate** settlement matches a claim when its amount equals the expected total exactly (same sign convention, same currency), its account's `mask` equals the claim's card last four when the claim has one (a claim with no card matches any account, but only when unambiguous), and its `period_date` is inside the window. Start the Amazon window at **-5 to +3 days around the ship date**, since the real data showed the charge 0 to 2 days *before* the ship date; tune it against the real data in step 8, and keep it a named constant per source.
   - **Ties:** among several candidates, prefer the same card, then the nearest date, then an Amazon-looking merchant; if still tied, link nothing and report it as ambiguous. The 13 ambiguous cases in the real data must resolve correctly or be reported, never guessed.
   - **One charge, several claims** (an order's shipments charged as one lump, seen 2 times in 3 on the real data): after single-claim matching, try the union of an order's unmatched claims against the remaining candidates. Only exact sums link.
3. **Persist and report:** `reconcile(uow, clock, ...)` returns a `ReconcileResult` (linked, ambiguous, unmatched details, unmatched settlements that look like the source's merchant, with amounts and dates and nothing more). It adds `auto` links and never removes a `manual` one. Re-running is idempotent. If a settlement later changes amount (a pending charge becomes posted at a different amount), a stale auto link is dropped and re-evaluated; a manual link is kept and flagged.
4. **Where it runs:** at the end of `goldman import amazon` and after `goldman sync` / the listen loop's sync (cheap: only unlinked rows are examined), and on demand as `goldman reconcile` (`--dry-run`, `--since`, `--verbose` to list the ambiguous and unmatched rows). A newly synced Plaid charge that matches already-imported lines links immediately; a charge that arrives before the next export stays counted as an ordinary Amazon charge (correct, and temporary).
5. **Classification interplay:** a settlement that becomes superseded is dropped from the review queue; a settlement that is already categorised keeps its classification row (history) but no longer counts. A newly synced charge is **not** sent to the classifier if it matches a claim at sync time (saves Jev calls); if it is classified first and linked later, nothing breaks. Alerts: the large-charge alert on a settlement that is linked is still sent once (it was a real charge), and the budget-threshold alerts use the exclusion automatically. Check `core/alerts.py` for double alerts when both the settlement and its details are new, and fix.
6. **Manual control (CLI):** `goldman link <detail-id> <settlement-id>` and `goldman unlink <detail-id>`. The TUI side is phase 3.
7. **Reports and totals:** confirm that the monthly report, the TUI Budgets and Analytics tabs, the net cash flow, and recurring-charge detection (`core/insights.detect_recurring`: a subscription seen as both an Amazon line and a charge must appear once) all agree after linking. Add a test per consumer with a linked pair.
8. **Real-data check (database copy, aggregates only):** import the real zip into a copy of the production database, run `goldman reconcile --verbose`, and compare with the planning-session numbers (about 374 of 395 shipments linkable). Tune the window if needed. Report: linked, ambiguous, unmatched on each side, and the total dollars of the linked settlements against the total dollars that previously counted twice. Also report the budget-category totals for one month before and after.
9. **Docs:** user guide ("How Amazon and PayPal purchases are reconciled": the exact-total rule, what "unmatched" means, how to link and unlink by hand), developer guide (the model, the rule, the window constant, the invariants), README.
10. **Ship:** bump to 0.15.0, `scripts/ci-check.sh`, merge, push, watch CI, report.

### Deliverables and how each is checked

| Deliverable | Check |
|---|---|
| `core/reconcile.py` | Unit tests for: exact match; wrong amount (no link); wrong card (no link); out-of-window date; tie broken by card; unresolvable tie (reported); order charged as one lump; refund to a credit; idempotent re-run; manual link survives; stale auto link dropped |
| The no-double-count guarantee | A test that builds a $25 Amazon purchase as one line plus one card charge and asserts the shopping budget shows $25, then removes the link and asserts it shows $50 (the failure this plan exists to prevent) |
| `goldman reconcile`, `link`, `unlink` | CLI tests |
| Consumer agreement | One test each for report, budgets, alerts, recurring, cash flow |
| Real-data run | The step 8 numbers recorded below |

### Cut line

Must ship: steps 2–5, 7, 8, 10 and `goldman reconcile`. Cut in this order if needed: `goldman link` (keep `unlink`), the one-charge-several-claims fallback, the `--verbose` listing. Moved items go under "Moved to phase 3".

### Acceptance criteria

- On the real data (database copy) at least 90% of Amazon shipments inside the Plaid history link, with zero wrong links in a hand check of 20 random pairs (done with amounts and dates only).
- Every ambiguous case is reported, none is guessed.
- The $25 test above passes; unlinking restores the old numbers.
- `scripts/ci-check.sh` and the CI run are green.

### Record (the session fills this in)

- Date, branch, version shipped: 2026-11-29, `feat/reconcile`, 0.15.0.
- Real-data results (linked / ambiguous / unmatched / dollars de-duplicated), on a copy of the production database: 414 order lines and 16 refunds imported; 388 settlements linked (409 detail rows, 395 of them order lines; $14,057.83 de-duplicated), 5 ambiguous (4 shown by the second `--verbose` run, which can no longer see the first claim's candidate), 16 order shipments without a charge, 5 Amazon-looking charges without an order. Of about 410 shipments and refunds that is over 94% linked. Hand check: 20 random pairs by amount and date, all consistent, and the card's last four agreed on all 395 order links; all offsets were 0 to 4 days before the ship date. October 2026 outflows (all accounts, no category filter) went from $21,899.03 to $20,843.73, so $1,055.30 stopped counting twice.
- Window and other constants as tuned: `AMAZON_WINDOW = (-5, 3)` unchanged (observed 0 to -4); `AMAZON_REFUND_WINDOW = (-3, 10)`, an untuned guess that linked the refunds that had a credit.
- Cut or moved to phase 3: the TUI side of link/unlink (planned for phase 3). Not done: per-consumer agreement tests for the TUI Analytics tab, net cash flow, and recurring detection (they read `transactions.list`, which the conformance suite covers; report, budgets, spend-by-category, monthly trend, and alerts have tests). `goldman link`/`unlink` became `goldman reconcile link`/`unlink` because `goldman link` is Plaid linking. `unlink` of an auto link does not stick (the next run remakes it); making it stick needs a rejection table, which is not built.
- Surprises worth a Gotchas entry: free ($0.00) shipments and refunds made noise as unmatched claims, so they make no claim. A charge tied between claims must be reserved, or a later claim could take it. Amazon's charge date never fell after the ship date.

---

## Phase 3: PayPal reconciliation and the TUI

Goal: a purchase paid through PayPal counts once. Each transaction on the Plaid-linked PayPal account is linked to the card or bank charge that funded it, using the phase 2 engine, and the TUI shows and controls links. No new data source, no PayPal API (see [Decision: no PayPal API](#decision-no-paypal-api)).

**Start by reading:** this plan's Findings (the PayPal sections especially) and Shared context; the Records of phases 1 and 2 and `git log`, and pick up anything moved here; `core/reconcile.py` (the `claims_from` interface), `app/tui/service.py`, `app/tui/app.py`, `app/tui/screens.py`, `tests/integration/tui/test_app.py`.

### Steps

1. **Branch** `feat/paypal-reconcile`.
2. **PayPal claims.** Add a source that turns each transaction on an account whose Plaid subtype is `paypal` into a one-transaction claim (outflow: expected charge of the same amount; inflow such as `Refund from Valve Corp.`: expected credit). No card last four (PayPal does not say which funded it), so a claim matches an equal amount on any card or bank account, and ambiguity is resolved by date closeness, then by a PayPal marker on the candidate (name contains `PAYPAL`, or `payment_meta.payment_processor` is `PayPal` in `raw_json`), then reported if still tied. The real data shows funding transactions from 1 day before to 5 days after the PayPal date (-1: 57, 0: 76, +1: 69, +2: 17, +3: 9, +4: 5, +5: 2), so start the window at **-2 to +6 days** and tune it in step 6. Keep it a named constant.
3. **Leave the rest counted.** About 58% of the PayPal-account transactions (328 of 563, mostly DoorDash and Uber) have no funding record anywhere in the data, so they are the only record and must keep counting. Add a test that an unmatched PayPal-account transaction still counts. Likewise the 10 PayPal-looking card and bank transactions with no PayPal-account partner stay counted. The reconcile report lists unmatched PayPal-account transactions as a count and a dollar total, not row by row, and says plainly that they are single records.
4. **Guard against transfers.** If a bank transaction is a top-up of the PayPal balance (a name like `TRANSFER PAYPAL ADD TO BALANCE`) it is money moving between the user's own accounts. Check that it classifies to the `transfers` category (which does not count toward spend), and add the rule or pfc seed if it does not. Report how many such rows the real data has (none were seen in the planning session's analysis).
4a. **Rejections (moved from phase 2; the user asked for it on 2026-11-29).** `unlink` of an automatic link must stick. Add migration `007_link_rejections.sql`: `transaction_link_rejections(detail_id TEXT NOT NULL REFERENCES transactions, settlement_id TEXT NOT NULL REFERENCES transactions, created_at TEXT NOT NULL, PRIMARY KEY (detail_id, settlement_id))`. A `TransactionLinkRepository` pair (`reject`, `rejections_for_detail` or similar) with SQLite and in-memory implementations and conformance tests. `goldman reconcile unlink` on an auto link records the rejection; `reconcile` never offers a rejected pair again, for any claim containing that detail, and still reports the claim as unmatched. A manual `link` of the pair clears its rejection. Test: link, unlink, re-run reconcile, and the pair stays unlinked. Update the user guide's `unlink` paragraph and the developer guide's last Reconciliation paragraph, which now say the opposite.
5. **The TUI.** In the Transactions tab: a marker on rows that are linked (a "Linked" column or a dim style, whichever reads better with the Description column added earlier); superseded settlements stay visible, dimmed, with the details that replaced them reachable from them; a key to unlink the highlighted row, and a key to link it to another (`goldman link` and `unlink` from phase 2 do the work). The review queue and Budgets views already use the exclusion; confirm. Pilot tests, and regenerate the Transactions snapshot after checking the diff.
6. **Real-data check (database copy, aggregates only):** run reconcile on the copy. Report: how many of the 235 expected PayPal-account transactions link, how many ambiguous, how many wrong in a hand check of 20 random pairs (amounts and dates only), and the month's shopping-type category totals before and after. The earlier Etsy case (`Payment to ETSY INC` 11/17 on the PayPal account, `ETSY INC` 11/18 on the Chase card, $23.35) must link, and the Amazon and PayPal linking together must not interfere (a charge is one settlement, never claimed by both).
7. **Docs:** user guide (how PayPal purchases are reconciled, what is and is not de-duplicated and why, that PayPal purchases stay vendor-level and why, the TUI keys), developer guide (the PayPal claims source, the window constant, the subtype check), README. Include one honest paragraph: PayPal does not give goldman item descriptions and the user chose not to use PayPal's API.
8. **Close the plan:** add a closing note to this Record. Ship: bump to 0.16.0, `scripts/ci-check.sh`, merge, push, watch CI, report.

### Deliverables and how each is checked

| Deliverable | Check |
|---|---|
| PayPal claims source | Table-driven tests: outflow to card; outflow to bank; inflow refund to a credit; equal amounts on two candidates broken by date and by PayPal marker; unresolvable tie reported; no candidate leaves it counted |
| Both sources at once | A test where an Amazon claim and a PayPal claim have the same amount near the same charge: the charge links once, the other claim is reported |
| No double count | An end-to-end test: a PayPal-account `Payment to ETSY INC` and a card `ETSY INC` of the same amount count once in the shopping category; unlinking restores both |
| TUI | Pilot tests for marker, unlink key, link key; snapshot updated after a diff check |
| Top-ups | A test that a PayPal balance top-up classifies to `transfers` |
| Real-data run | The step 6 numbers recorded below |

### Cut line

Must ship: steps 2, 3, 4a, 6, 8 (PayPal claims, nothing wrongly dropped, the real-data check). Cut in this order if needed: the TUI link key (keep the marker and unlink), the detail-from-settlement navigation, the top-up guard (record whether it was needed). Anything cut is recorded here, and the plan is then closed.

### Acceptance criteria

- On the real data (database copy) at least 90% of the 235 expected PayPal-account transactions link, with zero wrong links in the hand check; the unmatched 328 still count.
- The Etsy $23.35 purchase counts once.
- Amazon and PayPal linking do not interfere with each other.
- `scripts/ci-check.sh` and the CI run are green.

### Record (the session fills this in)

- Date, branch, version shipped: 2026-11-29, `feat/paypal-reconcile`, 0.16.0.
- Real-data results (linked / ambiguous / unmatched, and dollars de-duplicated), on a copy of the production database with the full Amazon export imported: 230 of the 563 PayPal-account transactions linked to a funding charge (132 on credit cards, 98 on checking), which is 97.9% of the 235 expected; $11,212.23 stopped counting twice. About 10 PayPal claims were ambiguous (equal small amounts, such as $5.00 and $15.00, on nearby days) and 323 had no funding charge and still count ($7,505.53 across the unmatched outflows, single records). Amazon was unchanged (409 order lines on 388 charges), no charge was claimed by both sources, and the earlier Etsy $23.35 payment linked to the card charge. Hand check of 20 random PayPal pairs by amount and date: all consistent (offsets -1 to +2, card or checking, equal amounts). October 2026 outflows (all accounts, categories that count) went from $21,899.03 with no links to $20,843.73 with Amazon linked to $19,617.73 with PayPal linked too ($1,226.00 less, 26 charges). The copy has no categories at all, so shopping-type category totals could not be compared.
- Window as tuned: `PAYPAL_WINDOW = (-2, 5)`. Offsets seen: -2: 5, -1: 57, 0: 73, 1: 65, 2: 16, 3: 9, 4: 3, 5: 1. A first try at `(-2, 6)` also linked one $5.00 payment at +6 with two same-amount neighbours; nothing needed it, so it was cut back.
- Top-up guard: not needed. The real data has no bank rows that look like a PayPal balance top-up. A test confirms such a row (Plaid `TRANSFER_OUT`) classifies to `transfers` through the existing seed.
- Cut: nothing from the cut line. Link rejections (4a) shipped: `goldman reconcile unlink` of an automatic link sticks, and a manual link of the pair clears it.
- Closing note: PayPal is reconciled over Plaid's data; there is no PayPal API code. Superseded charges stay visible in the TUI (dimmed, `matched (n)`), and `u` unlinks, `l` links, `g` shows a row with what it is linked to. Phase 4 (the approved extras) followed.

---

## Risks

- **A wrong link hides real spend.** Mitigated by exact-total linking only, card matching where the source has it, ambiguity reported rather than guessed, manual unlink, and the superseded row never being deleted.
- **PayPal matches are weaker than Amazon's.** There is no card last four to check, only amount and date, and 12 of the 235 expected links had more than one candidate in the planning analysis. Ties are reported, not guessed.
- **The Amazon export format changes** (Amazon has changed it before). The parser names a missing column and fails clearly instead of importing garbage.
- **Amazon charges that never appear in the export** (Prime, digital) stay counted as ordinary card charges. That is correct.
- **Classification cost:** line-level Amazon transactions mean more Jev calls. Rules run first, and `--since` limits the first import.
- **Personal data leaking into the repo.** See [Personal data](#personal-data).
- **The exact-amount rule misses** shipments whose lines were later partially refunded or repriced; they stay counted once on each side until reported and linked by hand. The reconcile report shows them.
- **Expectations:** the PayPal work fixes totals, not descriptions. The user guide says so.

## Open decisions

All decided on 2026-11-29 (the user approved every one, including the one the plan had left out). They become phase 4, below.

1. Import old Amazon history (before 2024-11-28) with `--all`, once, on the live database. Yes.
2. Amazon refunds inherit the category of the order lines they refund. Yes.
3. Import `Digital Content Orders.csv` (found in phase 1: 14 of 34 rows have a positive `Transaction Amount`). Yes.
4. PayPal's Activity CSV as a manual import in the style of Amazon's. Approved, then dropped later the same day: the user says the Activity CSV has nothing useful in it. No PayPal import of any kind is planned; the REST API stays ruled out too ([Decision: no PayPal API](#decision-no-paypal-api)).

## Phase 4: The approved extras

Version 0.17.0, after phase 3. A session told "Start phase 4" reads Shared context, the Records of phases 1 to 3, and this section. Branch `feat/import-extras`. Design each item at the start of its step, write the decisions into this section, then build. Each step ships tested and documented, and the whole follows the Shared context rules (synthetic fixtures only, no real rows in the repo or logs).

1. **Refund inheritance.** At import, a refund takes the category of the order's lines when they all share one (inherited classification, source `inherited`); when they differ, it goes to the classifier as today. Test both.
2. **Digital Content Orders.** A third CSV in the same zip, parsed by `adapters/amazon_export.py` (name a missing column, as for the other two), ids in the `amazon:` scheme, ingested as order lines. First find out what its rows mean: whether a positive `Transaction Amount` is a charge to a card, which card, and what date to use. Then add a claim shape to `AmazonClaims` if reconcile can match them. Real-data check on a copy.
3. **The one-time history import, last.** Take `goldman db backup`, then `goldman import amazon "Your Orders.zip" --all` on the live database, then `goldman reconcile`. Expect about 1,400 older lines in the review queue and Jev calls; say so before running, and run only when the user is present. Report counts. This is the only step that touches the live database.
4. **Docs, ship.** User guide, developer guide, README; closing note in this plan; bump to 0.17.0, `scripts/ci-check.sh`, merge, push, watch CI.

No PayPal import is part of phase 4 (see open decision 4). Cut line: must ship steps 1 to 3.

### Record (the session fills this in)

- Date, branch, version shipped: 2026-11-29 (in progress), `feat/import-extras`, not yet shipped (0.17.0 planned).
- Progress so far:
  - Step 1 (refund inheritance) done: `core/orders.inherit_refund_categories`, called by `goldman import amazon` between classifying the order lines and classifying the refunds. Tests for the same category, differing categories, an uncategorised line, and an existing classification.
  - Step 2 (digital content) done. What the rows mean: two rows per item (`Price Amount`, `Tax`), the charge is the sum of `Transaction Amount` (the tax row is 0.0), dated by `Order Date`, no card named (`Payment Instrument Details Not Available`). 17 items, 3 free (skipped), 14 charged (mostly the annual Prime fee). No new claim shape was needed: with no card, `AmazonClaims` makes the shipment `unique_only`, so it links only to a single candidate. Real data on a copy: 2 digital items fall inside the Plaid history (the 2025 and 2026 Prime renewals) and both linked; order shipments without a charge went 16 to 12 and Amazon-looking charges without an order 5 to 3.
  - The PayPal Activity CSV import was removed from the plan at the user's request (the file has nothing useful in it).
  - Step 3 (live history import) done 2026-11-29 with the user present. Backup first (`goldman db backup`, `backups/goldman-20261129-203852.db`), then `goldman import amazon "Your Orders.zip" --all` on the live database: 1,748 order lines and 94 refunds added (74 cancelled and 3 free digital items skipped), 1,842 transactions waiting for classification. A second run: 0 added, 0 updated, 1,842 unchanged. `goldman reconcile` linked 620 purchases ($25,548.06; the same as the copy's 414 lines plus 16 refunds plus digital, since nothing before the Plaid history has a charge to match). 15 ambiguous (13 on the rerun), 1,249 order shipments without a charge (almost all from before the Plaid history starts on 2024-11-28; 12 inside it, as on the copy), 3 Amazon-looking charges without an order. `goldman doctor` has no failures. Jev was not run (`TYPESAFE_API_KEY` is not set in this shell), so the 1,842 lines wait for `goldman reclassify` or `goldman review` with the key set.
- Results: see Progress above. Shipped as 0.17.0: refund category inheritance, Digital Content Orders import, and the one-time history import on the live database.
- Cut: the PayPal Activity CSV import, dropped at the user's request (the file has nothing useful in it). Closing note: the plan is complete. PayPal is reconciled over Plaid's data only; there is no PayPal import or API code.
