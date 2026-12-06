"""An in-memory `Database`: the reference backend for unit tests.

It passes the same conformance suite as SQLite (`tests/integration/conformance/`).
A unit of work copies the committed state on entry and swaps its copy in on commit,
so leaving without `commit()` discards changes. Units of work are serialized by a
lock, like SQLite's `BEGIN IMMEDIATE`.
"""

import copy
import threading
from dataclasses import dataclass, field, replace
from datetime import date, datetime
from typing import Self

from goldman.core.errors import DuplicateError, NotFoundError, RepositoryError
from goldman.core.models import (
    Account,
    AccountId,
    BalanceSnapshot,
    Budget,
    BudgetStatus,
    Category,
    CategorySpend,
    Classification,
    Item,
    ItemId,
    ItemStatus,
    LinkMethod,
    MonthSpend,
    Rule,
    SentLogEntry,
    SentLogKey,
    SentStatus,
    SyncCursor,
    Transaction,
    TransactionCategory,
    TransactionId,
    TransactionLink,
)
from goldman.core.money import Money
from goldman.core.periods import Period, PeriodKind, period_containing, previous_period
from goldman.core.repositories import UNCLASSIFIED, TransactionFilter

_ASCII_LOWER = str.maketrans('ABCDEFGHIJKLMNOPQRSTUVWXYZ', 'abcdefghijklmnopqrstuvwxyz')


def _fold(name: str) -> str:
    """ASCII-only case folding, matching SQLite's NOCASE collation."""
    return name.translate(_ASCII_LOWER)


@dataclass
class _State:
    items: dict[str, Item] = field(default_factory=dict)
    accounts: dict[str, Account] = field(default_factory=dict)
    balances: list[BalanceSnapshot] = field(default_factory=list)
    transactions: dict[str, Transaction] = field(default_factory=dict)
    links: dict[str, TransactionLink] = field(default_factory=dict)
    rejections: set[tuple[str, str]] = field(default_factory=set)
    categories: dict[int, Category] = field(default_factory=dict)
    transaction_categories: dict[int, TransactionCategory] = field(default_factory=dict)
    budgets: dict[int, Budget] = field(default_factory=dict)
    classifications: dict[int, Classification] = field(default_factory=dict)
    rules: dict[int, Rule] = field(default_factory=dict)
    sync_cursors: dict[str, SyncCursor] = field(default_factory=dict)
    sent_log: dict[SentLogKey, SentLogEntry] = field(default_factory=dict)
    next_id: int = 1

    def new_id(self) -> int:
        self.next_id += 1
        return self.next_id - 1


class _Repo:
    def __init__(self, uow: 'InMemoryUnitOfWork'):
        self._uow = uow

    @property
    def _s(self) -> _State:
        return self._uow._live_state()


class _Items(_Repo):
    def upsert(self, item: Item) -> None:
        self._s.items[item.item_id] = item

    def get(self, item_id: ItemId) -> Item | None:
        return self._s.items.get(item_id)

    def list(self) -> list[Item]:
        return sorted(self._s.items.values(), key=lambda i: i.item_id)

    def set_status(
        self, item_id: ItemId, status: ItemStatus, error_code: str | None, at: datetime
    ) -> None:
        found = self._s.items.get(item_id)
        if found is None:
            raise NotFoundError(f'No Item {item_id}')
        self._s.items[item_id] = replace(
            found, status=status, error_code=error_code, updated_at=at
        )


class _Accounts(_Repo):
    def upsert(self, account: Account) -> None:
        if account.item_id not in self._s.items:
            raise NotFoundError(f'No Item {account.item_id}')
        self._s.accounts[account.account_id] = account

    def get(self, account_id: AccountId) -> Account | None:
        return self._s.accounts.get(account_id)

    def list(
        self, item_id: ItemId | None = None, *, include_retired: bool = False
    ) -> list[Account]:
        return sorted(
            (
                a
                for a in self._s.accounts.values()
                if (item_id is None or a.item_id == item_id)
                and (include_retired or a.retired_at is None)
            ),
            key=lambda a: a.account_id,
        )

    def retire(self, item_id: ItemId, at: datetime) -> int:
        targets = [
            a
            for a in self._s.accounts.values()
            if a.item_id == item_id and a.retired_at is None
        ]
        for a in targets:
            self._s.accounts[a.account_id] = replace(a, retired_at=at)
        return len(targets)


