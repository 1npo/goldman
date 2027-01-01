# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.42.0] - 2027-01-01

### Added

- An accessibility page in the user guide says what the desktop app does and what is untested.
- In the desktop app, a **Chart** / **Table** switch shows the values behind the weekday, day-of-month, net worth, and Amazon import charts. The net worth table holds the readings the chart shows.
- A budget close to its limit is marked **▲ Near**, not only by the color of its bar.
- On Transactions and Institutions, **→** opens the selected row and **←** closes it.
- **Columns** has an up and a down arrow on each column, so a column moves with single clicks.

### Changed

- `LICENSE` names the copyright holder and year, and the downloads and packages no longer include `NOTICE`.
- The desktop app's colors have more contrast (WCAG 2.2 AA): darker accents and field edges by day, lighter field edges at dusk and night, a solid grey focus ring, and an outline around the chosen tab, menu item, and table row.
- Chart series that differed only by color also have stripes or dots.

### Fixed

- In the desktop app, errors, warnings, and messages with a button (**Undo**, **Re-categorize…**) stay until you close them instead of timing out, and every message is listed, none behind another.
- Screen readers hear how many results a search or filter leaves and what is loading, get names for the lists and the window, and hear which budget category a row is under.
- A refusal from the server, or a required field left empty, is marked on the field it is about.
- **Tab** reaches the minimize, maximize, and close buttons.
- The keyboard focus stays where it was when a page redraws, as after changing the period or a shortcut.
- Screen readers move through a table's rows with the arrow keys and read each row whole, each value with its column's name.
- What only pointing showed is reachable from the keyboard: the selected row shows its tooltip, and **Tab** reaches the tooltips of System. Tooltips can be pointed at, and **Escape** hides them.
- The arrow keys move along all the theme buttons, not only one step.
- A rule's count of matches keeps its tooltip when the table is redrawn.
- **Back** on Connect keeps the address you typed, and the search for servers no longer takes the focus when it ends.
- The **Reconnecting** dot stops pulsing after a few seconds, and doesn't pulse with reduced motion.
- With large system text the desktop app stays usable: the sidebar shows as its bar of icons, where it used to cover the page and dim it. Toolbars and rows of buttons wrap, dialogs scroll, and in a very short window headings scroll away with the page, so every control can be reached.
- Charts have names for screen readers, small trend lines read out their values, and chart tooltips stay while the pointer is on them and close with Esc. The amounts in the bars at the top of Budgets can be reached with Tab. The keyboard also reaches why a Balances range is disabled and, on the selected recurring charge, what it went up from.

## [0.41.0] - 2026-12-31

### Added

- About works from the keyboard: **C** changelog, **L** license, **O** project page, and the arrow, page, Home, and End keys move through what is open. The keys are listed at its foot.

### Changed

- The desktop icon is the gold logo on a black rounded square, in heavier lines.
- goldman is licensed under Apache 2.0 instead of MIT. Earlier releases stay under MIT.

### Fixed

- On Transactions, a ticked row is counted on **Actions** and listed in its menu even when the click on its box was missed.

## [0.40.0] - 2026-12-30

### Added

- About shows the API version, web engine, platform, and locale beside the version and build, and you can read the changelog, release by release, and the license in it.
- The desktop app imports Amazon orders: **Import** → **Amazon orders** on Transactions takes `Your Orders.zip`, shows what is in it, and imports the kinds and dates you choose.
- Balances shows how many accounts **Assets** and **Liabilities** each come from.

### Changed

- Importing Amazon orders reads the zip on your computer and sends the server only the orders in it, so **update the server and every client that imports together**. A mismatch is refused and nothing is imported.
- The logo and app icon are new: a ledger table inside a clockwise arrow, in the same colors as before.
- The user and developer guides are each a shorter main guide, with the longer topics on their own pages in `docs/user-guide/` and `docs/developer-guide/`, and dense text across the docs is broken into lists and tables.
- SQLite is built without its memory statistics, so database connections used at the same time no longer wait on each other to allocate memory.
- Releases are built while the tests run, so they are published sooner.

## [0.39.2] - 2026-12-30

### Changed

