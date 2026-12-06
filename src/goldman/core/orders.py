"""Turn an Amazon order-history export into transactions.

Amazon is an Item (`amazon`) with one Account (`amazon-orders`), and every order line
is a `Transaction` in it, so lines classify, budget, and report like any other
purchase. Ids are stable across exports, so importing the same or an overlapping
export again changes only what changed (an order that has since shipped).
"""

import json
from collections import Counter
from dataclasses import dataclass, field, replace
from datetime import date

from goldman.core.clock import Clock
from goldman.core.models import (
    AMAZON_ACCOUNT_ID,
    AMAZON_ITEM_ID,
    Account,
    Classification,
    ClassificationSource,
    Item,
    ItemSource,
    ItemStatus,
    Transaction,
    TransactionId,
)
from goldman.core.ports import ExportOrderLine, ExportRefund
from goldman.core.repositories import TransactionFilter, UnitOfWork

MERCHANT = 'Amazon'
ID_PREFIX = 'amazon:'


@dataclass(slots=True)
class ImportResult:
    """What `apply_amazon_export` did, in transactions."""

    added: int = 0
    updated: int = 0
    unchanged: int = 0
    refunds_added: int = 0
    refunds_updated: int = 0
    refunds_unchanged: int = 0
    skipped: Counter[str] = field(default_factory=Counter)
    changed_ids: list[TransactionId] = field(default_factory=list)
    """Ids of the transactions added or updated, for classification."""


def default_since(uow: UnitOfWork) -> date | None:
    """The day of the oldest transaction that isn't Amazon's, or None if there is
    none. Orders from before it are left out by default, so years of history from
    before goldman was linked to anything don't flood the review queue."""
    days = [
        t.period_date
        for t in uow.transactions.list(
            TransactionFilter(include_removed=True, include_superseded=True)
        )
        if t.account_id != AMAZON_ACCOUNT_ID
    ]
    return min(days, default=None)


def line_ids(lines: list[ExportOrderLine]) -> list[TransactionId]:
    """The id of each line: `amazon:<order>:<asin>:<n>`, where `n` numbers repeats of
    one ASIN within an order (1, 2, ...) in file order."""
    seen: Counter[tuple[str, str]] = Counter()
    ids = []
    for line in lines:
        key = (line.order_id, line.asin)
        seen[key] += 1
        ids.append(TransactionId(f'{ID_PREFIX}{line.order_id}:{line.asin}:{seen[key]}'))
    return ids


def refund_ids(refunds: list[ExportRefund]) -> list[TransactionId]:
    """`amazon:refund:<order>:<date>:<n>`, `n` numbering one order's refunds of a day."""
    seen: Counter[tuple[str, date]] = Counter()
    ids = []
    for refund in refunds:
        key = (refund.order_id, refund.refund_date)
        seen[key] += 1
        ids.append(
            TransactionId(
                f'{ID_PREFIX}refund:{refund.order_id}:{refund.refund_date}:{seen[key]}'
            )
        )
    return ids


def _ensure_account(uow: UnitOfWork, clock: Clock) -> None:
    """Create the Amazon Item and account if they are missing. Existing ones are left
    alone, so a repeat import writes nothing."""
    if uow.items.get(AMAZON_ITEM_ID) is None:
        uow.items.upsert(
            Item(
                item_id=AMAZON_ITEM_ID,
                institution_id=None,
                institution_name='Amazon',
                status=ItemStatus.OK,
                error_code=None,
                updated_at=clock.now(),
                source=ItemSource.AMAZON,
            )
        )
    if uow.accounts.get(AMAZON_ACCOUNT_ID) is None:
        uow.accounts.upsert(
            Account(
                account_id=AMAZON_ACCOUNT_ID,
                item_id=AMAZON_ITEM_ID,
                name='Amazon orders',
                official_name=None,
                mask=None,
                type='other',
                subtype='amazon',
            )
        )


def _line_transaction(
    line: ExportOrderLine, transaction_id: TransactionId, now
) -> Transaction:
    raw = {**line.raw, 'card_last4': line.card_last4 or ''}
    shipped = line.ship_date is not None
    return Transaction(
        transaction_id=transaction_id,
        account_id=AMAZON_ACCOUNT_ID,
        lineage_id=transaction_id,
        pending_transaction_id=None,
        amount=-line.total,
        date=line.ship_date or line.order_date,
        authorized_date=None,
        name=line.product_name or 'Amazon item',
        merchant_name=MERCHANT,
        pfc_primary=None,
        pfc_detailed=None,
        pending=not shipped,
        raw_json=json.dumps(raw, sort_keys=True),
        first_seen_at=now,
        updated_at=now,
    )


