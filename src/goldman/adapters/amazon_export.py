"""Read an Amazon "Your Orders" export (a zip) without extracting it.

The export is mostly delivery photos, so this opens the zip with `zipfile` and
streams the CSVs it needs from inside it; nothing is written to disk.

- `Your Amazon Orders/Order History.csv`: one row per order line.
- `Your Returns & Refunds/Refund Details.csv`: one row per refund.
- `Your Amazon Orders/Digital Content Orders.csv` (optional): two rows per digital
  item (price and tax); the charge is the sum of their `Transaction Amount`.

Rows that can't be used are counted by reason in `OrderExport.skipped`, never printed.
"""

import csv
import io
import re
import zipfile
from collections import Counter
from collections.abc import Iterator
from datetime import date
from decimal import ROUND_HALF_EVEN, Decimal, InvalidOperation
from pathlib import Path

from goldman.core.errors import ExportFormatError
from goldman.core.money import Money
from goldman.core.ports import ExportOrderLine, ExportRefund, OrderExport

ORDERS_FILE = 'Your Amazon Orders/Order History.csv'
REFUNDS_FILE = 'Your Returns & Refunds/Refund Details.csv'

ORDER_COLUMNS = (
    'Order ID',
    'Order Date',
    'Ship Date',
    'Order Status',
    'ASIN',
    'Product Name',
    'Total Amount',
    'Payment Method Type',
    'Currency',
)
REFUND_COLUMNS = ('Order ID', 'Refund Amount', 'Refund Date', 'Currency')
DIGITAL_FILE = 'Your Amazon Orders/Digital Content Orders.csv'
DIGITAL_COLUMNS = (
    'Order ID',
    'Digital Order Item ID',
    'Order Date',
    'Order Status',
    'ASIN',
    'Product Name',
    'Transaction Amount',
    'Base Currency Code',
)
DIGITAL_KEPT_COLUMNS = ('Order ID', 'Order Date', 'Order Status', 'ASIN', 'Product Name')
"""Kept in a digital item's `raw_json`; addresses and payment details are not."""

KEPT_COLUMNS = (
    *ORDER_COLUMNS,
    'Shipment Status',
    'Original Quantity',
    'Unit Price',
    'Shipment Item Subtotal',
    'Shipment Item Subtotal Tax',
    'Shipping Charge',
    'Total Discounts',
    'Website',
)
"""The columns kept in a transaction's `raw_json`. Address and name columns are not."""

_ORDERS_READ = '\0orders read'
_REFUNDS_READ = '\0refunds read'
_NOT_AVAILABLE = 'not available'
_CARD_LAST4 = re.compile(r'(\d{4})\s*$')
_CURRENCY = re.compile(r'^[A-Z]{3}$')
_CENT = Decimal('0.01')


def _find(archive: zipfile.ZipFile, name: str) -> str | None:
    members = archive.namelist()
    return (
        name
        if name in members
        else next((n for n in members if n.endswith('/' + name)), None)
    )


def _has_member(archive: zipfile.ZipFile, name: str) -> bool:
    return _find(archive, name) is not None


def _open_csv(archive: zipfile.ZipFile, name: str, required: tuple[str, ...]):
    """The rows of `name` (found at the top level or under one folder) as dicts."""
    found = _find(archive, name)
    if found is None:
        raise ExportFormatError(f'The export has no "{name}"; is it a "Your Orders" zip?')
    text = io.TextIOWrapper(archive.open(found), encoding='utf-8-sig', newline='')
    reader = csv.DictReader(text)
    missing = [c for c in required if c not in (reader.fieldnames or [])]
    if missing:
        raise ExportFormatError(
            f'"{name}" has no column {", ".join(repr(c) for c in missing)}; '
            'Amazon may have changed the export format'
        )
    return reader


def _clean(value: str | None) -> str:
    """Strip whitespace and the stray quotes Amazon puts around some values."""
    return (value or '').strip().strip('\'"').strip()


def _amount(text: str, currency: str) -> Money | None:
    cleaned = _clean(text).replace(',', '').lstrip('$')
    if not cleaned or cleaned.lower() == _NOT_AVAILABLE:
        return None
    try:
        value = Decimal(cleaned)
    except InvalidOperation:
        return None
    if not value.is_finite():
        return None
    return Money(int(value.quantize(_CENT, rounding=ROUND_HALF_EVEN) * 100), currency)


def _day(text: str) -> date | None:
    """The calendar day of an ISO date or timestamp. Where Amazon joined two
    timestamps with ' and ' (a shipment sent in parts), the first wins."""
    first = _clean(text.split(' and ')[0])
    if not first or first.lower() == _NOT_AVAILABLE:
        return None
    try:
        return date.fromisoformat(first[:10])
    except ValueError:
        return None


