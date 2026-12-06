"""Domain types that repositories store and return.

Repositories take and return these, never rows or SDK objects. Timestamps are
timezone-aware `datetime`s; calendar days are `date`s; amounts are `Money`.
Local ids (categories, transaction categories, budgets, rules, classifications) are
`int`s assigned by the repository: build the object with `id=None` and use the copy
`add` returns.
"""

from dataclasses import dataclass
from datetime import date, datetime
from enum import StrEnum
from typing import NewType

from goldman.core.money import Money
from goldman.core.periods import Period, PeriodKind

ItemId = NewType('ItemId', str)
AccountId = NewType('AccountId', str)
TransactionId = NewType('TransactionId', str)


def _require_aware(owner: object, **values: datetime | None) -> None:
    for name, value in values.items():
        if value is not None and (value.tzinfo is None or value.utcoffset() is None):
            raise ValueError(f'{type(owner).__name__}.{name} must be timezone-aware')


# --- Plaid-side records ------------------------------------------------------------


class ItemStatus(StrEnum):
    OK = 'ok'
    LOGIN_REQUIRED = 'login_required'
    PENDING_DISCONNECT = 'pending_disconnect'
    REMOVED = 'removed'


class ItemSource(StrEnum):
    """Where an Item's data comes from."""

    PLAID = 'plaid'
    AMAZON = 'amazon'
    """An Amazon order-history export, imported by `goldman import amazon`."""


AMAZON_ITEM_ID = ItemId('amazon')
AMAZON_ACCOUNT_ID = AccountId('amazon-orders')


@dataclass(frozen=True, slots=True)
class Item:
    """Non-secret state of one Item. A Plaid Item's access token stays in the token
    store; an Item whose `source` is not Plaid has none."""

    item_id: ItemId
    institution_id: str | None
    institution_name: str | None
    status: ItemStatus
    error_code: str | None
    updated_at: datetime
    source: ItemSource = ItemSource.PLAID

    def __post_init__(self) -> None:
        _require_aware(self, updated_at=self.updated_at)


@dataclass(frozen=True, slots=True)
class Account:
    account_id: AccountId
    item_id: ItemId
    name: str
    official_name: str | None
    mask: str | None
    type: str
    subtype: str | None
    retired_at: datetime | None = None

    def __post_init__(self) -> None:
        _require_aware(self, retired_at=self.retired_at)


@dataclass(frozen=True, slots=True)
class Transaction:
    """One Plaid transaction. `amount` is positive for money in.

    `lineage_id` is the id of the first (usually pending) transaction in the chain
    pending → posted, or the transaction's own id. `removed_at` marks a soft delete.
    """

    transaction_id: TransactionId
    account_id: AccountId
    lineage_id: TransactionId
    pending_transaction_id: TransactionId | None
    amount: Money
    date: date
    authorized_date: date | None
    name: str
    merchant_name: str | None
    pfc_primary: str | None
    pfc_detailed: str | None
    pending: bool
    raw_json: str
    first_seen_at: datetime
    updated_at: datetime
    removed_at: datetime | None = None

    def __post_init__(self) -> None:
        _require_aware(
            self,
            first_seen_at=self.first_seen_at,
            updated_at=self.updated_at,
            removed_at=self.removed_at,
        )

    @property
    def period_date(self) -> date:
        """The day that decides which period the transaction belongs to."""
        return self.authorized_date or self.date

    @property
    def spend(self) -> Money:
        """The outflow as a positive amount (a refund is negative spend)."""
        return -self.amount


class LinkMethod(StrEnum):
    AUTO = 'auto'
    MANUAL = 'manual'


@dataclass(frozen=True, slots=True)
class TransactionLink:
    """`detail_id` (an Amazon order line, say) is explained by `settlement_id` (the
    card or bank charge that paid for it). A detail has at most one settlement; a
    settlement may have many details. A settlement with a live detail is superseded:
    it is left out of listings and totals unless asked for."""

    detail_id: TransactionId
    settlement_id: TransactionId
    method: LinkMethod
    created_at: datetime
    confidence: float | None = None

    def __post_init__(self) -> None:
        if self.detail_id == self.settlement_id:
            raise ValueError('A transaction cannot be linked to itself')
        _require_aware(self, created_at=self.created_at)


LIABILITY_TYPES = frozenset({'credit', 'loan'})
"""Plaid account types whose balance is money owed."""


def is_liability(account_type: str) -> bool:
    return account_type in LIABILITY_TYPES


@dataclass(frozen=True, slots=True)
class BalanceSnapshot:
    """An account's balances as Plaid reported them at `taken_at`, unchanged: on a
    credit or loan account `current` is the amount owed, as a positive number. Any
    balance may be None when the institution does not report it."""

    account_id: AccountId
    taken_at: datetime
    current: Money | None = None
    available: Money | None = None
    limit: Money | None = None

    def __post_init__(self) -> None:
        _require_aware(self, taken_at=self.taken_at)

    @property
    def currency(self) -> str:
        return next(
            (m.currency for m in (self.current, self.available, self.limit) if m),
            'USD',
        )


