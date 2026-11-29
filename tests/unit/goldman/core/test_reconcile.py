from dataclasses import replace
from datetime import date, timedelta

import pytest

from goldman.adapters.amazon_export import read_amazon_export
from goldman.core.models import (
    Budget,
    Category,
    Classification,
    ClassificationSource,
    LinkMethod,
    TransactionId,
    TransactionLink,
)
from goldman.core.money import Money
from goldman.core.orders import apply_amazon_export
from goldman.core.periods import Period, PeriodKind, period_containing
from goldman.core.reconcile import (
    AMAZON_WINDOW,
    AmazonClaims,
    Claim,
    in_window,
    is_superseded,
    reconcile_database,
)
from goldman.core.repositories import TransactionFilter
from tests import builders
from tests.builders import T0, amazon_order_row, amazon_refund_row
from tests.fakes.clock import FixedClock
from tests.fakes.repositories import InMemoryDatabase

LINE = 'amazon:111-0000001-0000001:B000TEST01:1'
SHIP = date(2026, 11, 11)


def make_db(tmp_path, orders=None, refunds=None):
    """A database with a Visa (mask 1111) and an Amazon import of the given rows."""
    db = InMemoryDatabase()
    export = read_amazon_export(builders.amazon_export_zip(tmp_path, orders, refunds))
    with db.unit_of_work() as uow:
        uow.items.upsert(builders.item())
        uow.accounts.upsert(builders.account('card-1', mask='1111', type='credit'))
        uow.accounts.upsert(builders.account('card-2', mask='2222', type='credit'))
        apply_amazon_export(uow, list(export.lines), list(export.refunds), FixedClock(T0))
        uow.commit()
    return db


def charge(db, txn_id='c1', spend='10.00', on=SHIP - timedelta(days=1), **changes):
    changes.setdefault('account_id', 'card-1')
    changes.setdefault('merchant_name', 'Amazon')
    with db.unit_of_work() as uow:
        uow.transactions.upsert(
            builders.transaction(txn_id, spend=spend, on=on, **changes)
        )
        uow.commit()


def run(db, **kwargs):
    return reconcile_database(db, FixedClock(T0), **kwargs)


def links(db):
    with db.unit_of_work() as uow:
        return {
            tid: uow.links.for_detail(tid)
            for tid in (
                t.transaction_id
                for t in uow.transactions.list(TransactionFilter(include_superseded=True))
            )
            if uow.links.for_detail(tid)
        }