- The System page says "Needs a category" where it said "Uncategorized", and a budget category's menu says "set a budget" where it said "set a cap". Analytics, the alerts view, the keyboard shortcut list, `budget` help text and two error messages say "budget" instead of "cap" too.
- On the command line, budget tables head the amount `BUDGET` instead of `CAP`, and categorizing reports `Categorized N: … need a category` instead of `Classified N: … queued for review`.
- Release notes name the code that every part shares, such as settings, when it changes.

### Fixed

- A database upgrade that fails now leaves the database as it was, so trying again no longer overwrites the copy of the original in `backups/`.
- Revoking a device's token also ends the log and event streams it already has open.

## [0.39.1] - 2026-12-30

### Changed

- The actions for checked transactions are in one Actions menu, so checking a row no longer squeezes the search box or moves the table.

### Fixed

- The Connected clients table spaces its columns evenly and stays readable in a narrow window.

## [0.39.0] - 2026-12-29

### Added

- Rules can combine several conditions with "and" and "or", add "not contains" and "not exact", and match on the amount; `rules add --and/--or`, `rules edit --when` and `rules test --amount/--account/--pfc` are new.
- Disconnect from the server, which deletes this device's token there; connecting to another server also deletes the old token.
- Re-categorize can use rules, the decision model or both over a range of days, and shows what will change before running.
- Budgets has a Transactions column counting payments, and System can copy paths, addresses, versions and the fingerprint.

### Changed

- **Breaking:** the API is now version 2 (`/api/v2`), and rules are sent and returned as `when`; `POST /rules/test` replaces `GET /rules/test`. Update the server and clients together.
- Opening an existing database upgrades it to schema 12, after copying it to `backups/pre-v12-<name>`.
- Transactions has a new default column order (saved column arrangements reset once), and the row menu is gone in favor of buttons for checked rows.
- Tables are sorted by their headings; several pages have new wording and layout.

### Fixed

- Linking a removed bank again no longer counts its transactions twice, and keeps the categories and links you set.
- A server that moved to a new address has the old token deleted through it, `rules add` takes amounts below zero, and clicking rows in long tables works again.
- The Client card, the Connect search, the categories row menu and the sidebar's connection label show the right state.

## [0.38.0] - 2026-12-29

### Added

- An About dialog (`G A`) with the version, commit, author and license.

### Changed

- Jev is called the "decision model" wherever you read about it; `--source jev` still works as an alias of `--source model`.
- A budget's "Amount" is now its "Allocation", and System and Settings are under Configuration in the sidebar.
- The relay answers 503 when it can't get a key from Plaid, so Plaid retries instead of losing the webhook.

### Fixed

- The server never replaces an existing certificate it can't use; it stops and says why.

### Security

- The scheduled backup creates `backups/` readable by you only.

## [0.37.7] - 2026-12-28

### Changed

- Page Up and Page Down scroll every page smoothly instead of moving a table's selection.

## [0.37.6] - 2026-12-27

### Fixed

- Linux has its own window buttons, and Connected clients fits a narrow window.

## [0.37.5] - 2026-12-27

### Changed

- The app draws its own title bar, and Page Up and Page Down move through the command palette.

### Fixed

- System's frozen section titles no longer leave card outlines showing.

## [0.37.4] - 2026-12-27

### Changed

- Settings is in the sidebar's Setup group, and System is the first of its bottom buttons.

## [0.37.3] - 2026-12-27

### Changed

- Escape closes notices, System is `G S`, Settings is only `Ctrl+,`, and scrollbars always show.

### Fixed

- Banners no longer disappear and return, or make a scrolled page jump.

## [0.37.2] - 2026-12-27

### Changed

- The sidebar shows the connection under the app's name, and page changes are quicker.

### Fixed

- A page scrolled to its end no longer jumps when banners are redrawn.

## [0.37.1] - 2026-12-27

### Changed

- Transactions shows every transaction, loading the newest 500 first.
- A sync that a client asks for is in the server's log.

### Fixed

- Page changes no longer draw both pages over each other.

## [0.37.0] - 2026-12-27

### Added

- System follows the server's and the app's logs live and changes the schedule.

### Changed

- Long tables, the sidebar and the command palette are much faster.

## [0.36.0] - 2026-12-27

### Added

- A System page, in place of About, with server and client details, connected clients, jobs, health checks, logs and configuration.
- Early deposits are a setting (2 weekdays by default) instead of a fixed four days.

