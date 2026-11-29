"""What the Analytics tab shows: pure functions over classified transactions.

Everything takes `Entry` lists (a transaction plus its category name) and returns plain
results, so it is tested with fixed dates and no database. Spend follows the analytics
rules: categories that don't count toward spend (transfers, income) are left out,
refunds reduce spend, and unclassified transactions count. Income is money in under the
`income` category. Aggregates assume one currency (USD).
"""

from collections import defaultdict
from collections.abc import Iterable
from dataclasses import dataclass
from datetime import date, timedelta
from statistics import median

from goldman.core.models import (
    Account,
    BalanceSnapshot,
    BudgetStatus,
    Transaction,
    is_liability,
)
from goldman.core.money import Money
from goldman.core.periods import Period, PeriodKind, period_containing, previous_period

INCOME_CATEGORY = 'income'
UNCLASSIFIED = 'unclassified'

FIXED, VARIABLE, DISCRETIONARY = 'fixed', 'variable', 'discretionary'
BUCKETS = (FIXED, VARIABLE, DISCRETIONARY)
BUCKET_OF_CATEGORY = {
    'housing': FIXED,
    'utilities': FIXED,
    'subscriptions': FIXED,
    'health': FIXED,
    'groceries': VARIABLE,
    'transport': VARIABLE,
    'dining': DISCRETIONARY,
    'entertainment': DISCRETIONARY,
    'shopping': DISCRETIONARY,
    'travel': DISCRETIONARY,
}
"""Which bucket each default category falls in; any other category counts as variable."""

TREND_MONTHS = 12
HISTORY_MONTHS = 6
TOP_MERCHANTS = 10
TOP_TRANSACTIONS = 15
ANOMALY_RATIO = 2.5
"""A transaction this many times its category's typical size is flagged."""
FIRST_TIME_MIN = Money(10000)
"""A first-time merchant is flagged from this much."""
PACE_SLACK = 0.10
"""A budget this far ahead of the calendar is flagged as running hot."""


@dataclass(frozen=True, slots=True)
class Entry:
    """A transaction with its current category's name (None: not classified yet)."""

    txn: Transaction
    category: str | None
    counts: bool = True
    """Whether the category counts toward spend (True when unclassified)."""

    @property
    def merchant(self) -> str:
        return self.txn.merchant_name or self.txn.name

    @property
    def day(self) -> date:
        return self.txn.period_date

    @property
    def spend_cents(self) -> int:
        """Net spend (refunds negative); zero for categories that don't count."""
        return self.txn.spend.cents if self.counts else 0

    @property
    def income_cents(self) -> int:
        is_income = (self.category or '').casefold() == INCOME_CATEGORY
        return self.txn.amount.cents if is_income and self.txn.amount.cents > 0 else 0

    @property
    def category_name(self) -> str:
        return self.category or UNCLASSIFIED


def _within(entries: Iterable[Entry], period: Period) -> list[Entry]:
    return [e for e in entries if period.contains(e.day)]


def spend_total(entries: Iterable[Entry], period: Period) -> Money:
    return Money(sum(e.spend_cents for e in entries if period.contains(e.day)))


def income_total(entries: Iterable[Entry], period: Period) -> Money:
    return Money(sum(e.income_cents for e in entries if period.contains(e.day)))


def savings_rate(income: Money, spend: Money) -> float | None:
    """The share of income kept; None when there was no income."""
    if income.cents <= 0:
        return None
    return (income.cents - spend.cents) / income.cents


def months_ending(anchor: Period, count: int) -> list[Period]:
    """`count` month periods, oldest first, the last containing `anchor.start`."""
    months = [period_containing(PeriodKind.MONTH, anchor.start)]
    for _ in range(count - 1):
        months.insert(0, previous_period(months[0]))
    return months


def _add_months(day: date, months: int) -> date:
    index = day.year * 12 + day.month - 1 + months
    year, month = divmod(index, 12)
    month += 1
    for last in (day.day, 30, 29, 28):  # clamp: Jan 31 + 1 month is the last of Feb
        try:
            return date(year, month, last)
        except ValueError:
            continue
    raise AssertionError('unreachable')