@dataclass(frozen=True, slots=True)
class SyncCursor:
    item_id: ItemId
    cursor: str
    last_synced_at: datetime

    def __post_init__(self) -> None:
        _require_aware(self, last_synced_at=self.last_synced_at)


# --- goldman-side records ----------------------------------------------------------


@dataclass(frozen=True, slots=True)
class Category:
    """A budget category: what budgets and spend reports group by. `counts_toward_spend`
    is false for transfers and income. Transactions reach it through their
    `TransactionCategory`."""

    name: str
    counts_toward_spend: bool = True
    archived_at: datetime | None = None
    category_id: int | None = None

    def __post_init__(self) -> None:
        if not self.name.strip():
            raise ValueError('Category name must not be empty')
        _require_aware(self, archived_at=self.archived_at)


@dataclass(frozen=True, slots=True)
class TransactionCategory:
    """What a transaction is, as finely as the user wants (`utility-electric`,
    `utility-gas`). The classifier and the rules choose these; each one belongs to one
    budget category, which is where its spend is counted."""

    name: str
    budget_category_id: int
    archived_at: datetime | None = None
    transaction_category_id: int | None = None
    description: str | None = None
    """A short hint for the classifier about what belongs here."""

    def __post_init__(self) -> None:
        if not self.name.strip():
            raise ValueError('Transaction category name must not be empty')
        _require_aware(self, archived_at=self.archived_at)


@dataclass(frozen=True, slots=True)
class Budget:
    """One version of a category's budget, in effect from `effective_from`.

    `cap is None` ends the budget. `thresholds is None` uses the configured default.
    """

    category_id: int
    period_kind: PeriodKind
    cap: Money | None
    effective_from: date
    thresholds: tuple[float, ...] | None = None
    budget_id: int | None = None

    def __post_init__(self) -> None:
        if self.cap is not None and self.cap.cents <= 0:
            raise ValueError('A budget cap must be positive (use None to end it)')
        if self.thresholds is not None and not all(t > 0 for t in self.thresholds):
            raise ValueError('Budget thresholds must be positive fractions')


class ClassificationSource(StrEnum):
    RULE = 'rule'
    JEV = 'jev'
    MANUAL = 'manual'
    INHERITED = 'inherited'


@dataclass(frozen=True, slots=True)
class Classification:
    """A transaction category decision for a transaction. `transaction_category_id is
    None` means review it, and `suggested_transaction_category_id` then holds the
    classifier's best guess, if any."""

    transaction_id: TransactionId
    transaction_category_id: int | None
    source: ClassificationSource
    created_at: datetime
    confidence: float | None = None
    rule_id: int | None = None
    model: str | None = None
    is_current: bool = True
    classification_id: int | None = None
    suggested_transaction_category_id: int | None = None

    def __post_init__(self) -> None:
        _require_aware(self, created_at=self.created_at)


class RuleField(StrEnum):
    MERCHANT = 'merchant'
    NAME = 'name'
    PLAID_PFC = 'plaid_pfc'
    ACCOUNT = 'account'


class MatchKind(StrEnum):
    EXACT = 'exact'
    CONTAINS = 'contains'
    REGEX = 'regex'


class RuleOrigin(StrEnum):
    MANUAL_CORRECTION = 'manual_correction'
    USER = 'user'


@dataclass(frozen=True, slots=True)
class Rule:
    """Maps matching transactions to a transaction category. Lower `priority` is tried
    first.

    `min_spend` / `max_spend` bound the transaction's spend (inclusive) when set.
    """

    priority: int
    field: RuleField
    pattern: str
    match_kind: MatchKind
    transaction_category_id: int
    created_from: RuleOrigin
    min_spend: Money | None = None
    max_spend: Money | None = None
    enabled: bool = True
    rule_id: int | None = None


@dataclass(frozen=True, slots=True)
class SentLogKey:
    """What makes a report or alert unique. `None` parts mean "not applicable";
    an empty `subject_id` is stored as `None`."""

    kind: str
    period_start: date | None = None
    category_id: int | None = None
    threshold: float | None = None
    subject_id: str | None = None

    def __post_init__(self) -> None:
        if not self.kind:
            raise ValueError('SentLogKey.kind must not be empty')
        if self.subject_id == '':
            object.__setattr__(self, 'subject_id', None)
        if self.threshold is not None:
            object.__setattr__(self, 'threshold', float(self.threshold))


class SentStatus(StrEnum):
    CLAIMED = 'claimed'
    SENT = 'sent'


@dataclass(frozen=True, slots=True)
class SentLogEntry:
    key: SentLogKey
    status: SentStatus
    claimed_at: datetime
    sent_at: datetime | None = None

    def __post_init__(self) -> None:
        _require_aware(self, claimed_at=self.claimed_at, sent_at=self.sent_at)


# --- Analytics results -------------------------------------------------------------


@dataclass(frozen=True, slots=True)
class CategorySpend:
    """Spend in one category over a period. `category_id is None`: not yet classified."""

    category_id: int | None
    name: str
    spend: Money
    count: int


@dataclass(frozen=True, slots=True)
class BudgetStatus:
    category: Category
    budget: Budget
    spent: Money
    remaining: Money
    fraction: float


@dataclass(frozen=True, slots=True)
class MonthSpend:
    month: Period
    spend: Money
