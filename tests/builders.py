"""Builders for domain objects with defaults, so tests state only what matters."""

import csv
import io
import zipfile
from dataclasses import replace
from datetime import UTC, date, datetime
from pathlib import Path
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


ORDER_HEADER = [
    'Website',
    'Order ID',
    'Order Date',
    'Purchase Order Number',
    'Currency',
    'Unit Price',
    'Unit Price Tax',
    'Shipping Charge',
    'Total Discounts',
    'Total Owed',
    'Shipment Item Subtotal',
    'Shipment Item Subtotal Tax',
    'ASIN',
    'Product Condition',
    'Quantity',
    'Payment Instrument Type',
    'Order Status',
    'Shipment Status',
    'Ship Date',
    'Shipping Option',
    'Shipping Address',
    'Billing Address',
    'Carrier Name & Tracking Number',
    'Product Name',
    'Gift Message',
    'Gift Sender Name',
    'Gift Recipient Contact Details',
    'Item Serial Number',
    'Original Quantity',
    'Total Amount',
    'Payment Method Type',
]
"""The real export's column order, so synthetic files look like it."""


def amazon_order_row(**changes: str) -> dict[str, str]:
    """One synthetic `Order History.csv` row: a shipped $10.00 item paid with a Visa
    ending 1111. Every name and address is invented."""
    row = dict.fromkeys(ORDER_HEADER, '')
    row.update(
        {
            'Website': 'Amazon.com',
            'Order ID': '111-0000001-0000001',
            'Order Date': '2026-11-10T08:00:00Z',
            'Currency': 'USD',
            'Unit Price': '9.26',
            'Shipping Charge': '0',
            'Total Discounts': '0',
            'ASIN': 'B000TEST01',
            'Order Status': 'Closed',
            'Shipment Status': 'Shipped',
            'Ship Date': '2026-11-11T09:00:00Z',
            'Shipping Address': '1 Example Street, Nowhere',
            'Product Name': 'Test Widget',
            'Original Quantity': '1',
            'Total Amount': '10.00',
            'Payment Method Type': 'Visa - 1111',
        }
    )
    row.update(changes)
    return row


def amazon_refund_row(**changes: str) -> dict[str, str]:
    row = {
        'Order ID': '111-0000001-0000001',
        'Refund Amount': '10.00',
        'Refund Date': '2026-11-20T10:00:00Z',
        'Currency': 'USD',
    }
    row.update(changes)
    return row


DIGITAL_HEADER = [
    'ASIN',
    'Base Currency Code',
    'Billing Address',
    'Component Type',
    'Digital Order Item ID',
    'Order Date',
    'Order ID',
    'Order Status',
    'Product Name',
    'Shipping Address',
    'Transaction Amount',
]
"""A few of the real `Digital Content Orders.csv` columns (it has about 80)."""


def amazon_digital_rows(
    price: str = '4.99', tax: str = '0.0', **changes: str
) -> list[dict[str, str]]:
    """The two rows Amazon writes for one synthetic digital item: the `Price Amount`
    row holds the charge and the `Tax` row usually 0.0."""
    base = dict.fromkeys(DIGITAL_HEADER, '')
    base.update(
        {
            'ASIN': 'B000DIGI01',
            'Base Currency Code': 'USD',
            'Billing Address': '1 Example Street, Nowhere',
            'Digital Order Item ID': 'item-1',
            'Order Date': '2026-11-05T12:00:00Z',
            'Order ID': 'D01-0000001-0000001',
            'Order Status': 'SUCCESS',
            'Product Name': 'Test Ebook',
            'Shipping Address': '1 Example Street, Nowhere',
        }
    )
    base.update(changes)
    return [
        {**base, 'Component Type': 'Tax', 'Transaction Amount': tax},
        {**base, 'Component Type': 'Price Amount', 'Transaction Amount': price},
    ]


def _csv_text(header: list[str], rows: list[dict[str, str]]) -> str:
    out = io.StringIO(newline='')
    writer = csv.DictWriter(out, fieldnames=header, lineterminator='\n')
    writer.writeheader()
    writer.writerows(rows)
    return '﻿' + out.getvalue()


def amazon_export_zip(
    directory: Path,
    orders: list[dict[str, str]] | None = None,
    refunds: list[dict[str, str]] | None = None,
    *,
    name: str = 'Your Orders.zip',
    order_header: list[str] | None = None,
    include_refunds: bool = True,
    digital: list[dict[str, str]] | None = None,
) -> Path:
    """A small synthetic "Your Orders.zip" in `directory`: the two CSVs goldman reads
    (with a UTF-8 BOM, as Amazon writes them), plus a stand-in for a delivery photo."""
    path = directory / name
    with zipfile.ZipFile(path, 'w') as archive:
        archive.writestr(
            'Your Amazon Orders/Order History.csv',
            _csv_text(
                order_header or ORDER_HEADER,
                [amazon_order_row()] if orders is None else orders,
            ),
        )
        if include_refunds:
            archive.writestr(
                'Your Returns & Refunds/Refund Details.csv',
                _csv_text(
                    ['Order ID', 'Refund Amount', 'Refund Date', 'Currency'],
                    [] if refunds is None else refunds,
                ),
            )
        if digital is not None:
            archive.writestr(
                'Your Amazon Orders/Digital Content Orders.csv',
                _csv_text(DIGITAL_HEADER, digital),
            )
        archive.writestr('Your Amazon Orders/Delivery Photos/photo.jpg', b'\xff\xd8')
    return path