class _Balances(_Repo):
    def add(self, snapshot: BalanceSnapshot) -> None:
        if snapshot.account_id not in self._s.accounts:
            raise NotFoundError(f'No account {snapshot.account_id}')
        self._s.balances.append(snapshot)

    def _ordered(self) -> list[BalanceSnapshot]:
        # sorted() is stable, so equal times keep insertion order, like snapshot_id
        return sorted(self._s.balances, key=lambda b: b.taken_at)

    def latest(self, account_id: AccountId) -> BalanceSnapshot | None:
        found = [b for b in self._ordered() if b.account_id == account_id]
        return found[-1] if found else None

    def latest_all(self) -> list[BalanceSnapshot]:
        newest: dict[str, BalanceSnapshot] = {}
        for b in self._ordered():
            newest[b.account_id] = b
        return [newest[k] for k in sorted(newest)]

    def history(
        self, account_id: AccountId | None = None, since: datetime | None = None
    ) -> list[BalanceSnapshot]:
        return [
            b
            for b in self._ordered()
            if (account_id is None or b.account_id == account_id)
            and (since is None or b.taken_at >= since)
        ]


class _Transactions(_Repo):
    def upsert(self, txn: Transaction) -> None:
        if txn.account_id not in self._s.accounts:
            raise NotFoundError(f'No account {txn.account_id}')
        old = self._s.transactions.get(txn.transaction_id)
        if old is not None:
            txn = replace(txn, first_seen_at=old.first_seen_at)
        self._s.transactions[txn.transaction_id] = txn

    def get(self, transaction_id: TransactionId) -> Transaction | None:
        return self._s.transactions.get(transaction_id)

    def mark_removed(self, transaction_id: TransactionId, at: datetime) -> bool:
        txn = self._s.transactions.get(transaction_id)
        if txn is None:
            raise NotFoundError(f'No transaction {transaction_id}')
        if txn.removed_at is not None:
            return False
        self._s.transactions[transaction_id] = replace(txn, removed_at=at, updated_at=at)
        return True

    def by_lineage(self, lineage_id: TransactionId) -> list[Transaction]:
        return sorted(
            (t for t in self._s.transactions.values() if t.lineage_id == lineage_id),
            key=lambda t: (t.first_seen_at, t.transaction_id),
        )

    def list(self, filter: TransactionFilter | None = None) -> list[Transaction]:
        f = filter or TransactionFilter()
        found = [
            t
            for t in self._s.transactions.values()
            if (f.include_removed or t.removed_at is None)
            and (f.since is None or t.period_date >= f.since)
            and (f.until is None or t.period_date < f.until)
            and (f.account_id is None or t.account_id == f.account_id)
            and (f.include_superseded or not _is_superseded(self._s, t.transaction_id))
        ]
        found.sort(key=lambda t: t.transaction_id)
        found.sort(key=lambda t: t.period_date, reverse=True)
        return found if f.limit is None else found[: f.limit]


def _is_superseded(state: _State, transaction_id: TransactionId) -> bool:
    """Whether a link points here from a detail that is not removed."""
    return any(
        link.settlement_id == transaction_id
        and state.transactions[link.detail_id].removed_at is None
        for link in state.links.values()
    )


class _Links(_Repo):
    def add(self, link: TransactionLink) -> None:
        for transaction_id in (link.detail_id, link.settlement_id):
            if transaction_id not in self._s.transactions:
                raise NotFoundError(f'No transaction {transaction_id}')
        self._s.links[link.detail_id] = link
        if link.method is LinkMethod.MANUAL:
            self._s.rejections.discard((link.detail_id, link.settlement_id))

    def reject(self, detail_id, settlement_id, created_at) -> None:
        for transaction_id in (detail_id, settlement_id):
            if transaction_id not in self._s.transactions:
                raise NotFoundError(f'No transaction {transaction_id}')
        self._s.rejections.add((detail_id, settlement_id))

    def rejected_for(self, detail_ids) -> set[TransactionId]:
        wanted = set(detail_ids)
        return {TransactionId(s) for d, s in self._s.rejections if d in wanted}

    def remove(self, detail_id: TransactionId) -> bool:
        return self._s.links.pop(detail_id, None) is not None

    def for_detail(self, detail_id: TransactionId) -> TransactionLink | None:
        return self._s.links.get(detail_id)

    def for_settlement(self, settlement_id: TransactionId) -> list[TransactionLink]:
        return sorted(
            (x for x in self._s.links.values() if x.settlement_id == settlement_id),
            key=lambda x: x.detail_id,
        )

    def settlements_with_links(self) -> list[TransactionId]:
        return sorted({x.settlement_id for x in self._s.links.values()})


