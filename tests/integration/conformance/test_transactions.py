from datetime import date, timedelta

import pytest

from goldman.core.errors import NotFoundError
from goldman.core.models import AccountId, TransactionId
from goldman.core.money import Money
from goldman.core.repositories import TransactionFilter
from tests import builders
from tests.builders import T0


@pytest.fixture
def uow(db):
    """An open unit of work with one Item and two accounts (acct-1, acct-2)."""
    with db.unit_of_work() as uow:
        uow.items.upsert(builders.item('item-1'))
        uow.accounts.upsert(builders.account('acct-1'))
        uow.accounts.upsert(builders.account('acct-2'))
        yield uow


class TestTransactionRepositoryUpsert:
    def test_round_trips_every_field(self, uow):
        txn = builders.transaction(
            'txn-1',
            lineage_id=TransactionId('txn-0'),
            pending_transaction_id=TransactionId('txn-0'),
            amount=Money(12345, 'CAD'),
            authorized_date=date(2026, 11, 19),
            merchant_name=None,
            pfc_primary=None,
            pfc_detailed=None,
            pending=True,
            raw_json='{"a": 1}',
        )

        uow.transactions.upsert(txn)

        assert uow.transactions.get(TransactionId('txn-1')) == txn

    def test_upsert_is_idempotent(self, uow):
        txn = builders.transaction('txn-1')

        uow.transactions.upsert(txn)
        uow.transactions.upsert(txn)

        assert uow.transactions.list() == [txn]

    def test_second_upsert_replaces_fields_but_keeps_first_seen_at(self, uow):
        later = T0 + timedelta(days=1)
        uow.transactions.upsert(builders.transaction('txn-1', spend='5.00'))

        uow.transactions.upsert(
            builders.transaction(
                'txn-1', spend='6.00', first_seen_at=later, updated_at=later
            )
        )

        stored = uow.transactions.get(TransactionId('txn-1'))
        assert stored.amount == Money(-600)
        assert stored.updated_at == later
        assert stored.first_seen_at == T0

    def test_unknown_account_raises_not_found(self, uow):
        with pytest.raises(NotFoundError):
            uow.transactions.upsert(builders.transaction('txn-1', 'missing'))


class TestTransactionRepositoryMarkRemoved:
    def test_soft_deletes_and_hides_from_list(self, uow):
        later = T0 + timedelta(hours=2)
        uow.transactions.upsert(builders.transaction('txn-1'))

        changed = uow.transactions.mark_removed(TransactionId('txn-1'), later)

        stored = uow.transactions.get(TransactionId('txn-1'))
        assert changed is True
        assert (stored.removed_at, stored.updated_at) == (later, later)
        assert uow.transactions.list() == []
        assert uow.transactions.list(TransactionFilter(include_removed=True)) == [stored]

    def test_second_removal_is_a_no_op_returning_false(self, uow):
        uow.transactions.upsert(builders.transaction('txn-1'))
        uow.transactions.mark_removed(TransactionId('txn-1'), T0)

        changed = uow.transactions.mark_removed(TransactionId('txn-1'), T0 + timedelta(1))

        assert changed is False
        assert uow.transactions.get(TransactionId('txn-1')).removed_at == T0

    def test_missing_transaction_raises_not_found(self, uow):
        with pytest.raises(NotFoundError):
            uow.transactions.mark_removed(TransactionId('nope'), T0)


class TestTransactionRepositoryByLineage:
    def test_returns_chain_oldest_first_including_removed(self, uow):
        root = TransactionId('pending-1')
        uow.transactions.upsert(
            builders.transaction(
                'posted-1',
                lineage_id=root,
                pending_transaction_id=root,
                first_seen_at=T0 + timedelta(days=1),
            )
        )
        uow.transactions.upsert(builders.transaction('pending-1', pending=True))
        uow.transactions.mark_removed(root, T0 + timedelta(days=1))
        uow.transactions.upsert(builders.transaction('other'))

        chain = uow.transactions.by_lineage(root)

        assert [t.transaction_id for t in chain] == ['pending-1', 'posted-1']


class TestTransactionRepositoryList:
    @pytest.fixture
    def stored(self, uow):
        for txn in (
            builders.transaction('b', on=date(2026, 11, 2)),
            builders.transaction('a', on=date(2026, 11, 2)),
            builders.transaction('c', 'acct-2', on=date(2026, 11, 30)),
            builders.transaction('d', on=date(2026, 10, 31)),
            builders.transaction(
                'e', on=date(2026, 12, 1), authorized_date=date(2026, 11, 30)
            ),
        ):
            uow.transactions.upsert(txn)
        return uow

    @pytest.mark.parametrize(
        ('filter', 'expected'),
        [
            (TransactionFilter(), ['c', 'e', 'a', 'b', 'd']),
            (
                TransactionFilter(since=date(2026, 11, 1), until=date(2026, 12, 1)),
                ['c', 'e', 'a', 'b'],
            ),
            (TransactionFilter(since=date(2026, 11, 30)), ['c', 'e']),
            (TransactionFilter(until=date(2026, 11, 2)), ['d']),
            (TransactionFilter(account_id=AccountId('acct-2')), ['c']),
            (TransactionFilter(limit=2), ['c', 'e']),
            (TransactionFilter(limit=0), []),
        ],
        ids=['all', 'month', 'since', 'until', 'account', 'limit', 'limit-zero'],
    )
    def test_filters_on_period_date_newest_first(self, stored, filter, expected):
        ids = [t.transaction_id for t in stored.transactions.list(filter)]

        assert ids == expected
