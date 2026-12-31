# Screen reader checklist

Part of the [goldman developer guide](../DEVELOPER_GUIDE.md).

What to listen for in the desktop app with [Orca](https://orca.gnome.org/) on Linux. Automated checks can't hear what Orca says, so run this before claiming that a release conforms to WCAG 2.2 AA, and after changing tables, charts, messages, or forms.

## Start

The app runs on your desktop, connected to a throwaway server with made-up data.

1. Build and start the server (see [Desktop app harness](ui-harness.md)):

   ```sh
   scripts/capped.sh cargo build
   HARNESS_SQL=scripts/sample-data.sql scripts/ui-harness.sh start
   ```

2. Open the app on your desktop:

   ```sh
   scripts/ui-harness.sh cli ui
   ```

3. In another terminal, start Orca: `orca`.

When you finish, close the window, quit Orca, and run `scripts/ui-harness.sh stop`.

For each step, the text after **Hear** is what should be spoken. Exact wording varies by Orca version; what matters is that the information is there. Note anything missing, wrong, silent, or repeated endlessly.

## Pages and tables

1. Press `1` to `6`, then `g s`, `g y`, `g r`, and `Ctrl+,`. **Hear** each page's name, or what has the focus on it.
2. On Transactions (`2`), press `↓` and `↑`. **Hear** one whole row each time: each value with its column's name.
3. Press `Space` to check the row. **Hear** that it is checked, and how many are selected. Press `Escape`.
4. On a row with cut-off text, press `→`, then `←`. **Hear** "Expanded" and "Collapsed".
5. Press `/` and type `a`. **Hear** how many results are left. Type `zzzz`. **Hear** that nothing matches. Clear the field and press `Escape`.
6. On Categories (`g y`), arrow down to a category under a budget category. **Hear** which budget category it is under.

## Charts

1. On Balances (`3`), `Tab` to the chart. **Hear** its name.
2. `Tab` to the **Chart** / **Table** switch and choose **Table**. **Hear** the switch's state, and read a few values from the table.
3. Do the same for the weekday or day-of-month chart on Analytics (`4`; `v` changes the view).
4. On Budgets (`1`), `Tab` through the bars at the top. **Hear** each amount with what it is. On a budget close to its limit, **hear** "Near".

## Messages

1. Press `Ctrl+Shift+R` to sync. The throwaway server has no Plaid keys, so it fails. **Hear** "Syncing" and then the error, without moving the focus to it.
2. On Transactions, press `e`, choose a category, and press `Enter`. **Hear** the confirmation. `Tab` to **Undo**. **Hear** its name. Press `Enter`.
3. Press `Escape` until no message is left.
4. If you can run a re-categorize, **listen** to its progress panel: it should not talk without pause.

## Dialogs and lists

1. Press `Ctrl+K` and type `budg`. **Hear** the dialog's and field's names, how many commands match, and the highlighted one as you arrow. Press `Escape`.
2. On Transactions, press `o` for Columns. **Hear** each column and whether it is shown. Move one with `Shift+↓`, and **hear** or check that it moved. Press `Escape`.
3. On Budgets, press `a`. **Hear** the dialog's title and each field's label. Press `Enter` with the allocation empty. **Hear** which field needs a value. Type `abc` and press `Enter`. **Hear** why it was refused. Press `Escape`.
4. On Rules, press `a`, and fill in a condition. **Hear** how many transactions match. Press `Escape`.
5. On Transactions, press `i` for the Amazon import. **Hear** the dialog's title and **Choose file**. With an Amazon ZIP of your own, choose it, `Tab` to the two sliders, and move them with the arrows. **Hear** each slider's name and date. Close without importing, or import: the server is a throwaway.
6. Press `g a` for About. **Hear** its title. Press `Escape`.

## Connect

1. Press `Ctrl+K`, run **Disconnect from the server…**, and confirm. Then press `g c`.
2. **Hear** the current step and the field's name. Type `nosuchhost:1` and press `Enter`. **Hear** why it failed.

This disconnects the throwaway profile. Run `scripts/ui-harness.sh stop` and `start` again to reconnect.