class TestReconcile:
    def test_exact_amount_on_the_card_in_the_window_links(self, tmp_path):
        db = make_db(tmp_path)
        charge(db)

        result = run(db)

        assert [x.settlement_id for x in result.linked] == ['c1']
        assert links(db)[LINE].settlement_id == 'c1'
        assert links(db)[LINE].method is LinkMethod.AUTO

    def test_wrong_amount_does_not_link_and_is_reported(self, tmp_path):
        db = make_db(tmp_path)
        charge(db, spend='10.01')

        result = run(db)

        assert result.linked == []
        assert len(result.unmatched_claims) == 1
        assert [u.transaction_id for u in result.unmatched_charges] == ['c1']

    def test_wrong_card_does_not_link(self, tmp_path):
        db = make_db(tmp_path)
        charge(db, account_id='card-2')

        result = run(db)

        assert result.linked == []

    def test_date_outside_the_window_does_not_link(self, tmp_path):
        db = make_db(tmp_path)
        charge(db, on=SHIP + timedelta(days=AMAZON_WINDOW[1] + 1))

        assert run(db).linked == []

    def test_date_at_the_window_edge_links(self, tmp_path):
        db = make_db(tmp_path)
        charge(db, on=SHIP + timedelta(days=AMAZON_WINDOW[0]))

        assert len(run(db).linked) == 1

    def test_pending_charge_does_not_link(self, tmp_path):
        db = make_db(tmp_path)
        charge(db, pending=True)

        assert run(db).linked == []

    def test_unshipped_line_makes_no_claim(self, tmp_path):
        db = make_db(
            tmp_path,
            [amazon_order_row(**{'Ship Date': 'Not Available', 'Shipment Status': ''})],
        )
        charge(db)

        assert run(db).linked == []

    def test_nearest_date_breaks_a_tie(self, tmp_path):
        db = make_db(tmp_path)
        charge(db, 'far', on=SHIP - timedelta(days=4))
        charge(db, 'near', on=SHIP - timedelta(days=1))

        result = run(db)

        assert [x.settlement_id for x in result.linked] == ['near']
        assert result.linked[0].confidence < 1.0

    def test_amazon_looking_merchant_breaks_a_date_tie(self, tmp_path):
        db = make_db(tmp_path)
        charge(db, 'other', merchant_name='Corner Shop', name='CORNER SHOP')
        charge(db, 'amzn', merchant_name='Amazon', name='AMZN Mktp')

        assert [x.settlement_id for x in run(db).linked] == ['amzn']

    def test_unresolvable_tie_is_reported_and_nothing_links(self, tmp_path):
        db = make_db(tmp_path)
        charge(db, 'a')
        charge(db, 'b')

        result = run(db)

        assert result.linked == []
        assert [a.candidate_ids for a in result.ambiguous] == [('a', 'b')]
        assert links(db) == {}

    def test_tied_charges_are_not_given_to_another_claim(self, tmp_path):
        db = make_db(
            tmp_path,
            [
                amazon_order_row(),
                amazon_order_row(**{'Order ID': '111-0000002-0000002'}),
            ],
        )
        charge(db, 'a')
        charge(db, 'b')

        result = run(db)

        assert result.linked == []
        assert len(result.ambiguous) == 2

    def test_a_charge_pays_for_one_claim_only(self, tmp_path):
        db = make_db(
            tmp_path,
            [
                amazon_order_row(),
                amazon_order_row(
                    **{'Order ID': '111-0000002-0000002', 'Ship Date': '2026-11-13'}
                ),
            ],
        )
        charge(db, 'a', on=SHIP)
        charge(db, 'b', on=date(2026, 11, 13))

        result = run(db)

        assert sorted(x.settlement_id for x in result.linked) == ['a', 'b']

    def test_two_shipments_of_one_order_charged_as_one_lump_link_together(self, tmp_path):
        db = make_db(
            tmp_path,
            [
                amazon_order_row(**{'ASIN': 'B000TEST01', 'Total Amount': '10.00'}),
                amazon_order_row(
                    **{
                        'ASIN': 'B000TEST02',
                        'Total Amount': '5.50',
                        'Ship Date': '2026-11-12T09:00:00Z',
                    }
                ),
            ],
        )
        charge(db, 'lump', spend='15.50')

        result = run(db)

        assert [x.settlement_id for x in result.linked] == ['lump']
        assert len(links(db)) == 2

    def test_lines_of_one_shipment_sum_to_the_charge(self, tmp_path):
        db = make_db(
            tmp_path,
            [
                amazon_order_row(**{'Total Amount': '10.00'}),
                amazon_order_row(**{'ASIN': 'B000TEST02', 'Total Amount': '2.50'}),
            ],
        )
        charge(db, spend='12.50')

        assert len(run(db).linked) == 1
        assert len(links(db)) == 2

    def test_refund_links_to_a_card_credit(self, tmp_path):
        db = make_db(tmp_path, [], [amazon_refund_row()])
        with db.unit_of_work() as uow:
            uow.transactions.upsert(
                builders.transaction(
                    'credit',
                    'card-1',
                    amount=Money(1000),
                    on=date(2026, 11, 22),
                    merchant_name='Amazon',
                )
            )
            uow.commit()

        result = run(db)

        assert [x.settlement_id for x in result.linked] == ['credit']

    def test_refund_with_two_matching_credits_is_reported(self, tmp_path):
        db = make_db(tmp_path, [], [amazon_refund_row()])
        with db.unit_of_work() as uow:
            for name in ('c1', 'c2'):
                uow.transactions.upsert(
                    builders.transaction(
                        name,
                        'card-1',
                        amount=Money(1000),
                        on=date(2026, 11, 22),
                    )
                )
            uow.commit()

        result = run(db)

        assert result.linked == []
        assert len(result.ambiguous) == 1

    def test_a_second_run_changes_nothing(self, tmp_path):
        db = make_db(tmp_path)
        charge(db)
        run(db)
        before = links(db)

        again = run(db)

        assert again.linked == []
        assert links(db) == before

    def test_dry_run_writes_nothing(self, tmp_path):
        db = make_db(tmp_path)
        charge(db)

        result = run(db, dry_run=True)

        assert len(result.linked) == 1
        assert links(db) == {}

    def test_claims_before_since_are_left_alone(self, tmp_path):
        db = make_db(tmp_path)
        charge(db)

        result = run(db, since=SHIP + timedelta(days=1))

        assert result.linked == []

    def test_manual_link_survives_a_run(self, tmp_path):
        db = make_db(tmp_path)
        charge(db, 'c1', spend='99.00')
        with db.unit_of_work() as uow:
            uow.links.add(
                TransactionLink(
                    TransactionId(LINE), TransactionId('c1'), LinkMethod.MANUAL, T0
                )
            )
            uow.commit()

        result = run(db)

        assert links(db)[LINE].method is LinkMethod.MANUAL
        assert result.stale_manual == ['c1']
        assert result.dropped_stale == 0

    def test_auto_link_is_dropped_when_the_charge_changes_amount(self, tmp_path):
        db = make_db(tmp_path)
        charge(db)
        run(db)
        charge(db, spend='10.40')

        result = run(db)

        assert result.dropped_stale == 1
        assert links(db) == {}

    def test_auto_link_is_dropped_when_the_charge_is_removed(self, tmp_path):
        db = make_db(tmp_path)
        charge(db)
        run(db)
        with db.unit_of_work() as uow:
            uow.transactions.mark_removed(TransactionId('c1'), T0)
            uow.commit()

        result = run(db)

        assert result.dropped_stale == 1

    def test_stale_link_is_re_evaluated_in_the_same_run(self, tmp_path):
        db = make_db(tmp_path)
        charge(db, 'old')
        run(db)
        with db.unit_of_work() as uow:
            uow.transactions.mark_removed(TransactionId('old'), T0)
            uow.commit()
        charge(db, 'new')

        result = run(db)

        assert [x.settlement_id for x in result.linked] == ['new']

    def test_charges_on_the_amazon_account_are_never_settlements(self, tmp_path):
        db = make_db(tmp_path, [amazon_order_row(), amazon_order_row(ASIN='B2')])

        assert run(db).linked == []

    def test_no_claims_is_a_cheap_no_op(self, tmp_path):
        db = make_db(tmp_path, [])
        charge(db)

        result = run(db)

        assert result.linked == [] and result.unmatched_charges == []


