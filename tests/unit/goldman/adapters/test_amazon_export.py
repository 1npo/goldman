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


class TestReadDigitalContent:
    def digital(self, tmp_path, rows):
        return read(tmp_path, [], digital=rows)

    def test_an_item_is_one_line_summing_its_price_and_tax_rows(self, tmp_path):
        export = self.digital(tmp_path, builders.amazon_digital_rows('4.99', '0.40'))

        [line] = export.lines
        assert line.order_id == 'D01-0000001-0000001'
        assert line.asin == 'B000DIGI01'
        assert line.product_name == 'Test Ebook'
        assert line.total == Money(539)
        assert line.order_date == line.ship_date == date(2026, 11, 5)
        assert line.card_last4 is None
        assert export.rows_read == 2

    def test_raw_is_marked_digital_and_has_no_addresses(self, tmp_path):
        [line] = self.digital(tmp_path, builders.amazon_digital_rows()).lines

        assert line.raw['Digital'] == 'yes'
        assert line.raw['Order ID'] == 'D01-0000001-0000001'
        assert 'Billing Address' not in line.raw
        assert 'Shipping Address' not in line.raw

    def test_free_item_is_skipped_and_counted(self, tmp_path):
        export = self.digital(tmp_path, builders.amazon_digital_rows('0.0'))

        assert export.lines == ()
        assert export.skipped == {'free digital item': 1}

    def test_item_that_did_not_complete_is_skipped_and_counted(self, tmp_path):
        rows = builders.amazon_digital_rows(**{'Order Status': 'FAILED'})

        export = self.digital(tmp_path, rows)

        assert export.lines == ()
        assert export.skipped == {'digital order not completed': 1}

    def test_two_items_are_two_lines(self, tmp_path):
        rows = [
            *builders.amazon_digital_rows('1.00'),
            *builders.amazon_digital_rows(
                '2.00', **{'Digital Order Item ID': 'item-2', 'ASIN': 'B000DIGI02'}
            ),
        ]

        export = self.digital(tmp_path, rows)

        assert [line.total for line in export.lines] == [Money(100), Money(200)]

    def test_zip_without_the_digital_file_still_reads(self, tmp_path):
        export = read(tmp_path)

        assert len(export.lines) == 1

    def test_changed_digital_header_raises_naming_the_missing_column(self, tmp_path):
        rows = [
            {k: v for k, v in r.items() if k != 'Transaction Amount'}
            for r in builders.amazon_digital_rows()
        ]
        header = [c for c in builders.DIGITAL_HEADER if c != 'Transaction Amount']
        path = tmp_path / 'x.zip'
        with zipfile.ZipFile(path, 'w') as archive:
            archive.writestr(
                'Your Amazon Orders/Order History.csv',
                builders._csv_text(builders.ORDER_HEADER, []),
            )
            archive.writestr(
                'Your Returns & Refunds/Refund Details.csv',
                builders._csv_text(
                    ['Order ID', 'Refund Amount', 'Refund Date', 'Currency'], []
                ),
            )
            archive.writestr(
                'Your Amazon Orders/Digital Content Orders.csv',
                builders._csv_text(header, rows),
            )

        with pytest.raises(ExportFormatError, match="'Transaction Amount'"):
            read_amazon_export(path)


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