### Changed

- The sidebar's pages are grouped, and pages cross-fade.

## [0.35.1] - 2026-12-27

### Fixed

- Collapsing the sidebar no longer freezes the app.

## [0.35.0] - 2026-12-27

### Changed

- The sidebar slides, tooltips show at once, and Settings lists upcoming paydays.

## [0.34.0] - 2026-12-27

### Added

- Budgets opens with an Overview of income, spending and what remains.
- A Paydays setting: paychecks count on their payday, not the day the bank posts them.

### Fixed

- Interest in a contribution category adds to contributions instead of subtracting.

## [0.33.0] - 2026-12-26

### Added

- Link a refund to its purchase, so it counts under the purchase's category and month.

### Changed

- Budgets is monthly and shows expected and received income, contributions and what is unallocated.
- A contribution category's budget is a target: it sends no alerts and counts as saved.

## [0.32.1] - 2026-12-26

### Changed

- The sidebar is reordered, and the auto theme hours show only when Auto is chosen.

## [0.32.0] - 2026-12-26

### Added

- First-time merchants have their own Analytics tab.

### Changed

- Banks is now Institutions, with Fix login and Remove on each row.
- The sidebar collapses to a rail of icons, and the window title and sidebar show the version.
- Budgets, Transactions, Analytics, Balances and Settings have new layouts that fit narrower windows.

### Removed

- The "Nx typical" anomaly and the projection card are gone.

## [0.31.0] - 2026-12-20

### Added

- Re-categorize shows progress and can run over only the checked transactions (`Shift+C`).

### Changed

- The decision model categorizes many transactions at once, within its rate limits.
- The sidebar is reordered and the logo is new.

## [0.30.0] - 2026-12-20

### Added

- Re-categorize transactions from the app, with a preview and `reclassify --dry-run`.

### Fixed

- A repeated categorization where the decision model fails keeps the transaction's category.

## [0.29.0] - 2026-12-20

### Added

- A Rules page, and `goldman rules edit`, `delete` and `apply`, with a preview of what a rule matches.

## [0.28.0] - 2026-12-20

### Added

- Check many transactions and set their category at once, with undo; `goldman categorize` takes several ids.

## [0.27.0] - 2026-12-20

### Changed

- The About page is redesigned.

## [0.26.0] - 2026-12-20

### Added

- Keys for the next and previous page, and key hints in the sidebar.

## [0.25.0] - 2026-12-20

### Added

- Day, dusk, night, auto and system themes, with a picker in the sidebar.

## [0.24.0] - 2026-12-20

### Fixed

- Sorting, slow dialogs and layout problems across the app.

## [0.23.0] - 2026-12-20

### Added

- A Categories page, and restoring archived categories from the app and CLI.
- `goldman server fingerprint`, and zoom on the net worth chart.

### Changed

- The Transactions page is redesigned, with a filter panel, more filters and movable columns.

### Fixed

- The sidebar no longer closes on every click, and a stop signal sent at start-up is handled.

## [0.22.0] - 2026-12-17

### Added

- A desktop app (`goldman ui`) with Budgets, Transactions, Analytics, Balances, Alerts and bank linking.
- Release downloads: a Debian package, a Linux archive and a Windows zip, each with or without the app.

## [0.21.1] - 2026-12-16

### Fixed

- `goldman schedule set` can write the server's config under its systemd unit.

## [0.21.0] - 2026-12-16

### Added

- `goldman server`, an HTTPS server with device tokens that runs the scheduled jobs and receives webhooks, and `goldman connect`.
- `goldman jobs`, `goldman logs` and `goldman schedule`, and Windows support for the client.

### Changed

- **Breaking:** goldman is rewritten in Rust; commands now run against a server you connect to.

### Removed

- **Breaking:** the Python build, its terminal UI and its systemd timers.

## [0.20.0] - 2026-12-06

### Changed

- **Breaking:** `budget categories` is now `budget category list`, and adding a budget category no longer creates a transaction category unless you ask.

## [0.19.0] - 2026-12-06

### Changed

- The decision model's most probable category is always used, unless a rule matches.

### Removed

- **Breaking:** `classification.min_confidence` and review suggestions.

