from dataclasses import replace
from datetime import date, timedelta

from goldman.adapters.amazon_export import read_amazon_export
from goldman.core.models import (
    AMAZON_ACCOUNT_ID,
    AMAZON_ITEM_ID,
    Classification,
    ClassificationSource,
    ItemSource,
)
from goldman.core.money import Money
from goldman.core.orders import (
    apply_amazon_export,
    default_since,
    inherit_refund_categories,
    line_ids,
    refund_ids,
)
from goldman.core.ports import ExportRefund
from goldman.core.repositories import TransactionFilter
from tests import builders
from tests.builders import T0, amazon_order_row, amazon_refund_row
from tests.fakes.clock import FixedClock
from tests.fakes.repositories import InMemoryDatabase
from tests.helpers import add_category


def parse(tmp_path, orders=None, refunds=None):
    export = read_amazon_export(builders.amazon_export_zip(tmp_path, orders, refunds))
    return list(export.lines), list(export.refunds)


def run(db, lines, refunds, clock=None, since=None):
    with db.unit_of_work() as uow:
        result = apply_amazon_export(uow, lines, refunds, clock or FixedClock(T0), since)
        uow.commit()
    return result


def stored(db):
    with db.unit_of_work() as uow:
        return {
            t.transaction_id: t
            for t in uow.transactions.list(TransactionFilter(include_removed=True))
        }


class TestLineIds:
    def test_repeats_of_one_asin_in_an_order_are_numbered(self, tmp_path):
        lines, _ = parse(
            tmp_path,
            [
                amazon_order_row(),
                amazon_order_row(),
                amazon_order_row(ASIN='B000TEST02'),
            ],
        )

        assert line_ids(lines) == [
            'amazon:111-0000001-0000001:B000TEST01:1',
            'amazon:111-0000001-0000001:B000TEST01:2',
            'amazon:111-0000001-0000001:B000TEST02:1',
        ]


class TestRefundIds:
    def test_refunds_of_one_order_on_one_day_are_numbered(self):
        one = ExportRefund('111', Money(100), date(2026, 11, 1))

        assert refund_ids([one, one, replace(one, order_id='222')]) == [
            'amazon:refund:111:2026-11-01:1',
            'amazon:refund:111:2026-11-01:2',
            'amazon:refund:222:2026-11-01:1',
        ]


class TestApplyAmazonExport:
    def test_creates_the_amazon_item_and_account(self, tmp_path):
        db = InMemoryDatabase()
        lines, refunds = parse(tmp_path)

        run(db, lines, refunds)

        with db.unit_of_work() as uow:
            item = uow.items.get(AMAZON_ITEM_ID)
            account = uow.accounts.get(AMAZON_ACCOUNT_ID)
        assert item.source is ItemSource.AMAZON
        assert account.item_id == AMAZON_ITEM_ID

    def test_shipped_line_is_a_posted_outflow_on_its_ship_date(self, tmp_path):
        db = InMemoryDatabase()
        lines, refunds = parse(tmp_path)

        result = run(db, lines, refunds)

        [txn] = stored(db).values()
        assert result.added == 1
        assert txn.transaction_id == 'amazon:111-0000001-0000001:B000TEST01:1'
        assert txn.amount == Money(-1000)
        assert txn.date == date(2026, 11, 11)
        assert (txn.name, txn.merchant_name) == ('Test Widget', 'Amazon')
        assert not txn.pending

    def test_unshipped_line_is_pending_on_its_order_date(self, tmp_path):
        db = InMemoryDatabase()
        lines, refunds = parse(
            tmp_path, [amazon_order_row(**{'Ship Date': 'Not Available'})]
        )

        run(db, lines, refunds)

        [txn] = stored(db).values()
        assert (txn.pending, txn.date) == (True, date(2026, 11, 10))

    def test_raw_json_keeps_the_card_last_four(self, tmp_path):
        db = InMemoryDatabase()
        lines, refunds = parse(tmp_path)

        run(db, lines, refunds)

        [txn] = stored(db).values()
        assert '"card_last4": "1111"' in txn.raw_json

    def test_refund_is_money_in_named_after_the_product(self, tmp_path):
        db = InMemoryDatabase()
        lines, refunds = parse(tmp_path, refunds=[amazon_refund_row()])

        result = run(db, lines, refunds)

        refund = stored(db)['amazon:refund:111-0000001-0000001:2026-11-20:1']
        assert result.refunds_added == 1
        assert refund.amount == Money(1000)
        assert refund.name == 'Refund: Test Widget'

    def test_refund_of_an_unknown_order_gets_a_plain_name(self):
        db = InMemoryDatabase()
        refund = ExportRefund('999', Money(500), date(2026, 11, 2))

        run(db, [], [refund])

        [txn] = stored(db).values()
        assert txn.name == 'Amazon refund'

    def test_importing_twice_changes_nothing_the_second_time(self, tmp_path):
        db = InMemoryDatabase()
        clock = FixedClock(T0)
        lines, refunds = parse(tmp_path, refunds=[amazon_refund_row()])
        run(db, lines, refunds, clock)
        first = stored(db)
        clock.advance(timedelta(days=1))

        result = run(db, lines, refunds, clock)

        assert (result.added, result.updated, result.unchanged) == (0, 0, 1)
        assert result.refunds_unchanged == 1
        assert result.changed_ids == []
        assert stored(db) == first

    def test_order_that_shipped_since_is_updated(self, tmp_path):
        db = InMemoryDatabase()
        clock = FixedClock(T0)
        pending, _ = parse(tmp_path, [amazon_order_row(**{'Ship Date': 'Not Available'})])
        run(db, pending, [], clock)
        clock.advance(timedelta(days=2))
        shipped, _ = parse(tmp_path)

        result = run(db, shipped, [], clock)

        [txn] = stored(db).values()
        assert result.updated == 1
        assert (txn.pending, txn.date) == (False, date(2026, 11, 11))
        assert txn.updated_at == T0 + timedelta(days=2)
        assert txn.first_seen_at == T0

    def test_overlapping_export_adds_only_the_new_lines(self, tmp_path):
        db = InMemoryDatabase()
        first, _ = parse(tmp_path)
        run(db, first, [])
        both, _ = parse(
            tmp_path,
            [amazon_order_row(), amazon_order_row(**{'Order ID': '111-0000002-0000002'})],
        )

        result = run(db, both, [])

        assert (result.added, result.unchanged) == (1, 1)

    def test_since_skips_older_lines_and_counts_them(self, tmp_path):
        db = InMemoryDatabase()
        lines, refunds = parse(tmp_path)

        result = run(db, lines, refunds, since=date(2026, 11, 12))

        assert stored(db) == {}
        assert result.skipped == {'before the start date': 1}

    def test_changed_ids_lists_added_and_updated_lines(self, tmp_path):
        db = InMemoryDatabase()
        lines, refunds = parse(tmp_path)

        result = run(db, lines, refunds)

        assert result.changed_ids == ['amazon:111-0000001-0000001:B000TEST01:1']

    def test_a_smaller_later_export_removes_nothing(self, tmp_path):
        db = InMemoryDatabase()
        lines, _ = parse(tmp_path)
        run(db, lines, [])

        run(db, [], [])

        assert len(stored(db)) == 1