def _advance(day: date, days: int, months: int) -> date:
    return _add_months(day, months) if months else day + timedelta(days=days)


def _years_ago(day: date) -> date:
    return _add_months(day, -12)


# --- budget vs. actual, with pace ----------------------------------------------------


@dataclass(frozen=True, slots=True)
class PaceLine:
    status: BudgetStatus
    elapsed: float
    """How far through the period `today` is, 0 to 1."""
    level: str
    """`ok`, `watch` (spending faster than the calendar), `ahead` (more than 10 points
    faster), or `over` (the cap is reached)."""

    @property
    def gap(self) -> float:
        return self.status.fraction - self.elapsed


def elapsed_fraction(period: Period, today: date) -> float:
    if today < period.start:
        return 0.0
    if today >= period.end:
        return 1.0
    return ((today - period.start).days + 1) / period.days


def pace(statuses: list[BudgetStatus], period: Period, today: date) -> list[PaceLine]:
    """Each budget against the calendar, the furthest ahead of pace first."""
    elapsed = elapsed_fraction(period, today)
    lines = []
    for s in statuses:
        if s.fraction >= 1.0:
            level = 'over'
        elif s.fraction - elapsed > PACE_SLACK:
            level = 'ahead'
        elif s.fraction > elapsed:
            level = 'watch'
        else:
            level = 'ok'
        lines.append(PaceLine(s, elapsed, level))
    return sorted(lines, key=lambda p: (-p.gap, p.status.category.name))


# --- monthly trend and cash flow -----------------------------------------------------


@dataclass(frozen=True, slots=True)
class CashFlow:
    month: Period
    income: Money
    spend: Money
    savings_rate: float | None

    @property
    def net(self) -> Money:
        return self.income - self.spend


def cashflow(entries: Iterable[Entry], months: list[Period]) -> list[CashFlow]:
    income: defaultdict[str, int] = defaultdict(int)
    spend: defaultdict[str, int] = defaultdict(int)
    for e in entries:
        key = e.day.isoformat()[:7]
        income[key] += e.income_cents
        spend[key] += e.spend_cents
    return [
        CashFlow(
            m,
            Money(income[m.label]),
            Money(spend[m.label]),
            savings_rate(Money(income[m.label]), Money(spend[m.label])),
        )
        for m in months
    ]


def running_net(flows: list[CashFlow]) -> list[Money]:
    total, result = 0, []
    for f in flows:
        total += f.net.cents
        result.append(Money(total))
    return result


# --- category trends -----------------------------------------------------------------


@dataclass(frozen=True, slots=True)
class CategoryTrend:
    name: str
    this: Money
    last: Money
    average: Money
    """The mean of the three months before `this`."""
    history: list[int]
    """Monthly spend in cents, oldest first, ending with `this`."""

    @property
    def delta(self) -> float | None:
        """Change of `this` against `average`; None when the average is zero (new)."""
        if self.average.cents <= 0:
            return None
        return (self.this.cents - self.average.cents) / self.average.cents


def category_trends(entries: Iterable[Entry], anchor: Period) -> list[CategoryTrend]:
    """Per category: the month of `anchor.start` against last month and the 3-month
    average before it, biggest change (in percent) first, new categories on top."""
    months = months_ending(anchor, HISTORY_MONTHS)
    index = {m.label: n for n, m in enumerate(months)}
    spend: defaultdict[str, list[int]] = defaultdict(lambda: [0] * len(months))
    for e in entries:
        n = index.get(e.day.isoformat()[:7])
        if n is not None and e.spend_cents:
            spend[e.category_name][n] += e.spend_cents
    trends = []
    for name, history in spend.items():
        if not any(history):
            continue
        before = history[-4:-1]
        trends.append(
            CategoryTrend(
                name,
                Money(history[-1]),
                Money(history[-2]),
                Money(round(sum(before) / len(before))),
                history,
            )
        )

    def order(t: CategoryTrend) -> tuple[int, float, str]:
        return (
            (0, -t.this.cents, t.name) if t.delta is None else (1, -abs(t.delta), t.name)
        )

    return sorted(trends, key=order)


