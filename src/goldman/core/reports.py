"""Build the data behind a periodic report: totals, categories, budgets, and more.

Rendering lives in `adapters/email.py` and the templates; this module only decides
what the report says, so it needs no I/O beyond the repositories.
"""

from dataclasses import dataclass
from datetime import date, timedelta

from goldman.core.classification import review_queue
from goldman.core.models import ItemStatus, Transaction
from goldman.core.money import Money
from goldman.core.periods import (
    MONDAY,
    Period,
    PeriodKind,
    period_containing,
    previous_period,
)
from goldman.core.repositories import UNCLASSIFIED, Database, TransactionFilter
from goldman.core.transaction_categories import (
    budget_categories_by_transaction_category,
)

REPORT_KINDS: dict[str, PeriodKind] = {
    'daily': PeriodKind.DAY,
    'weekly': PeriodKind.WEEK,
    'monthly': PeriodKind.MONTH,
    'quarterly': PeriodKind.QUARTER,
    'annual': PeriodKind.YEAR,
}
"""Report names (as typed on the command line) and the period each one covers."""

INCOME_CATEGORY = 'income'
"""Doesn't count toward spend, but its deposits are what the report calls money in."""
TOP_MERCHANTS = 5
LARGEST_TRANSACTIONS = 5


@dataclass(frozen=True, slots=True)
class BudgetLine:
    cap: Money
    spent: Money
    remaining: Money
    fraction: float


@dataclass(frozen=True, slots=True)
class CategoryLine:
    name: str
    spend: Money
    count: int
    budget: BudgetLine | None


@dataclass(frozen=True, slots=True)
class MerchantLine:
    name: str
    spend: Money
    count: int


@dataclass(frozen=True, slots=True)
class TransactionLine:
    date: date
    name: str
    account: str
    category: str
    spend: Money


@dataclass(frozen=True, slots=True)
class ReportData:
    name: str
    period: Period
    money_in: Money
    """Deposits and refunds, gross; transfers and card payments are left out."""
    money_out: Money
    """Purchases as a positive number, gross; transfers and card payments left out."""
    spend: Money
    """Net spend: the sum of `categories`, so refunds reduce it."""
    previous_spend: Money
    categories: tuple[CategoryLine, ...]
    merchants: tuple[MerchantLine, ...]
    largest: tuple[TransactionLine, ...]
    budget_period: Period | None
    """What the budget lines cover: the report's period, or for a daily or weekly
    report, the month that period ends in (month to date)."""
    review_count: int
    attention: tuple[str, ...]
    """Items that need the user, as `'Bank: login_required'`."""

    @property
    def spend_change(self) -> Money:
        return self.spend - self.previous_spend

    @property
    def title(self) -> str:
        return f'Goldman {self.name} report: {self.period.label}'


def due_report(kind: PeriodKind, today: date, week_start: int = MONDAY) -> Period:
    """The period of `kind` that just ended before `today`: yesterday, last full week,
    last month, last quarter, or last year."""
    return previous_period(period_containing(kind, today, week_start))


def _months_of(period: Period) -> list[Period]:
    """The calendar months a budget roll-up for `period` covers."""
    if period.kind in (PeriodKind.DAY, PeriodKind.WEEK):
        return [period_containing(PeriodKind.MONTH, period.end - timedelta(days=1))]
    months = []
    day = period.start
    while day < period.end:
        month = period_containing(PeriodKind.MONTH, day)
        months.append(month)
        day = month.end
    return months


def _budget_lines(
    database: Database, period: Period
) -> tuple[Period | None, dict[int, BudgetLine]]:
    """Monthly budgets rolled up over the report's months: caps and spend add up."""
    months = _months_of(period)
    analytics = database.analytics()
    caps: dict[int, Money] = {}
    spent: dict[int, Money] = {}
    for month in months:
        for status in analytics.budget_status(month):
            cid = status.category.category_id
            assert cid is not None
            caps[cid] = caps.get(cid, Money.zero()) + status.budget.cap
            spent[cid] = spent.get(cid, Money.zero()) + status.spent
    if not caps:
        return None, {}
    lines = {
        cid: BudgetLine(
            cap,
            spent[cid],
            cap - spent[cid],
            spent[cid].cents / cap.cents if cap.cents else 0.0,
        )
        for cid, cap in caps.items()
    }
    budget_period = months[0] if len(months) == 1 else period
    return budget_period, lines


