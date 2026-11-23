"""What the TUI reads and changes, as plain functions over `Database`.

No Textual here, so it is tested without a terminal. Every method opens its own short
unit of work; nothing is held open while the user decides.
"""

from collections import Counter
from collections.abc import Callable
from dataclasses import dataclass, replace
from datetime import date, datetime

from goldman.core import budgets as bud
from goldman.core import classification as cls
from goldman.core.clock import Clock
from goldman.core.models import (
    AccountId,
    Budget,
    BudgetStatus,
    Category,
    CategorySpend,
    ClassificationSource,
    Item,
    ItemStatus,
    MatchKind,
    MonthSpend,
    Rule,
    RuleField,
    Transaction,
    TransactionId,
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
from goldman.core.repositories import Database, TransactionFilter

TREND_MONTHS = 12
TOP_MERCHANTS = 10


@dataclass(frozen=True, slots=True)
class TransactionRow:
    transaction: Transaction
    account_name: str
    category: Category | None
    source: ClassificationSource | None

    @property
    def merchant(self) -> str:
        return self.transaction.merchant_name or self.transaction.name


@dataclass(frozen=True, slots=True)
class TransactionQuery:
    """Which transactions the Transactions tab shows. `since`/`until` are inclusive."""

    text: str = ''
    category_id: int | None = None
    account_id: AccountId | None = None
    since: date | None = None
    until: date | None = None
    review_only: bool = False
    limit: int = 500


@dataclass(frozen=True, slots=True)
class MerchantSpend:
    merchant: str
    spend: Money
    count: int


@dataclass(frozen=True, slots=True)
class AnalyticsView:
    period: Period
    by_category: list[CategorySpend]
    trend: list[MonthSpend]
    merchants: list[MerchantSpend]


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
    category: Category
    rule: Rule | None
    also_categorized: int
    """Other review-queue transactions the new rule categorized."""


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

    def accounts(self) -> list[tuple[AccountId, str]]:
        with self._db.unit_of_work() as uow:
            return [(a.account_id, a.name) for a in uow.accounts.list()]

    def transactions(self, query: TransactionQuery) -> list[TransactionRow]:
        with self._db.unit_of_work() as uow:
            names = {
                a.account_id: a.name for a in uow.accounts.list(include_retired=True)
            }
            categories = {
                c.category_id: c for c in uow.categories.list(include_archived=True)
            }
            until = (
                None
                if query.until is None
                else query.until.fromordinal(query.until.toordinal() + 1)
            )
            found = uow.transactions.list(
                TransactionFilter(
                    since=query.since, until=until, account_id=query.account_id
                )
            )
            needle = query.text.strip().casefold()
            rows: list[TransactionRow] = []
            for txn in found:
                if needle and needle not in (
                    f'{txn.merchant_name or ""} {txn.name}'.casefold()
                ):
                    continue
                current = uow.classifications.current(txn.transaction_id)
                category = (
                    categories.get(current.category_id)
                    if current is not None and current.category_id is not None
                    else None
                )
                if query.review_only and category is not None:
                    continue
                if query.category_id is not None and (
                    category is None or category.category_id != query.category_id
                ):
                    continue
                rows.append(
                    TransactionRow(
                        txn,
                        names.get(txn.account_id, txn.account_id),
                        category,
                        None if current is None else current.source,
                    )
                )
                if len(rows) >= query.limit:
                    break
            return rows

    def analytics(self, period: Period) -> AnalyticsView:
        analytics = self._db.analytics()
        with self._db.unit_of_work() as uow:
            txns = uow.transactions.list(
                TransactionFilter(since=period.start, until=period.end)
            )
        spend: Counter[str] = Counter()
        count: Counter[str] = Counter()
        for txn in txns:
            if txn.spend.cents <= 0:
                continue
            name = txn.merchant_name or txn.name
            spend[name] += txn.spend.cents
            count[name] += 1
        merchants = [
            MerchantSpend(name, Money(cents), count[name])
            for name, cents in sorted(spend.items(), key=lambda kv: (-kv[1], kv[0]))
        ][:TOP_MERCHANTS]
        return AnalyticsView(
            period,
            analytics.spend_by_category(period),
            analytics.monthly_trend(TREND_MONTHS, period.start),
            merchants,
        )

    def status(self) -> StatusInfo:
        with self._db.unit_of_work() as uow:
            items = [i for i in uow.items.list() if i.status != ItemStatus.REMOVED]
            last = {}
            for item in items:
                cursor = uow.sync_cursors.get(item.item_id)
                last[item.institution_name or item.item_id] = (
                    None if cursor is None else cursor.last_synced_at
                )
            attention = [i for i in items if i.status != ItemStatus.OK]
            review = len(cls.review_queue(uow))
        return StatusInfo(self.environment, last, attention, review)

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
        self, transaction_id: TransactionId, category: Category
    ) -> list[RuleOption]:
        """The rules the TUI offers after a correction, "no rule" first."""
        assert category.category_id is not None
        with self._db.unit_of_work() as uow:
            txn = uow.transactions.get(transaction_id)
        assert txn is not None
        base = cls.rule_for_correction(txn, category.category_id)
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

    def proposed_rule(self, transaction_id: TransactionId, category: Category) -> Rule:
        with self._db.unit_of_work() as uow:
            txn = uow.transactions.get(transaction_id)
        assert txn is not None and category.category_id is not None
        return cls.rule_for_correction(txn, category.category_id)

    def recategorize(
        self,
        transaction_id: TransactionId,
        category: Category,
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