# --- fixed / variable / discretionary ------------------------------------------------


@dataclass(frozen=True, slots=True)
class SplitLine:
    bucket: str
    spend: Money
    fraction: float


def spend_split(entries: Iterable[Entry], period: Period) -> list[SplitLine]:
    totals = dict.fromkeys(BUCKETS, 0)
    for e in _within(entries, period):
        if e.spend_cents:
            bucket = BUCKET_OF_CATEGORY.get(e.category_name.casefold(), VARIABLE)
            totals[bucket] += e.spend_cents
    whole = sum(totals.values())
    return [
        SplitLine(b, Money(totals[b]), totals[b] / whole if whole > 0 else 0.0)
        for b in BUCKETS
    ]


# --- recurring charges ---------------------------------------------------------------

CADENCES = (
    # name, nominal days, tolerance, charges a year, months to step (0: use days)
    ('weekly', 7, 1, 52, 0),
    ('biweekly', 14, 2, 26, 0),
    ('monthly', 30, 4, 12, 1),
    ('quarterly', 91, 7, 4, 3),
    ('annual', 365, 15, 1, 12),
)
AMOUNT_TOLERANCE = 0.15
REGULAR_SHARE = 0.75


@dataclass(frozen=True, slots=True)
class Recurring:
    merchant: str
    category: str | None
    cadence: str
    amount: Money
    """The latest charge."""
    previous: Money
    last: date
    next: date
    per_year: int
    step_days: int
    step_months: int

    @property
    def annual(self) -> Money:
        return Money(self.amount.cents * self.per_year)

    @property
    def increase(self) -> Money | None:
        """How much the latest charge is above the one before it, if it is."""
        return self.amount - self.previous if self.amount > self.previous else None

    def advance(self, day: date) -> date:
        return _advance(day, self.step_days, self.step_months)


def _regular(values: list[float], nominal: float, tolerance: float) -> bool:
    near = sum(1 for v in values if abs(v - nominal) <= tolerance)
    return near >= max(1, REGULAR_SHARE * len(values))


def detect_recurring(entries: Iterable[Entry], today: date) -> list[Recurring]:
    """Merchants charging on a steady cadence at a steady amount, biggest annual cost
    first. Needs three charges (two for an annual one) and a charge recent enough that
    the subscription looks alive."""
    by_merchant: defaultdict[str, list[Entry]] = defaultdict(list)
    for e in entries:
        if e.spend_cents > 0:
            by_merchant[e.merchant.casefold()].append(e)
    found = []
    for group in by_merchant.values():
        per_day: dict[date, int] = defaultdict(int)
        for e in group:
            per_day[e.day] += e.spend_cents
        days = sorted(per_day)
        if len(days) < 2:
            continue
        gaps = [(b - a).days for a, b in zip(days, days[1:], strict=False)]
        typical = median(gaps)
        amounts = [per_day[d] for d in days]
        middle = median(amounts)
        if sum(abs(a - middle) <= AMOUNT_TOLERANCE * middle for a in amounts) < max(
            2, REGULAR_SHARE * len(amounts)
        ):
            continue
        for name, nominal, tolerance, per_year, months in CADENCES:
            if abs(typical - nominal) > tolerance or not _regular(
                gaps, nominal, tolerance
            ):
                continue
            if len(days) < (2 if name == 'annual' else 3):
                break
            if (today - days[-1]).days > nominal * 1.5:
                break  # stopped charging
            latest = max(group, key=lambda e: e.day)
            found.append(
                Recurring(
                    latest.merchant,
                    latest.category,
                    name,
                    Money(amounts[-1]),
                    Money(amounts[-2]),
                    days[-1],
                    _advance(days[-1], nominal, months),
                    per_year,
                    nominal,
                    months,
                )
            )
            break
    return sorted(found, key=lambda r: (-r.annual.cents, r.merchant.casefold()))


