---
Status: Implemented
---

# ui (desktop app)

## Purpose

`goldman ui`: a Tauri v2 window (WebKitGTK on Linux, WebView2 on Windows) over the API.

## Responsibilities

### Owns

- The bridge between the page and this machine ([`src/ui/`](../../../crates/goldman/src/ui/mod.rs))
- The frontend in [`crates/goldman/ui/`](../../../crates/goldman/ui/index.html)
- Keybindings, themes, the Link window, and the console window on Windows

### Does not own

- Data and figures: the [server](server.md) works out every figure the views show, except the Amazon import dialog's, which describe a file only this machine has read
- The connection protocol: [client](client.md)

## Interface

`goldman ui` (and bare `goldman` with a display: `DISPLAY` or `WAYLAND_DISPLAY`, always on Windows) calls `Host::open_ui`, which runs `ui::run`: one Tauri v2 window (WebKitGTK on Linux, WebView2 on Windows) over the frontend in `crates/goldman/ui/`, embedded at build time by `tauri::generate_context!`.

The `ui` Cargo feature pulls in `tauri` and `tauri-build`. Without it (`--no-default-features`, the headless release) the `ui` module isn't built and `goldman ui` says so.

Files: `bridge.rs` (what the webview may ask, testable without a window) with `bridge/import.rs` ([Amazon import](#amazon-import)), `keys.rs`, `link.rs` (the Link window's session), `session.rs` (how long the app has been connected), `app.rs` (Tauri: commands, windows, event stream), `console.rs` (Windows).

### Commands

Defined in: [`ui/app.rs`](../../../crates/goldman/src/ui/app.rs) (the commands) and [`ui/bridge.rs`](../../../crates/goldman/src/ui/bridge.rs) (what they do)

The page calls Tauri commands; those that can wait on the server or a program run on a blocking thread, so a slow one doesn't freeze the window.

| Command | Bridge method | Does |
|---|---|---|
| `state` | `state` | The saved server, the theme, the versions, and the config file ([below](#state)). |
| `browse`, `probe`, `connect` | same | [Connect](#connect) to a server and save the connection. |
| `disconnect` | `disconnect(local_only)` | Deletes this device's token on the server, then here ([below](#disconnect)). |
| `details` | `details` | System and About: this app's machine, web engine, process, and files. |
| `follow_log` | (in `app.rs`) | System's Logs card: streams a log to the page ([below](#follow_log)). |
| `call` | `call(method, path, body)` | One allowed API call with the pinned client and the token ([below](#call)). |
| `amazon_read`, `amazon_read_dropped` | same | Reads an Amazon export, chosen or dropped, and answers a row per item ([below](#amazon-import)). |
| `amazon_import`, `amazon_discard` | same | Sends the server what was chosen of the export; lets the export go. |
| `set_theme` | `set_theme` | `[client] theme`, edited line by line (`config::client::save_theme`). |
| `set_auto_hours` | `set_auto_hours` | The hours at which the `auto` theme changes to day, dusk, and night, saved in the client config. |
| `open_repository` | (in `app.rs`) | About's link: opens the package's `repository` in the system's browser. It takes no address. |
| `documents` | `documents` (a function, not a `Bridge` method) | About: the text of `LICENSE` and `CHANGELOG.md`, [built in](#ui-b008-about-shows-the-repositorys-own-license-and-changelog). |
| `keybindings`, `bind`, `reset_keys` | same | The keymap, and changes saved to `keybindings.toml`. |
| `connection`, `ready`, `quit`, `log` | (in `app.rs`) | The event stream's state; show the window once the page has its theme (it starts hidden, shown after 4 s anyway); quit; JavaScript errors into the log. |
| `open_link` | `LinkFlow::open` | `{itemId?}`: a link token (`POST /link/token`; with an Item, update mode), then the Link window. One at a time. |

#### `state`

It answers:

- the saved server (when there is a token too), with its version and the token commands for this device;
- `saved_url`, the address even without a token;
- the theme, the versions, and the config file.

#### Connect

Connecting goes in this order:

1. Discovery by mDNS.
2. The certificate's fingerprint.
3. The token is checked with `GET /about` and saved (`config::client::save_connection`, shared with `goldman connect`).

`connect` then deletes the previous token on its server (`client::retire`) and answers `old_token` when it couldn't.

#### `disconnect`

- Any failure to delete the token on the server, except a 401, changes nothing.
- With `local_only` it only deletes the token here.
- The page can't call `DELETE /devices/self` itself.
- Then the event follower starts again and finds no connection. The log follower is the page's to stop.

#### `follow_log`

- It sends the page `source`'s log as `log-lines` events. `source` is `server`, or `client`: this app's own, the newest 2000 lines in memory, `RecentLog`.
- The events come from a thread that ends when the page follows another log or leaves.
- `id` numbers the follower, and the page drops events with an older one.
- `kind` is `start`, `lines`, `lost` (tried again after 1 s, up to 30 s), or `failed`.

#### `call`

- The call is made only if `(method, path)` is in `bridge::ALLOWED`. `{}` matches one id segment, and the query is free.
- It answers `{data, notice}`, `notice` being what `Client::take_notice` says (a version difference, `X-Goldman-Warning`).
- The token never reaches the page.

#### Amazon import

The app reads the zip itself ([`services::amazon`](services.md#amazon-export)) and holds the `OrderExport` in memory, so the server gets only what was chosen. `POST /import/amazon` is not in `bridge::ALLOWED`: only these commands send it.

| Step | How |
|---|---|
| A chosen file | The page passes its bytes as the raw body of `amazon_read`, and its name, as base64 of UTF-8, in the `x-file-name` header. |
| A dropped file | Tauri's drag-and-drop handler gives the main window's drops to Rust, which keeps the path and emits `amazon-drag {kind: enter\|drop\|leave, names}`. `amazon_read_dropped` then reads the one file. The page never sees or names a path. |
| Read | Only a `.zip` of at most 256 MiB. Answers `{name, rows: [{kind, date, cents}], skipped, since}`; the product names stay in Rust. |
| `since` | From a dry run of an import of nothing. A server that refuses it can't take an export in this form, and the app says to update the server. |
| Import | `amazon_import(kinds, from, to)` sends `OrderExport::select` to `POST /import/amazon?all=true`. |
| The held export | Let go once the server has the choice, on `amazon_discard` (every way the dialog closes), on connect and disconnect, and when another file is read. A failed import keeps it for another try. |

**Commands per window.** `build.rs` lists every command (`AppManifest::commands`), so none is allowed by default; Tauri generates `allow-<command>` permissions (into `permissions/autogenerated/`, ignored by git) and each window's capability grants its own. A command added to `app.rs` must be added to `build.rs` and to a capability, or the page's `invoke` is refused.

Errors reach the page as `UiError {kind, message, status, code}`: `not_connected`, `api` (the server's status and code), `unreachable`, `refused` (a call not in `ALLOWED`), `invalid`, `config`.

### Keybindings

Defined in: [`ui/keys.rs`](../../../crates/goldman/src/ui/keys.rs)

- **The list:** `COMMANDS` lists every command the UI offers (id, title, scope, default keys). The palette and the settings screen list them in that order.
- **Handlers:** `ui/js/main.js` maps the global ids to what they do. A view's commands are in the view's `commands`, and its `can(id)` says whether one applies now (to the selected row, say).
- **Scopes:** a command whose scope is a view only works there.
- **Conflicts:** only commands whose scopes overlap can conflict: the same keys, or one the first stroke of the other's chord.
- **Writing keys:** `parse_keys` writes keys one way (modifiers `Ctrl+Alt+Shift+Meta` in that order, letters in capitals, Shift implied by other characters, named keys such as `ArrowUp`). `ui/js/keys.js` (`strokeOf`) writes key presses the same way, so the two compare as text.
- **The file:** `Keymap::parse` reads `keybindings.toml` (quoted dotted names or tables), keeps what it can use, and reports the rest as warnings.

## Behavior and guarantees

### UI-B001: The main window can only make allowed API calls

Others are `refused` and nothing is sent. Test: `makes_only_the_calls_the_ui_needs` in [`unit/ui/bridge.rs`](../../../crates/goldman/tests/unit/ui/bridge.rs).

### UI-B002: The main window can list and remove Items but not link them

Test: `lists_and_removes_banks_but_links_only_through_the_link_flow`.

### UI-B003: A token the server refuses is not saved

Test: `a_refused_token_saves_nothing`.

### UI-B004: A bad binding is refused and nothing is written

Test: `a_bad_binding_is_refused_and_nothing_is_written`.

### UI-B005: Every theme sets every colour token

Tests: `every_theme_sets_every_token`, `no_rule_outside_the_palettes_names_a_theme` in [`guard.rs`](../../../crates/goldman/tests/guard.rs).

### UI-B006: Disconnect changes nothing unless the server deletes the token or says it doesn't know it

Only `local_only`, which the page offers after a refusal and a typed confirmation, forgets it anyway. Tests: `disconnecting` in [`unit/ui/bridge.rs`](../../../crates/goldman/tests/unit/ui/bridge.rs).

### UI-B007: A token replaced while the app runs is picked up

`goldman connect` deletes the app's token. A call refused with 401 is made once more if the saved token has changed. Tests: `a_token_replaced_from_outside`.

### UI-B008: About shows the repository's own license and changelog

`build.rs` builds in the crate's `LICENSE` and `CHANGELOG.md`, which are links to the root's, so the published crate has them too. About lists only the dated releases of the changelog, not `[Unreleased]`. Tests: `documents::are_the_repositorys_license_and_changelog` in [`unit/ui/bridge.rs`](../../../crates/goldman/tests/unit/ui/bridge.rs), and `releases` and the repository's changelog in [`js/about.test.mjs`](../../../crates/goldman/tests/js/about.test.mjs).

### UI-B009: An Amazon import sends the server only what was chosen

The server never gets the zip or the rows left out, and an import that brings no answer can be tried again with the same selection. Tests: [`unit/ui/import.rs`](../../../crates/goldman/tests/unit/ui/import.rs).

### UI-B010: About is worked from the keyboard

C shows or hides the changelog, L the license, and O opens the project's page. While a text is shown, Up, Down, Home, and End move through the releases or scroll the license, and Page Up and Page Down scroll the text. The keys work from anywhere in the dialog, ignore Ctrl, Alt, Meta, and Shift, and are listed at its foot (`aboutHints`). ESC closes it. Test: `aboutHints` in [`js/about.test.mjs`](../../../crates/goldman/tests/js/about.test.mjs); the keys themselves are tested by hand.

### UI-B011: Every theme's colours meet WCAG 2.2 AA contrast

Text is at least 4.5:1, and edges, icons, focus, and selection marks at least 3:1. Test: `every_theme_has_enough_contrast` in [`guard.rs`](../../../crates/goldman/tests/guard.rs), over the pairs listed there. It can't tell that a rule in `app.css` uses a mark's token for text, and a pair not listed isn't checked.

### UI-B012: A message that must be read or used stays until closed

An error, a warning, or a toast with a button has no timeout (`toastDuration` in `js/dom.js`), and every toast is listed, each reachable by Tab and by a screen reader. Disconnecting and connecting close them, so that no button acts on another server. Tests: `toastDuration` in [`js/dom.test.mjs`](../../../crates/goldman/tests/js/dom.test.mjs); listing, reach, and closing are checked by hand.

### UI-B013: A redraw keeps the keyboard focus

After `render`, focus that was inside the element is on the same control (by `id`, else `data-focus`), and focus is never taken from where a view has put it since. A control gone from a list gives it to the same control of the list's first item; with no list or an empty one, it goes to the page's heading, or the dialog's. Tests: `focusMatch` and `render` in [`js/dom.test.mjs`](../../../crates/goldman/tests/js/dom.test.mjs).

### UI-B014: A table row is read whole

A row of a `Table` is named "Column value, …" (no colons, which Orca reads aloud) for its shown columns, in order, with what the tooltip of its `data-row-tip` cell says (one per table). Fixed columns, such as buttons, are left out. Tests: `spokenText` and `rowName` in [`js/table.test.mjs`](../../../crates/goldman/tests/js/table.test.mjs). What Orca says of it is checked by hand.

## How it works

### Window and security

**The main window never touches the network.** Two policies apply to `index.html`, and a load must pass both:

| Policy | Notes |
|---|---|
| The Content Security Policy in `tauri.conf.json` | Loosened for the [Link window](#link-window) |
| A `<meta>` policy in `index.html` | Allows only the app's own files and Tauri's IPC (`connect-src ipc: http://ipc.localhost`), no inline script or style, and no frames |

- Tauri's `freezePrototype` is off, because Plaid's script assigns to built-in prototypes. `index.html` loads `js/freeze.js` (`Object.freeze(Object.prototype)`) first instead.
- A refused load is logged (`securitypolicyviolation`, in `js/tauri.js`).
- The main window may open no other window (`on_new_window` denies).
- Commands go to `ui::bridge::Bridge`.

**The title bar** is the page's own:

- The main window has `.decorations(false)`.
- `js/titlebar.js` draws minimize, maximize, and close (in Windows' or Linux's style).
- The elements marked `data-tauri-drag-region` in `index.html` drag the window.
- `capabilities/main.json` grants the `core:window:*` permissions these need.

`js/glide.js` slides the scroll for Page Up and Page Down.

### Link window

**The Link window** (`link.html`, `js/link.js`, `ui::link::LinkFlow`) runs Plaid's script, which must come from Plaid's CDN (`https://cdn.plaid.com/link/v2/stable/link-initialize.js`), so it is a window apart from the one that holds the app.

- Its capability (`capabilities/link.json`) allows only `link_start`, `link_succeeded`, `link_choose`, `link_exited`, and `log`. It can't `call` the API.
- The global CSP allows that script, Plaid's frame (`frame-src https://cdn.plaid.com`), its API origins, and inline styles, which Plaid's script needs.
- Plaid opens an OAuth bank's login with `window.open`. `on_new_window` makes that an `oauth-N` window with no capability.

The flow is all in Rust, so the link token, the public token, and the Link metadata never pass through the main window:

1. `link_start` gives the page the token and the theme. The page loads Plaid's script and opens Link.
2. Plaid's `onSuccess` calls `link_succeeded(publicToken, metadata)`.
   - In update mode that is `POST /link/update-done`.
   - Otherwise it is `POST /link/duplicates`.
   - With no duplicates, `POST /link/exchange`.
   - With some, the page asks (`Step::Ask`), and `link_choose` replaces them (`exchange` with `replaces`), fixes the old Item instead (a new update-mode token, `Step::Reopen`), or cancels.
3. `onExit` calls `link_exited(error?)`. Closing the window cancels too.

Each ends with `link-finished {kind, message, warnings}` to the main window, which toasts it and reloads Institutions and the status.

`bridge::ALLOWED` holds only `GET /link/items`, `GET /link/status`, and `DELETE /link/items/{}` of the `/link` endpoints, so the main window can list and remove Items but not link them. `tests/unit/ui/link.rs` drives `LinkFlow` against the real router and a fake Plaid.

### Live updates

`app::follow` runs a thread (`goldman-events`) that opens `GET /events`. It emits `server-event {name}` for each event, and `connection {state}`:

| `state` | When |
|---|---|
| `live` | On `hello` |
| `lost` | The stream fails; retried after 1 s, doubling to 30 s |
| `none` | Without a connection |

- A new connection or a disconnect bumps a generation counter, and the old follower ends its stream at the next line, keep-alives included.
- `follow` records `connecting` before the new thread starts, and the page reads the state with `connection` rather than assume it, so a stream that is live at once isn't shown as connecting.
- On each `hello` the bridge asks `GET /about` (`learn`), which records this device's name and the server's version.
- The page reloads the view on screen (once per burst of events, after 250 ms) and the sidebar's counts (`GET /status`).

### Frontend shell

The frontend is plain HTML, CSS, and ES modules, no build step.

| File | Holds |
|---|---|
| `index.html` | The shell: sidebar, top bar, palette dialog, toaster |
| `js/main.js` | The app state, the router, the commands, and the banners |
| `js/views/` | The views |

Each view has `mount(root, app, options)`, and optionally:

- `refresh()`: called on Refresh, and after a burst of server events unless the view has `onServerEvent(name)`;
- `focus()` and `unmount()`;
- `connectionChanged()`: called when the event stream's state changes, after the sidebar and banners are redrawn (System redraws its Client card);
- `commands` (id → `(view) => …`) and `can(id)`.

State:

- Views keep their state between visits (the Transactions filters, the Analytics tab).
- The period is one for Budgets and Analytics, in `js/period.js` (`shown`, `periodHead`, `bindPeriodHead`, `stepPeriod`).
- `app.go("transactions", {filters})` opens Transactions with filters.

### Shared frontend pieces

- `js/overview.js` (`overview`: the Budgets view's Overview card; `sums` is its arithmetic, in cents)
- `js/table.js` (`Table`):
  - Sorting by column: a heading click cycles; from the keyboard Tab reaches one heading, Left and Right move along them, and Enter sorts. `drawn` is called after each draw.
  - One selected row moved by the arrow keys, Enter for the row's main action. Right and Left open and close a row that has a `data-expand` button.
  - The table is a `grid`, which makes Orca pass the arrow keys on to the page (with `role="table"` it reads cell by cell and keeps them), and each row is named with its cells: [UI-B014](#ui-b014-a-table-row-is-read-whole). A view that changes a cell already drawn calls `describe` on it.
  - With `reorderable` and a `storageKey` its columns can be moved and hidden (a column marked `hiddenByDefault` starts hidden), saved through `js/prefs.js`.
  - With `stickyHeader` its headings stay in view, provided no element between the table and `#view` scrolls.
  - With `multiSelect` a checkbox leads each row, and rows are *checked* apart from the one *selected* row, which stays the keyboard cursor and keeps `aria-selected`.
  - Keys for checking: Space, Ctrl/Shift+click, Shift with the moving keys, Ctrl+A, Escape.
  - A row's box that changes without its click being heard (`change`) sets `checked` to what it shows, so a ticked box is always counted.
  - `checked` holds keys, `checkRange` runs from `anchorKey`, `setRows` drops the keys of rows gone, `check(rows)` hears every change, and a live region says "N selected".
  - Transactions uses all of these, Categories only `stickyHeader`, under a `.sticky-bar` that sets `--table-top`.
- `js/tooltip.js` (every tooltip shows at once, on hover or keyboard focus: views write a plain `title`, and `titleTooltips`, called once at start, shows it instead of the browser's delayed one; use `setTip` to change the text of an element already on the page; `tooltips` gives formatted ones). A tooltip can be pointed at, and Escape hides it, without taking the Escape from anything else. A focused row shows the tip of its cell marked `data-row-tip`, one per table, so that a row has no tab stop of its own; clicks pass through that one, which covers the next row. Elsewhere an element whose `title` says more than its text is given `tabindex="0"`. Not yet: the Today marks on budget and spending bars, and the lines of a stacked Source cell
- `js/spinner.js` (`spinner`, `waiting`, `pageLoader`: LDRS's Dot Spinner, the one loading animation, from icon size in buttons and toasts to the page loader `app.go` shows; it animates only transforms and opacity, so it keeps moving while the page is built)
- `js/transition.js` (`fadeOut` and `fadeIn`: the fade between pages, see [Assets and transitions](#assets-and-transitions))
- `js/scrolling.js` (marks what casts the shadow at the top of the page; the card titles stick by CSS, so a `.card` clips with `overflow: clip`, never `hidden`, which would make it the scroller)
- `js/dom.js`:
  - `render`: draws markup into an element and keeps the focus: [UI-B013](#ui-b013-a-redraw-keeps-the-keyboard-focus). A control without an `id` that a redraw draws again needs a `data-focus` key, written `control:item` for one in a list.
  - `announce`: says a text to screen readers, through the page's live region in `index.html`, or under a modal dialog through the dialog's `.announcer`, since the page's is inert then. Views use it for result counts, "no match", and loading.
  - `toast`: see [UI-B012](#ui-b012-a-message-that-must-be-read-or-used-stays-until-closed). It undoes Basecoat's `inert` on the toasts behind the front one, as `app.css` lists them rather than piles them, and overrides `contains` on a toast's content so that Basecoat doesn't move the focus off it. Check both after a Basecoat upgrade.
- The sidebar under 48rem wide, which large system text reaches: `app.css` keeps it beside the page, without Basecoat's scrim, and `main.js` shows it as the rail until the toggle asks for it (`narrowOpen`, not saved). Under 22rem high the whole sidebar scrolls, not only its list of pages. So that every control stays reachable (2x text in the smallest window), `app.css` also wraps segmented controls and page headings under 48rem wide, lets a dialog scroll under 35rem high, and under 22rem high stops headings and toolbars sticking.
- `js/slide.js` (`slide`: the sidebar's slide lays the page out once, in its new place, and moves it there with a transform; never animate a width or margin that the page depends on, which is a layout at every frame)
- `js/row-window.js` (`RowWindow`, used by `Table` for more than 60 rows):
  - Only the rows on screen and 8 on either side are in the page, between two bodies of empty room, because every element on the page costs time at each layout and restyle, even when a dialog opens over it.
  - So look rows up in `table.order`, never in the DOM, and expect a row's element to come and go.
  - Rows with the longest texts stay in the table without height so that the columns keep their widths.
- `js/results.js`:
  - `resultTable`: compact read-only tables.
  - `compactTable`: the same, only as wide as its content, centered, with tight rows.
  - A table may give a row a class and a tooltip with `row`.
  - `statTiles`: values side by side in tiles, or a `wide` one across them.
  - `parseSyncSummary` turns a sync's one-line message into the rows of `syncResultTable` for job runs recorded before the server kept the numbers.
- `js/list-card.js` (what the command palette and the picker do alike: Page Up and Page Down with a glide, the keys listed at the foot, starting from the top, and announcing how many results what is typed leaves; Basecoat's command component does the arrows, Home, End, and Enter. About lists its keys with the same `keyHints`)
- `js/picker.js` (the `#picker` command dialog: `choose`, a filterable list resolving with the value picked or null; `checklist`, a list that stays open while its items are checked, unchecked, and reordered, with Shift+Up and Shift+Down or each item's up and down buttons, which is how columns are arranged. The buttons are beside the `option`, not in it, and are not tab stops)
- `js/schedule.js` (the schedule's wording and the dialog that changes it)
- `js/about.js` (`showAbout`: the About dialog, in the palette's frame):
  - Its facts come from the bridge's state (the commit among them being `GOLDMAN_BUILD`, which `build.rs` takes from git, or `unknown`), from `details` (web engine, operating system, architecture), and from `Intl` (locale).
  - The changelog and the license come from `documents`. It reads the changelog's `## [version] - date` and `###` headings and `-` bullets, and of inline Markdown only code, bold, and links (shown as their text).
  - Its link calls `open_repository`, which takes no address and opens the package's `repository` through `system::browser`.
  - Its keys are its own, not commands, so they can't be rebound: [UI-B010](#ui-b010-about-is-worked-from-the-keyboard).
- `js/form.js` (`form`: a Basecoat dialog whose `save` runs with the dialog open, so a refusal from the server is shown in it):
  - A refusal is tied to the field (`aria-invalid`, `aria-describedby`) where the form has only one that is typed in. A `required` field left empty is named before `save`.
  - The refusal shows after the fields, or, with `errorFirst`, as a red "Error" box directly under the title, which every dialog but Change the schedule asks for.
  - A dialog with no inputs focuses its submit button, or its cancel button with `preferCancel`, which also makes cancel the filled, last button.
  - `cancel` takes a label, or `false` for none.
  - `confirmWord` adds an input and keeps submit off until the word is typed.
  - `holdOpen` keeps the dialog open while `save` runs.
  - `check`, run before `save`, keeps the dialog open for a form that says what is wrong beside its fields.
  - A `save` that returns `keepOpen(value)` leaves the dialog open, finished, and closing it resolves with `value`.
  - `init` gets the dialog, `showError` for the failed requests of its own, and `setReady`, which keeps submit off while it is false.
- `js/disconnect.js` (`disconnect`: checks the server with `GET /about`, then the confirmations, or the refusal and **Disconnect anyway**; `leftoverDialog`: the old token that `connect` couldn't delete)
- `js/copy.js` (`copyText`, which toasts success or failure; `copyButton`, `commandBlock`, and the `onCopyClick` handler for them)
- `js/amazon-import.js` (`amazonImport`: the Import button's **Amazon orders** dialog: drop or choose, summary and timeline, import, result; the timeline step has a set size, so that its figures and alerts don't change it, and the others are as tall as they need) and `js/amazon-data.js` (its sums, date ranges, and timeline buckets, pure)
- `js/alert.js` (`alertBox`: a red, yellow, or blue box for an error, a warning, or a notice, with an optional short title)
- `js/rule-dialog.js` (`ruleDialog`: the add-or-edit rule dialog, which the Rules view and Transactions' **Create rule…** share):
  - It builds a rule's `when` as cards of conditions.
  - As the user types, it checks a regex and tests a sample through `POST /rules/test` and previews the draft through `POST /rules/preview`.
  - What is wrong with a field shows beside it, a failed request as the dialog's error.
- `js/rules.js` (how a rule reads: `whenText`, `whenList`, `previewText`, `countTiles`, `isPlaidRule`; `offerApply` and `applyRule` run a saved rule over existing transactions; `bridge::ALLOWED` holds every rules endpoint but `POST /rules/init`; it also holds `POST /categories/init`, for the empty Categories page)
- `js/chart.js`:
  - `chart`: Chart.js through Basecoat's chart helper, `vendor/basecoat/chart.min.js`, which takes the theme's `--chart-N` colours and redraws on a theme change.
  - Every chart needs a `label`, its accessible name; `chart` throws without one. A zooming chart has `role="application"` (it takes the arrow keys), any other `role="img"`.
  - With `table`, the card's heading gets the Chart/Table switch and the chart's `rows` and `series` are also a table, which `keep` can narrow (`refreshTable` fills it again) and `shown` hears about (Balances narrows it to the days in view and hides the zoom buttons). Which charts show as tables is kept in memory while the app runs, and saved nowhere.
  - A series marked `striped` is filled with stripes of the card's colour. Where series are told apart in CSS (Overview bars, Analytics split, import kinds), `app.css` adds the stripes and dots: no series differs by colour alone.
  - The tooltips of `chart.min.js` are hidden by Chart.js as the pointer leaves the canvas; `hoverableTip` keeps one open while the pointer is on it and places it above the marks where there is room, so that it doesn't take a click meant for one. Esc closes it.
  - `timeline` places rows by date on a linear day axis, since no Chart.js date adapter is vendored.
  - `zoom` takes a `ChartZoom` from `js/zoom.js`, which holds the window of days and dollars shown and the wheel, drag, and arrow-key handling, and which Balances keeps between visits.
  - `clearCharts` destroys them, with their tooltips, before a redraw or when the view unmounts.
  - `sparkline`: inline SVG, named by its label and every value.
  - `viewSwitch`, `dataTable`: the switch and the table, which `amazon-import.js` uses for its timeline too.

Analytics has several tables per tab; the one that last had the focus is the one its row commands act on.

The server works out every figure the views show (`/analytics` and `/balances` carry the derived ones too), so the JavaScript only adds cents for totals and never rounds money. The Amazon import dialog counts and adds the export's rows the same way (`js/amazon-data.js`).

### Rendering rules

- **Escaping:** `js/dom.js`'s `html` tagged template escapes every interpolated value. Markup passes through only as `raw(...)` (icons, fragments built with `html`).
- **No `style` attributes:** the CSP refuses them, so markup gives sizes as `data-width` and `data-left` (percentages), which `render` sets through the DOM.
- **Inherited custom properties:** never change one on `<body>` or a page while something moves, because it restyles every element under it (250 to 500 ms with 500 transactions). Set it on the element that uses it, or set the plain property.
- **Styles:** Basecoat's Nova components (`.btn`, `.card`, `.table`, `.alert`, `.badge`, `.kbd`, the sidebar, the command dialog, toasts) plus `app.css`. Colours use Basecoat's tokens.

### Themes

The three themes are classes on `<html>`, exactly one of `day`, `dusk`, `night`. It is a class, not a `data-` attribute, because Basecoat's chart helper redraws only when `class` changes.

| File | Holds |
|---|---|
| `ui/themes.css` | The palettes (`:root` is day, `html.night` the former dark values, `html.dusk` new), loaded after Basecoat and before `app.css` |
| `js/theme.js` | What applies them |

- The *choice* (`day|dusk|night|auto|system`, saved) gives the *theme* through the pure `themeFor`.
- `auto` re-checks the clock on a timer (`nextBoundary`) and on `visibilitychange`.
- Dusk and night also get `html.dark`, which stays only as Basecoat's flag for its own dark component rules (the vendored CSS keys on it and is never edited).
- goldman's own CSS never names a theme class, only tokens (`--sticky-shadow`, `--link-hue`, `--gold`, …).
- The picker is in the sidebar footer (`themePicker` in `main.js`), the auto hours in Settings. `app.setTheme` saves the choice and redraws both.

Contrast ([UI-B011](#ui-b011-every-themes-colours-meet-wcag-22-aa-contrast)):

- `--gold`, `--ok`, and `--warn` colour marks (edges, icons, bars, dots); words use `--gold-text`, `--ok-text`, and `--warn-text`. `--destructive-text` is for red words on a red tint.
- Keyboard focus is a 2px solid `--ring` outline, and the chosen segment, tab, menu item, and table row are outlined too.
- A tint under words (link pills, destructive buttons) is mixed into `--card`, so that a selected row behind it doesn't lower the contrast.

Adding to the themes:

- **A token:** define it in all three palettes.
- **A theme:** add a class block that sets every token, a name in `THEMES`/`APPLIED`, a label in the picker and Settings, and its palette in the lists `every_theme_has_enough_contrast` checks.

The guard tests in `tests/guard.rs` (`every_theme_sets_every_token`, `no_rule_outside_the_palettes_names_a_theme`) fail when a palette lacks a token Basecoat's dark or light set has, or `app.css` names a theme.

### Assets and transitions

- Vendored files are pinned with their hashes in `ui/vendor/README.md`.
- The icon is `icons/icon.svg` (a ledger table in a clockwise arrow, gold on a rounded square of the night theme's black), rasterized by `scripts/draw-icon.py` into `icon.png` and `icon.ico` (rerun it after changing the design).
- `ui/icon.svg` is the same logo without the square, in thinner lines, cropped to the ring so that it fills its box. The app paints it through a CSS mask (`.logo`), gold beside the name (the sidebar and System).

`app.go` fades the old page out (40 ms), mounts the new one, and fades it in (80 ms) with `js/transition.js`: the two are never on screen together.

- Only the opacity of `#view` is animated.
- A page that takes more than 200 ms (`LOADER_AFTER`) shows the loader first and fades in once mounted.
- With reduced motion, or a window that isn't visible, nothing fades.
- Don't use the View Transitions API for it: it fades two pictures over each other, and WebKitGTK flashes when it swaps them.

A new scrolling element goes in the scrollbar rule near the top of `app.css` (a rule for every element would slow the sidebar's slide).

### Data and pages

The bridge calls `Client::answer`, which gives each answer its own notices, as pages make several calls at once.

**System:**

- What is added to a value is a tag or a chip from `withTags(value, ...tags)`: a data point, not a sentence.
- An error gets a row of its own.

**Transactions:**

- It asks for the newest 100, then for all (`loadRest`), as `GET /transactions` answers only 500 without a `limit`.
- Its arrangement of columns is saved under `table.transactions.v2`: a new default order needs a new name, or saved arrangements keep the old one.
- Its narrow layouts ask the width of `#view`, not of the results: a size container can't grow with what it holds, and a table wider than the window (hidden columns shown, long names) must widen the page so that `#view` scrolls sideways under the bar.

## Data and state

The server's URL and fingerprint, the theme, and the auto hours are in `config.toml`; the token is in `client-token`, what the server said about it in `client-about.json`, and keys in `keybindings.toml`, all beside it; layout choices are in the webview's `localStorage` (`js/prefs.js`). The Amazon export read last is held in memory only, until the server has the selection or the dialog closes.

## Failure, security, and observability

The device token never reaches the page. A refused load and JavaScript errors go to the app's log.

## Dependencies

- [client](client.md), [config](config.md), [system](system.md), `mdns`, `logging`, `error`, `protocol` (Link result types)
- [services](services.md) (`amazon`: reading the export) and [domain](domain.md) (`orders`: the export and choosing from it)
- `tauri` (feature `ui`), and the vendored Basecoat, Chart.js, Geist, Lucide, and LDRS files

## Testing

### Test seams

`Bridge` over `Remote` and `Fs`; `LinkFlow`.

### Required scenarios

| Tests | Cover |
|---|---|
| `tests/unit/ui/`, the bridge over `RouterRemote` and `MemFs` | State, connect, the allow-list, API errors, the event stream, theme and keybinding files |
| `tests/unit/ui/import.rs` | Reading a chosen or dropped export, and sending the choice |
| `tests/unit/ui/`, `keys` | Writing keys, the defaults, the file, conflicts, keys shared between views |
| `tests/unit/cli/ui.rs` | `goldman ui` and bare `goldman` |

`every_theme_has_enough_contrast` in `tests/guard.rs` checks the colors (UI-B011). `tests/js/` covers the page's parsing and wording logic, the focus kept across redraws, and rows' spoken names and keys. What a screen reader says is checked by hand with the [checklist](../../developer-guide/screen-reader-checklist.md). The window itself has no automated tests in CI. Check it by hand on Linux and Windows.
