"""Persistence protocols: repositories, the unit of work, and analytics.

Each method's docstring is its contract. `tests/integration/conformance/` checks
every backend (the in-memory fake and SQLite) against exactly these contracts, so a
new backend is done when that suite passes unchanged.

Common rules for every repository:

- Arguments and results are domain types from `core/models.py`.
- A reference to a missing parent record (an account's Item, a budget's category)
  raises `NotFoundError`. Breaking a unique key raises `DuplicateError`.
- Changes are visible inside the unit of work at once, and to other units of work
  only after `commit()`.
"""

from collections.abc import Callable, Sequence
from dataclasses import dataclass
from datetime import date, datetime
from typing import Protocol, Self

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
    MonthSpend,
    Rule,
    SentLogEntry,
    SentLogKey,
    SyncCursor,
    Transaction,
    TransactionCategory,
    TransactionId,
    TransactionLink,
)
from goldman.core.periods import Period


class ItemRepository(Protocol):
    def upsert(self, item: Item) -> None:
        """Insert `item`, or replace every field of the stored Item with that id."""
        ...

    def get(self, item_id: ItemId) -> Item | None: ...

    def list(self) -> list[Item]:
        """Every Item, removed ones included, ordered by `item_id`."""
        ...

    def set_status(
        self, item_id: ItemId, status: ItemStatus, error_code: str | None, at: datetime
    ) -> None:
        """Set status and error code, and `updated_at = at`. `NotFoundError` if absent."""
        ...


class AccountRepository(Protocol):
    def upsert(self, account: Account) -> None:
        """Insert `account`, or replace every field of the stored one.

        `NotFoundError` if its Item doesn't exist.
        """
        ...

    def get(self, account_id: AccountId) -> Account | None: ...

    def list(
        self, item_id: ItemId | None = None, *, include_retired: bool = False
    ) -> list[Account]:
        """Accounts (of one Item, if given) ordered by `account_id`."""
        ...

    def retire(self, item_id: ItemId, at: datetime) -> int:
        """Set `retired_at = at` on the Item's unretired accounts; return how many."""
        ...


@dataclass(frozen=True, slots=True)
class TransactionFilter:
    """`since` (inclusive) and `until` (exclusive) apply to `period_date`."""

    since: date | None = None
    until: date | None = None
    account_id: AccountId | None = None
    include_removed: bool = False
    include_superseded: bool = False
    """Also list settlements that have a live detail (see `TransactionLink`)."""
    limit: int | None = None


class BalanceRepository(Protocol):
    """Balance snapshots: one per account per sync, never changed or deleted."""

    def add(self, snapshot: BalanceSnapshot) -> None:
        """Store `snapshot`. `NotFoundError` if its account doesn't exist."""
        ...

    def latest(self, account_id: AccountId) -> BalanceSnapshot | None: ...

    def latest_all(self) -> list[BalanceSnapshot]:
        """The newest snapshot of every account that has one, ordered by account id.
        Retired accounts are included; filter them with `accounts.list`."""
        ...

    def history(
        self, account_id: AccountId | None = None, since: datetime | None = None
    ) -> list[BalanceSnapshot]:
        """Snapshots (of one account, if given) taken at or after `since`, oldest
        first."""
        ...


class TransactionRepository(Protocol):
    def upsert(self, txn: Transaction) -> None:
        """Insert `txn`, or replace the stored one's fields except `first_seen_at`,
        which keeps its first value. `NotFoundError` if the account doesn't exist."""
        ...

    def get(self, transaction_id: TransactionId) -> Transaction | None:
        """The transaction, even if it was removed."""
        ...

    def mark_removed(self, transaction_id: TransactionId, at: datetime) -> bool:
        """Soft-delete: set `removed_at = at` and `updated_at = at` unless already
        removed. True if it changed; `NotFoundError` if the transaction doesn't exist."""
        ...

    def by_lineage(self, lineage_id: TransactionId) -> list[Transaction]:
        """Every transaction in the lineage, removed ones included, oldest
        `first_seen_at` first (ties by `transaction_id`)."""
        ...

    def list(self, filter: TransactionFilter | None = None) -> list[Transaction]:
        """Matching transactions, newest `period_date` first (ties by
        `transaction_id`), without removed ones unless `include_removed`, and without
        superseded ones unless `include_superseded`."""
        ...