# --- anomalies -----------------------------------------------------------------------


@dataclass(frozen=True, slots=True)
class Anomaly:
    entry: Entry
    spend: Money
    typical: Money | None
    """The median size of the category's earlier transactions."""
    ratio: float | None
    first_time: bool

    @property
    def flagged(self) -> bool:
        return self.first_time or (self.ratio or 0) >= ANOMALY_RATIO

    @property
    def flag(self) -> str:
        parts = []
        if self.ratio is not None and self.ratio >= ANOMALY_RATIO:
            parts.append(f'{self.ratio:.1f}x typical')
        if self.first_time:
            parts.append('first-time merchant')
        return ', '.join(parts)


def anomalies(entries: Iterable[Entry], period: Period) -> list[Anomaly]:
    """The period's largest purchases, plus any smaller one that is out of character,
    biggest first. A purchase is out of character at 2.5x its category's median earlier
    purchase (three needed), or at $100 from a merchant not seen before."""
    entries = list(entries)
    earlier = [e for e in entries if e.day < period.start and e.spend_cents > 0]
    sizes: defaultdict[str, list[int]] = defaultdict(list)
    for e in earlier:
        sizes[e.category_name].append(e.spend_cents)
    seen = {e.merchant.casefold() for e in entries if e.day < period.start}
    rows = []
    for e in _within(entries, period):
        if e.spend_cents <= 0:
            continue
        history = sizes.get(e.category_name, [])
        typical = Money(round(median(history))) if len(history) >= 3 else None
        ratio = e.spend_cents / typical.cents if typical and typical.cents > 0 else None
        first = (
            bool(earlier)
            and e.merchant.casefold() not in seen
            and e.spend_cents >= FIRST_TIME_MIN.cents
        )
        rows.append(Anomaly(e, e.txn.spend, typical, ratio, first))
    rows.sort(key=lambda a: (-a.spend.cents, a.entry.day, a.entry.merchant))
    top = {id(a) for a in rows[:TOP_TRANSACTIONS]}
    keep = [a for a in rows if id(a) in top or a.flagged]
    return keep[: TOP_TRANSACTIONS * 2]


# --- calendar patterns ---------------------------------------------------------------


def weekday_spend(entries: Iterable[Entry], period: Period) -> list[int]:
    """Spend in cents for Monday to Sunday."""
    totals = [0] * 7
    for e in _within(entries, period):
        totals[e.day.weekday()] += e.spend_cents
    return totals


def month_day_spend(entries: Iterable[Entry], period: Period) -> list[int]:
    """Spend in cents for day 1 to day 31 of the month."""
    totals = [0] * 31
    for e in _within(entries, period):
        totals[e.day.day - 1] += e.spend_cents
    return totals


# --- merchants -----------------------------------------------------------------------


@dataclass(frozen=True, slots=True)
class MerchantStat:
    merchant: str
    spend: Money
    count: int
    previous: Money
    """Spend at the merchant in the period before."""

    @property
    def average(self) -> Money:
        return Money(round(self.spend.cents / self.count)) if self.count else Money(0)

    @property
    def change(self) -> float | None:
        if self.previous.cents <= 0:
            return None
        return (self.spend.cents - self.previous.cents) / self.previous.cents


def merchant_stats(
    entries: Iterable[Entry], period: Period, limit: int = TOP_MERCHANTS
) -> list[MerchantStat]:
    before = previous_period(period)
    spend: defaultdict[str, int] = defaultdict(int)
    count: defaultdict[str, int] = defaultdict(int)
    names: dict[str, str] = {}
    prior: defaultdict[str, int] = defaultdict(int)
    for e in entries:
        if e.spend_cents <= 0:
            continue
        key = e.merchant.casefold()
        if period.contains(e.day):
            spend[key] += e.spend_cents
            count[key] += 1
            names[key] = e.merchant
        elif before.contains(e.day):
            prior[key] += e.spend_cents
    ranked = sorted(spend, key=lambda k: (-spend[k], names[k]))[:limit]
    return [
        MerchantStat(names[k], Money(spend[k]), count[k], Money(prior[k])) for k in ranked
    ]