## [0.18.1] - 2026-12-06

### Changed

- `import amazon` shows progress.

## [0.18.0] - 2026-12-06

### Added

- Transaction categories under budget categories, and `goldman txn-category`.

## [0.17.0] - 2026-11-29

### Added

- Amazon refunds take their order's category, and digital orders are imported.

## [0.16.0] - 2026-11-29

### Added

- PayPal payments are matched to the charges that paid for them, and unlinking sticks.

## [0.15.0] - 2026-11-29

### Added

- Amazon order lines are linked to their card charges; `goldman reconcile`.

## [0.14.0] - 2026-11-29

### Added

- `goldman import amazon` imports your Amazon order history.

## [0.13.0] - 2026-11-29

### Added

- Account balances and net worth, Analytics views and sortable tables in the terminal UI.

## [0.12.3] - 2026-11-29

### Changed

- `reclassify` shows each transaction as it is classified, without other libraries' log lines.

## [0.12.2] - 2026-11-29

### Changed

- `reclassify` logs one line per transaction.

## [0.12.1] - 2026-11-29

### Added

- Debug logging of categorization.

## [0.12.0] - 2026-11-29

### Changed

- Default category names are lowercase.

## [0.11.1] - 2026-11-29

### Fixed

- `doctor` no longer reports a missing Pub/Sub grant that is there.

## [0.11.0] - 2026-11-28

### Added

- `goldman accounts`.

## [0.10.0] - 2026-11-22

### Added

- `goldman doctor`, `db backup`, `recurring`, per-category charge limits and budget editing in the terminal UI.
- Timers for nightly backups and an optional daily refresh.

## [0.9.0] - 2026-11-22

### Added

- A terminal UI for budgets, transactions and analytics.

## [0.8.0] - 2026-11-22

### Added

- `goldman listen` syncs as Plaid webhooks arrive.

## [0.7.1] - 2026-11-22

### Added

- A relay that verifies Plaid webhooks, and `items set-webhook` and `fire-webhook`.

## [0.7.0] - 2026-11-22

### Added

- Email alerts for budget thresholds and large charges.

## [0.6.0] - 2026-11-22

### Added

- Emailed daily to annual reports, with systemd timers.

## [0.5.0] - 2026-11-22

### Added

- Categorization by rules and the decision model, with a review queue.

## [0.4.1] - 2026-11-22

### Changed

- Sandbox data is kept in its own database.

## [0.4.0] - 2026-11-22

### Added

- `goldman sync` and `goldman transactions`.

## [0.3.0] - 2026-11-22

### Added

- Budgets, and `goldman budget`.

## [0.2.0] - 2026-11-22

### Added

- Configuration, `goldman link`, and Plaid tokens kept in your password store.

## [0.1.0] - 2026-11-21

### Added

- The project's first version.

