from dataclasses import replace
from datetime import date, timedelta

import pytest

from goldman.core.errors import NotFoundError
from goldman.core.models import (
    Budget,
    Classification,
    ClassificationSource,
    ItemSource,
    LinkMethod,
    TransactionId,
    TransactionLink,
)
from goldman.core.money import Money
from goldman.core.periods import PeriodKind, period_containing
from goldman.core.repositories import TransactionFilter
from tests import builders
from tests.builders import T0
from tests.helpers import add_category

NOV = period_containing(PeriodKind.MONTH, date(2026, 11, 1))
DETAIL = TransactionId('line-1')
OTHER_DETAIL = TransactionId('line-2')
SETTLEMENT = TransactionId('charge-1')


def link(detail=DETAIL, settlement=SETTLEMENT, **changes):
    base = TransactionLink(detail, settlement, LinkMethod.AUTO, T0, confidence=0.9)
    return replace(base, **changes)


@pytest.fixture
def uow(db):
    """An open unit of work: a card account with a $25 charge and an Amazon account
    with two lines ($10 and $15), all classified `shopping`, which has a $100 budget."""
    with db.unit_of_work() as uow:
        uow.items.upsert(builders.item('item-1'))
        uow.items.upsert(builders.item('amazon', source=ItemSource.AMAZON))
        uow.accounts.upsert(builders.account('card'))
        uow.accounts.upsert(builders.account('amazon-orders', 'amazon'))
        shopping, shopping_txn = add_category(uow, 'shopping')
        uow.budgets.add_version(
            Budget(
                shopping.category_id, PeriodKind.MONTH, Money(10000), date(2026, 11, 1)
            )
        )
        for txn in (
            builders.transaction('charge-1', 'card', spend='25.00'),
            builders.transaction('line-1', 'amazon-orders', spend='10.00'),
            builders.transaction('line-2', 'amazon-orders', spend='15.00'),
        ):
            uow.transactions.upsert(txn)
            uow.classifications.add(
                Classification(
                    txn.transaction_id,
                    shopping_txn.transaction_category_id,
                    ClassificationSource.RULE,
                    T0,
                )
            )
        yield uow


class TestItemSource:
    def test_source_round_trips(self, db):
        with db.unit_of_work() as uow:
            uow.items.upsert(builders.item('amazon', source=ItemSource.AMAZON))
            uow.items.upsert(builders.item('item-1'))
            uow.commit()

        with db.unit_of_work() as uow:
            sources = {i.item_id: i.source for i in uow.items.list()}

        assert sources == {'amazon': ItemSource.AMAZON, 'item-1': ItemSource.PLAID}


class TestTransactionLinkRepository:
    def test_add_round_trips_every_field(self, uow):
        stored = link(method=LinkMethod.MANUAL, confidence=None)

        uow.links.add(stored)

        assert uow.links.for_detail(DETAIL) == stored

    def test_for_detail_without_link_is_none(self, uow):
        assert uow.links.for_detail(DETAIL) is None

    def test_add_replaces_the_details_existing_link(self, uow):
        uow.transactions.upsert(builders.transaction('charge-2', 'card'))
        uow.links.add(link())

        uow.links.add(link(settlement=TransactionId('charge-2')))

        assert uow.links.for_detail(DETAIL).settlement_id == 'charge-2'
        assert uow.links.for_settlement(SETTLEMENT) == []

    def test_for_settlement_returns_every_detail_ordered(self, uow):
        uow.links.add(link(OTHER_DETAIL))
        uow.links.add(link(DETAIL))

        found = uow.links.for_settlement(SETTLEMENT)

        assert [x.detail_id for x in found] == ['line-1', 'line-2']

    def test_settlements_with_links_lists_each_once(self, uow):
        uow.links.add(link(DETAIL))
        uow.links.add(link(OTHER_DETAIL))

        assert uow.links.settlements_with_links() == [SETTLEMENT]

    def test_remove_deletes_the_link(self, uow):
        uow.links.add(link())

        removed = uow.links.remove(DETAIL)

        assert (removed, uow.links.for_detail(DETAIL)) == (True, None)

    def test_remove_without_link_returns_false(self, uow):
        assert uow.links.remove(DETAIL) is False

    def test_add_with_missing_settlement_raises_not_found(self, uow):
        with pytest.raises(NotFoundError):
            uow.links.add(link(settlement=TransactionId('nope')))

    def test_add_with_missing_detail_raises_not_found(self, uow):
        with pytest.raises(NotFoundError):
            uow.links.add(link(detail=TransactionId('nope')))

    def test_link_to_itself_is_refused(self):
        with pytest.raises(ValueError):
            link(detail=SETTLEMENT)


