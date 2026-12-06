"""Pure conversions between domain types and SQLite column values.

`*_row(obj)` returns a dict of column values; `to_*(row)` builds the domain object
from any mapping of column names (a `sqlite3.Row` or a dict).
"""

import json
from collections.abc import Mapping
from datetime import UTC, date, datetime
from typing import Any

from goldman.core.models import (
    Account,
    AccountId,
    BalanceSnapshot,
    Budget,
    Category,
    Classification,
    ClassificationSource,
    Item,
    ItemId,
    ItemSource,
    ItemStatus,
    LinkMethod,
    MatchKind,
    Rule,
    RuleField,
    RuleOrigin,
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
from goldman.core.periods import PeriodKind

Row = Mapping[str, Any]


# --- Scalars -----------------------------------------------------------------------


def ts(value: datetime | None) -> str | None:
    """A UTC ISO 8601 string with microseconds, so timestamps sort as text."""
    if value is None:
        return None
    if value.tzinfo is None or value.utcoffset() is None:
        raise ValueError('Refusing to store a naive datetime')
    return value.astimezone(UTC).isoformat(timespec='microseconds')


def to_ts(text: str | None) -> datetime | None:
    return None if text is None else datetime.fromisoformat(text)


def day(value: date | None) -> str | None:
    return None if value is None else value.isoformat()


def to_day(text: str | None) -> date | None:
    return None if text is None else date.fromisoformat(text)


def _cents(money: Money | None) -> int | None:
    return None if money is None else money.cents


def _money(cents: int | None, currency: str) -> Money | None:
    return None if cents is None else Money(cents, currency)


# --- Records -----------------------------------------------------------------------


def item_row(item: Item) -> dict[str, Any]:
    return {
        'item_id': item.item_id,
        'institution_id': item.institution_id,
        'institution_name': item.institution_name,
        'status': item.status.value,
        'error_code': item.error_code,
        'updated_at': ts(item.updated_at),
        'source': item.source.value,
    }


def to_item(row: Row) -> Item:
    return Item(
        item_id=ItemId(row['item_id']),
        institution_id=row['institution_id'],
        institution_name=row['institution_name'],
        status=ItemStatus(row['status']),
        error_code=row['error_code'],
        updated_at=to_ts(row['updated_at']),
        source=ItemSource(row['source']),
    )


def link_row(link: TransactionLink) -> dict[str, Any]:
    return {
        'detail_id': link.detail_id,
        'settlement_id': link.settlement_id,
        'method': link.method.value,
        'confidence': link.confidence,
        'created_at': ts(link.created_at),
    }


def to_link(row: Row) -> TransactionLink:
    return TransactionLink(
        detail_id=TransactionId(row['detail_id']),
        settlement_id=TransactionId(row['settlement_id']),
        method=LinkMethod(row['method']),
        confidence=row['confidence'],
        created_at=to_ts(row['created_at']),
    )


def account_row(account: Account) -> dict[str, Any]:
    return {
        'account_id': account.account_id,
        'item_id': account.item_id,
        'name': account.name,
        'official_name': account.official_name,
        'mask': account.mask,
        'type': account.type,
        'subtype': account.subtype,
        'retired_at': ts(account.retired_at),
    }


def to_account(row: Row) -> Account:
    return Account(
        account_id=AccountId(row['account_id']),
        item_id=ItemId(row['item_id']),
        name=row['name'],
        official_name=row['official_name'],
        mask=row['mask'],
        type=row['type'],
        subtype=row['subtype'],
        retired_at=to_ts(row['retired_at']),
    )


def balance_row(snapshot: BalanceSnapshot) -> dict[str, Any]:
    return {
        'account_id': snapshot.account_id,
        'taken_at': ts(snapshot.taken_at),
        'current_cents': _cents(snapshot.current),
        'available_cents': _cents(snapshot.available),
        'limit_cents': _cents(snapshot.limit),
        'currency': snapshot.currency,
    }


def to_balance(row: Row) -> BalanceSnapshot:
    currency = row['currency']
    return BalanceSnapshot(
        account_id=AccountId(row['account_id']),
        taken_at=to_ts(row['taken_at']),
        current=_money(row['current_cents'], currency),
        available=_money(row['available_cents'], currency),
        limit=_money(row['limit_cents'], currency),
    )


def transaction_row(txn: Transaction) -> dict[str, Any]:
    return {
        'transaction_id': txn.transaction_id,
        'account_id': txn.account_id,
        'lineage_id': txn.lineage_id,
        'pending_transaction_id': txn.pending_transaction_id,
        'amount_cents': txn.amount.cents,
        'currency': txn.amount.currency,
        'date': day(txn.date),
        'authorized_date': day(txn.authorized_date),
        'period_date': day(txn.period_date),
        'name': txn.name,
        'merchant_name': txn.merchant_name,
        'plaid_pfc_primary': txn.pfc_primary,
        'plaid_pfc_detailed': txn.pfc_detailed,
        'pending': int(txn.pending),
        'raw_json': txn.raw_json,
        'first_seen_at': ts(txn.first_seen_at),
        'updated_at': ts(txn.updated_at),
        'removed_at': ts(txn.removed_at),
    }


def to_transaction(row: Row) -> Transaction:
    pending_id = row['pending_transaction_id']
    return Transaction(
        transaction_id=TransactionId(row['transaction_id']),
        account_id=AccountId(row['account_id']),
        lineage_id=TransactionId(row['lineage_id']),
        pending_transaction_id=TransactionId(pending_id) if pending_id else None,
        amount=Money(row['amount_cents'], row['currency']),
        date=to_day(row['date']),
        authorized_date=to_day(row['authorized_date']),
        name=row['name'],
        merchant_name=row['merchant_name'],
        pfc_primary=row['plaid_pfc_primary'],
        pfc_detailed=row['plaid_pfc_detailed'],
        pending=bool(row['pending']),
        raw_json=row['raw_json'],
        first_seen_at=to_ts(row['first_seen_at']),
        updated_at=to_ts(row['updated_at']),
        removed_at=to_ts(row['removed_at']),
    )


def category_row(category: Category) -> dict[str, Any]:
    return {
        'category_id': category.category_id,
        'name': category.name,
        'counts_toward_spend': int(category.counts_toward_spend),
        'archived_at': ts(category.archived_at),
    }


def to_category(row: Row) -> Category:
    return Category(
        name=row['name'],
        counts_toward_spend=bool(row['counts_toward_spend']),
        archived_at=to_ts(row['archived_at']),
        category_id=row['category_id'],
    )


def transaction_category_row(c: TransactionCategory) -> dict[str, Any]:
    return {
        'transaction_category_id': c.transaction_category_id,
        'name': c.name,
        'budget_category_id': c.budget_category_id,
        'description': c.description,
        'archived_at': ts(c.archived_at),
    }


def to_transaction_category(row: Row) -> TransactionCategory:
    return TransactionCategory(
        name=row['name'],
        budget_category_id=row['budget_category_id'],
        archived_at=to_ts(row['archived_at']),
        transaction_category_id=row['transaction_category_id'],
        description=row['description'],
    )


def budget_row(budget: Budget) -> dict[str, Any]:
    return {
        'budget_id': budget.budget_id,
        'category_id': budget.category_id,
        'period_kind': budget.period_kind.value,
        'cap_cents': _cents(budget.cap),
        'currency': budget.cap.currency if budget.cap else 'USD',
        'effective_from': day(budget.effective_from),
        'thresholds_json': (
            None if budget.thresholds is None else json.dumps(list(budget.thresholds))
        ),
    }


def to_budget(row: Row) -> Budget:
    thresholds = row['thresholds_json']
    return Budget(
        category_id=row['category_id'],
        period_kind=PeriodKind(row['period_kind']),
        cap=_money(row['cap_cents'], row['currency']),
        effective_from=to_day(row['effective_from']),
        thresholds=None if thresholds is None else tuple(json.loads(thresholds)),
        budget_id=row['budget_id'],
    )


def classification_row(c: Classification) -> dict[str, Any]:
    return {
        'id': c.classification_id,
        'transaction_id': c.transaction_id,
        'transaction_category_id': c.transaction_category_id,
        'source': c.source.value,
        'confidence': c.confidence,
        'rule_id': c.rule_id,
        'model': c.model,
        'created_at': ts(c.created_at),
        'is_current': int(c.is_current),
        'suggested_transaction_category_id': c.suggested_transaction_category_id,
    }


def to_classification(row: Row) -> Classification:
    return Classification(
        transaction_id=TransactionId(row['transaction_id']),
        transaction_category_id=row['transaction_category_id'],
        source=ClassificationSource(row['source']),
        created_at=to_ts(row['created_at']),
        confidence=row['confidence'],
        rule_id=row['rule_id'],
        model=row['model'],
        is_current=bool(row['is_current']),
        classification_id=row['id'],
        suggested_transaction_category_id=row['suggested_transaction_category_id'],
    )


def rule_row(rule: Rule) -> dict[str, Any]:
    bounds = [m for m in (rule.min_spend, rule.max_spend) if m is not None]
    return {
        'rule_id': rule.rule_id,
        'priority': rule.priority,
        'field': rule.field.value,
        'pattern': rule.pattern,
        'match_kind': rule.match_kind.value,
        'min_cents': _cents(rule.min_spend),
        'max_cents': _cents(rule.max_spend),
        'currency': bounds[0].currency if bounds else 'USD',
        'transaction_category_id': rule.transaction_category_id,
        'created_from': rule.created_from.value,
        'enabled': int(rule.enabled),
    }


def to_rule(row: Row) -> Rule:
    return Rule(
        priority=row['priority'],
        field=RuleField(row['field']),
        pattern=row['pattern'],
        match_kind=MatchKind(row['match_kind']),
        transaction_category_id=row['transaction_category_id'],
        created_from=RuleOrigin(row['created_from']),
        min_spend=_money(row['min_cents'], row['currency']),
        max_spend=_money(row['max_cents'], row['currency']),
        enabled=bool(row['enabled']),
        rule_id=row['rule_id'],
    )


def sync_cursor_row(cursor: SyncCursor) -> dict[str, Any]:
    return {
        'item_id': cursor.item_id,
        'cursor': cursor.cursor,
        'last_synced_at': ts(cursor.last_synced_at),
    }


def to_sync_cursor(row: Row) -> SyncCursor:
    return SyncCursor(
        item_id=ItemId(row['item_id']),
        cursor=row['cursor'],
        last_synced_at=to_ts(row['last_synced_at']),
    )


def sent_log_key_row(key: SentLogKey) -> dict[str, str]:
    """Key columns, with `''` for a part that doesn't apply."""
    return {
        'kind': key.kind,
        'period_start': day(key.period_start) or '',
        'category_id': '' if key.category_id is None else str(key.category_id),
        'threshold': '' if key.threshold is None else repr(float(key.threshold)),
        'subject_id': key.subject_id or '',
    }


def to_sent_log_entry(row: Row) -> SentLogEntry:
    key = SentLogKey(
        kind=row['kind'],
        period_start=to_day(row['period_start'] or None),
        category_id=int(row['category_id']) if row['category_id'] else None,
        threshold=float(row['threshold']) if row['threshold'] else None,
        subject_id=row['subject_id'] or None,
    )
    return SentLogEntry(
        key=key,
        status=SentStatus(row['status']),
        claimed_at=to_ts(row['claimed_at']),
        sent_at=to_ts(row['sent_at']),
    )
