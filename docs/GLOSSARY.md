# Glossary

goldman tracks spending from bank and card accounts and warns when it nears a budget. These are the words the project uses for its own ideas.

## Accounts and transactions

**Institution**:
A bank, card issuer, or other company that holds accounts.
_Avoid_: bank (as the general word), provider

**Item**:
One login at one institution, covering one or more accounts, or the imported Amazon orders, which have no login. An institution can have more than one Item.
_Avoid_: institution (for the login), bank connection, link

**Account**:
One bank, card, loan, or investment account, or the account that holds imported Amazon orders.

**Account linking**:
Giving goldman access to a login through Plaid, which creates an Item.
_Avoid_: connecting (that is a client reaching the server)

**Takeover**:
A newly linked account carrying on from the same account of a removed or replaced Item, so that the history both downloaded counts once.
_Avoid_: merge, migration

**Transaction**:
One movement of money into or out of an account, or one imported Amazon order line or refund.

**Pending transaction**:
A transaction the institution has reported but not yet settled. The posted transaction replaces it and keeps its transaction category.

**Posted transaction**:
A transaction the institution has settled.
_Avoid_: cleared, completed

**Sync**:
Downloading what changed in each Item's transactions and balances since the last time.
_Avoid_: fetch, pull, refresh

**Bank refresh**:
Asking Plaid to check an institution for new transactions right away, before a sync.
_Avoid_: refresh (on its own, which means reloading a view in the app)

**Balance**:
What an account held or owed when a sync read it.
_Avoid_: snapshot, reading

**Net worth**:
The balances of all accounts together, with what is owed subtracted.

## Linked transactions

**Purchase**:
A transaction that records what was bought, such as an Amazon order line or a PayPal payment.
_Avoid_: detail, order (for one line)

**Charge**:
A card or bank transaction that takes money from an account, including one that paid for purchases recorded elsewhere.
_Avoid_: settlement, funding charge, outflow

**Payment**:
Money paid out once, however many transactions record it. A charge and the purchases it paid for are one payment.
_Avoid_: purchase (which is one thing bought)

**Charge link**:
The pairing of a purchase with the charge that paid for it, so that the money counts once. One charge can cover several purchases.
_Avoid_: transaction link, link (on its own), match

**Reconciliation**:
Finding and creating charge links automatically.
_Avoid_: matching, de-duplication

**Refund**:
Money returned for a purchase.
_Avoid_: credit, return

**Refund link**:
The pairing of a refund with its purchase, so that the refund takes back what the purchase added to its budget.
_Avoid_: link (on its own)

## Categories and rules

**Transaction category**:
What one transaction is, as finely as you like, such as `utility-electric`. Each belongs to one budget category.
_Avoid_: category (when the level matters), subcategory

**Budget category**:
A group of transaction categories that budgets, reports, and alerts add up, such as utilities. It either counts toward spending or doesn't.
_Avoid_: category (when the level matters), bucket

**Plaid category**:
Plaid's own description of a transaction, which a rule can match on. It is neither a transaction category nor a budget category.
_Avoid_: PFC, personal finance category

**Rule**:
One or more conditions on a transaction and the transaction category that matching transactions get.

**Decision model**:
The outside model that picks a transaction category when no rule matches.
_Avoid_: Jev (one such model), classifier, AI

**Categorize**:
To give a transaction its transaction category, by hand, by rule, or by the decision model.
_Avoid_: classify, sort, tag

**Re-categorize**:
To run the rules, the decision model, or both again over transactions, leaving choices made by hand alone.
_Avoid_: reclassify (except as the command `goldman reclassify`), run the pipeline again

**Needs a category**:
The state of a transaction that has no transaction category yet.
_Avoid_: uncategorized, unclassified, needs review, queued for review

**Unclassified**:
The name under which money that needs a category is totaled and filtered, in reports, database views, and `--category`.
_Avoid_: unclassified as a description of a transaction (it needs a category)

**Review queue**:
The transactions that need a category, taken one at a time.
_Avoid_: backlog, inbox

**Archive**:
To hide a category from new use without deleting it or changing past transactions.
_Avoid_: delete, remove, retire

## Budgets and income

**Budget**:
The amount planned for a budget category over a week, month, quarter, or year. It is a limit, except for a contribution category, where it is a target.
_Avoid_: cap, limit

**Allocation**:
The amount a budget sets for its budget category in one budget period.
_Avoid_: cap, limit

**Budget period**:
The week, month, quarter, or year that a budget covers.

**Effective date**:
The date from which a changed budget applies, from the first period that starts on or after it.
_Avoid_: start date

**Threshold**:
A share of a budget at which an alert is sent.

**Spending**:
Money paid out, less refunds, in budget categories that count toward spending.
_Avoid_: spend, outflow, expenses

**Contribution**:
Money put into savings, donations, or the like, including interest earned there.
_Avoid_: saving, deposit

**Contribution category**:
A budget category whose budget is a target to reach, so that going past it is good.
_Avoid_: savings category

**Target**:
The budget of a contribution category.
_Avoid_: goal, cap

**Income**:
Money that arrives under the `income` budget category. Interest in a contribution category is not income.
_Avoid_: money in, earnings

**Expected income**:
The income a month should bring: what has arrived and what regular income is still to come.
_Avoid_: upcoming income, estimated income

**Payday**:
The day a paycheck is due, which decides the month it counts in even if it is deposited earlier.
_Avoid_: pay date, deposit date

**Surplus**:
Expected income and interest that no budget claims.
_Avoid_: unallocated, leftover

**Pace**:
How spending so far compares with how much of the budget period has passed.

**Recurring charge**:
A charge that repeats at a steady interval.
_Avoid_: subscription (which is also a budget category), stream

## Reports and alerts

**Report**:
An emailed summary of one period's spending.

**Alert**:
An email sent as soon as a budget passes a threshold or a single large charge appears.
_Avoid_: notification, warning

**Budget alert**:
An alert that a budget category's spending has reached a threshold of its budget.

**Large-charge alert**:
An alert that one charge is over the single-charge limit.
_Avoid_: single-charge alert

## Server and clients

**Server**:
The machine or program that holds the data and secrets and does the scheduled work.
_Avoid_: listener, daemon, host

**Client**:
The command line or the app, when it reaches the server.

**App**:
goldman's desktop window.
_Avoid_: UI, GUI, desktop client

**Server identity**:
The server's certificate and key, made once, which clients recognize by the certificate's fingerprint.

**Device**:
One machine, or one use of a machine, that the server has issued a token to, under a name such as `laptop`.
_Avoid_: user, account

**Device token**:
The secret a client sends with each request. The server keeps only a hash of it, and revoking it ends the client's access.
_Avoid_: password, API key, session, token (on its own)

**Paired**:
A device is paired with a server while the server holds its token.
_Avoid_: registered, linked (that is Account linking and Charge link)

**Disconnect**:
Ending a client's pairing: its token is deleted on the server, then on the device. **Disconnect anyway** deletes it on the device only, so the device stays paired.
_Avoid_: log out, sign out

**Access token**:
The secret Plaid gives for reading one Item. Only the server holds it.
_Avoid_: token (on its own), Plaid token

**Job**:
One run of work the server does, such as a sync, a report, or a backup.
_Avoid_: task, run

**Schedule**:
When the server starts each kind of job by itself.

**Webhook**:
A message from Plaid saying that something changed for an Item.

**Relay**:
The separate service that receives Plaid's webhooks and queues them for the server.
