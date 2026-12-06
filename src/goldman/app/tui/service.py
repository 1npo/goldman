"""What the TUI reads and changes, as plain functions over `Database`.

No Textual here, so it is tested without a terminal. Every method opens its own short
unit of work; nothing is held open while the user decides.
"""

from collections.abc import Callable
from dataclasses import dataclass, replace
from datetime import date, datetime, timedelta

from goldman.core import budgets as bud
from goldman.core import classification as cls
from goldman.core import insights as ins
from goldman.core.clock import Clock
from goldman.core.models import (
    Account,
    AccountId,
    BalanceSnapshot,
    Budget,
    BudgetStatus,
    Category,
    CategorySpend,
    ClassificationSource,
    Item,
    ItemSource,
    ItemStatus,
    LinkMethod,
    MatchKind,
    MonthSpend,
    Rule,
    RuleField,
    Transaction,
    TransactionCategory,
    TransactionId,
    TransactionLink,
)
from goldman.core.money import Money
from goldman.core.periods import (
    MONDAY,
    Period,
    PeriodKind,
    next_period,
    period_containing,
    previous_period,
)
from goldman.core.reconcile import is_detail_account
from goldman.core.repositories import Database, TransactionFilter, UnitOfWork
from goldman.core.transaction_categories import (
    budget_categories_by_transaction_category,
)

TREND_MONTHS = ins.TREND_MONTHS


@dataclass(frozen=True, slots=True)
class TransactionRow:
    transaction: Transaction
    account_name: str
    category: TransactionCategory | None
    """The transaction category: what the user sees and changes."""
    source: ClassificationSource | None
    budget_category: Category | None = None
    """The budget category the transaction category belongs to."""
    is_detail: bool = False
    """On an Amazon or PayPal account: can be linked to the charge that paid it."""
    linked_to: TransactionId | None = None
    """The charge this detail is linked to."""
    covers: int = 0
    """How many live details are linked to this charge (more than 0: superseded)."""

    @property
    def superseded(self) -> bool:
        return self.covers > 0

    @property
    def merchant(self) -> str:
        return self.transaction.merchant_name or self.transaction.name

    @property
    def description(self) -> str:
        """The bank's description, or '' when it is just the merchant again."""
        name = self.transaction.name
        return '' if name.casefold() == self.merchant.casefold() else name


@dataclass(frozen=True, slots=True)
class TransactionQuery:
    """Which transactions the Transactions tab shows. `since`/`until` are inclusive."""

    text: str = ''
    category_id: int | None = None
    account_id: AccountId | None = None
    since: date | None = None
    until: date | None = None
    review_only: bool = False
    only_ids: tuple[TransactionId, ...] | None = None
    """Show just these transactions (a charge and the details linked to it)."""
    limit: int = 500


@dataclass(frozen=True, slots=True)
class AnalyticsView:
    period: Period
    by_category: list[CategorySpend]
    trend: list[MonthSpend]
    merchants: list[ins.MerchantStat]
    insights: ins.Insights


@dataclass(frozen=True, slots=True)
class BalanceRow:
    """One account on the Balances tab, with its newest snapshot (None: never read)."""

    institution: str
    account: Account
    snapshot: BalanceSnapshot | None

    @property
    def worth(self) -> Money | None:
        """What it adds to net worth (negative for a credit or loan account)."""
        return (
            None if self.snapshot is None else ins.worth(self.account.type, self.snapshot)
        )


@dataclass(frozen=True, slots=True)
class BalancesView:
    rows: list[BalanceRow]
    net_worth: ins.NetWorth
    series: list[ins.NetWorthPoint]


@dataclass(frozen=True, slots=True)
class StatusInfo:
    environment: str
    last_sync: dict[str, datetime | None]
    """Institution name → last successful sync, None if never."""
    attention: list[Item]
    review_count: int


@dataclass(frozen=True, slots=True)
class RuleOption:
    """One way to turn a correction into a rule; `rule` is None for "no rule"."""

    label: str
    rule: Rule | None


@dataclass(frozen=True, slots=True)
class Recategorized:
    category: TransactionCategory
    rule: Rule | None
    also_categorized: int
    """Other review-queue transactions the new rule categorized."""