class TransactionLinkRepository(Protocol):
    """Links from detail transactions to the settlement that paid for them."""

    def add(self, link: TransactionLink) -> None:
        """Store `link`, replacing the detail's existing link if it has one.
        `NotFoundError` if either transaction doesn't exist."""
        ...

    def remove(self, detail_id: TransactionId) -> bool:
        """Delete the detail's link. False if it had none."""
        ...

    def for_detail(self, detail_id: TransactionId) -> TransactionLink | None: ...

    def for_settlement(self, settlement_id: TransactionId) -> list[TransactionLink]:
        """Links to the settlement, ordered by `detail_id`. Links whose detail was
        removed are included; they simply don't supersede anything."""
        ...

    def settlements_with_links(self) -> list[TransactionId]:
        """Settlements that have at least one link, ordered by id."""
        ...

    def reject(
        self, detail_id: TransactionId, settlement_id: TransactionId, created_at: datetime
    ) -> None:
        """Remember that the pair must not be linked automatically. Idempotent.
        `NotFoundError` if either transaction doesn't exist."""
        ...

    def rejected_for(self, detail_ids: Sequence[TransactionId]) -> set[TransactionId]:
        """Settlements rejected for any of the details."""
        ...


class CategoryRepository(Protocol):
    def add(self, category: Category) -> Category:
        """Store a new category and return it with its `category_id`.

        Names are unique ignoring ASCII case; a clash raises `DuplicateError`.
        """
        ...

    def get(self, category_id: int) -> Category | None: ...

    def by_name(self, name: str) -> Category | None:
        """The category whose name matches ignoring ASCII case, archived or not."""
        ...

    def list(self, *, include_archived: bool = False) -> list[Category]:
        """Categories ordered by name (ASCII case-insensitive)."""
        ...

    def update(self, category: Category) -> None:
        """Replace the stored fields of `category` (matched by `category_id`): renames,
        archiving, `counts_toward_spend`. `NotFoundError` or `DuplicateError`."""
        ...


class TransactionCategoryRepository(Protocol):
    def add(self, category: TransactionCategory) -> TransactionCategory:
        """Store a new transaction category and return it with its id.

        Names are unique ignoring ASCII case, among all transaction categories; a clash
        raises `DuplicateError`. `NotFoundError` if the budget category doesn't exist.
        """
        ...

    def get(self, transaction_category_id: int) -> TransactionCategory | None: ...

    def by_name(self, name: str) -> TransactionCategory | None:
        """The transaction category whose name matches ignoring ASCII case, archived
        or not."""
        ...

    def list_for_budget(self, category_id: int) -> list[TransactionCategory]:
        """The non-archived transaction categories assigned to a budget category."""
        ...

    def list(self, *, include_archived: bool = False) -> list[TransactionCategory]:
        """Transaction categories ordered by name (ASCII case-insensitive)."""
        ...

    def update(self, category: TransactionCategory) -> None:
        """Replace the stored fields of `category` (matched by its id): renames,
        archiving, the description, and the budget category it belongs to.
        `NotFoundError` or `DuplicateError`."""
        ...


class BudgetRepository(Protocol):
    def add_version(self, budget: Budget) -> Budget:
        """Store a new version and return it with its `budget_id`.

        `NotFoundError` if the category doesn't exist.
        """
        ...

    def in_effect(self, category_id: int, period: Period) -> Budget | None:
        """The version in effect for the whole of `period`: the latest one with
        `effective_from <= period.start` (later `budget_id` wins a tie), of any period
        kind. None if there is none or it ended the budget (`cap is None`). The
        caller decides what a version of a different kind means for `period`."""
        ...

    def history(self, category_id: int) -> list[Budget]:
        """Every version of the category's budget, by `effective_from` then
        `budget_id`."""
        ...


class ClassificationRepository(Protocol):
    def add(self, classification: Classification) -> Classification:
        """Store `classification` as the transaction's current one, mark any earlier
        one not current, and return it with its id and `is_current=True`.

        `NotFoundError` if the transaction or transaction category doesn't exist.
        """
        ...

    def current(self, transaction_id: TransactionId) -> Classification | None: ...

    def history(self, transaction_id: TransactionId) -> list[Classification]:
        """Every classification of the transaction, oldest first."""
        ...