def _currency(text: str) -> str | None:
    code = _clean(text).upper() or 'USD'
    return code if _CURRENCY.match(code) else None


def _lines(archive: zipfile.ZipFile, skipped: Counter[str]) -> Iterator[ExportOrderLine]:
    for row in _open_csv(archive, ORDERS_FILE, ORDER_COLUMNS):
        skipped[_ORDERS_READ] += 1
        if _clean(row['Order Status']).lower() == 'cancelled':
            skipped['cancelled order'] += 1
            continue
        currency = _currency(row['Currency'])
        total = None if currency is None else _amount(row['Total Amount'], currency)
        order_date = _day(row['Order Date'])
        order_id = _clean(row['Order ID'])
        if currency is None:
            skipped['unreadable currency'] += 1
        elif total is None:
            skipped['no total amount'] += 1
        elif order_date is None or not order_id:
            skipped['no order id or date'] += 1
        else:
            method = _CARD_LAST4.search(_clean(row['Payment Method Type']))
            kept = {c: (row.get(c) or '').strip() for c in KEPT_COLUMNS}
            yield ExportOrderLine(
                order_id=order_id,
                asin=_clean(row['ASIN']),
                product_name=(row['Product Name'] or '').strip(),
                order_date=order_date,
                ship_date=_day(row['Ship Date']),
                total=total,
                card_last4=method[1] if method else None,
                raw=kept,
            )


def _digital(
    archive: zipfile.ZipFile, skipped: Counter[str]
) -> Iterator[ExportOrderLine]:
    """One line per digital item. Amazon writes two rows per item (`Price Amount` and
    `Tax`) and puts the charge in `Transaction Amount`, so the item's rows are summed.
    The export names no card for these, so `card_last4` is None. The file is optional:
    older exports lack it."""
    if not _has_member(archive, DIGITAL_FILE):
        return
    items: dict[str, list[dict[str, str]]] = {}
    for row in _open_csv(archive, DIGITAL_FILE, DIGITAL_COLUMNS):
        skipped[_ORDERS_READ] += 1
        items.setdefault(_clean(row['Digital Order Item ID']), []).append(row)
    for rows in items.values():
        first = rows[0]
        currency = _currency(first['Base Currency Code'])
        order_id = _clean(first['Order ID'])
        order_date = _day(first['Order Date'])
        amounts = (
            [_amount(r['Transaction Amount'], currency) for r in rows] if currency else []
        )
        if _clean(first['Order Status']).upper() != 'SUCCESS':
            skipped['digital order not completed'] += 1
        elif currency is None or None in amounts:
            skipped['unreadable digital amount'] += 1
        elif order_date is None or not order_id:
            skipped['no order id or date'] += 1
        else:
            cents = sum(a.cents for a in amounts if a is not None)
            if cents <= 0:
                skipped['free digital item'] += 1
                continue
            kept = {c: (first.get(c) or '').strip() for c in DIGITAL_KEPT_COLUMNS}
            kept['Total Amount'] = str(Decimal(cents) / 100)
            kept['Digital'] = 'yes'
            yield ExportOrderLine(
                order_id=order_id,
                asin=_clean(first['ASIN']),
                product_name=(first['Product Name'] or '').strip(),
                order_date=order_date,
                ship_date=order_date,
                total=Money(cents, currency),
                card_last4=None,
                raw=kept,
            )


def _refunds(archive: zipfile.ZipFile, skipped: Counter[str]) -> Iterator[ExportRefund]:
    for row in _open_csv(archive, REFUNDS_FILE, REFUND_COLUMNS):
        skipped[_REFUNDS_READ] += 1
        currency = _currency(row['Currency'])
        amount = None if currency is None else _amount(row['Refund Amount'], currency)
        refund_date = _day(row['Refund Date'])
        order_id = _clean(row['Order ID'])
        if amount is None or refund_date is None or not order_id or currency is None:
            skipped['unreadable refund'] += 1
            continue
        yield ExportRefund(order_id, abs(amount), refund_date)


def read_amazon_export(path: Path) -> OrderExport:
    """Parse the export zip at `path`. Raises `ExportFormatError` when it isn't a zip,
    lacks one of the two CSVs, or a CSV lacks a column goldman needs."""
    try:
        archive = zipfile.ZipFile(path)
    except FileNotFoundError:
        raise ExportFormatError(f'No such file: {path}') from None
    except (zipfile.BadZipFile, OSError) as e:
        raise ExportFormatError(f'{path} is not a readable zip file: {e}') from None
    counts: Counter[str] = Counter()
    with archive:
        lines = (*_lines(archive, counts), *_digital(archive, counts))
        refunds = tuple(_refunds(archive, counts))
    rows_read = counts.pop(_ORDERS_READ, 0) + counts.pop(_REFUNDS_READ, 0)
    return OrderExport(lines, refunds, rows_read, dict(counts))