class _Categories(_Repo):
    def _check_unique(self, name: str, category_id: int | None) -> None:
        for c in self._s.categories.values():
            if _fold(c.name) == _fold(name) and c.category_id != category_id:
                raise DuplicateError(f'A category named {c.name!r} already exists')

    def add(self, category: Category) -> Category:
        self._check_unique(category.name, None)
        stored = replace(category, category_id=self._s.new_id())
        self._s.categories[stored.category_id] = stored
        return stored

    def get(self, category_id: int) -> Category | None:
        return self._s.categories.get(category_id)

    def by_name(self, name: str) -> Category | None:
        return next(
            (c for c in self._s.categories.values() if _fold(c.name) == _fold(name)),
            None,
        )

    def list(self, *, include_archived: bool = False) -> list[Category]:
        return sorted(
            (
                c
                for c in self._s.categories.values()
                if include_archived or c.archived_at is None
            ),
            key=lambda c: (_fold(c.name), c.category_id),
        )

    def update(self, category: Category) -> None:
        if category.category_id not in self._s.categories:
            raise NotFoundError(f'No category {category.category_id}')
        self._check_unique(category.name, category.category_id)
        self._s.categories[category.category_id] = category


class _TransactionCategories(_Repo):
    def _check(self, category: TransactionCategory, own_id: int | None) -> None:
        if category.budget_category_id not in self._s.categories:
            raise NotFoundError(f'No category {category.budget_category_id}')
        for c in self._s.transaction_categories.values():
            if (
                _fold(c.name) == _fold(category.name)
                and c.transaction_category_id != own_id
            ):
                raise DuplicateError(
                    f'A transaction category named {c.name!r} already exists'
                )

    def add(self, category: TransactionCategory) -> TransactionCategory:
        self._check(category, None)
        stored = replace(category, transaction_category_id=self._s.new_id())
        self._s.transaction_categories[stored.transaction_category_id] = stored
        return stored

    def get(self, transaction_category_id: int) -> TransactionCategory | None:
        return self._s.transaction_categories.get(transaction_category_id)

    def by_name(self, name: str) -> TransactionCategory | None:
        return next(
            (
                c
                for c in self._s.transaction_categories.values()
                if _fold(c.name) == _fold(name)
            ),
            None,
        )

    def list_for_budget(self, category_id: int) -> list[TransactionCategory]:
        return [c for c in self.list() if c.budget_category_id == category_id]

    def list(self, *, include_archived: bool = False) -> list[TransactionCategory]:
        return sorted(
            (
                c
                for c in self._s.transaction_categories.values()
                if include_archived or c.archived_at is None
            ),
            key=lambda c: (_fold(c.name), c.transaction_category_id),
        )

    def update(self, category: TransactionCategory) -> None:
        if category.transaction_category_id not in self._s.transaction_categories:
            raise NotFoundError(
                f'No transaction category {category.transaction_category_id}'
            )
        self._check(category, category.transaction_category_id)
        self._s.transaction_categories[category.transaction_category_id] = category


class _Budgets(_Repo):
    def add_version(self, budget: Budget) -> Budget:
        if budget.category_id not in self._s.categories:
            raise NotFoundError(f'No category {budget.category_id}')
        stored = replace(budget, budget_id=self._s.new_id())
        self._s.budgets[stored.budget_id] = stored
        return stored

    def in_effect(self, category_id: int, period: Period) -> Budget | None:
        return _in_effect(self._s, category_id, period)

    def history(self, category_id: int) -> list[Budget]:
        return sorted(
            (b for b in self._s.budgets.values() if b.category_id == category_id),
            key=lambda b: (b.effective_from, b.budget_id),
        )


def _in_effect(state: _State, category_id: int, period: Period) -> Budget | None:
    versions = [
        b
        for b in state.budgets.values()
        if b.category_id == category_id and b.effective_from <= period.start
    ]
    if not versions:
        return None
    latest = max(versions, key=lambda b: (b.effective_from, b.budget_id))
    return latest if latest.cap is not None else None