# --- projection ----------------------------------------------------------------------

RECENT_DAYS = 14


@dataclass(frozen=True, slots=True)
class Projection:
    spent: Money
    upcoming: Money
    """Recurring charges still expected before the period ends."""
    daily_rate: Money
    """Recent non-recurring spend per day."""
    days_left: int
    budget: Money | None

    @property
    def total(self) -> Money:
        return Money(
            self.spent.cents
            + self.upcoming.cents
            + self.daily_rate.cents * self.days_left
        )


def project(
    entries: Iterable[Entry],
    period: Period,
    today: date,
    recurring: list[Recurring],
    budget: Money | None,
) -> Projection | None:
    """The period's end-of-period spend, or None when `today` is not in the period."""
    if not period.contains(today):
        return None
    entries = list(entries)
    spent = spend_total(entries, period)
    days_left = (period.end - today).days - 1
    upcoming = 0
    for r in recurring:
        due = r.next
        while due < period.end:
            if due > today:
                upcoming += r.amount.cents
            due = r.advance(due)
    names = {r.merchant.casefold() for r in recurring}
    window_start = max(period.start, today - timedelta(days=RECENT_DAYS - 1))
    window_days = (today - window_start).days + 1
    recent = sum(
        e.spend_cents
        for e in entries
        if window_start <= e.day <= today and e.merchant.casefold() not in names
    )
    return Projection(
        spent, Money(upcoming), Money(round(recent / window_days)), days_left, budget
    )


# --- year over year ------------------------------------------------------------------


@dataclass(frozen=True, slots=True)
class YearOverYear:
    label: str
    current: Money
    previous: Money
    ytd_current: Money
    ytd_previous: Money

    @staticmethod
    def change(now: Money, then: Money) -> float | None:
        return (now.cents - then.cents) / then.cents if then.cents > 0 else None


def year_over_year(
    entries: Iterable[Entry], period: Period, today: date
) -> YearOverYear | None:
    """The period and the year to date against a year earlier; None until the data
    reaches back that far."""
    entries = list(entries)
    if not entries:
        return None
    if period.kind is PeriodKind.WEEK:
        ago = Period(
            period.kind, period.start - timedelta(364), period.end - timedelta(364)
        )
    else:
        ago = Period(period.kind, _years_ago(period.start), _years_ago(period.end))
    if min(e.day for e in entries) >= ago.end:
        return None
    as_of = min(today, period.end - timedelta(1))
    year_start = date(as_of.year, 1, 1)
    this_ytd = Period(PeriodKind.YEAR, year_start, as_of + timedelta(1))
    last_ytd = Period(
        PeriodKind.YEAR, _years_ago(year_start), _years_ago(as_of) + timedelta(1)
    )
    return YearOverYear(
        ago.label,
        spend_total(entries, period),
        spend_total(entries, ago),
        spend_total(entries, this_ytd),
        spend_total(entries, last_ytd),
    )


# --- net worth -----------------------------------------------------------------------


def worth(account_type: str, snapshot: BalanceSnapshot) -> Money | None:
    """What the account adds to net worth: its balance for an asset (the available
    balance if the bank reports no current one), minus what is owed for a credit or
    loan account. None when the bank reported nothing usable, or not in USD."""
    if snapshot.currency != 'USD':
        return None
    if is_liability(account_type):
        return None if snapshot.current is None else -snapshot.current
    return snapshot.current if snapshot.current is not None else snapshot.available


@dataclass(frozen=True, slots=True)
class NetWorth:
    assets: Money
    liabilities: Money
    """What is owed, as a positive amount."""

    @property
    def net(self) -> Money:
        return self.assets - self.liabilities