LINK_SEARCH_DAYS = 10
"""How far from a detail's date the link picker looks for a charge."""


def _is_detail(account: Account | None) -> bool:
    return account is not None and is_detail_account(account)


def _live_details(uow: UnitOfWork, transaction_id: TransactionId) -> list[TransactionId]:
    found = []
    for link in uow.links.for_settlement(transaction_id):
        detail = uow.transactions.get(link.detail_id)
        if detail is not None and detail.removed_at is None:
            found.append(link.detail_id)
    return found


def _linked_to(uow: UnitOfWork, transaction_id: TransactionId) -> TransactionId | None:
    link = uow.links.for_detail(transaction_id)
    return None if link is None else link.settlement_id


class TuiService:
    def __init__(
        self,
        db: Database,
        clock: Clock,
        *,
        environment: str = 'sandbox',
        week_start: int = MONDAY,
        min_confidence: float = 0.7,
        on_categorized: Callable[[], None] | None = None,
    ):
        self._db = db
        self._clock = clock
        self.environment = environment
        self._week_start = week_start
        self._min_confidence = min_confidence
        self._on_categorized = on_categorized

    # --- periods ---------------------------------------------------------------

    def current_period(self, kind: PeriodKind = PeriodKind.MONTH) -> Period:
        return period_containing(kind, self._clock.today(), self._week_start)

    @staticmethod
    def previous(period: Period) -> Period:
        return previous_period(period)

    @staticmethod
    def next(period: Period) -> Period:
        return next_period(period)

    # --- reads -----------------------------------------------------------------

    def budgets(self, period: Period) -> list[BudgetStatus]:
        return self._db.analytics().budget_status(period)

    def categories(self) -> list[Category]:
        with self._db.unit_of_work() as uow:
            return uow.categories.list()

    def transaction_categories(self) -> list[TransactionCategory]:
        with self._db.unit_of_work() as uow:
            return uow.transaction_categories.list()

    def accounts(self) -> list[tuple[AccountId, str]]:
        with self._db.unit_of_work() as uow:
            return [(a.account_id, a.name) for a in uow.accounts.list()]

    def transactions(self, query: TransactionQuery) -> list[TransactionRow]:
        with self._db.unit_of_work() as uow:
            names = {
                a.account_id: a.name for a in uow.accounts.list(include_retired=True)
            }
            categories = {
                c.transaction_category_id: c
                for c in uow.transaction_categories.list(include_archived=True)
            }
            budget_of = budget_categories_by_transaction_category(uow)
            until = (
                None
                if query.until is None
                else query.until.fromordinal(query.until.toordinal() + 1)
            )
            found = uow.transactions.list(
                TransactionFilter(
                    since=query.since,
                    until=until,
                    account_id=query.account_id,
                    include_superseded=True,
                )
            )
            accounts = {a.account_id: a for a in uow.accounts.list(include_retired=True)}
            needle = query.text.strip().casefold()
            rows: list[TransactionRow] = []
            for txn in found:
                if (
                    query.only_ids is not None
                    and txn.transaction_id not in query.only_ids
                ):
                    continue
                covers = len(_live_details(uow, txn.transaction_id))
                if query.review_only and covers:
                    continue  # superseded: its details carry the spend
                if needle and needle not in (
                    f'{txn.merchant_name or ""} {txn.name}'.casefold()
                ):
                    continue
                current = uow.classifications.current(txn.transaction_id)
                category = (
                    categories.get(current.transaction_category_id)
                    if current is not None and current.transaction_category_id is not None
                    else None
                )
                budget = (
                    budget_of.get(category.transaction_category_id)
                    if category is not None
                    else None
                )
                if query.review_only and category is not None:
                    continue
                if query.category_id is not None and (
                    budget is None or budget.category_id != query.category_id
                ):
                    continue
                rows.append(
                    TransactionRow(
                        txn,
                        names.get(txn.account_id, txn.account_id),
                        category,
                        None if current is None else current.source,
                        budget_category=budget,
                        is_detail=_is_detail(accounts.get(txn.account_id)),
                        linked_to=_linked_to(uow, txn.transaction_id),
                        covers=covers,
                    )
                )
                if len(rows) >= query.limit:
                    break
            return rows

    def analytics(self, period: Period) -> AnalyticsView:
        analytics = self._db.analytics()
        today = self._clock.today()
        statuses = analytics.budget_status(period)
        entries = self._entries(ins.history_start(period, today), period.end)
        insights = ins.build_insights(entries, statuses, period, today)
        return AnalyticsView(
            period,
            analytics.spend_by_category(period),
            analytics.monthly_trend(TREND_MONTHS, period.start),
            insights.merchants,
            insights,
        )

    def _entries(self, since: date, until: date) -> list[ins.Entry]:
        """Transactions in `[since, until)` with their current category's name."""
        with self._db.unit_of_work() as uow:
            budget_of = budget_categories_by_transaction_category(uow)
            entries = []
            for txn in uow.transactions.list(TransactionFilter(since=since, until=until)):
                current = uow.classifications.current(txn.transaction_id)
                category = (
                    budget_of.get(current.transaction_category_id)
                    if current is not None and current.transaction_category_id is not None
                    else None
                )
                entries.append(
                    ins.Entry(
                        txn,
                        category.name if category else None,
                        category.counts_toward_spend if category else True,
                    )
                )
            return entries

    def balances(self) -> BalancesView:
        """Every live account with its newest balance, today's net worth, and net
        worth over time from the stored snapshots."""
        with self._db.unit_of_work() as uow:
            items = {
                i.item_id: i for i in uow.items.list() if i.source is ItemSource.PLAID
            }
            accounts = [
                a
                for a in uow.accounts.list()
                if a.item_id in items and items[a.item_id].status != ItemStatus.REMOVED
            ]
            latest = {b.account_id: b for b in uow.balances.latest_all()}
            history = uow.balances.history()
        rows = [
            BalanceRow(
                items[a.item_id].institution_name or a.item_id,
                a,
                latest.get(a.account_id),
            )
            for a in accounts
        ]
        rows.sort(key=lambda r: (r.institution.casefold(), r.account.name.casefold()))
        worth = ins.net_worth(
            (r.account.type, r.snapshot) for r in rows if r.snapshot is not None
        )
        return BalancesView(rows, worth, ins.net_worth_series(accounts, history))

    def status(self) -> StatusInfo:
        with self._db.unit_of_work() as uow:
            items = [
                i
                for i in uow.items.list()
                if i.status != ItemStatus.REMOVED and i.source is ItemSource.PLAID
            ]
            last = {}
            for item in items:
                cursor = uow.sync_cursors.get(item.item_id)
                last[item.institution_name or item.item_id] = (
                    None if cursor is None else cursor.last_synced_at
                )
            attention = [i for i in items if i.status != ItemStatus.OK]
            review = len(cls.review_queue(uow))
        return StatusInfo(self.environment, last, attention, review)

    # --- links -----------------------------------------------------------------

    def linked_ids(self, transaction_id: TransactionId) -> tuple[TransactionId, ...]:
        """The transaction, the charge it is linked to (or the details linked to it),
        and that charge's other details."""
        with self._db.unit_of_work() as uow:
            link = uow.links.for_detail(transaction_id)
            settlement = transaction_id if link is None else link.settlement_id
            ids = [
                settlement,
                *(x.detail_id for x in uow.links.for_settlement(settlement)),
            ]
        return tuple(dict.fromkeys([transaction_id, *ids]))

    def unlink(self, transaction_id: TransactionId) -> int:
        """Undo the links of a detail, or of every detail of a charge. An automatic
        link that is undone is remembered, so reconcile does not make it again.
        Returns how many links were removed."""
        with self._db.unit_of_work() as uow:
            links = [
                x
                for x in (
                    uow.links.for_detail(transaction_id),
                    *uow.links.for_settlement(transaction_id),
                )
                if x is not None
            ]
            for link in links:
                uow.links.remove(link.detail_id)
                if link.method is LinkMethod.AUTO:
                    uow.links.reject(
                        link.detail_id, link.settlement_id, self._clock.now()
                    )
            uow.commit()
        return len(links)

    def link_candidates(
        self, detail_id: TransactionId, limit: int = 40
    ) -> list[TransactionRow]:
        """Charges the detail could be linked to: not details themselves, not already
        paying for something, nearest in date first."""
        with self._db.unit_of_work() as uow:
            detail = uow.transactions.get(detail_id)
            if detail is None:
                return []
            accounts = {a.account_id: a for a in uow.accounts.list()}
            near = uow.transactions.list(
                TransactionFilter(
                    since=detail.period_date - timedelta(days=LINK_SEARCH_DAYS),
                    until=detail.period_date + timedelta(days=LINK_SEARCH_DAYS + 1),
                )
            )
            found = [
                t
                for t in near
                if t.account_id in accounts
                and not _is_detail(accounts[t.account_id])
                and t.amount.currency == detail.amount.currency
            ]
            found.sort(
                key=lambda t: (
                    t.amount != detail.amount,
                    abs((t.period_date - detail.period_date).days),
                    t.transaction_id,
                )
            )
            return [
                TransactionRow(t, accounts[t.account_id].name, None, None)
                for t in found[:limit]
            ]

    def link(self, detail_id: TransactionId, settlement_id: TransactionId) -> None:
        """Link by hand, whatever the amounts. Clears a remembered rejection of the
        pair. Raises `GoldmanError` if either transaction is missing."""
        with self._db.unit_of_work() as uow:
            uow.links.add(
                TransactionLink(
                    detail_id, settlement_id, LinkMethod.MANUAL, self._clock.now()
                )
            )
            uow.commit()

    # --- writes ----------------------------------------------------------------

    def set_budget(self, category: Category, kind: PeriodKind, cap: str) -> Budget:
        """Set `category`'s `kind` budget to `cap` ("250.00"), from the start of the
        current period. Raises `GoldmanError` for a bad amount or an archived category."""
        amount = Money.parse(cap)
        with self._db.unit_of_work() as uow:
            budget = bud.set_budget(
                uow,
                category.name,
                kind,
                amount,
                today=self._clock.today(),
                now=True,
                week_start=self._week_start,
            )
            uow.commit()
        return budget

    def rule_options(
        self, transaction_id: TransactionId, category: TransactionCategory
    ) -> list[RuleOption]:
        """The rules the TUI offers after a correction, "no rule" first."""
        assert category.transaction_category_id is not None
        with self._db.unit_of_work() as uow:
            txn = uow.transactions.get(transaction_id)
        assert txn is not None
        base = cls.rule_for_correction(txn, category.transaction_category_id)
        options = [RuleOption('No rule', None)]
        label = 'merchant' if base.field is RuleField.MERCHANT else 'name'
        options.append(RuleOption(f'Exact {label} {base.pattern!r}', base))
        options.append(
            RuleOption(
                f'{label.capitalize()} contains {base.pattern!r}',
                replace(base, match_kind=MatchKind.CONTAINS),
            )
        )
        if base.field is RuleField.MERCHANT:
            options.append(
                RuleOption(
                    f'Exact name {txn.name!r}',
                    replace(base, field=RuleField.NAME, pattern=txn.name),
                )
            )
        return options

    def proposed_rule(
        self, transaction_id: TransactionId, category: TransactionCategory
    ) -> Rule:
        with self._db.unit_of_work() as uow:
            txn = uow.transactions.get(transaction_id)
        assert txn is not None and category.transaction_category_id is not None
        return cls.rule_for_correction(txn, category.transaction_category_id)

    def recategorize(
        self,
        transaction_id: TransactionId,
        category: TransactionCategory,
        rule: Rule | None = None,
    ) -> Recategorized:
        """Record the manual choice, add `rule` if given, and re-run the rules over the
        review queue. Raises `GoldmanError` (from the core) on a bad rule."""
        with self._db.unit_of_work() as uow:
            cls.correct(uow, transaction_id, category, self._clock.now())
            added = None if rule is None else cls.add_rule(uow, rule)
            rest = (
                [q.transaction.transaction_id for q in cls.review_queue(uow)]
                if added is not None
                else []
            )
            uow.commit()
        also = 0
        if rest:
            summary = cls.classify_transactions(
                self._db,
                rest,
                None,
                self._clock,
                self._min_confidence,
                redo={ClassificationSource.JEV},
            )
            also = summary.rule
        if self._on_categorized is not None:
            self._on_categorized()
        return Recategorized(category, added, also)