def _refund_transaction(
    refund: ExportRefund, transaction_id: TransactionId, name: str, now
) -> Transaction:
    raw = {
        'Order ID': refund.order_id,
        'Refund Amount': str(refund.amount.to_decimal()),
        'Refund Date': refund.refund_date.isoformat(),
        'Currency': refund.amount.currency,
    }
    return Transaction(
        transaction_id=transaction_id,
        account_id=AMAZON_ACCOUNT_ID,
        lineage_id=transaction_id,
        pending_transaction_id=None,
        amount=refund.amount,
        date=refund.refund_date,
        authorized_date=None,
        name=name,
        merchant_name=MERCHANT,
        pfc_primary=None,
        pfc_detailed=None,
        pending=False,
        raw_json=json.dumps(raw, sort_keys=True),
        first_seen_at=now,
        updated_at=now,
    )


def _same(stored: Transaction, new: Transaction) -> bool:
    """Whether the import would change nothing (timestamps and removal aside)."""
    return (
        replace(
            new,
            first_seen_at=stored.first_seen_at,
            updated_at=stored.updated_at,
            removed_at=stored.removed_at,
        )
        == stored
        and stored.removed_at is None
    )


def apply_amazon_export(
    uow: UnitOfWork,
    lines: list[ExportOrderLine],
    refunds: list[ExportRefund],
    clock: Clock,
    since: date | None = None,
) -> ImportResult:
    """Store the export's lines and refunds as transactions in the Amazon account.

    Lines and refunds dated before `since` are skipped. A transaction already stored
    and identical is left untouched; a changed one (an order that shipped) is
    updated. Nothing is ever removed, so a smaller later export doesn't undo history.
    """
    result = ImportResult()
    now = clock.now()
    _ensure_account(uow, clock)
    products: dict[str, str] = {}
    for line in lines:
        products.setdefault(line.order_id, line.product_name)

    candidates: list[tuple[Transaction, bool]] = []
    for line, tid in zip(lines, line_ids(lines), strict=True):
        candidates.append((_line_transaction(line, tid, now), False))
    for refund, tid in zip(refunds, refund_ids(refunds), strict=True):
        name = products.get(refund.order_id)
        label = f'Refund: {name}' if name else 'Amazon refund'
        candidates.append((_refund_transaction(refund, tid, label, now), True))

    for txn, is_refund in candidates:
        if since is not None and txn.date < since:
            result.skipped['before the start date'] += 1
            continue
        stored = uow.transactions.get(txn.transaction_id)
        if stored is not None and _same(stored, txn):
            outcome = 'unchanged'
        else:
            outcome = 'added' if stored is None else 'updated'
            uow.transactions.upsert(txn)
            result.changed_ids.append(txn.transaction_id)
        name = f'refunds_{outcome}' if is_refund else outcome
        setattr(result, name, getattr(result, name) + 1)
    return result


def _order_id(txn: Transaction) -> str | None:
    try:
        return json.loads(txn.raw_json or '{}').get('Order ID') or None
    except ValueError:
        return None


def inherit_refund_categories(
    uow: UnitOfWork, refund_ids_: list[TransactionId], clock: Clock
) -> int:
    """Give each refund the category of the order's lines when they all have one and
    it is the same, as an `inherited` classification. Returns how many were given.

    A refund that already has a classification, or whose order has no lines, an
    uncategorised line, or lines in different categories, is left for the classifier.
    """
    wanted: dict[TransactionId, str] = {}
    for tid in refund_ids_:
        txn = uow.transactions.get(tid)
        order = _order_id(txn) if txn is not None else None
        if order is not None and uow.classifications.current(tid) is None:
            wanted[tid] = order
    if not wanted:
        return 0
    orders = set(wanted.values())
    categories: dict[str, set[int | None]] = {}
    for txn in uow.transactions.list(
        TransactionFilter(account_id=AMAZON_ACCOUNT_ID, include_superseded=True)
    ):
        if txn.transaction_id.startswith(f'{ID_PREFIX}refund:'):
            continue
        order = _order_id(txn)
        if order in orders:
            current = uow.classifications.current(txn.transaction_id)
            categories.setdefault(order, set()).add(
                current.transaction_category_id if current is not None else None
            )
    given = 0
    for tid, order in wanted.items():
        found = categories.get(order, set())
        if len(found) == 1 and None not in found:
            uow.classifications.add(
                Classification(
                    tid,
                    next(iter(found)),
                    ClassificationSource.INHERITED,
                    clock.now(),
                    1.0,
                )
            )
            given += 1
    return given
