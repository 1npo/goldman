# Accessibility

Part of the [goldman user guide](../USER_GUIDE.md).

How the desktop app (`goldman ui`) measures up to [WCAG](https://www.w3.org/TR/WCAG22/) 2.2, levels A and AA, from version 0.42.0.

## Status

**goldman does not claim conformance.** The app was built to meet WCAG 2.2 A and AA and was checked with automated tests, by inspection, and from the keyboard, with the exceptions below. Screen reader support has not been fully tested.

| | |
|---|---|
| Covers | The desktop app on Linux, in the day, dusk, and night themes |
| Screen reader | Orca: only the reading of table rows on Transactions has been checked |
| Not tested | Windows, and screen readers other than Orca |
| Not covered | The command line, emailed reports, and Plaid's own window inside **Link** |

Most checks of the app's screens ran its pages in the Chromium browser engine, not the one the app uses on Linux (WebKitGTK).

## Known exceptions

- By day, the **Surplus** part of the bar at the top of Budgets is faint against its card. Its amount is also given as text.
- Where a charge paid for several purchases, only pointing at a line of the **Source** column says which purchase it is. The lines are in the order the row's link pill lists the purchases.
- Only pointing at the **Today** mark on a budget or spending bar names it.

## What the app does

- **Keyboard:** everything works without a mouse. Press `?` for the shortcuts, and change or remove any of them in **Settings** (see [Keyboard shortcuts](desktop-app.md#keyboard-shortcuts)).
- **Large text:** the app follows your system's text scaling. It was checked up to 2× in the smallest window.
- **Colour:** nothing is told by colour alone, and text and controls meet the WCAG contrast ratios, except as above.
- **Charts:** a **Chart** / **Table** switch shows the values behind the weekday, day-of-month, net worth, and Amazon import charts.
- **Messages:** errors, warnings, and messages with a button stay until you close them. `Escape` closes them when no dialog is open.

## Report a problem

Open an issue in the [goldman repository](https://github.com/1npo/goldman/issues). Say what you were doing, and which screen reader or text size you use. Leave your financial data out.