class TestInheritRefundCategories:
    REFUND = 'amazon:refund:111-0000001-0000001:2026-11-20:1'

    def seeded(self, tmp_path, line_categories):
        """An imported order with one line per entry of `line_categories` (a category
        name, or None for an uncategorised line) and a refund of the order."""
        db = InMemoryDatabase()
        rows = [
            amazon_order_row(ASIN=f'B000TEST0{i}') for i in range(len(line_categories))
        ]
        lines, refunds = parse(tmp_path, rows, [amazon_refund_row()])
        run(db, lines, refunds)
        with db.unit_of_work() as uow:
            ids = {name: add_category(uow, name)[1] for name in ('a', 'b')}
            for tid, name in zip(line_ids(lines), line_categories, strict=True):
                if name is not None:
                    uow.classifications.add(
                        Classification(
                            tid,
                            ids[name].transaction_category_id,
                            ClassificationSource.RULE,
                            T0,
                        )
                    )
            uow.commit()
        return db, ids

    def inherit(self, db):
        with db.unit_of_work() as uow:
            given = inherit_refund_categories(uow, [self.REFUND], FixedClock(T0))
            current = uow.classifications.current(self.REFUND)
            uow.commit()
        return given, current

    def test_lines_in_one_category_give_the_refund_that_category(self, tmp_path):
        db, ids = self.seeded(tmp_path, ['a', 'a'])

        given, current = self.inherit(db)

        assert given == 1
        assert current.transaction_category_id == ids['a'].transaction_category_id
        assert current.source is ClassificationSource.INHERITED

    def test_lines_in_different_categories_leave_the_refund_alone(self, tmp_path):
        db, _ = self.seeded(tmp_path, ['a', 'b'])

        given, current = self.inherit(db)

        assert (given, current) == (0, None)

    def test_an_uncategorised_line_leaves_the_refund_alone(self, tmp_path):
        db, _ = self.seeded(tmp_path, ['a', None])

        given, current = self.inherit(db)

        assert (given, current) == (0, None)

    def test_a_refund_that_is_already_classified_is_not_replaced(self, tmp_path):
        db, ids = self.seeded(tmp_path, ['a'])
        with db.unit_of_work() as uow:
            uow.classifications.add(
                Classification(
                    self.REFUND,
                    ids['b'].transaction_category_id,
                    ClassificationSource.MANUAL,
                    T0,
                )
            )
            uow.commit()

        given, current = self.inherit(db)

        assert given == 0
        assert current.transaction_category_id == ids['b'].transaction_category_id


class TestDefaultSince:
    def test_is_the_oldest_non_amazon_transaction(self):
        db = InMemoryDatabase()
        with db.unit_of_work() as uow:
            uow.items.upsert(builders.item())
            uow.accounts.upsert(builders.account())
            uow.transactions.upsert(builders.transaction('a', on=date(2026, 5, 1)))
            uow.transactions.upsert(builders.transaction('b', on=date(2026, 3, 9)))

            assert default_since(uow) == date(2026, 3, 9)

    def test_ignores_amazon_transactions(self, tmp_path):
        db = InMemoryDatabase()
        lines, _ = parse(tmp_path)
        run(db, lines, [])

        with db.unit_of_work() as uow:
            assert default_since(uow) is None