class _Classifications(_Repo):
    def add(self, classification: Classification) -> Classification:
        c = classification
        if c.transaction_id not in self._s.transactions:
            raise NotFoundError(f'No transaction {c.transaction_id}')
        for category_id in (
            c.transaction_category_id,
            c.suggested_transaction_category_id,
        ):
            if (
                category_id is not None
                and category_id not in self._s.transaction_categories
            ):
                raise NotFoundError(f'No transaction category {category_id}')
        if c.rule_id is not None and c.rule_id not in self._s.rules:
            raise NotFoundError(f'No rule {c.rule_id}')
        for old in list(self._s.classifications.values()):
            if old.transaction_id == c.transaction_id and old.is_current:
                self._s.classifications[old.classification_id] = replace(
                    old, is_current=False
                )
        stored = replace(c, classification_id=self._s.new_id(), is_current=True)
        self._s.classifications[stored.classification_id] = stored
        return stored

    def current(self, transaction_id: TransactionId) -> Classification | None:
        return _current_classification(self._s, transaction_id)

    def history(self, transaction_id: TransactionId) -> list[Classification]:
        return sorted(
            (
                c
                for c in self._s.classifications.values()
                if c.transaction_id == transaction_id
            ),
            key=lambda c: c.classification_id,
        )


def _current_classification(
    state: _State, transaction_id: TransactionId
) -> Classification | None:
    return next(
        (
            c
            for c in state.classifications.values()
            if c.transaction_id == transaction_id and c.is_current
        ),
        None,
    )


class _Rules(_Repo):
    def add(self, rule: Rule) -> Rule:
        if rule.transaction_category_id not in self._s.transaction_categories:
            raise NotFoundError(f'No transaction category {rule.transaction_category_id}')
        stored = replace(rule, rule_id=self._s.new_id())
        self._s.rules[stored.rule_id] = stored
        return stored

    def get(self, rule_id: int) -> Rule | None:
        return self._s.rules.get(rule_id)

    def list(self, *, include_disabled: bool = False) -> list[Rule]:
        return sorted(
            (r for r in self._s.rules.values() if include_disabled or r.enabled),
            key=lambda r: (r.priority, r.rule_id),
        )

    def set_enabled(self, rule_id: int, enabled: bool) -> None:
        rule = self._s.rules.get(rule_id)
        if rule is None:
            raise NotFoundError(f'No rule {rule_id}')
        self._s.rules[rule_id] = replace(rule, enabled=enabled)


class _SyncCursors(_Repo):
    def get(self, item_id: ItemId) -> SyncCursor | None:
        return self._s.sync_cursors.get(item_id)

    def set(self, cursor: SyncCursor) -> None:
        if cursor.item_id not in self._s.items:
            raise NotFoundError(f'No Item {cursor.item_id}')
        self._s.sync_cursors[cursor.item_id] = cursor


class _SentLog(_Repo):
    def claim(self, key: SentLogKey, at: datetime) -> bool:
        if key in self._s.sent_log:
            return False
        self._s.sent_log[key] = SentLogEntry(key, SentStatus.CLAIMED, at)
        return True

    def reclaim(self, key: SentLogKey, at: datetime, stale_before: datetime) -> bool:
        entry = self._s.sent_log.get(key)
        if (
            entry is None
            or entry.status is not SentStatus.CLAIMED
            or not entry.claimed_at < stale_before
        ):
            return False
        self._s.sent_log[key] = replace(entry, claimed_at=at)
        return True

    def mark_sent(self, key: SentLogKey, at: datetime) -> None:
        entry = self._s.sent_log.get(key)
        if entry is None:
            raise NotFoundError(f'Sent-log key was never claimed: {key}')
        self._s.sent_log[key] = replace(entry, status=SentStatus.SENT, sent_at=at)

    def get(self, key: SentLogKey) -> SentLogEntry | None:
        return self._s.sent_log.get(key)

    def stale_claims(self, older_than: datetime) -> list[SentLogEntry]:
        return sorted(
            (
                e
                for e in self._s.sent_log.values()
                if e.status is SentStatus.CLAIMED and e.claimed_at < older_than
            ),
            key=lambda e: e.claimed_at,
        )

    def list(self, since: datetime | None = None) -> list[SentLogEntry]:
        return sorted(
            (
                e
                for e in self._s.sent_log.values()
                if since is None or e.claimed_at >= since
            ),
            key=lambda e: e.claimed_at,
        )


