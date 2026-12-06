"""Apply Plaid's `/transactions/sync` changes for one Item to the repositories.

`sync_item` reads the Item's cursor, fetches every page until `has_more` is false
(no unit of work is open while it talks to Plaid), then applies all pages and the
new cursor in **one** unit of work. A crash or error before that commit leaves the
old cursor in place, so running sync again is always safe.

Pending → posted: Plaid reports the posted transaction as new, with
`pending_transaction_id` naming the pending one (which it also removes). The
posted transaction joins the pending one's lineage, inherits its category, and the
pending one is soft-removed if Plaid hasn't removed it already.
"""

import logging
import time
from collections.abc import Callable, Iterable, Sequence
from dataclasses import dataclass, field

from goldman.core.clock import Clock
from goldman.core.errors import ItemLoginRequiredError, NotFoundError, PlaidError
from goldman.core.models import (
    Account,
    AccountId,
    BalanceSnapshot,
    Classification,
    ClassificationSource,
    Item,
    ItemId,
    ItemStatus,
    SyncCursor,
    Transaction,
    TransactionId,
)
from goldman.core.ports import AccountInfo, PlaidGateway, PlaidTransaction, SyncPage
from goldman.core.repositories import TransactionFilter, UnitOfWork, UnitOfWorkFactory
from goldman.core.secrets import Secret

log = logging.getLogger(__name__)

MUTATION_DURING_PAGINATION = 'TRANSACTIONS_SYNC_MUTATION_DURING_PAGINATION'
MAX_RESTARTS = 3
"""Times a sync starts over after the data changed mid-pagination."""
MAX_ATTEMPTS = 3
"""Tries per page when Plaid fails with a transient error."""
BACKOFF_SECONDS = 2.0
"""Wait before the second try; doubles for each later one."""

Sleep = Callable[[float], None]


@dataclass(frozen=True, slots=True)
class LinkedItem:
    """An Item to sync: its id, access token, and what the token store knows."""

    item_id: ItemId
    access_token: Secret
    institution_id: str | None = None
    institution_name: str | None = None
    replaces: tuple[ItemId, ...] = ()
    """Items this one replaced (relinked as a duplicate); see `_retire_replaced`."""

    @property
    def label(self) -> str:
        return self.institution_name or self.item_id


@dataclass(frozen=True, slots=True)
class SyncResult:
    """What one sync changed. The id lists are what to classify and alert on."""

    item_id: ItemId
    added: int
    modified: int
    removed: int
    new_transaction_ids: tuple[TransactionId, ...] = ()
    modified_transaction_ids: tuple[TransactionId, ...] = ()


class SyncError(PlaidError):
    """A sync gave up (too many restarts, or another sync kept winning)."""


# --- Fetching ----------------------------------------------------------------------


def _retrying[T](call: Callable[[], T], sleep: Sleep) -> T:
    """`call()`, tried up to `MAX_ATTEMPTS` times while Plaid fails transiently."""
    for attempt in range(1, MAX_ATTEMPTS + 1):
        try:
            return call()
        except PlaidError as e:
            if not e.transient or attempt == MAX_ATTEMPTS:
                raise
            delay = BACKOFF_SECONDS * 2 ** (attempt - 1)
            log.warning('%s; retrying in %.0f s', e, delay)
            sleep(delay)
    raise AssertionError('unreachable')  # pragma: no cover


def _fetch_page(
    gateway: PlaidGateway, token: Secret, cursor: str | None, sleep: Sleep
) -> SyncPage:
    return _retrying(lambda: gateway.sync_transactions(token, cursor), sleep)


def _fetch_balances(
    gateway: PlaidGateway, item: LinkedItem, sleep: Sleep
) -> list[AccountInfo]:
    """The Item's accounts with their balances, from `/accounts/get` (the bank's last
    refresh, not real time). A failure is logged and gives no balances: the
    transactions are worth storing without them."""
    try:
        return _retrying(lambda: gateway.get_accounts(item.access_token), sleep)
    except PlaidError as e:
        log.warning('%s: could not read balances: %s', item.label, e)
        return []


def _fetch_all(
    gateway: PlaidGateway, item: LinkedItem, start: str | None, sleep: Sleep
) -> list[SyncPage] | None:
    """Every page after `start`, or None if Plaid's data changed mid-pagination."""
    pages: list[SyncPage] = []
    cursor = start
    while True:
        try:
            page = _fetch_page(gateway, item.access_token, cursor, sleep)
        except PlaidError as e:
            if e.code == MUTATION_DURING_PAGINATION:
                log.info('%s: data changed during pagination; restarting', item.label)
                return None
            raise
        pages.append(page)
        if not page.has_more:
            return pages
        cursor = page.next_cursor


def _read_cursor(uow_factory: UnitOfWorkFactory, item_id: ItemId) -> str | None:
    with uow_factory() as uow:
        found = uow.sync_cursors.get(item_id)
    return None if found is None else found.cursor


# --- Applying ----------------------------------------------------------------------


