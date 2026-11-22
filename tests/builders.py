"""Builders for domain objects with defaults, so tests state only what matters."""

from dataclasses import replace
from datetime import UTC, date, datetime
from typing import Any

from goldman.core.models import (
    Account,
    AccountId,
    Item,
    ItemId,
    ItemStatus,
    Transaction,
    TransactionId,
)
from goldman.core.money import Money
from goldman.core.ports import AccountInfo, PlaidTransaction, SyncPage

T0 = datetime(2026, 11, 21, 12, 0, tzinfo=UTC)
"""A fixed instant for timestamps."""


def item(item_id: str = 'item-1', **changes: Any) -> Item:
    base = Item(
        item_id=ItemId(item_id),
        institution_id='ins_109508',
        institution_name='First Platypus Bank',
        status=ItemStatus.OK,
        error_code=None,
        updated_at=T0,
    )
    return replace(base, **changes)


def account(
    account_id: str = 'acct-1', item_id: str = 'item-1', **changes: Any
) -> Account:
    base = Account(
        account_id=AccountId(account_id),
        item_id=ItemId(item_id),
        name='Plaid Checking',
        official_name='Plaid Gold Standard 0% Interest Checking',
        mask='0000',
        type='depository',
        subtype='checking',
    )
    return replace(base, **changes)


def transaction(
    transaction_id: str = 'txn-1',
    account_id: str = 'acct-1',
    *,
    spend: str | None = None,
    on: date = date(2026, 11, 20),
    **changes: Any,
) -> Transaction:
    """A posted purchase. `spend='12.34'` sets `amount` to -$12.34."""
    base = Transaction(
        transaction_id=TransactionId(transaction_id),
        account_id=AccountId(account_id),
        lineage_id=TransactionId(transaction_id),
        pending_transaction_id=None,
        amount=-Money.parse(spend) if spend is not None else Money(-1000),
        date=on,
        authorized_date=None,
        name='TRADER JOES #123',
        merchant_name="Trader Joe's",
        pfc_primary='FOOD_AND_DRINK',
        pfc_detailed='FOOD_AND_DRINK_GROCERIES',
        pending=False,
        raw_json='{}',
        first_seen_at=T0,
        updated_at=T0,
    )
    return replace(base, **changes)


def account_info(account_id: str = 'acct-1', **changes: Any) -> AccountInfo:
    base = AccountInfo(
        account_id=account_id,
        name='Plaid Checking',
        official_name='Plaid Gold Standard 0% Interest Checking',
        mask='0000',
        type='depository',
        subtype='checking',
    )
    return replace(base, **changes)


def plaid_txn(
    transaction_id: str = 'txn-1',
    account_id: str = 'acct-1',
    *,
    spend: str = '10.00',
    on: date = date(2026, 11, 20),
    **changes: Any,
) -> PlaidTransaction:
    """A posted purchase as the Plaid gateway reports it. `spend='12.34'` means
    `amount` is -$12.34."""
    base = PlaidTransaction(
        transaction_id=transaction_id,
        account_id=account_id,
        pending_transaction_id=None,
        amount=-Money.parse(spend),
        date=on,
        authorized_date=None,
        name='TRADER JOES #123',
        merchant_name="Trader Joe's",
        pfc_primary='FOOD_AND_DRINK',
        pfc_detailed='FOOD_AND_DRINK_GROCERIES',
        pending=False,
        raw_json=f'{{"transaction_id": "{transaction_id}"}}',
    )
    return replace(base, **changes)


def sync_page(
    *,
    added: tuple[PlaidTransaction, ...] = (),
    modified: tuple[PlaidTransaction, ...] = (),
    removed: tuple[str, ...] = (),
    accounts: tuple[AccountInfo, ...] | None = None,
    next_cursor: str = 'cursor-1',
    has_more: bool = False,
) -> SyncPage:
    """A sync page; `accounts` defaults to one account, `acct-1`."""
    return SyncPage(
        added=added,
        modified=modified,
        removed=removed,
        accounts=(account_info(),) if accounts is None else accounts,
        next_cursor=next_cursor,
        has_more=has_more,
    )