class TestSupersededTransactions:
    def test_superseded_settlement_is_left_out_of_list(self, uow):
        uow.links.add(link(DETAIL))

        ids = {t.transaction_id for t in uow.transactions.list()}

        assert ids == {'line-1', 'line-2'}

    def test_include_superseded_lists_it(self, uow):
        uow.links.add(link(DETAIL))

        found = uow.transactions.list(TransactionFilter(include_superseded=True))

        assert 'charge-1' in {t.transaction_id for t in found}

    def test_removing_the_link_brings_it_back(self, uow):
        uow.links.add(link(DETAIL))

        uow.links.remove(DETAIL)

        assert 'charge-1' in {t.transaction_id for t in uow.transactions.list()}

    def test_removed_detail_does_not_hide_its_settlement(self, uow):
        uow.links.add(link(DETAIL))

        uow.transactions.mark_removed(DETAIL, T0 + timedelta(days=1))

        assert 'charge-1' in {t.transaction_id for t in uow.transactions.list()}

    def test_settlement_stays_hidden_while_one_detail_is_live(self, uow):
        uow.links.add(link(DETAIL))
        uow.links.add(link(OTHER_DETAIL))

        uow.transactions.mark_removed(DETAIL, T0 + timedelta(days=1))

        assert 'charge-1' not in {t.transaction_id for t in uow.transactions.list()}

    def test_superseded_settlement_is_left_out_of_spend_and_budget(self, db, uow):
        uow.links.add(link(DETAIL))
        uow.links.add(link(OTHER_DETAIL))
        uow.commit()

        spend = db.analytics().spend_by_category(NOV)
        [status] = db.analytics().budget_status(NOV)

        assert [(s.name, s.spend, s.count) for s in spend] == [
            ('shopping', Money(2500), 2)
        ]
        assert status.spent == Money(2500)

    def test_unlinking_restores_the_double_count(self, db, uow):
        uow.links.add(link(DETAIL))
        uow.links.add(link(OTHER_DETAIL))
        uow.links.remove(DETAIL)
        uow.links.remove(OTHER_DETAIL)
        uow.commit()

        [status] = db.analytics().budget_status(NOV)

        assert status.spent == Money(5000)

    def test_unlinked_details_and_settlements_all_count(self, db, uow):
        uow.commit()

        [status] = db.analytics().budget_status(NOV)

        assert status.spent == Money(5000)


class TestLinkRejections:
    def test_rejected_settlements_are_listed_for_the_detail(self, uow):
        uow.links.reject(DETAIL, SETTLEMENT, T0)

        assert uow.links.rejected_for([DETAIL]) == {SETTLEMENT}

    def test_rejecting_twice_is_harmless(self, uow):
        uow.links.reject(DETAIL, SETTLEMENT, T0)
        uow.links.reject(DETAIL, SETTLEMENT, T0)

        assert uow.links.rejected_for([DETAIL]) == {SETTLEMENT}

    def test_rejections_of_several_details_are_combined(self, uow):
        uow.transactions.upsert(builders.transaction('charge-2', 'card'))
        uow.links.reject(DETAIL, SETTLEMENT, T0)
        uow.links.reject(OTHER_DETAIL, TransactionId('charge-2'), T0)

        found = uow.links.rejected_for([DETAIL, OTHER_DETAIL])

        assert found == {SETTLEMENT, TransactionId('charge-2')}

    def test_other_details_are_unaffected(self, uow):
        uow.links.reject(DETAIL, SETTLEMENT, T0)

        assert uow.links.rejected_for([OTHER_DETAIL]) == set()

    def test_unknown_transaction_raises_not_found(self, uow):
        with pytest.raises(NotFoundError):
            uow.links.reject(DETAIL, TransactionId('nope'), T0)

    def test_manual_link_of_the_pair_clears_the_rejection(self, uow):
        uow.links.reject(DETAIL, SETTLEMENT, T0)

        uow.links.add(link(method=LinkMethod.MANUAL, confidence=None))

        assert uow.links.rejected_for([DETAIL]) == set()

    def test_auto_link_keeps_the_rejection(self, uow):
        uow.links.reject(DETAIL, SETTLEMENT, T0)

        uow.links.add(link())

        assert uow.links.rejected_for([DETAIL]) == {SETTLEMENT}