@dataclass(slots=True)
class _Tally:
    new: list[TransactionId] = field(default_factory=list)
    modified: list[TransactionId] = field(default_factory=list)
    removed: int = 0

    def result(self, item_id: ItemId) -> SyncResult:
        modified = tuple(t for t in dict.fromkeys(self.modified) if t not in self.new)
        return SyncResult(
            item_id=item_id,
            added=len(self.new),
            modified=len(modified),
            removed=self.removed,
            new_transaction_ids=tuple(self.new),
            modified_transaction_ids=modified,
        )


def _ensure_item(uow: UnitOfWork, item: LinkedItem, clock: Clock) -> None:
    stored = uow.items.get(item.item_id)
    if stored is None:
        uow.items.upsert(
            Item(
                item_id=item.item_id,
                institution_id=item.institution_id,
                institution_name=item.institution_name,
                status=ItemStatus.OK,
                error_code=None,
                updated_at=clock.now(),
            )
        )
    elif stored.status is ItemStatus.LOGIN_REQUIRED:
        uow.items.set_status(item.item_id, ItemStatus.OK, None, clock.now())


def _upsert_accounts(
    uow: UnitOfWork, item_id: ItemId, accounts: Iterable[AccountInfo]
) -> None:
    for info in accounts:
        stored = uow.accounts.get(AccountId(info.account_id))
        uow.accounts.upsert(
            Account(
                account_id=AccountId(info.account_id),
                item_id=item_id,
                name=info.name,
                official_name=info.official_name,
                mask=info.mask,
                type=info.type,
                subtype=info.subtype,
                retired_at=None if stored is None else stored.retired_at,
            )
        )


def _snapshot_balances(
    uow: UnitOfWork, balances: Iterable[AccountInfo], clock: Clock
) -> None:
    """One snapshot per live account that reported any balance."""
    now = clock.now()
    for info in balances:
        stored = uow.accounts.get(AccountId(info.account_id))
        reported = (info.current_balance, info.available_balance, info.credit_limit)
        if stored is None or stored.retired_at is not None or not any(reported):
            continue
        current, available, limit = reported
        uow.balances.add(
            BalanceSnapshot(stored.account_id, now, current, available, limit)
        )


def _inherit_category(uow: UnitOfWork, pending: Transaction, posted: Transaction):
    previous = uow.classifications.current(pending.transaction_id)
    if previous is None or previous.transaction_category_id is None:
        return
    uow.classifications.add(
        Classification(
            transaction_id=posted.transaction_id,
            transaction_category_id=previous.transaction_category_id,
            source=ClassificationSource.INHERITED,
            created_at=posted.updated_at,
            confidence=previous.confidence,
        )
    )


def _upsert(uow: UnitOfWork, p: PlaidTransaction, clock: Clock, tally: _Tally) -> None:
    now = clock.now()
    txn_id = TransactionId(p.transaction_id)
    pending_id = (
        TransactionId(p.pending_transaction_id) if p.pending_transaction_id else None
    )
    stored = uow.transactions.get(txn_id)
    pending = uow.transactions.get(pending_id) if pending_id else None
    if stored is not None:
        lineage, first_seen, removed_at = (
            stored.lineage_id,
            stored.first_seen_at,
            stored.removed_at,
        )
    else:
        lineage = pending.lineage_id if pending else (pending_id or txn_id)
        first_seen, removed_at = now, None
    txn = Transaction(
        transaction_id=txn_id,
        account_id=AccountId(p.account_id),
        lineage_id=lineage,
        pending_transaction_id=pending_id,
        amount=p.amount,
        date=p.date,
        authorized_date=p.authorized_date,
        name=p.name,
        merchant_name=p.merchant_name,
        pfc_primary=p.pfc_primary,
        pfc_detailed=p.pfc_detailed,
        pending=p.pending,
        raw_json=p.raw_json,
        first_seen_at=first_seen,
        updated_at=now,
        removed_at=removed_at,
    )
    uow.transactions.upsert(txn)
    if stored is not None:
        tally.modified.append(txn_id)
        return
    tally.new.append(txn_id)
    if pending is not None:
        _inherit_category(uow, pending, txn)
        uow.transactions.mark_removed(pending.transaction_id, now)


def _remove(uow: UnitOfWork, transaction_id: str, clock: Clock, tally: _Tally) -> None:
    try:
        uow.transactions.mark_removed(TransactionId(transaction_id), clock.now())
    except NotFoundError:
        log.debug('Plaid removed %s, which goldman never stored', transaction_id)
        return
    tally.removed += 1


def _item_transactions(uow: UnitOfWork, item_id: ItemId) -> list[Transaction]:
    """The Item's transactions that aren't removed, on all its accounts."""
    return [
        t
        for account in uow.accounts.list(item_id, include_retired=True)
        for t in uow.transactions.list(
            TransactionFilter(account_id=account.account_id, include_superseded=True)
        )
    ]


