---
Status: Approved
Level: Light
Plan: Not needed, one session
Date: 2026-12-30
Work branch: feat/import-dialog
Request: "Add an always-visible Import dropdown to the Transactions page, with an option to import an Amazon \"Your Orders.zip\" through a centered dialog with a drop area and a file button, accepting only .zip."
---

# Import button and Amazon import dialog

<!-- The agent's working file for one effort. The user doesn't read it. -->

## Summary

The desktop app gets an Import dropdown on Transactions. Its Amazon option opens a dialog that takes a "Your Orders.zip" (drop or file button), summarizes it on the spot, lets the user choose which kinds of order data and which dates to import, then imports the choice. Today only `goldman import amazon` can import.

## Outcome

(Built 2026-12-30, commit `89b7db5`; reviewed the same day on `feat/import-dialog`. Waiting for the user's acceptance.)

FR-001 to FR-006, FR-008, FR-009, NFR-001 and NFR-003 are built. NFR-002 and NFR-004 wait for the user's own try; nothing has run on real Windows.

Verified:
- `scripts/capped.sh scripts/ci-check.sh` passed. One CSS rule changed afterwards (toolbar), followed by the guard and JS tests.
- `scripts/windows-check.sh clippy` and `test` passed (gnu target under Wine).
- UI harness, 1400×900 and 880×560, fake 36 MB export: file button (GTK's own chooser, so the raw IPC body works on Linux), a real drag and drop from a GTK drag source, range dragging, Month/Year, unticking, import, unreadable zip, server down then **Retry**, both themes. Dialog, cards and footer keep their size as values change.

Departures from the design: see Deviations.

Review (spec, standards, architecture, bugs) fixed: a zip over 32 MiB from an older command line got a bare 413 instead of the "update goldman" message; blank or half-typed days left counts on the cards while the footer said 0; no reason was shown for a bad or reversed range (also the case when From starts after the file ends); dragging a range that couldn't move widened it back to the 1st of the month; a range over the whole timeline couldn't be redrawn by dragging; a year label could be missing; closing while a file loaded left it held in the app; the palette could stack a second dialog; card checkboxes had the whole card as their name; stale docs and comments. A second look at those fixes found two more, also fixed: a slow dropped file could replace one chosen meanwhile (Import would send the wrong file's orders), and an export with nothing importable opened with a date error.

Re-verified after the fixes: `scripts/capped.sh scripts/ci-check.sh`; UI harness at 1400×900 and 880×560, screenshots of every state. `scripts/windows-check.sh clippy` and `test` passed (under Wine).

Rejected by the user (2026-12-30): the menu item had lost its box icon, the range had no visible handles, and the result screen was mostly empty space. Cause: the build drifted from prototype B and the review compared against this file's one-line description and did not judge the rendered screens. Redrawn from prototype B (recovered from the session logs): icons, header, primary **Choose file**, card colours and borders, chart scale, gridlines, hover readout, grip handles with arrow keys, gold selection with colour only inside it, result tiles. The date error moved from the top alert to beside the dates.

Re-verified after the redraw: `scripts/capped.sh scripts/ci-check.sh`; UI harness screenshots of every state, night theme and the minimum window. Windows check not rerun (only page files changed). Drag and drop not retried live. A fresh review of the redraw found three more, fixed: a handle drag counted from the pointer, not the range's end, so on a long file it could move the wrong way; clicking a handle didn't focus it for the arrow keys; year labels weren't centred under their years.

As in prototype B, a bar's colour shows what the whole month or year holds for the ticked kinds, clipped to the range, so its height isn't the selected count (plain in the year view). The cards and the footer give the selected figures.

The user then rejected the result tiles (large numbers in a dialog). Shown ten HTML replicas, they chose "Confirmation" (2026-12-30): a narrow dialog with a tick, "Imported", a badge per non-zero count, and a full-width **Done**. Very large counts take two lines of badges, as in the replica.

Left unfixed:
- A return imported before its order's lines never takes the order's category (inheritance runs only for refunds added or changed by that import). Now easy to reach by unticking a kind. Changing it changes `import_orders` behavior; it can be categorized by hand.
- After a server error in reconcile or classify, Retry reports unchanged and those rows are not classified (existing behavior, as in Failures and trust).
- A newer command line against an older server says the upload is not a readable zip file (documented in the user guide; translating it changes CLI error output).
- The size check of a dropped file uses `std::fs::metadata`, not the `Fs` seam, which has no size operation (adding one changes that interface).

## Scope

- Import button and dropdown on the Transactions page, one item: Amazon orders.
- Centered dialog: drop area, file button, summary, choices, import, result.
- Command palette entry and keyboard shortcut.

## Out of scope

- Filtering by Amazon's `Department` column (user declined, 2026-12-30).
- `Digital Returns.csv` (not read today, stays unread).
- Other import sources; choosing single orders; removing imported lines.
- Any change to `goldman import amazon`'s options or default.

## Requirements

| ID | Requirement | Verified by |
|---|---|---|
| FR-001 | An **Import** button is on the Transactions page whenever the page shows, including empty and no-match states and whatever rows are checked (not on the connect or load-error screens). Its dropdown has one item, **Amazon orders**. It is also a command in the palette, with shortcut `I`, rebindable like the others. | Keys unit tests; harness screenshots |
| FR-002 | The item opens a centered dialog with a large drop area and a file button. Only a `.zip` (any letter case), one file at a time, is accepted; otherwise an error shows in the dialog and nothing is read or sent. | JS tests; user drops and chooses files on Linux and Windows |
| FR-003 | On drop or choice the app itself opens the ZIP at once and shows, for Orders, Digital Orders and Returns (labels capitalized exactly so): number of items, total, first and last date; plus how many rows can't be imported. Nothing is imported yet. An unreadable or non-Amazon ZIP shows an error and another file can be given. | Automated tests over fake exports; JS tests; user try |
| FR-004 | The user ticks the kinds (all ticked at first) and sets **From** (preset: date of the oldest non-Amazon transaction; with none, the file's first date) and **To** (preset: the file's last date). Both ends inclusive. Each row is judged by its own date: an order line by ship date (order date if unshipped), a digital line by order date, a return by refund date. Counts update with the choices; Import is disabled when nothing is selected. | Automated tests; JS tests |
| FR-005 | Import brings in exactly the selection. The dialog stays open with a spinner and a **Cancel** button (it closes the dialog; a server that has the rows still finishes; approved 2026-12-30), then shows the result (added, updated, unchanged, linked to card charges, waiting for review); the list behind refreshes. An import never removes what was imported before. | Integration tests; user try |
| FR-006 | `goldman import amazon` behaves as before. | Existing tests |
| FR-007 | Removed by the user, 2026-12-30: no progress percentage ("unnecessary complexity"). A spinner shows until the result. | n/a |
| NFR-001 | Importing in pieces gives the same lines as importing everything at once: no duplicates, no line overwriting another. | Integration test: subsets then full import |
| NFR-002 | The drop area and file button work on Linux and Windows. | User tries both (no automated test can drag a file into the window) |
| FR-008 | (Prototype B, chosen by the user 2026-12-30.) Wide dialog: a toggle card per kind with its count, total, first and last date; a timeline of items per month or year (toggle) over the whole file, with a draggable date range kept in step with From and To, excluded bars dimmed. | JS tests of the range and totals logic; user try |
| NFR-003 | The dialog, cards, footer and chart keep the same size whatever the values are; nothing wraps or shifts as numbers change. (User, 2026-12-30.) | Measured in the UI harness at two window widths; user try |
| NFR-004 | The pointer stays visible over the chart, its handles and while dragging, on Linux (sway) and Windows. (User, 2026-12-30.) | User try |
| FR-009 | (User, 2026-12-30, in the understanding check.) If no answer comes back from an import, the dialog shows an error alert (without changing size) and the **Import** button reads **Retry**. The read export stays in memory while the dialog is open, so Retry needs no new file or reading. The dialog has a **Cancel** button to leave if retries keep failing. | Bridge and JS tests; user try |

"Returns" means the refunds in `Refund Details.csv`, which goldman already reads.

## Constraints

- Server refuses uploads over 256 MiB (`server/api/mod.rs:282`); the app should refuse them first with a message.
- The webview has no network access; calls go through the Rust bridge and its allow list.
- `ui-elements` skill: no explanatory text under elements; show the summary and result as labeled data.

## Quality attribute priorities

1. Money is right (no duplicates, no surprise imports).
2. Same behavior on Linux and Windows.
3. Reuse what the app has; no new third-party dependency.
(Approved with the requirements.)

## Notes

### Survey (main `b1c355d`), paths under `crates/goldman/`

UI:
- Toolbar: `ui/js/views/transactions.js` `drawShell()` :458 (Search, Filter, Columns, Actions :477). Empty states keep the toolbar (:592-627); no connection shows Connect (`ui/js/main.js:97`); load failure replaces the view (:290).
- `ui/js/views/actions-menu.js` `ActionsMenu({menu,button,items,checked,restore})` is reusable; CSS `.actions-anchor`/`.actions-menu` (`ui/app.css:2871-2930`).
- Dialogs: `form()` (`ui/js/form.js:43`): `<dialog>` with `holdOpen`, `keepOpen()`, `setReady`; focuses first input; open dialogs suppress keybindings (`ui/js/keys.js:109`).
- Commands: `src/ui/keys.rs` `COMMANDS`, view `commands` (transactions.js:125) and `can()` (:147, default needs `this.rows`). `tests/unit/ui/keys.rs:83-105,215` enforce ids and no conflicting defaults.
- `link_changed` event leads to `serverEvent` (`main.js:502-520`); Transactions has no `onServerEvent`.

Rust:
- `api()` → `call` command (`src/ui/app.rs:325`) → `Bridge::call` (`src/ui/bridge.rs:451`), JSON bodies only, `ALLOWED` :27. A new command needs `build.rs:14`, `generate_handler!` (app.rs:92), `capabilities/main.json`.
- `Client::upload` exists (`src/client/mod.rs:157`), 15 min timeout; `with_client` (bridge.rs:586) may run its closure twice on 401.
- No window disables Tauri's drag-drop handler (app.rs:120), so it is on: HTML5 drop doesn't work (Windows certainly, Linux inferred); the app would get `tauri://drag-drop` events with file paths. No file input or dialog plugin today. A stray drop could navigate the page if the handler is off (inferred).

Server and domain:
- `POST /api/v2/import/amazon?since=&all=&dry_run=` (`src/server/api/admin.rs:98-140`), raw zip body. Errors 422 `invalid`. `link_changed` only on success. No progress, no concurrency guard. Lines commit before reconcile/classify (`src/domain/orders.rs:429`): after a later failure, re-importing doesn't classify them.
- `ImportParams` has no `deny_unknown_fields`: an older server would ignore new selection parameters and import everything. Client and server only need the same `API_VERSION` (`src/client/mod.rs:286-316`).
- Reader: `src/services/amazon.rs` `read_export_from` → `OrderExport {lines, refunds, rows_read, skipped}` (`domain/orders.rs:54-61`). It reads only the three CSVs, not the photos. `services` and `domain` are compiled into the app; `ui → services`/`domain` would be a new module dependency (needs approval).
- **Trap:** line and refund ids number repeats by position over the whole export (`orders.rs:134-148,283-296`). Apply any selection after numbering.
- Reconciliation matches a charge to a whole shipment's sum; date and kind selection never splits a shipment.
- A return imported without its order line inherits no category (`orders.rs:370-375`).
- A newer import of an older export overwrites newer line details.

### The user's real export (names and headings only, 2026-12-30, with permission)

`$HOME/Your Orders.zip`, 36 MB, mostly delivery photos. Read today: `Your Amazon Orders/Order History.csv` (has `Department`, `Website`), `Your Amazon Orders/Digital Content Orders.csv`, `Your Returns & Refunds/Refund Details.csv`. Not read: Cart History, Digital Borrowed Items, Delivery Photos, Digital Returns, Replacement Orders, Return Requests, Returns Status, reviews, sustainability, invoice PDF, Whole Foods preferences. The user allowed headings only; don't read its rows without asking.

Fakes: `tests/fakes/amazon`. Import tests: `tests/integration/api.rs:233`, `tests/unit/client.rs:64`, `tests/unit/services/amazon.rs`. JS tests have no real DOM.

### Docs the build touches

`docs/architecture/modules/ui.md` (commands, UI-B behaviors from B009, window and security, frontend shell), `docs/user-guide/desktop-app.md` (Transactions, shortcuts table), `docs/user-guide/amazon-and-paypal.md`, `CHANGELOG.md`, `transactions` screenshot.

## Prototype findings

- Two versions shown: A (compact table dialog), B (cards and timeline). User prefers B.
- B bug: pointer vanished over the chart on the user's sway + Firefox (no `XCURSOR_THEME`; the chart used `cursor: crosshair`, likely the missing shape, inferred).
- B bug: a large total wrapped inside its card at about 768 px page width, growing the card and dialog.

### Approved layout (prototype B; code removed)

Dialog titled "Amazon orders", × at top right, fixed size through every step.
1. Drop: large dashed drop area with an upload icon, "Drop Your Orders.zip", a "Choose file" button; footer Cancel. Errors show in the dialog.
2. Choose: header has the file name chip and "Change file". Three equal cards (kind color square, name, checkbox; tinted border and fill when ticked), each with labeled rows Items (big), Total (big), First, Last. Then a warning icon, "Rows that can't be imported" and count. Then From and To date inputs, with a Month/Year segmented control at the right. Then a bar chart of items per month or year, stacked by kind, unselected bars grey, a tinted selected range with a drag handle at each edge (move or draw the range too). Footer: "Selected N items", Cancel, Import.
3. Importing: a spinner (the app's existing one; percentage ring dropped, FR-007); Cancel.
4. Result: five stat tiles (Added, Updated, Unchanged; Linked to card charges, Waiting for review); footer Done.

Cards, numbers and footer never wrap (Items and Total on separate rows, tabular numbers). Only default and pointer cursors over the chart. The toolbar Import button sits after Actions, icon plus label.

## Design

(Approved 2026-12-30.)

### Flow

1. Drop step. File button: page `<input type=file accept=.zip>`, bytes to Rust as a raw IPC body (name in a header). Drop: Tauri's drag-drop handler stays on (default); the main window's `WindowEvent::DragDrop` is handled in Rust, which keeps the dropped path and tells the page only names and enter/leave/drop. While the drop step is open a drop anywhere on the window counts (no hit testing: positions differ in units between platforms).
2. Rust reads the ZIP with `services::amazon`, drops the bytes, holds the `OrderExport`, and asks the server for the preset From date (dry run of the import with empty lists; response `since`). An old server refuses that body here, before anything is chosen.
3. Page gets per row only kind, date, cents, plus the can't-import count; it does totals and the chart itself.
4. Import: page sends kinds, from, to. Rust filters the held export and posts it with `all=true`. On a successful answer the export is dropped; on failure it is kept for retry.
5. A failed import returns to the choose step (choices kept, editable) with the alert, **Retry** and **Cancel**. **Cancel** also stays during the spinner, because a silently dead connection may not report for up to 15 minutes (`CALL_TIMEOUT`); cancelling closes the dialog and doesn't stop a server that has the rows.

### Modules and interfaces

- **server** `POST /api/v2/import/amazon` (changed; same query `since`, `all`, `dry_run`; same response): body is JSON `{rows_read, skipped: {reason: n}, lines: [{order_id, asin, n, product_name, order_date, ship_date?, total, card_last4?, raw}], refunds: [{order_id, n, amount, date, product?}]}`. The server builds ids from these (`amazon:<order>:<asin>:<n>`, `amazon:refund:<order>:<date>:<n>`), so a client can't name an id outside the Amazon namespace. 422 `invalid`: not this format; a ZIP body (message: update goldman on that computer); repeated id; `n` < 1; empty order id. Body limit 32 MiB (was 256). No `API_VERSION` bump: a mismatched pair fails only for Amazon import, and nothing is written. When the refusal comes from a server of another version, the app says to update it.
- **domain::orders**: `OrderLine` and `Refund` gain `n: usize`, assigned by the reader over the whole export before any selection (`line_ids`/`refund_ids` use it); `OrderExport.skipped` keys become `String`; the three types (and `Money` if needed) serialize. A selection function: kinds (orders, digital, returns) and an inclusive date range over the export, using ship-else-order date and refund date; digital is `raw["Digital"] == "yes"`.
- **cli** `goldman import amazon`: reads the ZIP with `services::amazon::read_export` and posts the whole export. Same options and output. File errors name the path.
- **ui** (Rust, `Bridge`, exposed as Tauri commands; `ALLOWED` unchanged): read a file (name, bytes), read the dropped file, import a selection (kinds, from, to), discard. Holds at most one export; replaced by the next read; dropped on discard, success and disconnect. Each command goes in `build.rs`, `generate_handler!`, `capabilities/main.json`. Rust to page: a drag event (enter, leave, drop with file names).
- **ui** (page): Import menu (`ActionsMenu`), command `transactions.import` (default key `I`), an import dialog module for the steps and a pure module (filter, totals, month/year buckets, `.zip` check) for node tests. Layout: see Prototype findings.
- **Dependencies**: `ui` gains `services` and `domain`. `server` no longer uses `services::amazon`. No new third-party crate.

### Data and state

No schema change. Stored transactions are identical to today's. The held export is memory only, in the desktop app.

### Failures and trust

- Unreadable or non-Amazon ZIP: error in the dialog, choose again.
- Connection lost after Import: the server's task finishes anyway; a retry reports unchanged and duplicates nothing. Rows commit before reconcile and classify (existing behavior): a server error in those leaves rows that a re-import won't classify; not changed here.
- Two imports at once: no guard, as today; ids make it harmless.
- Drop paths come only from the OS event, never from the page. Dropped or chosen content must be a `.zip` (checked in Rust too) under 256 MiB.
- The server treats the JSON as untrusted (limit, validation above).
- Totals on cards add cents regardless of currency (goldman assumes one; the export has had one GBP row).

### Testing

- Domain: ids survive selection; importing pieces then everything equals importing everything once (NFR-001).
- Server API: new body; ZIP body refused; repeated or bad `n`.
- CLI integration: output unchanged.
- Bridge unit tests (fake router): read, select, import, release on success, kept on failure; page-supplied paths not accepted.
- Node tests: extension check, filtering, totals, buckets.
- By the user, Linux and Windows: drop, file button, pointer over the chart. Harness screenshots for size stability.
- Verify early in the build: a 36 MB raw IPC body on Linux and Windows (inferred to work, not tried). Windows drop and file button untried.

## Decisions
- (User, 2026-12-30) Update the existing `POST /api/v2/import/amazon` to take the selected lines; `goldman import amazon` stays (same name, options, output) and sends lines too.
- Spike 1 (WebKitGTK 2.54, sway, Dolphin and Thunar): page `<input type=file>` works (36 MB read in 55 ms). HTML5 drop gives no `File`, only type `text/uri-list`. Drop-through-page is ruled out on Linux.
- Spike 2: the signals wry uses (`drag-data-received` info 2, `drag-drop`) read the dropped ZIP's path correctly, Dolphin and Thunar.

- Prototypes (user asked, 2026-12-30): two clickable throwaway versions in the session scratchpad (`proto-a`, `proto-b`), fake data; remove once requirements are approved.
- Summary shows what is in the file, not what is already imported; the result says added/updated/unchanged.
- (User, 2026-12-30) Only what the user chose to import is sent to the server. Once the server has received it, the app keeps neither the ZIP nor its rows in memory. App reads the ZIP, drops its bytes after parsing, keeps the parsed rows until the server has the selection.
- (User, 2026-12-30) No progress percentage. Do not build a new ZIP from the selection.
- File intake: the user leaned to the page. Spikes changed it: file button through the page, drop through Tauri's handler (in the design approval).
- (Build, 2026-12-30) The design would have lost refund names: a refund is named from its order's first line, which a selection may leave out (kind unticked, or order before From), and a re-import would rename stored refunds (breaks NFR-001). The reader now gives each `Refund` a `product` over the whole export, sent with it. User approved: "Send the name".

## Approvals

Understanding check (2026-12-30): one scenario, lost connection during import. The user described Retry behavior (became FR-009); explained that the server may already have saved, and a retry then reports unchanged.

| What | Approved on |
|---|---|
| Level: Light | 2026-12-30 |
| Scope and requirements (FR-001 to FR-008, NFR-001 to NFR-004, quality priorities), after trying the fixed prototype B | 2026-12-30 |
| Module responsibilities and seams, interfaces, dependencies and data ownership (the Design section, with Cancel during the spinner) | 2026-12-30 |
| Add `product?` to each refund of the import body (sends the refunded product's name even when its order line wasn't chosen) | 2026-12-30 |

## Open questions

- None.

## Progress

- 2026-12-30: one session, built, tested, documented, committed. `transactions` screenshot retaken (the script's other images restored).

## Deviations

- `Refund.product` added to the import body (approved, see Decisions).
- **From** and **To** are typed `YYYY-MM-DD` fields, as in the Filter panel, not the webview's date pickers.
- The Transactions search box now gives way further (`flex-basis` 10rem to 6rem), so **Import** stays on the toolbar's one row at the minimum window width. The box is narrow there.
- The Amazon import no longer uses `Client::upload`; `goldman link import` still does (`cli/link.rs`).
- The result is the replica the user chose on 2026-12-30, not the five stat tiles of "Approved layout"; it leaves out zero counts.
- The dialog does not keep one height through every step, as "Approved layout" says: prototype B itself shrank the result, and the user rejected the empty space a set height left. The choose step has a set height (NFR-003); the others are as tall as they need.
- In a window 640 px tall or less the cards and gaps close up, so the chart fits under an error.

## Next phase

Read first: this file; `AGENTS.md`; `docs/architecture/modules/{ui,server,domain}.md`; `git diff main...feat/import-dialog`.

Goal: review the build against this file.

Current state: `feat/import-dialog`, feature in `89b7db5`; nothing pushed or merged. `docs/requests/2026-12-30-various.md` is the user's unrelated request, leave it alone.

Verification: `scripts/capped.sh scripts/ci-check.sh`; `scripts/windows-check.sh clippy` and `test`; UI harness.

Open issues:
- The user's own try (Linux and Windows): drop, **Choose file**, pointer over the chart. The server must be built from this branch; a released 0.39.2 server refuses the import. Windows program: `target/x86_64-pc-windows-gnu/debug/goldman.exe` with `WebView2Loader.dll` beside it (`scripts/capped.sh cargo build --locked --target x86_64-pc-windows-gnu`).
- **Waiting for review** and **Linked to card charges** are the server's figures for the whole database, as the command line prints them, not only for this import.
- The dialog's DOM code (`ui/js/amazon-import.js`) has no automated test: the JS tests have no DOM. Its sums and ranges (`amazon-data.js`) do.

Priming prompt:

Model: Sonnet 5.6, High (the server, command line and app change together, and line numbering affects money)

```text
/sdlc-review docs/work/plans/plan-2026-12-30-amazon-import-dialog.md
```