def _kind_name(kind: PeriodKind) -> str:
    return next(name for name, k in REPORT_KINDS.items() if k == kind)


def build_report(period: Period, database: Database) -> ReportData:
    """Everything a report of `period` shows, read from `database`."""
    analytics = database.analytics()
    category_spend = analytics.spend_by_category(period)
    previous = analytics.spend_by_category(previous_period(period))
    budget_period, budgets = _budget_lines(database, period)

    categories = tuple(
        CategoryLine(
            c.name,
            c.spend,
            c.count,
            budgets.get(c.category_id) if c.category_id is not None else None,
        )
        for c in category_spend
    )
    # A budgeted category with no spend still shows, so "$0 of $400" is visible.
    shown = {c.category_id for c in category_spend}
    with database.unit_of_work() as uow:
        names = {c.category_id: c.name for c in uow.categories.list()}
        extra = tuple(
            CategoryLine(names[cid], Money.zero(), 0, line)
            for cid, line in budgets.items()
            if cid not in shown and cid in names
        )
        budget_of = budget_categories_by_transaction_category(uow)
        accounts = {a.account_id: a.name for a in uow.accounts.list(include_retired=True)}
        transactions = uow.transactions.list(
            TransactionFilter(since=period.start, until=period.end)
        )
        classified = []
        deposits = []
        for txn in transactions:
            current = uow.classifications.current(txn.transaction_id)
            tcid = current.transaction_category_id if current is not None else None
            budget = budget_of.get(tcid) if tcid is not None else None
            category = budget.name if budget is not None else UNCLASSIFIED
            counts = budget is None or budget.counts_toward_spend
            if counts:
                classified.append((txn, category))
            is_income = budget is not None and budget.name.casefold() == INCOME_CATEGORY
            if txn.amount.cents > 0 and (counts or is_income):
                deposits.append(txn)
        review_count = len(review_queue(uow))
        attention = tuple(
            f'{item.institution_name or item.item_id}: {item.status.value}'
            for item in uow.items.list()
            if item.status not in (ItemStatus.OK, ItemStatus.REMOVED)
        )

    money_in = Money.sum(t.amount for t in deposits)
    money_out = Money.sum(t.spend for t, _ in classified if t.spend.cents > 0)
    return ReportData(
        name=_kind_name(period.kind),
        period=period,
        money_in=money_in,
        money_out=money_out,
        spend=Money.sum(c.spend for c in category_spend),
        previous_spend=Money.sum(c.spend for c in previous),
        categories=categories + extra,
        merchants=_top_merchants([t for t, _ in classified]),
        largest=_largest(classified, accounts),
        budget_period=budget_period,
        review_count=review_count,
        attention=attention,
    )


def _top_merchants(transactions: list[Transaction]) -> tuple[MerchantLine, ...]:
    totals: dict[str, tuple[int, int]] = {}
    for t in transactions:
        name = t.merchant_name or t.name
        cents, count = totals.get(name, (0, 0))
        totals[name] = (cents + t.spend.cents, count + 1)
    lines = [MerchantLine(n, Money(c), k) for n, (c, k) in totals.items() if c > 0]
    lines.sort(key=lambda m: (-m.spend.cents, m.name.casefold()))
    return tuple(lines[:TOP_MERCHANTS])


def _largest(
    classified: list[tuple[Transaction, str]], accounts: dict[str, str]
) -> tuple[TransactionLine, ...]:
    spends = [(t, c) for t, c in classified if t.spend.cents > 0]
    spends.sort(key=lambda tc: (-tc[0].spend.cents, tc[0].transaction_id))
    return tuple(
        TransactionLine(
            t.period_date,
            t.merchant_name or t.name,
            accounts.get(t.account_id, t.account_id),
            category,
            t.spend,
        )
        for t, category in spends[:LARGEST_TRANSACTIONS]
    )
