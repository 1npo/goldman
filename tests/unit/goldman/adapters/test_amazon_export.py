import zipfile
from datetime import date

import pytest

from goldman.adapters.amazon_export import read_amazon_export
from goldman.core.errors import ExportFormatError
from goldman.core.money import Money
from tests import builders
from tests.builders import amazon_order_row, amazon_refund_row


def read(tmp_path, orders=None, refunds=None, **kwargs):
    return read_amazon_export(
        builders.amazon_export_zip(tmp_path, orders, refunds, **kwargs)
    )


class TestReadAmazonExport:
    def test_reads_a_shipped_line_with_every_field(self, tmp_path):
        export = read(tmp_path)

        [line] = export.lines
        assert line.order_id == '111-0000001-0000001'
        assert line.asin == 'B000TEST01'
        assert line.product_name == 'Test Widget'
        assert line.order_date == date(2026, 11, 10)
        assert line.ship_date == date(2026, 11, 11)
        assert line.total == Money(1000)
        assert line.card_last4 == '1111'
        assert export.rows_read == 1
        assert export.skipped == {}

    def test_strips_the_byte_order_mark_from_the_first_column(self, tmp_path):
        export = read(tmp_path, [amazon_order_row(Website='Amazon.com')])

        assert len(export.lines) == 1

    def test_keeps_only_the_columns_goldman_needs_in_raw(self, tmp_path):
        [line] = read(tmp_path).lines

        assert 'Shipping Address' not in line.raw
        assert line.raw['Payment Method Type'] == 'Visa - 1111'

    def test_two_ship_dates_joined_by_and_use_the_first(self, tmp_path):
        row = amazon_order_row(
            **{
                'Ship Date': '2026-11-11T09:00:00Z and 2026-11-13T10:00:00Z',
                'Order Status': 'Shipped and Shipped',
            }
        )

        [line] = read(tmp_path, [row]).lines

        assert line.ship_date == date(2026, 11, 11)

    def test_ship_date_not_available_is_unshipped(self, tmp_path):
        row = amazon_order_row(**{'Ship Date': 'Not Available'})

        [line] = read(tmp_path, [row]).lines

        assert line.ship_date is None

    def test_quoted_negative_amount_is_read(self, tmp_path):
        row = amazon_order_row(**{'Total Amount': "'-0.65'"})

        [line] = read(tmp_path, [row]).lines

        assert line.total == Money(-65)

    def test_blank_payment_method_has_no_card(self, tmp_path):
        row = amazon_order_row(**{'Payment Method Type': ''})

        [line] = read(tmp_path, [row]).lines

        assert line.card_last4 is None

    def test_payment_method_without_digits_has_no_card(self, tmp_path):
        row = amazon_order_row(**{'Payment Method Type': 'Gift Certificate/Card'})

        [line] = read(tmp_path, [row]).lines

        assert line.card_last4 is None

    def test_non_usd_row_keeps_its_own_currency(self, tmp_path):
        row = amazon_order_row(
            Currency='GBP', **{'Total Amount': '12.50', 'Website': 'Amazon.co.uk'}
        )

        [line] = read(tmp_path, [row]).lines

        assert line.total == Money(1250, 'GBP')

    def test_blank_currency_is_dollars(self, tmp_path):
        [line] = read(tmp_path, [amazon_order_row(Currency='')]).lines

        assert line.total.currency == 'USD'

    def test_cancelled_order_is_skipped_and_counted(self, tmp_path):
        rows = [amazon_order_row(**{'Order Status': 'Cancelled'}), amazon_order_row()]

        export = read(tmp_path, rows)

        assert len(export.lines) == 1
        assert export.skipped == {'cancelled order': 1}
        assert export.rows_read == 2

    def test_row_without_a_total_is_skipped_and_counted(self, tmp_path):
        row = amazon_order_row(**{'Total Amount': 'Not Available'})

        export = read(tmp_path, [row])

        assert export.lines == ()
        assert export.skipped == {'no total amount': 1}

    def test_row_with_an_unreadable_date_is_skipped_and_counted(self, tmp_path):
        row = amazon_order_row(**{'Order Date': 'yesterday'})

        export = read(tmp_path, [row])

        assert export.skipped == {'no order id or date': 1}

    def test_reads_refunds(self, tmp_path):
        export = read(tmp_path, [], [amazon_refund_row(**{'Refund Amount': '4.25'})])

        [refund] = export.refunds
        assert refund.order_id == '111-0000001-0000001'
        assert refund.amount == Money(425)
        assert refund.refund_date == date(2026, 11, 20)
        assert export.rows_read == 1

    def test_unreadable_refund_is_skipped_and_counted(self, tmp_path):
        export = read(tmp_path, [], [amazon_refund_row(**{'Refund Amount': 'n/a'})])

        assert export.refunds == ()
        assert export.skipped == {'unreadable refund': 1}

    def test_zip_without_the_refunds_file_raises_naming_it(self, tmp_path):
        path = builders.amazon_export_zip(tmp_path, include_refunds=False)

        with pytest.raises(ExportFormatError, match='Refund Details.csv'):
            read_amazon_export(path)

    def test_zip_without_the_orders_file_raises_naming_it(self, tmp_path):
        path = tmp_path / 'other.zip'
        with zipfile.ZipFile(path, 'w') as archive:
            archive.writestr('readme.txt', 'nothing here')

        with pytest.raises(ExportFormatError, match='Order History.csv'):
            read_amazon_export(path)

    def test_changed_header_raises_naming_the_missing_column(self, tmp_path):
        header = [c for c in builders.ORDER_HEADER if c != 'Total Amount']
        path = builders.amazon_export_zip(tmp_path, [], order_header=header)

        with pytest.raises(ExportFormatError, match="'Total Amount'"):
            read_amazon_export(path)

    def test_file_that_is_not_a_zip_raises(self, tmp_path):
        path = tmp_path / 'not.zip'
        path.write_text('plain text')

        with pytest.raises(ExportFormatError, match='not a readable zip'):
            read_amazon_export(path)

    def test_missing_file_raises(self, tmp_path):
        with pytest.raises(ExportFormatError, match='No such file'):
            read_amazon_export(tmp_path / 'nope.zip')

    def test_never_writes_to_disk(self, tmp_path):
        path = builders.amazon_export_zip(tmp_path)
        before = sorted(p.name for p in tmp_path.rglob('*'))

        read_amazon_export(path)

        assert sorted(p.name for p in tmp_path.rglob('*')) == before

    def test_reads_files_under_an_extra_top_level_folder(self, tmp_path):
        source = builders.amazon_export_zip(tmp_path)
        nested = tmp_path / 'nested.zip'
        with zipfile.ZipFile(source) as src, zipfile.ZipFile(nested, 'w') as dst:
            for member in src.namelist():
                dst.writestr(f'Export/{member}', src.read(member))

        export = read_amazon_export(nested)

        assert len(export.lines) == 1
