# The desktop app

Part of the [goldman user guide](../USER_GUIDE.md).

- [Find your way around](#find-your-way-around)
  - [The sidebar](#the-sidebar)
  - [Banners](#banners)
  - [Tables](#tables)
  - [Focus and tooltips](#focus-and-tooltips)
- [The Budgets view](#the-budgets-view)
  - [Expected income](#expected-income)
  - [Paydays](#paydays)
- [The Transactions view](#the-transactions-view)
- [The Analytics view](#the-analytics-view)
  - [Overview](#overview)
  - [Trends](#trends)
  - [Recurring](#recurring)
- [The Balances view](#the-balances-view)
- [The Categories view](#the-categories-view)
- [The Rules view](#the-rules-view)
- [The Alerts view](#the-alerts-view)
- [The Institutions view](#the-institutions-view)
- [System](#system)
  - [Connected clients](#connected-clients)
  - [Latest jobs](#latest-jobs)
  - [Logs](#logs)
- [About](#about)
- [Keyboard shortcuts](#keyboard-shortcuts)
- [Change a shortcut](#change-a-shortcut)
- [Theme](#theme)

## Find your way around

| Part | What it shows |
|---|---|
| Sidebar | The app's name and version, the connection, the views, and a few buttons; see [The sidebar](#the-sidebar). |
| Title bar | The app draws its own: drag the window by the top of the sidebar or by the page title's row, and double-click either to maximize. The minimize, maximize, and close buttons are in the top right corner, and **Tab** reaches them. |
| Page title | The name of the view. It stays in view as you scroll, and so does the title of the card you are in, until you have scrolled past the whole card. To reload the view, press **Ctrl+R** or **F5** (or use the command palette). |
| Banners | Server problems, logins to fix, a dropped connection, or a version difference; see [Banners](#banners). |
| Messages | What just happened, listed in the bottom right corner. A plain confirmation fades. An error, a warning, or a message with a button (**Undo**, **Re-categorize…**) stays until you close it; **ESC** closes them all when no dialog is open. |
| System | The app and the server in detail; see [System](#system). |

The app reloads what it shows when the server says something changed (a sync, a budget, a category), so you don't need to refresh by hand.

### The sidebar

At the top is the app's name with the version under it (the window's title shows them too).

Under the name is the connection, with the server's address and the Plaid environment it runs in (`production` is blue). The connection reads:

- **Live**: the server's updates arrive.
- **Reconnecting…**: the connection dropped and the app is retrying.
- **Not connected**.

Then come the views, in four groups:

| Group | Views |
|---|---|
| **Money** | Budgets, Transactions, Balances |
| **Insights** | Analytics, Alerts |
| **Setup** | Institutions, Categories, Rules |
| **Configuration** | System, Settings |

- Each listed page's keys are shown at the end of its row.
- **Ctrl+PageDown** and **Ctrl+PageUp** go to the next and previous page in the sidebar's order. They wrap around at the ends, and skip pages that need a server while none is connected.
- Transactions shows how many transactions wait for a category.

At the bottom are these buttons, each with its keys:

| Button | What it does |
|---|---|
| **Sync** | Syncs every Item now, as `goldman sync` does. A notice then shows a table of what each bank added, changed, and removed. |
| **Commands** | Opens the command palette (see [Keyboard shortcuts](#keyboard-shortcuts)). |
| **About** | See [About](#about). |

The theme buttons are last.

To collapse the sidebar to a narrow bar of icons, use the button beside the name (which shows its keys) or **Ctrl+B**. Expand it the same way. The app remembers which. While it is collapsed:

- point at an icon for its name;
- only the connection's dot shows;
- the theme buttons become one, for the theme in use; click it for the next.

With large system text, or a high text scaling factor, the window has less room. The sidebar then shows as this bar of icons whatever you chose. The button still expands it, beside the page, until the window has room again.

### Banners

A banner appears for:

- **A server problem**, such as webhooks that can't be pulled.
- **An institution that needs you to log in again.** **Fix login** opens Institutions.
- **A dropped connection:** **Disconnected from the server**, with why, and **Retrying**.
- **A server that runs another goldman version.**

A server problem or a version difference has an **×** that closes it, until the problem clears and returns. The others stay while their cause lasts.

### Tables

Most views are tables.

- **Select a row:** one row is selected. Click it, or move with the arrow keys, Home, and End.
- **Open a row:** on Transactions and Institutions, → shows the whole of the selected row, and ← closes it.
- **From the keyboard,** the selected row shows what pointing would tell you: who set a transaction's category, what a rule matches, or why an institution has its status. A screen reader reads the row whole, each value with its column's name.
- **Scroll:** **Page Up** and **Page Down** scroll the whole page, on every view.
- **Act on a row:** the commands of the view (see [Keyboard shortcuts](#keyboard-shortcuts)) act on the selected row, and Enter or a double click runs its main one.
- **Sort:** click a column's heading to sort on it, again to reverse the sort, and a third time to go back to the default order. From the keyboard, Tab to the headings, move along them with ← and →, and press Enter to sort.
- **Reverse:** `Shift+S` reverses the current order, the default one included.
- **Empty values** sort last.
- **Several tables:** where a view has several, Tab moves between them, and the commands act on the one last used.

### Focus and tooltips

- When a page redraws, the keyboard focus stays on the control that had it. If that control is gone, the focus goes to the same control of the list's first item, or to the page's heading.
- A tooltip also shows when you Tab to what it belongs to. You can move the pointer onto it, and Escape hides it.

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

The **Categories** table follows. Each budget has a row with how many payments it took (**Transactions**), what was spent, what is left, and a bar. Spending in a category without a budget, or with no category yet (`unclassified`), is listed last, so no spending is missing.

**Transactions** counts money paid out once, however many transactions record it:

- A PayPal purchase and its card charge are one.
- So is a charge for three Amazon items (one in each category those items are in).
- Refunds, and interest or dividends earned, are not counted; interest you are charged is.

The bar's color says where the row stands:

| Row | Bar | When |
|---|---|---|
| Budget | Red, with a warning sign | Only past the budget; exactly at it is fine. |
| Budget | Amber, with **▲ Near** beside the category | From 80% while the month is running. |
| Contribution | Red | Under its target. |
| Contribution | Green, with a check mark | From the target on. |

Past a contribution's target, **Left** shows how far past it is (`+$700.00`). In the current month a line on each bar marks how much of the month is gone.

- **Month**: the arrows (or `[` and `]`) step to the previous and next month, and **This month** (or `.`) comes back. Budgets are shown by the month; weekly, quarterly, and yearly ones are in Analytics and `goldman budget status`.
- **Edit** (the pencil on each row, or `E` for the selected one): a new amount for that budget, from the start of the month shown or of the next one. The server keeps the earlier amount for the months before. On a row without a budget, the plus sets one.
- **Add a budget** (at the top of the page, or `A`): an allocation for a category that has no monthly budget.
- **Transactions** (the receipt on each row, or `T` or Enter for the selected one): the category's transactions in the month shown.

To make a category's budget a target, choose **Make its budget a target (contributions)** in its **…** list in [Categories](#the-categories-view), or run `goldman budget category contribution NAME`. A category named `contributions` already is one.

### Expected income

goldman expects income to keep arriving as it has: anything under the `income` category that came every week, every two weeks, or every month.

- It counts the paydays in the month, so a month with three brings three paychecks.
- A paycheck is expected to be what the last one was.
- Other monthly income is expected to be the average of the last three.
- What came only now and then (an ATM fee paid back) counts once it arrives.
- Income more than five days late is no longer expected.

### Paydays

A paycheck counts on its payday, not on the day the bank posts it: one deposited on Wednesday, December 30 for Friday, January 1 is January's income, in Budgets and in Analytics.

Set your paydays under **Settings**, **Paydays**:

| Setting | What to choose |
|---|---|
| **Frequency** | Every week, every two weeks, or every month. |
| **Payday** | Any one payday to count from. |
| **Early deposits** | Whether your bank pays early, and by how many days (below). |

The default is every two weeks on Friday, counted from January 1, 2027. A monthly payday on a day some months don't have is the last day of those months. The setting is saved on the server, so every device shares it.

The table there shows:

- your next three paydays;
- the days the paycheck for each may be deposited (**Deposit window**);
- the month it counts in (**Budget month**).

Some banks pay a paycheck out before the payday. **Early deposits** says so, and how many days before (1 to 5; at first it is on, with 2). Weekends don't count as days: with 2, a paycheck for a Friday can come from Wednesday on, and one for a Monday from Thursday on. Turn it off if your bank never pays early.

Income is taken for paychecks when it arrives as often as the setting says, within these days:

- **From** the first early day. With early deposits off, from the payday, or for a payday on a weekend, the Friday before.
- **To** two days after the payday.

Other income keeps the day it was posted. The emailed reports still count a paycheck on the day it was posted.

Ending a budget, thresholds, and per-category alert limits stay in `goldman budget` and `config.toml`.

## The Transactions view

Every transaction, newest first (the newest 100 show at once, and the older ones follow by themselves within a moment; how many there are is under the last one). The columns, from the left:

| Column | Shows |
|---|---|
| Date | The year, with the month and day under it. |
| Account | The account's name. |
| Link | What the row is linked with (below). |
| Description | The merchant, with the bank's description under it. Pending transactions are marked. |
| Amount | Money that left the account is red and money that came in green; a zero is uncolored. A pending amount is grey. |
| Plaid Category (hidden at first) | Plaid's detailed code for the transaction, else its primary one. |
| Transaction Category | The category, or **Needs a category**. |
| Transaction Category From (hidden at first) | Who chose the category: **Rule**, **Decision model**, **By hand**, or **Inherited** (from the pending transaction). |
| Budget Category | The budget category the transaction category belongs to. |

A charge whose purchases were linked to it is struck through and grey. The purchases carry its spending, and the category columns list theirs, one line for each purchase, in the same order in every column (a long name that wraps can push the lines apart).

- The search and the column headings stay in view as you scroll.
- Category names show in full, wrapping in a narrow window.
- The description and account are cut short with an ellipsis (point at it to read all of it).
- The small arrow at the end of a description, or → on the selected row, shows its whole row, wrapped (← closes it). Any number of rows can be open.
- When the columns don't fit, the table scrolls sideways.

What you can do in the table:

- **Link column**: marks what a row is linked with.

  | Mark | Marks |
  |---|---|
  | **Linked** (blue) | A purchase linked to the charge that paid for it. |
  | **Covers 3** (violet) | A charge that paid for three purchases. |
  | **Refund** | A refund linked to its purchase. |
  | **Refunded** | That purchase. |

  Point at **Linked** or **Covers 3**, or Tab to it from the selected row, to see the charge or the purchases; click it to show them together.
- **Search** (`/`): merchant, description, or either category, as you type. Enter, Escape, or the down arrow goes back to the table; Escape also empties the search.
- **Filter** (`F`): a panel with these filters:

  | Filter | Key |
  |---|---|
  | Budget category | `C` |
  | Transaction category | `T` |
  | Account | `A` |
  | Dates | `D` |
  | Linked or not | none |
  | Only those that need a category | `R` (switches this without the panel) |

  - Each change applies at once. Escape, **Done**, or a click outside closes the panel.
  - The button counts the filters in use, and each is a chip under the search: **×** removes it, **Clear all** (`X`) removes every one and the search.
  - Dates take `YYYY-MM-DD` at either end, or a quick range (this month, last month, the last 30 days, this year).
- **Columns** (`O`, or the **Columns** button above the table): one list of every column, with a check mark on those shown.
  - Enter or a click shows or hides the active one, and the list stays open.
  - **Shift+↑** and **Shift+↓** move it, and so do the arrows at the end of each column's line.
  - At least one column stays shown.
  - **Reset to the default columns** puts back the order and what is hidden.
  - You can also drag a heading, or press Alt+Left and Alt+Right on one.
  - The app remembers the arrangement.
- **Change the category** (`E`, or Enter, or a double click):
  1. Pick a category (type to filter).
  2. Choose whether to add a rule for transactions like it, as `goldman review` offers: no rule (the first choice), the exact merchant, merchants containing it, or the exact name.

  A new rule also sorts the transactions still waiting for a category. A choice made by hand is never overwritten. The server sends the budget alerts the change causes.
- **Select several**: each row starts with a checkbox.

  | To | Do this |
  |---|---|
  | Check a row | Click its checkbox, or press Space on the selected row. |
  | Check one more row | Ctrl+click. |
  | Check every row from the last one you started at | Shift+click, or Shift with the arrow keys, Home, End, Page Up, or Page Down. |
  | Check all the rows loaded | `Ctrl+A`, or the checkbox in the headings. |
  | Clear the checks | Escape. |

  The checks stay through a refresh and a sort; changing the filters or leaving the view clears them.
- **Actions**: the button beside **Columns** shows how many rows are checked, and opens a menu of what can be done with them. Checking a row moves nothing on the page.
  - With no row checked, the menu holds **Re-categorize…**, for transactions by date.
  - With rows checked it holds the items below, and **Re-categorize…** then covers just those rows.

  In the menu, Enter or Space on the button opens it, ↑, ↓, Home, and End move, and Enter runs. Escape, Tab, or a click outside closes it, keeping the rows checked; after Escape the table has the keys again, so a second Escape clears the checks.

  The keys below work with the menu closed or open. They act on the checked row when one is checked, and on the highlighted row when none is; a double click always means the row clicked.

  | In the menu | Key | Shown with rows checked |
  |---|---|---|
  | **Set category…** | `Shift+E`, `E` | Always. |
  | **Create rule…** | `M` | One row, or several that share a merchant or a description. |
  | **Link to charge…** | `L` | One Amazon or PayPal purchase. |
  | **Link to refunded purchase…** | `Shift+L` | One row of money that came back. |
  | **Unlink** (**Unlink its purchases** for a charge) | `U` | One linked row. |
  | **Show linked** | `V` | One linked row. |
  | **Re-categorize…** | `Shift+C` | Always. |
  | **Clear selection** | `Escape` | Always. |

  With several rows checked, `E` changes all of them, and `L`, `Shift+L`, `U`, and `V` say to check one transaction.
- **Set the category of the selected rows** (`Shift+E` or `E`, or **Set category…**): pick a category, then confirm.
  - The confirm names the count and the category, warns that rules and the decision model won't change these transactions afterwards, and counts the rows by the category they have now.
  - Each becomes your choice; a row already in that category by your choice is left as it is.
  - At most 500 at a time, and all or none: if one fails, none changes.
  - The message after it has **Undo**, which stays until you close it and puts back each row's category and how it was chosen, except a row you changed again since.
  - With one row checked, this is **Change the category**, with its offer of a rule.
- **Re-categorize the selected rows** (`Shift+C`, or **Actions** → **Re-categorize…** with rows checked): runs your rules and the decision model again on just those, in the [re-categorize dialog](categorizing.md#run-the-pipeline-again). Rows you chose a category for by hand, and inherited ones, stay; the dialog says how many.
- **Make a rule from this** (`M`, or **Create rule…**): opens the [rule dialog](#the-rules-view) filled in with the exact merchant (or the exact description when there is none) and, when the rows share one, their category. After you save, it offers to apply the rule to the transactions it matches now.
- **Link to a charge** (`L`): for an Amazon or PayPal purchase, the card charge that paid for it, from the charges within 10 days (those with the same amount first).
- **Link a refund to its purchase** (`Shift+L`): for money that came back, the purchase it is for, from the year before it (the same order, merchant, or amount first). See [Refunds](../USER_GUIDE.md#refunds).
- **Unlink** (`U`): undoes the links of a purchase, or of every purchase of a charge. A link goldman made itself is remembered as undone, so reconciling doesn't make it again.
- **Show what it is linked with** (`V`): the purchase, its charge, and the charge's other purchases.
- **Actions** → **Re-categorize…** with no row checked: the [re-categorize dialog](categorizing.md#run-the-pipeline-again), for transactions by date.
- **Import** (the button beside **Actions**, or `I`): brings in purchases from a file. Its one item, **Amazon orders**, takes the export zip and lets you choose what to import from it; see [Import in the desktop app](amazon-and-paypal.md#import-in-the-desktop-app).

## The Analytics view

Six views of the period's spending, under a strip of four figures:

| Figure | What it is |
|---|---|
| Spent | What is spent (so far, in the current period). |
| Budget left | The budget left across budgeted categories. |
| Savings rate | Income less spending, over income. |
| Projected total | The current period only: what is spent, plus recurring charges still due, plus the last two weeks' daily rate, without recurring merchants, for the days left. |

You step through periods as in [Budgets](#the-budgets-view) (`[`, `]`, `.`), and `K` switches between week, month, quarter, and year.

**Overview**, **Trends**, **Spending**, **Recurring**, **Largest purchases**, and **First-time merchants** are tabs. Click one, or press `V` and `Shift+V` for the next and previous (the left and right arrows move along the tabs when one has the focus).

| View | Shows |
|---|---|
| Overview | Each budget of the period's kind against the calendar, with its pace; see [Overview](#overview). |
| Trends | Fixed, variable, and discretionary spending, year over year, and the last twelve months; see [Trends](#trends). |
| Spending | Spending by day of the week and day of the month; spending by category with each one's share; the top 10 merchants with visits, average, and change from the period before (**new** when there was nothing then). |
| Recurring | Merchants that charge on a steady cadence at a steady amount; see [Recurring](#recurring). |
| Largest purchases | The period's 15 largest purchases. |
| First-time merchants | Purchases of $100 or more at a merchant you have not paid before the period. |

**By day of the week** and **By day of the month** each have a **Chart** / **Table** switch; the table lists the amount for each day. A chart's choice lasts until you close the app.

**Transactions** (`T`, or Enter) opens Transactions filtered to the selected row: a category for the period (or the month shown, in Trends; a category called `unclassified` shows the transactions without a category), a month, a merchant for the period, a recurring merchant at any date, or the purchase's merchant on its day.

Income is money in under a category named `income`, a paycheck on its [payday](#paydays). Interest in a contributions category is a contribution that also came in, so it adds to both sides of the net. Categories that don't count toward spending are left out, as in Budgets. The savings rate counts contributions as saved, not spent.

### Overview

Each budget of the period's kind is set against the calendar: spent, budget, and a bar with a line for how much of the period is gone, and its pace. The budgets furthest ahead come first. The paces are:

- **On pace**
- **A little ahead**: spending faster than time passes.
- **Ahead of pace**: more than 10 points faster.
- **Over budget**

### Trends

The view shows:

- **The split:** the period's spending in three parts:
  - fixed (housing, utilities, subscriptions, health);
  - variable (groceries, transport, and any other category);
  - discretionary (dining, entertainment, shopping, travel).
- **Year over year:** the period and the year to date against a year earlier, once there is a year of history.
- **The chart:** income and spending for the twelve months to the period's month (click a month for its transactions).
- **By category:** each category's spending that month against the month before and the average of the three before that, with the change and a six-month line. New categories come first, then the biggest change.
- **By month:** the twelve months one by one with the net, the share saved, and the running net.

### Recurring

A recurring merchant charges on a steady cadence (weekly, every 2 weeks, monthly, quarterly, yearly) at a steady amount. goldman finds them in the last two years of transactions.

- **Each row** has the latest amount, the last and next dates, and the cost a year.
- **The view** also has how many there are and their yearly total.
- **A rise:** a charge higher than the one before is marked with the rise. Point at the mark, or **Tab** to it from its selected row, to see what it went up from.
- **To be listed**, a merchant needs three charges (two for a yearly one), and the latest recent enough to look active.

This is worked out from your own transactions, so it can differ from `goldman recurring`, which asks Plaid.

## The Balances view

Every linked account with its newest balance, and your net worth. Each sync saves the balances the bank last gave Plaid (usually refreshed a few times a day, not live; goldman never asks Plaid for real-time balances, which Plaid bills per request).

- **Assets**, **Liabilities** (credit cards and loans), and **Net worth** at the top, with how net worth has changed since the first reading.
  - Under **Assets** and **Liabilities** is how many accounts each comes from. An account with no balance yet, or in another currency than US dollars, is in neither.
- **Net worth over time**: one point for each day a sync read balances, placed by date; an account not read that day counts at its latest reading.
  - The chart is shown once there are readings from two days.
  - **Chart** / **Table** shows the readings as a table instead. It holds the readings the chart showed, and the range buttons change them, and the zoom buttons are hidden.
  - The **Net worth** tile says how net worth moved over the readings in view ("since Sep 17", "from Aug 21 to Nov 16").
- **Range and zoom**: the buttons **1M** to **All** choose how far back the chart goes, ending at the last reading (a range that reaches past the first reading is disabled, and its tip says why; **R** opens the same choice, and the app remembers it). Zoom in time and in dollars:
  - The mouse wheel zooms time around the pointer; **Shift** and the wheel zooms the dollar axis. When the chart is zoomed all the way out the wheel scrolls the page again.
  - Drag to move the chart. Drag along the time axis, or along the dollar axis, to select a span to zoom to; **Escape** cancels a drag.
  - **Time** (earlier, out, in, later) and **Dollars** (out, in, **Fit**) buttons do the same without a mouse. With the chart focused, the arrow keys move it; **+** and **-** zoom in and out, and **0** (or **Reset**) shows the whole chart again.
  - The chart doesn't zoom past three days or five dollars, or beyond the readings. A zoom you made by hand lasts while you change theme or visit another view, but not a restart; the range does.
- The accounts: institution, name and mask, type, **Balance**, **Available**, **Limit** (cards), and **Updated**.
  - **Balance** is what it is worth to you: what you owe on a card or loan is negative, in red.
  - **Updated** reads `never` for an account not read yet.
  - Accounts on removed Items are left out, and amounts not in US dollars are left out of the totals.
- **Transactions** (`T`, or Enter): the selected account's transactions.
- With no accounts yet, the page has a **Link an account** button, which does what the one on [Institutions](#the-institutions-view) does.

## The Categories view

Your budget categories, each followed by its transaction categories (see [Two levels](categorizing.md#two-levels-transaction-categories-and-budget-categories)), with the same changes `goldman budget category` and `goldman txn-category` make.

- A line under each name gives its description.
- A budget category shows its current cap (change it in [Budgets](#the-budgets-view)) and whether it counts toward spending.
- Each row shows how many transactions it has (a budget category's count includes its archived transaction categories). Click the count, or press **T**, to see those transactions in Transactions.
- Transactions' category picker ends with **Manage categories…**, which opens this view.
- The heading row and the buttons above the table stay in view as you scroll.

What you can do here:

- **Add** (`A`): a budget category, or a transaction category under one. Whether a budget category counts toward spending is chosen here and can't be changed afterwards, as in the command line.
- **Rename** (`R`) and **Edit description** (`D`).
- **Make its budget a target (contributions)**, or a limit again, in a budget category's **…** list: see [Budgets](#the-budgets-view).
- **Move to another budget category** (`M`): for a transaction category. Budget alerts the move causes are sent by the server.
- **Archive** or **Restore** (`Delete`). Archiving never deletes: it hides a category and is how you undo a category you added. An archived category is listed after you choose **Show archived** (`V`).
  - A budget category can't be archived while it has transaction categories that aren't archived (the dialog names them: move them first).
  - Archiving a budget category that has a budget ends that budget, which the dialog says first.
  - A transaction category can't be archived while an enabled rule uses it; disable the rule on the [Rules](#the-rules-view) page or with `goldman rules disable`.
  - Restoring a budget category does not bring back the budget its archive ended.
  - A transaction category can't be restored while its budget category is archived.
- **Re-categorize…**: runs your rules and the decision model again over the categories they chose (see [Run the pipeline again](categorizing.md#run-the-pipeline-again)).
  - After you add, rename, describe, move, archive, or restore a transaction category, a message offers it too; it stays until you use or close it.
  - An archived category's transactions stay in it until you re-categorize.
- When the server has no categories yet, **Add the starter set** makes the budget categories and transaction categories that `goldman budget init --with-txn-categories` does; the page shows that command too.

Changes made from the command line show up in the open page.

## The Rules view

Your [rules](categorizing.md#rules), in the order they are tried, with these columns:

| Column | Shows |
|---|---|
| **Priority** | The rule's priority; lower is tried first. |
| **When** | Each condition on its own line, joined by "and" and "or". |
| **Category** | The category the rule sets. |
| **Budget Category** | The budget category that one belongs to. |
| **Added by** | **You**, **Correction**, or **Plaid categories**: a rule on one of Plaid's own categories at a priority `goldman rules init` uses, 900 or 1000. |
| **Matches** | How many transactions it matches now. |
| **On** | A switch. |

The narrowest window leaves out **Added by**; the search still finds it.

- **Search** (`/`) the text, the category, or who added a rule. **Hide disabled** (`V`) is on at first. **Hide Plaid categories** (`P`) hides the rules whose only conditions are one Plaid category and, if any, an amount, such as those `goldman rules init` makes.
- **New rule** (`A`) and **Edit** (`E`; Enter lists the row's actions) open the same dialog:
  - **When** and **and** rows: a field, how it matches, and the text, or **from** and **to** for an amount (leave one as `any`). **+ and** adds a condition that must hold too. **+ or** adds another card, and the rule matches when all the conditions of any one card hold. **×** removes a condition; a card goes with its last one.
  - **Set transaction category to** (type to find one by name or description) and **Priority** (lower is tried first).
  - **Matches**, once every condition is filled in: how many transactions, the newest four of them, and, once a category is chosen, how many **Will change**, are **Already there**, are decided by an **Earlier rule**, or were **Set by hand**. A row that won't change is grey; point at it to see why.
  - **Test here**: type a description, which stands for the merchant too. Amount, account and Plaid category are asked when your conditions use them.
    - It shows the category such a transaction would get with this rule added, which rule decides, and whether this one matches.
    - When the answer depends on something not filled in, **Depends on** names it and lists what could happen.

  What's wrong with a field (nothing typed, a regex that doesn't compile, **from** above **to**) is shown beside it, and the rule isn't saved until it is right.
- **Disable** or **Enable** (`D`, or the switch). A disabled rule stops sorting new transactions; those it sorted keep their category.
- **Apply to existing transactions** (`R`): after a confirm with the new category and the counts, moves the transactions the rule matches now to its category. Transactions you categorized by hand stay, and so do those a rule tried earlier decides. Saving a rule that would change any offers the same.
- **Delete** (`Delete`): after a confirm. Transactions it sorted keep their category.

The decision model and categories with clear descriptions stay the main way transactions are sorted. A rule is for what a description can't tell the model, such as which of your accounts a transfer went to.

## The Alerts view

The budget and large-charge alerts the server has emailed (see [Alerts](alerts.md#alerts)), newest first, as `goldman alerts list` shows them: when, the kind (**Budget** or **Charge**), what it was about, and whether it was sent or is still being sent. With no `[email]` in the server's `config.toml`, no alerts are sent and the list stays empty.

## The Institutions view

The institutions the server syncs (its Items, see [Linking accounts](../USER_GUIDE.md#linking-accounts)), with the server's Plaid environment (`sandbox` or `production`): each institution's accounts (name, last four digits, kind), the day it was linked, and its status, which the app asks Plaid for each time the view opens:

| Status | Means |
|---|---|
| **Checking…** | The app is still asking Plaid. |
| **Unknown** | Plaid couldn't be asked; the message says why. |
| **Connected** | Plaid can read the institution. |
| **Needs your login** | The institution wants you to sign in again: **Fix login**. |
| **Institution unavailable** | The institution isn't answering Plaid; try again later. |
| **Not at Plaid** | Plaid no longer knows this link: remove it and link the institution again. |
| **Problem** | Another error; hovering over the badge names it. |

- **Link an account** (`A`): opens Plaid Link in a window of its own.
  - Pick the institution, sign in, and choose the accounts, as in [Link an account](../USER_GUIDE.md#link-an-account). When it is done the window closes and the app says what happened.
  - An institution that has you sign in on its own site (OAuth) opens that in another window; finish there and Plaid carries on.
  - If the institution is already linked with some of the same accounts, the app asks whether to **Fix the existing link**, **Replace it**, or **Cancel**.
- Each row ends with **Fix login** and **Remove** buttons, which act on that row's institution; the keys act on the selected row.
- A name too long for its column is cut short; the arrow beside it, or → on the selected row, shows it all.
- **Fix login** (`F`): Plaid Link for the selected institution, to sign in again or change which accounts it shares.
- **Remove** (`Delete`): after you confirm, deletes the link at Plaid and on the server (see [Remove an account](linking-accounts.md#remove-an-account)). Its transactions stay.

Closing the Link window cancels: nothing is linked or changed. Importing Items stays in [`goldman link import`](linking-accounts.md#import-items-from-the-plaid-quickstart).

## System

Opened with **System** under **Configuration** in the sidebar, or with G then S. It works without a server too, with only the cards about the app. The cards are in three sections: **Client and server**, **Syncing and jobs**, and **Diagnostics**.

| Card | What it shows |
|---|---|
| goldman | The client's version and the server's, each with its API version. The older of the two is marked **Outdated**. |
| Client | The connection (with the server's response time and any last error), the web engine, and where configuration and shortcuts are saved. Has **[Disconnect](server-and-clients.md#disconnect-a-device)**, which reads **Disconnected**, greyed, with no connection. |
| Server | Address, certificate, data folder, database, log file, Plaid environment, webhook loop state (with its last error), and uncategorized count. Has **Change servers**, or **Connect to a server** with no connection. |
| Connected clients | The clients connected now, and the others the server knows; see [Connected clients](#connected-clients). |
| Institutions | When each last synced, and whether it is connected or needs a new login. |
| Latest jobs | The last five jobs, or all the server remembers with **Show all**; see [Latest jobs](#latest-jobs). |
| Schedule | What the server runs by itself, with next runs. **Custom** marks non-defaults. **Change the schedule** sets how often it syncs and when other jobs run, or turns one off, as `goldman schedule set` does. It takes effect at once. |
| Health checks | **Run the checks** runs `goldman doctor` on the server. |
| Logs | The server's log, or this app's (**Client**) since it started, from the level you pick; see [Logs](#logs). |
| Server configuration | The server's effective configuration, without its secrets, as `goldman config show` prints it. |

In the first three cards, the button at the end of a row (versions, web engine, paths, address, and certificate) copies the value alone, and a notice says it was copied.

### Connected clients

The card lists the clients connected now, this device first (**You**). After them, as **Offline**, come:

- the others that have called since the server started, with their last call;
- the devices that have a token but haven't called.

| For each client | Shows |
|---|---|
| Program | **App**, or **CLI** for the command line. |
| Version | In yellow when outdated. |
| Platform | Its platform. |
| Address | Its address. |
| Status | Its status and since when: when it connected or, offline, its last call. |
| Requests | How many requests it has made since the server started. |

- Only an open desktop app stays connected; the command line calls and leaves.
- A client that lost the server for less than five minutes (while it restarted for an upgrade, say) keeps the time it first connected.
- Versions up to 0.36 don't report that, so theirs reads **Before** the time they came back when the server has restarted since.
- Versions before 0.36 don't report a platform.

### Latest jobs

- A sync says which institutions changed and which failed.
- A job's arrow opens what each institution did, the exact times, and everything the server logged while it ran.
- A sync where an institution failed starts open.

### Logs

- **Follow:** new lines show as they are written, and **Follow** keeps the newest in sight.
- **Read older lines:** scroll up, and Follow turns off. The lines stay where they are, and the foot of the card counts the new ones.
- **Go back to the newest:** click that count, scroll back to the end, or turn Follow on.
- **Filter:** type in **Filter** to narrow the lines, new ones too.
- **Copy:** **Copy** copies the lines shown.
- **Sync lines:** **Sync** writes a line when it starts, one for each institution, and one when it finishes.
- **Server gone:** if the server goes away, the lines stay until it is back.
- **Debug lines:** the server keeps them only when it runs with `--log-level DEBUG`.

## About

**About** at the bottom of the sidebar (or G then A, or the command palette) shows:

- the author, and a link to the project's page, which opens in your browser;
- the app's version and its API version;
- the commit the app was built from (`unknown` for a build from a source archive);
- the web engine, the platform, and the locale.

**Changelog** and **Apache-2.0 License** open the text below, and close it on a second press. The changelog lists the releases up to the one you are running on the left, and shows the notes of the selected one.

About has keys of its own, listed at its foot. They can't be changed in Settings.

| Key | What it does |
|---|---|
| C | Show or hide the changelog |
| L | Show or hide the license |
| O | Open the project's page |
| Up, Down | Previous or next release, or scroll the license |
| Page Up, Page Down | Scroll the release notes or the license |
| Home, End | Newest or oldest release, or the top or bottom of the license |
| ESC | Close the dialog |

A click outside also closes it.

## Keyboard shortcuts

Every action is a command with a name, and most have keys. **?** lists every shortcut in Settings.

**Ctrl+K** opens the command palette:

- Type part of a command's name, then **Enter** runs it. The palette shows each command's keys.
- The commands of the page you are on come first, under **On this page**; those that work anywhere follow, under **Everywhere**.
- **PageUp** and **PageDown** move through the list a screenful at a time.
- The bar at the bottom lists the palette's own keys (**ESC** closes it).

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
| none | Disconnect from the server… | `server.disconnect` |

These work only in their view:

| Keys | Command | Name |
|---|---|---|
| [, ] | Budgets: previous, next month | `budgets.period.previous`, `budgets.period.next` |
| . | Budgets: this month | `budgets.period.current` |
| E | Budgets: edit the budget | `budgets.edit-cap` |
| A | Budgets: add a budget | `budgets.add` |
| T | Budgets: show the category's transactions | `budgets.show-transactions` |
| / | Transactions: search | `transactions.search` |
| F | Transactions: open the filter panel | `transactions.filter.open` |
| C, T, A, D | Transactions: filter by budget category, transaction category, account, dates | `transactions.filter.category`, `.transaction-category`, `.account`, `.dates` |
| R | Transactions: only those without a category | `transactions.filter.review` |
| X | Transactions: clear the filters | `transactions.filter.clear` |
| I | Transactions: import Amazon orders | `transactions.import` |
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
| Shift+S | Budgets, Transactions, Analytics, Balances, Alerts, Institutions: reverse the sort | `budgets.sort.reverse`, `transactions.sort.reverse`, `analytics.sort.reverse`, `balances.sort.reverse`, `alerts.sort.reverse`, `institutions.sort.reverse` |

The palette lists a view's commands while you're in it, and only those that apply to the selected row. Two views may give the same keys to different commands.

The other lists that open in the middle of the window (categories, accounts, charges, rules, columns) work like the palette: type to filter, **↑** and **↓**, **PageUp** and **PageDown**, **Home** and **End**, **Enter**, and **ESC** or a click outside to close. The bar at the bottom lists the keys.

"G then B" is a chord: press G, let go, then B within 1.5 seconds; the top bar shows `G …` while it waits. In a text field, keys type text; only shortcuts with Ctrl, Alt, or Meta, and the function keys, work there. Escape closes a dialog, or the notices at the corner of the window when no dialog is open.

## Change a shortcut

In **Settings**, under **Keyboard shortcuts**:

| To | Do this |
|---|---|
| Add a shortcut | Choose **+** (in the **Actions** column) beside a command and press the keys: one stroke, or two in a row for a chord. Escape cancels. |
| Remove a shortcut | **×** |
| Put back a command's own | **Default** (also in **Actions**, shown once a command is changed) |
| Put back every one | **Reset all** |

Two commands with the same keys, or where one's keys start the other's chord, are flagged in red and listed above the table.

Your changes are saved in `keybindings.toml`, beside `config.toml`, which you can also edit by hand; the app reads it when it starts. Each line names a command and gives a key, a list of keys, or `[]` for none:

```toml
"palette.open" = "Ctrl+P"
"view.budgets" = ["1", "G B"]
"app.quit" = []
```

- **Keys** are written as modifiers (`Ctrl`, `Alt`, `Shift`, `Meta`) and a key, joined by `+`: a letter (`Ctrl+Shift+R`), a character (`?`, `Ctrl+,`), or a named key (`Enter`, `Escape`, `Space`, `ArrowUp`, `PageDown`, `F5`).
- **Shifted characters:** write the character Shift types rather than Shift and the key: `?`, not `Shift+/`.
- **Chords** are two strokes separated by a space.
- **Escape, Tab, and Shift+Tab** can't start a shortcut.
- **A line the app can't use** (an unknown command, a key it doesn't know) is ignored and named in Settings; the rest still applies.
- **Saving from Settings** rewrites the file, without your comments.

## Theme

The app has three themes: **day** (light), **dusk** (dimmed and warm), and **night** (dark). There are five choices:

- **Day**, **Dusk**, and **Night** fix the theme.
- **Auto** goes by the time of day: day from 07:00, dusk from 18:00, and night from 21:00 until 07:00 the next morning.
- **System** follows your desktop: night when it is dark, day when it is light. It changes when the desktop does.

Pick one in any of these ways:

- The five buttons at the bottom of the sidebar. Hover over **Auto** or **System** to see the theme they give now, and for Auto until what time, on a 12-hour clock.
- **Settings**, **Appearance**.
- Ctrl+Shift+L, to cycle through them.

The default is **System**. The choice is saved as `theme` in `[client]` of `config.toml`.

To change when Auto switches, set **Day from**, **Dusk from**, and **Night from** under **Settings**, **Appearance** (or **Reset to defaults**); they are shown while **Auto** is chosen.

- **Order:** the times are local time and must come in that order within one day: a dusk that runs past midnight isn't possible.
- **A change that breaks the order** is refused under the fields, and the saved times stay as they were.
- **Saved as** `auto_day_from`, `auto_dusk_from`, and `auto_night_from` in `[client]`.
- **Format:** your system may show the time fields in 12-hour form; they are saved as 24-hour `HH:MM`.

Old files with `theme = "light"` or `"dark"` still work: they read as day and night, and are rewritten as such the next time you choose a theme.