def net_worth(balances: Iterable[tuple[str, BalanceSnapshot]]) -> NetWorth:
    """Assets minus liabilities over `(account type, newest snapshot)` pairs."""
    assets = liabilities = 0
    for account_type, snapshot in balances:
        value = worth(account_type, snapshot)
        if value is None:
            continue
        if is_liability(account_type):
            liabilities -= value.cents
        else:
            assets += value.cents
    return NetWorth(Money(assets), Money(liabilities))


@dataclass(frozen=True, slots=True)
class NetWorthPoint:
    day: date
    worth: NetWorth


def net_worth_series(
    accounts: Iterable[Account], history: Iterable[BalanceSnapshot]
) -> list[NetWorthPoint]:
    """Net worth at the end of each day that has a snapshot (UTC days): every
    account counts at its newest snapshot so far, so a day on which only one account
    was read still includes the others. Accounts not in `accounts` are left out."""
    types = {a.account_id: a.type for a in accounts}
    by_day: defaultdict[date, list[BalanceSnapshot]] = defaultdict(list)
    for snap in history:
        if snap.account_id in types:
            by_day[snap.taken_at.date()].append(snap)
    newest: dict[str, BalanceSnapshot] = {}
    points = []
    for day in sorted(by_day):
        for snap in sorted(by_day[day], key=lambda s: s.taken_at):
            newest[snap.account_id] = snap
        points.append(
            NetWorthPoint(day, net_worth((types[k], v) for k, v in newest.items()))
        )
    return points


# --- everything ----------------------------------------------------------------------


@dataclass(frozen=True, slots=True)
class Insights:
    period: Period
    today: date
    spent: Money
    income: Money
    savings_rate: float | None
    budget_remaining: Money | None
    """Caps minus spend across budgeted categories; None without budgets."""
    pace: list[PaceLine]
    projection: Projection | None
    months: list[CashFlow]
    cumulative: list[Money]
    trends: list[CategoryTrend]
    split: list[SplitLine]
    year_over_year: YearOverYear | None
    recurring: list[Recurring]
    anomalies: list[Anomaly]
    weekday: list[int]
    month_day: list[int]
    merchants: list[MerchantStat]
    trend_anchor: Period


def history_start(period: Period, today: date) -> date:
    """The first day the insights read: two years of months before the period."""
    anchor = trend_anchor(period, today)
    return _add_months(anchor.start, -(12 + TREND_MONTHS))


def trend_anchor(period: Period, today: date) -> Period:
    """The month the trend panels end on: the month of the period's last day, but no
    later than the current month."""
    last = min(period.end - timedelta(1), today)
    return period_containing(PeriodKind.MONTH, max(last, period.start))


def build_insights(
    entries: list[Entry],
    statuses: list[BudgetStatus],
    period: Period,
    today: date,
) -> Insights:
    spent = spend_total(entries, period)
    income = income_total(entries, period)
    anchor = trend_anchor(period, today)
    months = months_ending(anchor, TREND_MONTHS)
    flows = cashflow(entries, months)
    recurring = detect_recurring(entries, today)
    caps = Money.sum(s.budget.cap for s in statuses if s.budget.cap) if statuses else None
    remaining = None if caps is None else caps - Money.sum(s.spent for s in statuses)
    return Insights(
        period=period,
        today=today,
        spent=spent,
        income=income,
        savings_rate=savings_rate(income, spent),
        budget_remaining=remaining,
        pace=pace(statuses, period, today),
        projection=project(entries, period, today, recurring, caps),
        months=flows,
        cumulative=running_net(flows),
        trends=category_trends(entries, anchor),
        split=spend_split(entries, period),
        year_over_year=year_over_year(entries, period, today),
        recurring=recurring,
        anomalies=anomalies(entries, period),
        weekday=weekday_spend(entries, period),
        month_day=month_day_spend(entries, period),
        merchants=merchant_stats(entries, period),
        trend_anchor=anchor,
    )