class RuleRepository(Protocol):
    def add(self, rule: Rule) -> Rule:
        """Store a new rule and return it with its `rule_id`. `NotFoundError` if
        the transaction category doesn't exist."""
        ...

    def get(self, rule_id: int) -> Rule | None: ...

    def list(self, *, include_disabled: bool = False) -> list[Rule]:
        """Rules in the order they are tried: `priority`, then `rule_id`."""
        ...

    def set_enabled(self, rule_id: int, enabled: bool) -> None:
        """`NotFoundError` if the rule doesn't exist."""
        ...


class SyncCursorRepository(Protocol):
    def get(self, item_id: ItemId) -> SyncCursor | None: ...

    def set(self, cursor: SyncCursor) -> None:
        """Insert or replace the Item's cursor. `NotFoundError` if the Item is absent."""
        ...


class SentLogRepository(Protocol):
    """Makes reports and alerts idempotent: claim a key, send, then mark it sent."""

    def claim(self, key: SentLogKey, at: datetime) -> bool:
        """Record `key` as claimed at `at`. False if the key is already in the log
        (claimed or sent), so only one claimant ever wins a key."""
        ...

    def reclaim(self, key: SentLogKey, at: datetime, stale_before: datetime) -> bool:
        """Take over a claim older than `stale_before` that was never marked sent,
        setting `claimed_at = at`. False otherwise."""
        ...

    def mark_sent(self, key: SentLogKey, at: datetime) -> None:
        """Set status sent and `sent_at = at`. `NotFoundError` if never claimed."""
        ...

    def get(self, key: SentLogKey) -> SentLogEntry | None: ...

    def stale_claims(self, older_than: datetime) -> list[SentLogEntry]:
        """Claims not marked sent with `claimed_at < older_than`, oldest first."""
        ...

    def list(self, since: datetime | None = None) -> list[SentLogEntry]:
        """Entries claimed at or after `since` (all if None), oldest first."""
        ...


class UnitOfWork(Protocol):
    """One atomic database transaction across every repository.

    Use as a context manager. `commit()` makes the changes durable and ends the unit
    of work; leaving the block without it (or by an exception) discards them. Any use
    after `commit()` or after the block raises `RepositoryError`. Units of work that
    write are serialized, so keep them short and never call a network service
    inside one.
    """

    items: ItemRepository
    accounts: AccountRepository
    balances: BalanceRepository
    transactions: TransactionRepository
    links: TransactionLinkRepository
    categories: CategoryRepository
    transaction_categories: TransactionCategoryRepository
    budgets: BudgetRepository
    classifications: ClassificationRepository
    rules: RuleRepository
    sync_cursors: SyncCursorRepository
    sent_log: SentLogRepository

    def __enter__(self) -> Self: ...

    def __exit__(self, *exc: object) -> None: ...

    def commit(self) -> None: ...


UnitOfWorkFactory = Callable[[], UnitOfWork]

UNCLASSIFIED = 'unclassified'
"""The `CategorySpend.name` for transactions with no category yet."""


class AnalyticsRepository(Protocol):
    """Read-only questions over committed data.

    Shared rules: only transactions that aren't removed count; a transaction's
    category is its current classification's; spend is `-amount`, so refunds reduce
    it; categories with `counts_toward_spend = False` are left out, while
    transactions with no category yet count, under `category_id = None`.
    """

    def spend_by_category(self, period: Period) -> list[CategorySpend]:
        """Spend per category for transactions with `period_date` in `period`, one row
        per category that has any, largest spend first (ties by name)."""
        ...

    def budget_status(self, period: Period) -> list[BudgetStatus]:
        """One row per non-archived category whose budget in effect for `period` (see
        `BudgetRepository.in_effect`) has `period.kind`, ordered by category name.
        `remaining = cap - spent`; `fraction = spent / cap`."""
        ...

    def monthly_trend(self, months: int, today: date) -> list[MonthSpend]:
        """Total spend for each of the `months` calendar months ending with the one
        containing `today`, oldest first, zero for months with none."""
        ...


class Database(Protocol):
    """A storage backend: hands out units of work and the analytics repository."""

    def unit_of_work(self) -> UnitOfWork: ...

    def analytics(self) -> AnalyticsRepository: ...
