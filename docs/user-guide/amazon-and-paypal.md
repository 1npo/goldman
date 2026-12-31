# Amazon and PayPal purchases

Part of the [goldman user guide](../USER_GUIDE.md).

## Importing Amazon orders

Your bank only shows "AMZN Mktp US" for an Amazon charge. Amazon's own order history says what you bought. goldman imports that history, one transaction per order line, so each line gets its own category and a single card charge can spread across several budget categories.

### Request the export

1. Sign in at amazon.com and find Amazon's page for requesting a copy of your data. Its name and location change from time to time; searching Amazon's help for "request my data" finds it.
2. Ask for "Your Orders" and submit. Amazon emails a link when the export is ready.
3. Download the zip (named `Your Orders.zip` in the export goldman was written against). It is large because it holds delivery photos; goldman reads the two spreadsheets it needs from inside the zip and never unpacks it.

Do not unzip it first; goldman wants the zip.

goldman reads the zip on the computer that has it and sends the server only the orders. So that computer and the server need goldman releases that agree on this: update both. Otherwise the import is refused with `The server can't take Amazon orders from this app. Update goldman on the server.` (the app), or `This server takes the orders read out of the zip, not the zip itself: update goldman on the computer that sent it` (an older command line). A newer command line talking to an older server says `The upload is not a readable zip file`: the zip is fine, so update the server.

You can import from the desktop app, choosing what to take, or from the command line.

### Import in the desktop app

1. On the Transactions page, click **Import**, then **Amazon orders** (or press `I`).
2. Drop `Your Orders.zip` on the window, or click **Choose file**. One `.zip` of up to 256 MiB.
3. Check what the file holds. Nothing is imported yet.
   - A card each for **Orders**, **Digital Orders**, and **Returns**: the number of items, their total, and the first and last date.
   - **Rows that can't be imported**: cancelled orders, free digital items, and the like.