class InMemoryUnitOfWork:
    def __init__(self, database: 'InMemoryDatabase'):
        self._db = database
        self._state: _State | None = None
        self.items = _Items(self)
        self.accounts = _Accounts(self)
        self.balances = _Balances(self)
        self.transactions = _Transactions(self)
        self.links = _Links(self)
        self.categories = _Categories(self)
        self.transaction_categories = _TransactionCategories(self)
        self.budgets = _Budgets(self)
        self.classifications = _Classifications(self)
        self.rules = _Rules(self)
        self.sync_cursors = _SyncCursors(self)
        self.sent_log = _SentLog(self)

    def _live_state(self) -> _State:
        if self._state is None:
            raise RepositoryError('This unit of work has ended')
        return self._state

    def __enter__(self) -> Self:
        if not self._db._lock.acquire(timeout=5):
            raise RepositoryError('database is busy')
        self._state = copy.deepcopy(self._db._state)
        return self

    def __exit__(self, *exc: object) -> None:
        if self._state is not None:
            self._state = None
            self._db._lock.release()

    def commit(self) -> None:
        state = self._live_state()
        self._db._state = state
        self._state = None
        self._db._lock.release()


class InMemoryAnalytics:
    def __init__(self, database: 'InMemoryDatabase'):
        self._db = database

    def _spend_rows(self, period: Period) -> list[tuple[Category | None, Transaction]]:
        state = self._db._state
        rows = []
        for t in state.transactions.values():
            if t.removed_at is not None or not period.contains(t.period_date):
                continue
            if _is_superseded(state, t.transaction_id):
                continue
            current = _current_classification(state, t.transaction_id)
            tcat = (
                state.transaction_categories[current.transaction_category_id]
                if current is not None and current.transaction_category_id is not None
                else None
            )
            category = state.categories[tcat.budget_category_id] if tcat else None
            if category is None or category.counts_toward_spend:
                rows.append((category, t))
        return rows

    def spend_by_category(self, period: Period) -> list[CategorySpend]:
        totals: dict[int | None, tuple[str, int, int]] = {}
        for category, t in self._spend_rows(period):
            key = category.category_id if category else None
            name = category.name if category else UNCLASSIFIED
            _, cents, count = totals.get(key, (name, 0, 0))
            totals[key] = (name, cents + t.spend.cents, count + 1)
        result = [
            CategorySpend(key, name, Money(cents), count)
            for key, (name, cents, count) in totals.items()
        ]
        result.sort(key=lambda r: _fold(r.name))
        result.sort(key=lambda r: r.spend.cents, reverse=True)
        return result

    def budget_status(self, period: Period) -> list[BudgetStatus]:
        state = self._db._state
        spent: dict[int, int] = {}
        for category, t in self._spend_rows(period):
            if category is not None:
                spent[category.category_id] = (
                    spent.get(category.category_id, 0) + t.spend.cents
                )
        result = []
        for category in state.categories.values():
            if category.archived_at is not None:
                continue
            budget = _in_effect(state, category.category_id, period)
            if budget is None or budget.period_kind != period.kind:
                continue
            used = Money(spent.get(category.category_id, 0))
            result.append(
                BudgetStatus(
                    category,
                    budget,
                    used,
                    budget.cap - used,
                    used.cents / budget.cap.cents,
                )
            )
        result.sort(key=lambda r: (_fold(r.category.name), r.category.category_id))
        return result

    def monthly_trend(self, months: int, today: date) -> list[MonthSpend]:
        if months < 1:
            raise ValueError(f'months must be at least 1, got {months}')
        month = period_containing(PeriodKind.MONTH, today)
        periods = [month]
        for _ in range(months - 1):
            periods.append(previous_period(periods[-1]))
        return [
            MonthSpend(p, Money.sum(t.spend for _, t in self._spend_rows(p)))
            for p in reversed(periods)
        ]


class InMemoryDatabase:
    def __init__(self) -> None:
        self._state = _State()
        self._lock = threading.Lock()

    def unit_of_work(self) -> InMemoryUnitOfWork:
        return InMemoryUnitOfWork(self)

    def analytics(self) -> InMemoryAnalytics:
        return InMemoryAnalytics(self)
