# The desktop app

How to use `goldman ui`. Back to the [user guide](index.md).

## Contents

- [Open it](#open-it)
- [Connect it](#connect-it)
- [Find your way around](#find-your-way-around)
- [The Budgets view](#the-budgets-view)
  - [Expected income](#expected-income)
  - [Paydays](#paydays)
- [The Transactions view](#the-transactions-view)
- [The Analytics view](#the-analytics-view)
- [The Balances view](#the-balances-view)
- [The Categories view](#the-categories-view)
- [The Rules view](#the-rules-view)
- [The Alerts view](#the-alerts-view)
- [The Institutions view](#the-institutions-view)
- [System](#system)
- [About](#about)
- [Keyboard shortcuts](#keyboard-shortcuts)
- [Change a shortcut](#change-a-shortcut)
- [Theme](#theme)

`goldman ui` opens goldman in a window of its own. It is a client like the command line: it reaches your server over the same pinned HTTPS connection, with the same device token, and shows what changes on the server as it happens. It has Budgets, Transactions, Analytics, Balances, Categories, Rules, Alerts, Institutions (linking accounts through Plaid), settings, and keyboard shortcuts.

## Open it

```sh
goldman ui
```

Plain `goldman` opens it too when there is a desktop to show it on (on Linux, when `DISPLAY` or `WAYLAND_DISPLAY` is set; always on Windows), and prints the help otherwise. `--config PATH` works as for every command. A build without the app (the `goldman-headless` package, or `--no-default-features`) answers `goldman ui` with `error: This build of goldman has no UI; install the goldman build with the UI (the goldman package, not goldman-headless).`

## Connect it

On a machine that isn't connected yet, the app opens on **Connect**, which takes the same three steps as [`goldman connect`](index.md#connect-a-client):

1. **Find the server.** It lists the servers that answer on the LAN; pick one, or type its address (`myserver`, `myserver:24443`, or `https://192.168.1.5:24443`).
2. **Check its certificate.** Compare the fingerprint with the one `goldman server fingerprint` prints on the server, and choose **Continue**.
3. **Give a device token** made on the server with `goldman server token add DEVICE`. **Show** reveals what you typed.

The app saves the connection where `goldman connect` does, so a machine connected either way is connected for both. To switch servers, open **System** (under **Configuration** in the sidebar) and choose **Connect to another server**.

## Find your way around

| Part | What it shows |
|---|---|
| Sidebar | The app's name with the version under it (the window's title shows them too), then the connection (**Live** when the server's updates arrive, **Reconnecting…** when the connection dropped and the app is retrying, **Not connected**) with the server's address and the Plaid environment it runs in (`production` is blue), then the views in four groups: **Money** (Budgets, Transactions, Balances), **Insights** (Analytics, Alerts), **Setup** (Institutions, Categories, Rules), and **Configuration** (System, Settings). Collapse it to a narrow bar of icons with the button beside the name (which shows its keys) or **Ctrl+B**, and expand it the same way; the app remembers which. Point at an icon for its name. Collapsed, only the connection's dot shows, and the theme buttons become one, for the theme in use; click it for the next. Each listed page's keys are shown at the end of its row; **Ctrl+PageDown** and **Ctrl+PageUp** go to the next and previous page in the sidebar's order, wrapping around at the ends and skipping pages that need a server while none is connected. Transactions shows how many transactions wait for a category. At the bottom, each with its keys: **Sync** (sync every Item now, as `goldman sync` does; a notice then shows a table of what each bank added, changed, and removed), **Commands**, and **About** (see [About](#about)). The theme buttons are last. |
| Title bar | The app draws its own: drag the window by the top of the sidebar or by the page title's row, and double-click either to maximize. The minimize, maximize, and close buttons are in the top right corner. |
| Page title | The name of the view. It stays in view as you scroll, and so does the title of the card you are in, until you have scrolled past the whole card. To reload the view, press **Ctrl+R** or **F5** (or use the command palette). |
| Banners | A server problem (such as webhooks that can't be pulled), an institution that needs you to log in again (**Fix login** opens Institutions), a dropped connection, or a server that runs another goldman version. A server problem or a version difference has an **×** that closes it, until the problem clears and returns; the others stay while their cause lasts. |
| System | The app and the server in detail; see [System](#system). |

The app reloads what it shows when the server says something changed (a sync, a budget, a category), so you don't need to refresh by hand.

Most views are tables. One row is selected: click it, or move with the arrow keys, Home, and End. **Page Up** and **Page Down** scroll the whole page, on every view. The commands of the view (see [Keyboard shortcuts](#keyboard-shortcuts)) act on the selected row, and Enter or a double click runs its main one. Click a column's heading to sort on it, again to reverse the sort, and a third time to go back to the default order; **Default order** in the sort list (`S`) does the same at once, and `Shift+S` reverses the default order itself. Empty values sort last. Where a view has several tables, Tab moves between them, and the commands act on the one last used.

## The Budgets view

Where a month's income goes. The idea is that every dollar of it is allocated to a budget: spending less than a budget is fine, spending more is not, and what is left over goes to contributions (savings, donations), whose budget is a target to reach rather than a limit.

**Overview** sums up the month, first as two bars and then as the sums behind them.

The **Income** bar fills up as income arrives, to what is [expected](#expected-income) (point at **Expected** to see what is still to come). The **Spend** bar is what you allocated to budgets, filled as far as it was used, with a black mark where each plan ends:

| Part | Meaning |
|---|---|
| **Categories** | Everything spent outside contributions, against the budgets for it. |
| **Budget**, **Excess** | What was spent within the budgets, and past them (dark red). |
| **Contributions** | What went to contributions, against their target. Red under the target, green at it or past it. |
| **Target** | What fills the target. The part still missing is pale red. |
| **Surplus** | Expected income and interest that no budget claims, which is free to contribute. It is not part of the plan, so its **Plan** is always $0.00 and leaving it alone is fine. |
| **Excess** (contributions) | What was contributed past the target and the surplus (dark green). |

A group shows its parts only when it has more than one. Under the bars:

| Sum | Adds up |
|---|---|
| **Income** | Paychecks and other income: expected, received, and the difference. |
| **Spend** | Categories and contributions: planned, actual, and the difference. |
| **Remaining** | Income, plus interest, less spending. Under **Plan** it is what the budgets leave over: the surplus, or a negative amount when they add up to more than should come in. |

**Interest** put in a contributions category (a transaction category such as `contribution-interest` that belongs to it) counts as a contribution, not as income: it pays for part of the target. Money taken back out of savings reduces contributions.

The **Categories** table follows. Each budget has a row with what was spent, what is left, and a bar. The bar is red, with a warning sign, only past the budget; exactly at it is fine. It is amber from 80% while the month is running. A contribution's bar is red under its target and green, with a check mark, from the target on, and **Left** shows how far past it is (`+$700.00`). In the current month a line on each bar marks how much of the month is gone. Spending in a category without a budget, or with no category yet (`unclassified`), is listed last, so no spending is missing.

- **Month**: the arrows (or `[` and `]`) step to the previous and next month, and **This month** (or `.`) comes back. Budgets are shown by the month; weekly, quarterly, and yearly ones are in Analytics and `goldman budget status`.
- **Edit** (the pencil on each row, or `E` for the selected one): a new amount for that budget, from the start of the month shown or of the next one. The server keeps the earlier amount for the months before. On a row without a budget, the plus sets one.
- **Add a budget** (at the top of the page, or `A`): an allocation for a category that has no monthly budget.
- **Transactions** (the receipt on each row, or `T` or Enter for the selected one): the category's transactions in the month shown.

To make a category's budget a target, choose **Make its budget a target (contributions)** in its **…** list in [Categories](#the-categories-view), or run `goldman budget category contribution NAME`. A category named `contributions` already is one.

### Expected income

goldman expects income to keep arriving as it has: anything under the `income` category that came every week, every two weeks, or every month. It counts the paydays in the month, so a month with three brings three paychecks. A paycheck is expected to be what the last one was, and other monthly income, the average of the last three. What came only now and then (an ATM fee paid back) counts once it arrives, and income more than five days late is no longer expected.

### Paydays

A paycheck counts on its payday, not on the day the bank posts it: one deposited on Wednesday, December 30 for Friday, January 1 is January's income, in Budgets and in Analytics. Set your paydays under **Settings**, **Paydays**: **Frequency** (every week, every two weeks, or every month) and **Payday**, any one payday to count from. The default is every two weeks on Friday, counted from January 1, 2027. The table shows your next three paydays, the days the paycheck for each may be deposited (**Deposit window**), and the month it counts in (**Budget month**). A monthly payday on a day some months don't have is the last day of those months.

Some banks pay a paycheck out before the payday. **Early deposits** says so, and how many days before (1 to 5; at first it is on, with 2). Weekends don't count as days: with 2, a paycheck for a Friday can come from Wednesday on, and one for a Monday from Thursday on. Turn it off if your bank never pays early.

Income is taken for paychecks when it arrives as often as the setting says, from the first early day (or the payday, with early deposits off; for a payday on a weekend, the Friday before) to two days after the payday. Other income keeps the day it was posted. The setting is saved on the server, so every device shares it. The emailed reports still count a paycheck on the day it was posted.

Ending a budget, thresholds, and per-category alert limits stay in `goldman budget` and `config.toml`.

## The Transactions view

Every transaction, newest first (the newest 100 show at once, and the older ones follow by themselves within a moment; how many there are is under the last one): the date, the merchant and the bank's description, its link, the account, the transaction category and how it was chosen (`rule`, `decision model`, `inherited`; none for one chosen by hand), the budget category, and the amount (money in is green). A charge whose purchases were linked to it is struck through: the purchases carry its spending, and the category columns list theirs, one above the other (`groceries ×2` for two alike). Pending transactions are marked. The search and the column headings stay in view as you scroll. Long text is cut short with an ellipsis (point at it to read all of it); the small arrow at the end of a description shows its whole row, wrapped, and any number of rows can be open.

- **Link column**: **Linked** (blue) marks a purchase linked to the charge that paid for it, and **Covers 3** (violet) a charge that paid for three purchases. Point at one, or Tab to it from the selected row, to see the charge or the purchases; click it to show them together. **Refund** marks a refund linked to its purchase, and **Refunded** that purchase.
- **Search** (`/`): merchant, description, or either category, as you type. Enter, Escape, or the down arrow goes back to the table; Escape also empties the search.
- **Filter** (`F`): a panel with the budget category (`C`), the transaction category (`T`), the account (`A`), the dates (`D`), linked or not, and only those that need a category (`R` switches this without the panel). Each change applies at once; Escape, **Done**, or a click outside closes the panel. The button counts the filters in use, and each is a chip under the search: **×** removes it, **Clear all** (`X`) removes every one and the search. Dates take `YYYY-MM-DD` at either end, or a quick range (this month, last month, the last 30 days, this year).
- **Columns** (`O`, or the button at the right of the headings): move, hide, or show a column, or go back to the default ones. You can also drag a heading, or press Alt+Left and Alt+Right on one. The app remembers the arrangement.
- **Change the category** (`E`, or Enter): pick a category (type to filter), then whether to add a rule for transactions like it, as `goldman review` offers: no rule (the first choice), the exact merchant, merchants containing it, or the exact name. A new rule also sorts the transactions still waiting for a category. A choice made by hand is never overwritten. The server sends the budget alerts the change causes.
- **Select several**: each row starts with a checkbox. Click it, or press Space on the selected row; Ctrl+click checks one more row, Shift+click or Shift with the arrow keys, Home, End, Page Up, or Page Down checks every row from the last one you started at, `Ctrl+A` (or the checkbox in the headings) checks all the rows loaded, and Escape clears. The checks stay through a refresh and a sort; changing the filters or leaving the view clears them.
- **Set the category of the selected rows** (`Shift+E`, or **Set category…** in the bar that appears beside **Filter**): pick a category, then confirm. The confirm names the count and the category and what the rows have now ("Now: 7 transfers, 3 without a category"). Each becomes your choice, as with `E`; a row already in that category by your choice is left as it is. At most 500 at a time, and all or none: if one fails, none changes. The toast after it has **Undo** (for 12 seconds), which puts back each row's category and how it was chosen, except a row you changed again since.
- **Re-categorize the selected rows** (`Shift+C`, or **Re-categorize…** in the bar): runs your rules and the decision model again on just those, in the [re-categorize dialog](recipes.md#run-the-pipeline-again). Rows you chose a category for by hand, and inherited ones, stay; the dialog says how many.
- **Make a rule from this** (`M`, in the row's **…** list, or **Make a rule…** in the bar when the checked rows share a merchant or a description): opens the [rule dialog](#the-rules-view) filled in with the exact merchant (or the exact description when there is none) and, when the rows share one, their category. After you save, it offers to apply the rule to the transactions it matches now.
- **Link to a charge** (`L`): for an Amazon or PayPal purchase, the card charge that paid for it, from the charges within 10 days (those with the same amount first).
- **Link a refund to its purchase** (`Shift+L`): for money that came back, the purchase it is for, from the year before it (the same order, merchant, or amount first). See [Refunds](recipes.md#refunds).
- **Unlink** (`U`): undoes the links of a purchase, or of every purchase of a charge. A link goldman made itself is remembered as undone, so reconciling doesn't make it again.
- **Show what it is linked with** (`V`): the purchase, its charge, and the charge's other purchases.
- **Re-categorize…** (at the right of the toolbar, hidden while rows are checked): the [re-categorize dialog](recipes.md#run-the-pipeline-again).
- **…** at the end of a row lists the actions that apply to it.

## The Analytics view

Six views of the period's spending, under a strip of four figures: what is spent (so far, in the current period), the budget left across budgeted categories, the savings rate (income less spending, over income), and the projected total for the period (the current period only: what is spent, plus recurring charges still due, plus the last two weeks' daily rate, without recurring merchants, for the days left). You step through periods as in [Budgets](#the-budgets-view) (`[`, `]`, `.`), and `K` switches between week, month, quarter, and year. **Overview**, **Trends**, **Spending**, **Recurring**, **Largest purchases**, and **First-time merchants** are tabs: click one, or press `V` and `Shift+V` for the next and previous (the left and right arrows move along the tabs when one has the focus).

| View | Shows |
|---|---|
| Overview | Each budget of the period's kind against the calendar: spent, cap, and a bar with a line for how much of the period is gone, and its pace: **On pace**, **A little ahead** (spending faster than time passes), **Ahead of pace** (more than 10 points faster), **Over the cap**. Furthest ahead first. |
| Trends | The period's spending split into fixed (housing, utilities, subscriptions, health), variable (groceries, transport, and any other category), and discretionary (dining, entertainment, shopping, travel). Year over year: the period and the year to date against a year earlier, once there is a year of history. Then income and spending for the twelve months to the period's month, as a chart (click a month for its transactions); each category's spending that month against the month before and the average of the three before that, with the change and a six-month line, new categories first, then the biggest change; and the twelve months one by one with the net, the share saved, and the running net. |
| Spending | Spending by day of the week and day of the month; spending by category with each one's share; the top 10 merchants with visits, average, and change from the period before (**new** when there was nothing then). |
| Recurring | Merchants that charge on a steady cadence (weekly, every 2 weeks, monthly, quarterly, yearly) at a steady amount, found in the last two years of transactions: the latest amount, the last and next dates, and the cost a year, with how many there are and their yearly total. A charge higher than the one before is marked with the rise. A merchant needs three charges (two for a yearly one), and the latest recent enough to look active. This is worked out from your own transactions, so it can differ from `goldman recurring`, which asks Plaid. |
| Largest purchases | The period's 15 largest purchases. |
| First-time merchants | Purchases of $100 or more at a merchant you have not paid before the period. |

**Transactions** (`T`, or Enter) opens Transactions filtered to the selected row: a category for the period (or the month shown, in Trends; a category called `unclassified` shows the transactions without a category), a month, a merchant for the period, a recurring merchant at any date, or the purchase's merchant on its day.

Income is money in under a category named `income`, a paycheck on its [payday](#paydays). Interest in a contributions category is a contribution that also came in, so it adds to both sides of the net. Categories that don't count toward spending are left out, as in Budgets. The savings rate counts contributions as saved, not spent.

## The Balances view

Every linked account with its newest balance, and your net worth. Each sync saves the balances the bank last gave Plaid (usually refreshed a few times a day, not live; goldman never asks Plaid for real-time balances, which Plaid bills per request).

- **Assets**, **Liabilities** (credit cards and loans), and **Net worth** at the top, with how net worth has changed since the first reading.
- **Net worth over time**: one point for each day a sync read balances, placed by date; an account not read that day counts at its latest reading. The line appears after a second day of syncs. The tile beside it says how net worth moved over the readings in view ("since Sep 17", "from Aug 21 to Nov 16").
- **Range and zoom**: the buttons **1M** to **All** choose how far back the chart goes, ending at the last reading (a range that reaches past the first reading is disabled; **R** opens the same choice, and the app remembers it). Zoom in time and in dollars:
  - The mouse wheel zooms time around the pointer; **Shift** and the wheel zooms the dollar axis. When the chart is zoomed all the way out the wheel scrolls the page again.
  - Drag to move the chart. Drag along the time axis, or along the dollar axis, to select a span to zoom to; **Escape** cancels a drag.
  - **Time** (earlier, out, in, later) and **Dollars** (out, in, **Fit**) buttons do the same without a mouse. With the chart focused, the arrow keys move it; **+** and **-** zoom in and out, and **0** (or **Reset**) shows the whole chart again.
  - The chart doesn't zoom past three days or five dollars, or beyond the readings. A zoom you made by hand lasts while you change theme or visit another view, but not a restart; the range does.
- The accounts: institution, name and mask, type, **Balance** (what it is worth to you: what you owe on a card or loan is negative, in red), **Available**, **Limit** (cards), and **Updated** (`never` for an account not read yet). Accounts on removed Items are left out, and amounts not in US dollars are left out of the totals.
- **Transactions** (`T`, or Enter): the selected account's transactions.

## The Categories view

Your budget categories, each followed by its transaction categories (see [Two levels](recipes.md#two-levels-transaction-categories-and-budget-categories)), with the same changes `goldman budget category` and `goldman txn-category` make. A line under each name gives its description. A budget category shows its current cap (change it in [Budgets](#the-budgets-view)) and whether it counts toward spending; each row shows how many transactions it has (a budget category's count includes its archived transaction categories). Click the count, or press **T**, to see those transactions in Transactions. Transactions' category picker ends with **Manage categories…**, which opens this view. The heading row and the buttons above the table stay in view as you scroll.

- **Add** (`A`): a budget category, or a transaction category under one. Whether a budget category counts toward spending is chosen here and can't be changed afterwards, as in the command line.
- **Rename** (`R`) and **Edit description** (`D`).
- **Make its budget a target (contributions)**, or a limit again, in a budget category's **…** list: see [Budgets](#the-budgets-view).
- **Move to another budget category** (`M`): for a transaction category. Budget alerts the move causes are sent by the server.
- **Archive** or **Restore** (`Delete`). Archiving never deletes: it hides a category and is how you undo a category you added. An archived category is listed after you choose **Show archived** (`V`). A budget category can't be archived while it has transaction categories that aren't archived (the dialog names them: move them first), and archiving one that has a budget ends that budget, which the dialog says first. A transaction category can't be archived while an enabled rule uses it; disable the rule on the [Rules](#the-rules-view) page or with `goldman rules disable`. Restoring a budget category does not bring back the budget its archive ended, and a transaction category can't be restored while its budget category is archived.
- **Re-categorize…**: runs your rules and the decision model again over the categories they chose (see [Run the pipeline again](recipes.md#run-the-pipeline-again)). After you add, rename, describe, move, archive, or restore a transaction category, a message offers it too; dismiss it or let it go away. Archiving a category says how many transactions are in it: they stay there until you re-categorize.
- When the server has no categories yet, the page shows `goldman budget init --with-txn-categories`, which makes a starting set.

Changes made from the command line show up in the open page.

## The Rules view

Your [rules](recipes.md#rules), in the order they are tried: the priority, the condition as a sentence (`Description contains "to Savings account XXXXXX4751"`), the category it sends transactions to (with its budget category), the amount it is limited to, where it came from (**Added by you**, **From a correction**, or **Plaid category** for a rule on Plaid's own categories), how many transactions it matches now, and a switch that turns it on or off. On a narrow window, the amount and where it came from move under the sentence.

- **Search** (`/`) the text, the category, or where a rule came from. **Hide disabled** (`V`) is on at first; **Hide Plaid categories** (`P`) hides the rules `goldman rules init` makes.
- **New rule** (`A`) and **Edit** (`E`; Enter lists the row's actions): a dialog with the field and how it matches, the text, the category (type to find one by name or description), an amount range, and the priority. As you type, it shows how many transactions the rule would match and, of those, how many would change and how many stay: chosen by hand, already in that category, or decided by a rule tried earlier, with the newest five. **Try it on** says whether the rule matches a text you paste, and which saved rule matches it now. A pattern the server refuses (a blank one, a regex that doesn't compile, a minimum above the maximum) is shown there before you save.
- **Disable** or **Enable** (`D`, or the switch). A disabled rule stops sorting new transactions; those it sorted keep their category.
- **Apply to existing transactions** (`R`): after a confirm that says how many, moves the transactions the rule matches now to its category. Transactions you categorized by hand stay, and so do those a rule tried earlier decides. The dialog offers the same after you save a rule.
- **Delete** (`Delete`): after a confirm. Transactions it sorted keep their category.

The decision model and categories with clear descriptions stay the main way transactions are sorted. A rule is for what a description can't tell the model, such as which of your accounts a transfer went to.

## The Alerts view

The budget and large-charge alerts the server has emailed (see [Alerts](recipes.md#alerts)), newest first, as `goldman alerts list` shows them: when, the kind (**Budget** or **Charge**), what it was about, and whether it was sent or is still being sent. With no `[email]` in the server's `config.toml`, no alerts are sent and the list stays empty.

## The Institutions view

The institutions the server syncs (its Items, see [Linking accounts](recipes.md#linking-accounts)), with the server's Plaid environment (`sandbox` or `production`): each institution's accounts (name, last four digits, kind), the day it was linked, and its status, which the app asks Plaid for each time the view opens:

| Status | Means |
|---|---|
| **Checking…** | The app is still asking Plaid. |
| **Unknown** | Plaid couldn't be asked; the message says why. |
| **Connected** | Plaid can read the institution. |
| **Needs your login** | The institution wants you to sign in again: **Fix login**. |
| **Institution unavailable** | The institution isn't answering Plaid; try again later. |
| **Not at Plaid** | Plaid no longer knows this link: remove it and link the institution again. |
| **Problem** | Another error; hovering over the badge names it. |

- **Link an account** (`A`): opens Plaid Link in a window of its own. Pick the institution, sign in, and choose the accounts, as in [Link an account](recipes.md#link-an-account); when it is done the window closes and the app says what happened. An institution that has you sign in on its own site (OAuth) opens that in another window; finish there and Plaid carries on. If the institution is already linked with some of the same accounts, the app asks whether to **Fix the existing link**, **Replace it**, or **Cancel**.
- Each row ends with **Fix login** and **Remove** buttons, which act on that row's institution; the keys act on the selected row.
- **Fix login** (`F`): Plaid Link for the selected institution, to sign in again or change which accounts it shares.
- **Remove** (`Delete`): after you confirm, deletes the link at Plaid and on the server (see [Remove an account](recipes.md#remove-an-account)). Its transactions stay.

Closing the Link window cancels: nothing is linked or changed. Importing Items stays in [`goldman link import`](recipes.md#import-items-from-the-plaid-quickstart).

## System

Opened with **System** under **Configuration** in the sidebar, or with G then S. It works without a server too, with only the cards about the app. The cards are in three sections: **Client and server**, **Syncing and jobs**, and **Diagnostics**.

| Card | What it shows |
|---|---|
| goldman | The client's version and the server's, each with its API version. The older of the two is marked **Outdated**. |
| Client | The connection, with the server's response time and the last error if there is one, the app's web engine, and where its configuration and shortcuts are saved. |
| Server | Its address and certificate, its data folder, database, and log file, the Plaid environment, the webhook loop's state (with its last error), and how many transactions are uncategorized. **Connect to another server** is here. |
| Connected clients | The clients connected now, this device first (**You**): the program (**App**, or **CLI** for the command line) and its version (in yellow when outdated), its platform, its address, its status and since when (when it connected or, offline, its last call), and how many requests it has made since the server started. A client that lost the server for less than five minutes (while it restarted for an upgrade, say) keeps the time it first connected. Versions up to 0.36 don't report that, so theirs reads **Before** the time they came back when the server has restarted since; versions before 0.36 don't report a platform. After them, as **Offline**, come the others that have called since the server started, with their last call, and the devices that have a token but haven't called. Only an open desktop app stays connected; the command line calls and leaves. |
| Institutions | When each last synced, and whether it is connected or needs a new login. |
| Latest jobs | The last five jobs, or all the server remembers with **Show all**. A sync says which institutions changed and which failed. A job's arrow opens what each institution did, the exact times, and everything the server logged while it ran. A sync where an institution failed starts open. |
| Schedule | What the server runs by itself, and when each runs next. **Custom** marks what isn't the default. **Change the schedule** sets how often it syncs and when the other jobs run, or turns one off, as `goldman schedule set` does; it takes effect at once. |
| Health checks | **Run the checks** runs `goldman doctor` on the server. |
| Logs | The server's log, or this app's (**Client**) since it started, from the level you pick. New lines show as they are written, and **Follow** keeps the newest in sight. Scroll up to read, and Follow turns off: the lines stay where they are, and the foot of the card counts the new ones. Click that count, scroll back to the end, or turn Follow on to go on from the newest. Type in **Filter** to narrow the lines, new ones too; **Copy** copies the lines shown. **Sync** writes a line when it starts, one for each institution, and one when it finishes. If the server goes away, the lines stay until it is back. The server keeps debug lines only when it runs with `--log-level DEBUG`. A server from before 0.37 can't send its log as it is written: there, **Reload** takes the place of Follow. |
| Server configuration | The server's effective configuration, without its secrets, as `goldman config show` prints it. |

## About

**About** at the bottom of the sidebar (or G then A, or the command palette) shows the version, the commit the app was built from (`unknown` for a build from a source archive), the author, the license, and a link to the project's page, which opens in your browser. **ESC** or a click outside closes it.

## Keyboard shortcuts

Every action is a command with a name, and most have keys. **Ctrl+K** opens the command palette: type part of a command's name, then **Enter** runs it; the palette shows each command's keys. The commands of the page you are on come first, under **On this page**; those that work anywhere follow, under **Everywhere**. **PageUp** and **PageDown** move through the list a screenful at a time. The bar at the bottom lists the palette's own keys (**ESC** closes it). **?** lists every shortcut in Settings.

| Keys | Command | Name |
|---|---|---|
| Ctrl+K | Open the command palette | `palette.open` |
| 1, or G then B | Go to Budgets | `view.budgets` |
| 2, or G then T | Go to Transactions | `view.transactions` |
| 3, or G then W | Go to Balances | `view.balances` |
| 4, or G then N | Go to Analytics | `view.analytics` |
| 5, or G then L | Go to Alerts | `view.alerts` |
| 6, or G then I | Go to Institutions | `view.institutions` |
| G then Y | Go to Categories | `view.categories` |
| G then R | Go to Rules | `view.rules` |
| Ctrl+, | Open settings | `view.settings` |
| ? | Show keyboard shortcuts | `view.keybindings` |
| G then S | Go to System | `view.system` |
| G then C | Connect to a server | `view.connect` |
| G then A | About goldman | `view.about` |
| Ctrl+PageDown | Go to the next page | `view.next` |
| Ctrl+PageUp | Go to the previous page | `view.previous` |
| Ctrl+R, F5 | Refresh | `app.refresh` |
| Ctrl+Shift+R | Sync with the institutions now | `server.sync` |
| Ctrl+Shift+L | Switch theme (day, dusk, night, auto, system) | `theme.cycle` |
| Ctrl+B | Collapse or expand the sidebar | `sidebar.toggle` |
| Ctrl+Q | Quit | `app.quit` |
| none | Re-categorize transactions… | `classify.reclassify` |

These work only in their view:

| Keys | Command | Name |
|---|---|---|
| [, ] | Budgets: previous, next month | `budgets.period.previous`, `budgets.period.next` |
| . | Budgets: this month | `budgets.period.current` |
| E | Budgets: edit the cap | `budgets.edit-cap` |
| A | Budgets: add a budget | `budgets.add` |
| T | Budgets: show the category's transactions | `budgets.show-transactions` |
| / | Transactions: search | `transactions.search` |
| F | Transactions: open the filter panel | `transactions.filter.open` |
| C, T, A, D | Transactions: filter by budget category, transaction category, account, dates | `transactions.filter.category`, `.transaction-category`, `.account`, `.dates` |
| R | Transactions: only those without a category | `transactions.filter.review` |
| X | Transactions: clear the filters | `transactions.filter.clear` |
| E | Transactions: change the category | `transactions.categorize` |
| Shift+E | Transactions: change the category of the selected rows | `transactions.bulk-category` |
| Shift+C | Transactions: re-categorize the selected rows | `transactions.bulk-recategorize` |
| M | Transactions: make a rule from this | `transactions.make-rule` |
| L | Transactions: link to a charge | `transactions.link` |
| Shift+L | Transactions: link a refund to its purchase | `transactions.link-refund` |
| U | Transactions: unlink | `transactions.unlink` |
| V | Transactions: show what it is linked with | `transactions.show-linked` |
| O | Transactions: move, show, or hide columns | `transactions.columns` |
| [, ], ., K | Analytics: previous, next, this period; switch period | `analytics.period.previous`, `.next`, `.current`, `.kind` |
| V, Shift+V | Analytics: next, previous view | `analytics.tab.next`, `analytics.tab.previous` |
| T | Analytics: show the selected row's transactions | `analytics.show-transactions` |
| T | Balances: show the account's transactions | `balances.show-transactions` |
| R | Balances: choose the chart's range | `balances.range` |
| + or =, - | Balances: zoom the chart in, out | `balances.zoom-in`, `balances.zoom-out` |
| 0 | Balances: show the whole chart | `balances.zoom-reset` |
| A | Categories: add a category | `categories.add` |
| R, D | Categories: rename, edit the description | `categories.rename`, `categories.describe` |
| M | Categories: move to another budget category | `categories.assign` |
| Delete | Categories: archive or restore | `categories.archive` |
| V | Categories: show or hide archived | `categories.show-archived` |
| T | Categories: show the category's transactions | `categories.show-transactions` |
| / | Rules: search | `rules.search` |
| A, E | Rules: add a rule, edit | `rules.add`, `rules.edit` |
| D | Rules: disable or enable | `rules.toggle` |
| R | Rules: apply to existing transactions | `rules.apply` |
| Delete | Rules: delete | `rules.delete` |
| V, P | Rules: show or hide disabled ones, those from Plaid's categories | `rules.show-disabled`, `rules.show-seeds` |
| A | Institutions: link an account | `institutions.link` |
| F | Institutions: fix the login | `institutions.fix` |
| Delete | Institutions: remove | `institutions.remove` |
| S, Shift+S | Budgets, Transactions, Analytics, Balances, Alerts, Institutions: sort by…, reverse the sort | `budgets.sort`, `transactions.sort`, `analytics.sort`, `balances.sort`, `alerts.sort`, `institutions.sort`, and `.reverse` |

The palette lists a view's commands while you're in it, and only those that apply to the selected row. Two views may give the same keys to different commands.

"G then B" is a chord: press G, let go, then B within 1.5 seconds; the top bar shows `G …` while it waits. In a text field, keys type text; only shortcuts with Ctrl, Alt, or Meta, and the function keys, work there. Escape closes a dialog, or the notices at the corner of the window when no dialog is open.

## Change a shortcut

In **Settings**, under **Keyboard shortcuts**, choose **+** (in the **Actions** column) beside a command and press the keys: one stroke, or two in a row for a chord (Escape cancels). **×** removes a shortcut, **Default** (also in **Actions**, shown once a command is changed) puts back a command's own, and **Reset all** puts back every one. Two commands with the same keys, or where one's keys start the other's chord, are flagged in red and listed above the table.

Your changes are saved in `keybindings.toml`, beside `config.toml`, which you can also edit by hand; the app reads it when it starts. Each line names a command and gives a key, a list of keys, or `[]` for none:

```toml
"palette.open" = "Ctrl+P"
"view.budgets" = ["1", "G B"]
"app.quit" = []
```

Keys are written as modifiers (`Ctrl`, `Alt`, `Shift`, `Meta`) and a key, joined by `+`: a letter (`Ctrl+Shift+R`), a character (`?`, `Ctrl+,`), or a named key (`Enter`, `Escape`, `Space`, `ArrowUp`, `PageDown`, `F5`). Write the character Shift types rather than Shift and the key: `?`, not `Shift+/`. A chord is two strokes separated by a space. Escape, Tab, and Shift+Tab can't start a shortcut. A line the app can't use (an unknown command, a key it doesn't know) is ignored and named in Settings; the rest still applies. Saving from Settings rewrites the file, without your comments.

## Theme

The app has three themes: **day** (light), **dusk** (dimmed and warm), and **night** (dark). There are five choices:

- **Day**, **Dusk**, and **Night** fix the theme.
- **Auto** goes by the time of day: day from 07:00, dusk from 18:00, and night from 21:00 until 07:00 the next morning.
- **System** follows your desktop: night when it is dark, day when it is light. It changes when the desktop does.

Pick one with the five buttons at the bottom of the sidebar (hover over **Auto** or **System** to see the theme they give now, and for Auto until what time, on a 12-hour clock), under **Settings**, **Appearance**, or press Ctrl+Shift+L to cycle through them. The default is **System**. The choice is saved as `theme` in `[client]` of `config.toml`.

To change when Auto switches, set **Day from**, **Dusk from**, and **Night from** under **Settings**, **Appearance** (or **Reset to defaults**); they are shown while **Auto** is chosen. The times are local time and must come in that order within one day: a dusk that runs past midnight isn't possible. A change that breaks the order is refused under the fields and the saved times stay as they were. They are saved as `auto_day_from`, `auto_dusk_from`, and `auto_night_from` in `[client]`. Your system may show the time fields in 12-hour form; they are saved as 24-hour `HH:MM`.

Old files with `theme = "light"` or `"dark"` still work: they read as day and night, and are rewritten as such the next time you choose a theme.