[unreleased]: https://github.com/1npo/goldman/compare/v0.42.0...HEAD
[0.42.0]: https://github.com/1npo/goldman/compare/v0.41.0...v0.42.0
[0.41.0]: https://github.com/1npo/goldman/compare/v0.40.0...v0.41.0
[0.40.0]: https://github.com/1npo/goldman/compare/v0.39.2...v0.40.0
[0.39.2]: https://github.com/1npo/goldman/compare/v0.39.1...v0.39.2
[0.39.1]: https://github.com/1npo/goldman/compare/v0.39.0...v0.39.1
[0.39.0]: https://github.com/1npo/goldman/compare/v0.38.0...v0.39.0
[0.38.0]: https://github.com/1npo/goldman/compare/v0.37.7...v0.38.0
[0.37.7]: https://github.com/1npo/goldman/compare/v0.37.6...v0.37.7
[0.37.6]: https://github.com/1npo/goldman/compare/v0.37.5...v0.37.6
[0.37.5]: https://github.com/1npo/goldman/compare/v0.37.4...v0.37.5
[0.37.4]: https://github.com/1npo/goldman/compare/v0.37.3...v0.37.4
[0.37.3]: https://github.com/1npo/goldman/compare/v0.37.2...v0.37.3
[0.37.2]: https://github.com/1npo/goldman/compare/v0.37.1...v0.37.2
[0.37.1]: https://github.com/1npo/goldman/compare/v0.37.0...v0.37.1
[0.37.0]: https://github.com/1npo/goldman/compare/v0.36.0...v0.37.0
[0.36.0]: https://github.com/1npo/goldman/compare/v0.35.1...v0.36.0
[0.35.1]: https://github.com/1npo/goldman/compare/v0.35.0...v0.35.1
[0.35.0]: https://github.com/1npo/goldman/compare/v0.34.0...v0.35.0
[0.34.0]: https://github.com/1npo/goldman/compare/v0.33.0...v0.34.0
[0.33.0]: https://github.com/1npo/goldman/compare/v0.32.1...v0.33.0
[0.32.1]: https://github.com/1npo/goldman/compare/v0.32.0...v0.32.1
[0.32.0]: https://github.com/1npo/goldman/compare/v0.31.0...v0.32.0
[0.31.0]: https://github.com/1npo/goldman/compare/v0.30.0...v0.31.0
[0.30.0]: https://github.com/1npo/goldman/compare/v0.29.0...v0.30.0
[0.29.0]: https://github.com/1npo/goldman/compare/v0.28.0...v0.29.0
[0.28.0]: https://github.com/1npo/goldman/compare/v0.27.0...v0.28.0
[0.27.0]: https://github.com/1npo/goldman/compare/v0.26.0...v0.27.0
[0.26.0]: https://github.com/1npo/goldman/compare/v0.25.0...v0.26.0
[0.25.0]: https://github.com/1npo/goldman/compare/v0.24.0...v0.25.0
[0.24.0]: https://github.com/1npo/goldman/compare/v0.23.0...v0.24.0
[0.23.0]: https://github.com/1npo/goldman/compare/v0.22.0...v0.23.0
[0.22.0]: https://github.com/1npo/goldman/compare/v0.21.1...v0.22.0
[0.21.1]: https://github.com/1npo/goldman/compare/v0.21.0...v0.21.1
[0.21.0]: https://github.com/1npo/goldman/compare/v0.20.0...v0.21.0
[0.20.0]: https://github.com/1npo/goldman/compare/v0.19.0...v0.20.0
[0.19.0]: https://github.com/1npo/goldman/compare/v0.18.1...v0.19.0
[0.18.1]: https://github.com/1npo/goldman/compare/v0.18.0...v0.18.1
[0.18.0]: https://github.com/1npo/goldman/compare/v0.17.0...v0.18.0
[0.17.0]: https://github.com/1npo/goldman/compare/v0.16.0...v0.17.0
[0.16.0]: https://github.com/1npo/goldman/compare/v0.15.0...v0.16.0
[0.15.0]: https://github.com/1npo/goldman/compare/v0.14.0...v0.15.0
[0.14.0]: https://github.com/1npo/goldman/compare/v0.13.0...v0.14.0
[0.13.0]: https://github.com/1npo/goldman/compare/v0.12.3...v0.13.0
[0.12.3]: https://github.com/1npo/goldman/compare/v0.12.2...v0.12.3
[0.12.2]: https://github.com/1npo/goldman/compare/v0.12.1...v0.12.2
[0.12.1]: https://github.com/1npo/goldman/compare/v0.12.0...v0.12.1
[0.12.0]: https://github.com/1npo/goldman/compare/v0.11.1...v0.12.0
[0.11.1]: https://github.com/1npo/goldman/compare/v0.11.0...v0.11.1
[0.11.0]: https://github.com/1npo/goldman/compare/v0.10.0...v0.11.0
[0.10.0]: https://github.com/1npo/goldman/compare/v0.9.0...v0.10.0
[0.9.0]: https://github.com/1npo/goldman/compare/v0.8.0...v0.9.0
[0.8.0]: https://github.com/1npo/goldman/compare/v0.7.1...v0.8.0
[0.7.1]: https://github.com/1npo/goldman/compare/v0.7.0...v0.7.1
[0.7.0]: https://github.com/1npo/goldman/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/1npo/goldman/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/1npo/goldman/compare/v0.4.1...v0.5.0
[0.4.1]: https://github.com/1npo/goldman/compare/v0.4.0...v0.4.1
[0.4.0]: https://github.com/1npo/goldman/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/1npo/goldman/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/1npo/goldman/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/1npo/goldman/releases/tag/v0.1.0