def _retire_replaced(uow: UnitOfWork, item: LinkedItem, clock: Clock) -> None:
    """Retire the Items `item` replaced, without counting history twice.

    The new Item downloads the same history again, so the old Item's transactions
    dated on or after the new Item's earliest transaction are soft-removed. This
    runs on every sync: a later historical update can move that date earlier.
    """
    now = clock.now()
    cutoff = min((t.date for t in _item_transactions(uow, item.item_id)), default=None)
    for old_id in item.replaces:
        old = uow.items.get(old_id)
        if old is None:
            continue
        if old.status is not ItemStatus.REMOVED:
            uow.items.set_status(old_id, ItemStatus.REMOVED, None, now)
        uow.accounts.retire(old_id, now)
        if cutoff is None:
            continue
        overlap = [t for t in _item_transactions(uow, old_id) if t.date >= cutoff]
        for t in overlap:
            uow.transactions.mark_removed(t.transaction_id, now)
        if overlap:
            log.info(
                'Hid %d transactions of replaced Item %s dated %s or later',
                len(overlap),
                old_id,
                cutoff,
            )


def _apply(
    uow: UnitOfWork,
    item: LinkedItem,
    pages: Sequence[SyncPage],
    balances: Sequence[AccountInfo],
    clock: Clock,
) -> SyncResult:
    _ensure_item(uow, item, clock)
    accounts = {a.account_id: a for a in balances}
    for page in pages:
        accounts.update((a.account_id, a) for a in page.accounts)
    _upsert_accounts(uow, item.item_id, accounts.values())
    _snapshot_balances(uow, balances, clock)
    tally = _Tally()
    for page in pages:
        for p in page.added:
            _upsert(uow, p, clock, tally)
        for p in page.modified:
            _upsert(uow, p, clock, tally)
        for transaction_id in page.removed:
            _remove(uow, transaction_id, clock, tally)
    if item.replaces:
        _retire_replaced(uow, item, clock)
    next_cursor = pages[-1].next_cursor
    if next_cursor:
        uow.sync_cursors.set(SyncCursor(item.item_id, next_cursor, clock.now()))
    return tally.result(item.item_id)


# --- Entry point -------------------------------------------------------------------


def sync_item(
    uow_factory: UnitOfWorkFactory,
    gateway: PlaidGateway,
    item: LinkedItem,
    clock: Clock,
    *,
    sleep: Sleep = time.sleep,
) -> SyncResult:
    """Fetch and store everything new for `item` since its cursor, and a snapshot of
    each account's balances from `/accounts/get` (skipped if that call fails).

    Restarts from the first cursor (up to `MAX_RESTARTS` times) when Plaid reports
    the data changed during pagination, or when another sync stored a newer cursor
    meanwhile. Raises `PlaidError` (`ItemLoginRequiredError` when the user must log
    in again); nothing is stored then.
    """
    for _ in range(MAX_RESTARTS + 1):
        start = _read_cursor(uow_factory, item.item_id)
        pages = _fetch_all(gateway, item, start, sleep)
        if pages is None:
            continue
        balances = _fetch_balances(gateway, item, sleep)
        with uow_factory() as uow:
            current = uow.sync_cursors.get(item.item_id)
            if (None if current is None else current.cursor) != start:
                log.info('%s: another sync stored a newer cursor; restarting', item.label)
                continue
            result = _apply(uow, item, pages, balances, clock)
            uow.commit()
        return result
    raise SyncError(
        f'Sync of {item.label} gave up after {MAX_RESTARTS} restarts',
        code=MUTATION_DURING_PAGINATION,
        transient=True,
    )


@dataclass(frozen=True, slots=True)
class ItemOutcome:
    """How one Item's sync went: a result, or the Plaid error that stopped it."""

    item: LinkedItem
    result: SyncResult | None = None
    error: PlaidError | None = None

    @property
    def ok(self) -> bool:
        return self.error is None


def _mark_login_required(
    uow_factory: UnitOfWorkFactory, item: LinkedItem, error: PlaidError, clock: Clock
) -> None:
    with uow_factory() as uow:
        _ensure_item(uow, item, clock)
        uow.items.set_status(
            item.item_id, ItemStatus.LOGIN_REQUIRED, error.code, clock.now()
        )
        uow.commit()


def sync_items(
    uow_factory: UnitOfWorkFactory,
    gateway: PlaidGateway,
    items: Iterable[LinkedItem],
    clock: Clock,
    *,
    sleep: Sleep = time.sleep,
) -> list[ItemOutcome]:
    """Sync each Item in turn. A Plaid error stops only that Item: an Item that needs
    a new login is marked `login_required`; other errors are logged and reported."""
    outcomes = []
    for item in items:
        try:
            result = sync_item(uow_factory, gateway, item, clock, sleep=sleep)
        except ItemLoginRequiredError as e:
            log.warning('%s needs a new login: %s', item.label, e)
            _mark_login_required(uow_factory, item, e, clock)
            outcomes.append(ItemOutcome(item, error=e))
        except PlaidError as e:
            log.error('Sync of %s failed: %s', item.label, e)
            outcomes.append(ItemOutcome(item, error=e))
        else:
            outcomes.append(ItemOutcome(item, result=result))
    return outcomes