4. Choose what to take. The cards and the count at the bottom follow your choice.

   | To | Do this |
   |---|---|
   | Leave a kind out | Untick its card. |
   | Set the dates | Type **From** and **To** (`YYYY-MM-DD`, both included). From starts at the day of the oldest transaction goldman has from anywhere else (with none, the file's first day), To at the file's last day. |
   | Set the dates on the chart | Drag a handle at either end of the shaded range, or drag the range itself. Drag across the chart outside the shading for a new range (when everything is shaded, anywhere). With a handle focused, the arrow keys move it a day, **Page Up** and **Page Down** 30 days. |
   | See the counts as numbers | **Chart** / **Table**: a table of each month or year, with the items of each kind. Orders are solid on the chart, digital orders striped, and returns dotted. |
   | Read one month or year | Point at its bar. |
   | See the chart by year | Click **Year**. |

   An order line counts by the day it shipped (by the order date until it ships), a digital one by its order date, and a return by the day of the refund.
5. Click **Import**. The dialog then says **Imported**, with how many items were added, updated, and unchanged, how many are linked to card charges, and how many are to review. A count of zero is left out. The last two cover all your transactions, not only this import.

If the server doesn't answer, the dialog says why and the button reads **Retry**. **Cancel** or **×** closes the dialog; an import the server already has still finishes there.

### Import from the command line

Run this on any client:

```sh
goldman import amazon "Your Orders.zip"
# Read 12 rows (importing orders from 2026-01-01 on)
# Order lines: 7 added, 0 updated, 0 unchanged
# Refunds: 1 added, 0 updated, 0 unchanged
# Skipped 4: 3 before the start date, 1 cancelled order
# 8 transactions waiting for classification
# Reconciled: 5 purchases linked ($84.17), 0 ambiguous, 1 order shipment without a charge, 0 Amazon-looking charges without an order
```

Importing is safe to repeat on every new export. Lines already imported and unchanged are left alone, and an order that has shipped since the last import is updated. Nothing is ever removed, so a smaller export doesn't undo earlier ones.

By default the command imports orders from the day of the oldest transaction it has from anywhere else, so years of older Amazon history don't flood the review queue. `--since YYYY-MM-DD` picks a day; `--all` imports everything; `--dry-run` shows the counts and writes nothing. See [`goldman import amazon`](reference.md#goldman-import-amazon).

New lines are categorized like any other transaction: rules first, then the decision model, then `goldman review`. On imported order lines, a `merchant` condition reads the product name, because every line has the merchant `Amazon`. So a rule on the merchant `Amazon` does not match them; write rules on the product name instead.

### What an imported order looks like

- Each line is a transaction in an account named `Amazon orders` (it shows in `goldman accounts` and has no balance, so it never appears in balances or net worth).
- The amount is the line's total including tax. The date is the ship date; until the order ships the line is pending and dated by the order date.
- A refund is a deposit named `Refund: <product>`. It gets the category of its order's lines when they all share one (shown as `inherited`); otherwise it is classified like any other transaction.
- Digital purchases (Kindle books, Prime Video, the annual Prime fee) come from the export's `Digital Content Orders.csv` and are imported the same way, dated by the order date.
  - Amazon doesn't say which card paid for them, so goldman links one only when exactly one charge of that amount fits.
  - Free digital items are skipped.
- Non-dollar orders keep their own currency and are not converted.

An order line and the card charge that paid for it are the same purchase, so goldman links them and counts it once. See [How Amazon and PayPal purchases are reconciled](#how-amazon-and-paypal-purchases-are-reconciled).

## How Amazon and PayPal purchases are reconciled

A $25 order is an order line in the Amazon export and a $25 charge on your card. Counting both would double your spending, so goldman links the two:

- the order line carries the description and the category;
- the card charge is left out of budgets, reports, spending totals, and the review queue.

Nothing is deleted; unlinking brings the charge back.

goldman links automatically after `goldman import amazon` and after every sync, scheduled or webhook-driven. You can also run it any time with [`goldman reconcile`](reference.md#goldman-reconcile).

**The rule is exact totals only.** Lines of one order that shipped on the same day are added up. A card charge matches that total when it:

- equals it to the cent;
- is on the card the order was paid with (the last four digits in Amazon's export);
- is dated from five days before to three days after the ship date.

An order whose shipments were charged as one lump is matched as a lump. A refund links to the credit of the same amount on your card.

If more than one charge fits, goldman prefers the nearest date, then a charge whose merchant looks like Amazon. If it still can't tell, it links nothing and lists the case as *ambiguous*. It never guesses.

What "unmatched" means, as `goldman reconcile --verbose` shows:

- **no charge**: an order shipment with no card charge of that exact total. Gift-card or split payments, a card goldman doesn't know, or a charge that hasn't posted yet. The order line still counts, once.
- **no order**: a charge that looks like Amazon but no order line explains it (a Prime fee that isn't in the digital export, an order newer than your last export). It still counts, once.
- **ambiguous**: several charges fit. Both sides still count until you decide.

To decide by hand:

| Command | Does |
|---|---|
| `goldman reconcile link LINE-ID CHARGE-ID` | Links an order line to a charge |
| `goldman reconcile unlink LINE-ID` | Undoes a link |

`goldman reconcile --verbose` prints the ids of the charges it listed; order line ids look like `amazon:<order id>:<asin>:1`.

A link you make by hand is never removed by the automatic run; if its totals stop adding up, `--verbose` flags it.

`unlink` on an automatic link sticks: goldman remembers the pair and never links it again, though the purchase is still listed as unmatched. Linking the pair by hand forgets that.

### PayPal

PayPal is linked to your bank through Plaid like any other account, so goldman sees each PayPal payment twice: once on the PayPal account (`Payment to ETSY INC`) and once on the card or bank account that funded it (`ETSY INC`, or `PAYPAL *ETSY`).

The same rule applies, with PayPal's side as the *purchase* and the funding charge as the *charge*. The PayPal payment links to a card or bank charge that:

- is exactly the same amount;
- is dated from two days before to five days after the PayPal date.

PayPal does not say which card paid, so any card or bank account can match. When several charges fit:

1. The nearest date wins.
2. Then a charge that says PayPal wins.
3. A tie that remains is reported as ambiguous.

A PayPal refund (money in) links to the matching credit the same way.

What is **not** de-duplicated, and why:

- **A PayPal payment with no funding charge** (on real data, more than half of them, mostly food delivery and rides) is the only record of that spend, so it keeps counting. `goldman reconcile` reports these as a count and a dollar total, not row by row.
- **A card or bank charge that mentions PayPal but has no PayPal payment** (a purchase paid straight from a card through PayPal's checkout, say) is also the only record, and keeps counting. `--verbose` lists them as `no PayPal`.
- **A transfer that tops up your PayPal balance** moves your own money between accounts. Plaid labels these as transfers, which a `transfers` transaction category under the `transfers` budget category (see `goldman rules init`) leaves out of spending.

PayPal purchases stay at the level of a vendor (`Etsy`, `Valve`): goldman has no list of what you bought, because PayPal doesn't give it to goldman. The PayPal REST API would add that for some payments, but goldman deliberately does not use it, so there is nothing to set up and no PayPal credentials to keep.