class TestNoDoubleCount:
    def _world(self, tmp_path):
        db = make_db(tmp_path, [amazon_order_row(**{'Total Amount': '25.00'})])
        with db.unit_of_work() as uow:
            shopping = uow.categories.add(Category('shopping'))
            uow.budgets.add_version(
                Budget(
                    shopping.category_id,
                    PeriodKind.MONTH,
                    Money.parse('500'),
                    date(2026, 1, 1),
                )
            )
            uow.commit()
        charge(db, spend='25.00')
        with db.unit_of_work() as uow:
            for tid in (LINE, 'c1'):
                uow.classifications.add(
                    Classification(
                        TransactionId(tid),
                        shopping.category_id,
                        ClassificationSource.RULE,
                        T0,
                    )
                )
            uow.commit()
        return db

    def _spent(self, db):
        period = period_containing(PeriodKind.MONTH, SHIP)
        (status,) = db.analytics().budget_status(period)
        return status.spent

    def test_the_purchase_counts_once_and_unlinking_restores_the_double_count(
        self, tmp_path
    ):
        db = self._world(tmp_path)
        assert self._spent(db) == Money.parse('50.00')

        run(db)
        linked = self._spent(db)
        with db.unit_of_work() as uow:
            uow.links.remove(TransactionId(LINE))
            uow.commit()

        assert linked == Money.parse('25.00')
        assert self._spent(db) == Money.parse('50.00')

    def test_spend_by_category_agrees(self, tmp_path):
        db = self._world(tmp_path)
        run(db)
        period = Period(PeriodKind.MONTH, date(2026, 11, 1), date(2026, 12, 1))

        (row,) = db.analytics().spend_by_category(period)

        assert (row.spend, row.count) == (Money.parse('25.00'), 1)

    def test_monthly_trend_agrees(self, tmp_path):
        db = self._world(tmp_path)
        run(db)

        trend = db.analytics().monthly_trend(1, SHIP)

        assert trend[-1].spend == Money.parse('25.00')


class TestIsSuperseded:
    def test_charge_with_a_live_detail_is_superseded(self, tmp_path):
        db = make_db(tmp_path)
        charge(db)
        run(db)

        with db.unit_of_work() as uow:
            assert is_superseded(uow, TransactionId('c1'))
            assert not is_superseded(uow, TransactionId(LINE))

    def test_charge_whose_detail_was_removed_is_not(self, tmp_path):
        db = make_db(tmp_path)
        charge(db)
        run(db)
        with db.unit_of_work() as uow:
            uow.transactions.mark_removed(TransactionId(LINE), T0)

            assert not is_superseded(uow, TransactionId('c1'))


class TestInWindow:
    @pytest.mark.parametrize(
        ('offset', 'expected'), [(-6, False), (-5, True), (3, True), (4, False)]
    )
    def test_offsets_around_the_claim_date(self, offset, expected):
        claim = Claim('t', 'k', (), Money(-100), SHIP, AMAZON_WINDOW)
        txn = builders.transaction(on=SHIP + timedelta(days=offset))

        assert in_window(claim, txn) is expected


class TestAmazonClaims:
    def test_free_shipment_makes_no_claim(self, tmp_path):
        db = make_db(tmp_path, [amazon_order_row(**{'Total Amount': '0.00'})])
        charge(db, spend='5.00')

        result = run(db)

        assert result.unmatched_claims == []

    def test_blank_card_claim_needs_a_unique_candidate(self, tmp_path):
        db = make_db(tmp_path, [amazon_order_row(**{'Payment Method Type': ''})])
        with db.unit_of_work() as uow:
            details = uow.transactions.list(TransactionFilter())
            claims = AmazonClaims().claims_from(
                [replace(t) for t in details if t.account_id == 'amazon-orders']
            )

        assert [(c.card_last4, c.unique_only) for c in claims] == [(None, True)]
