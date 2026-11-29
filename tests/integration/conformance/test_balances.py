from datetime import timedelta

import pytest

from goldman.core.errors import NotFoundError
from goldman.core.models import BalanceSnapshot
from goldman.core.money import Money
from tests import builders
from tests.builders import T0


@pytest.fixture
def accounts(db):
    with db.unit_of_work() as uow:
        uow.items.upsert(builders.item('item-1'))
        uow.accounts.upsert(builders.account('a'))
        uow.accounts.upsert(builders.account('b', name='Card', type='credit'))
        uow.commit()
    return db


def snap(account, hours, current=None, available=None, limit=None):
    return BalanceSnapshot(
        account,
        T0 + timedelta(hours=hours),
        None if current is None else Money(current),
        None if available is None else Money(available),
        None if limit is None else Money(limit),
    )


class TestBalanceRepository:
    def test_stores_all_three_balances_and_reads_them_back(self, accounts):
        saved = snap('b', 1, current=12345, available=87655, limit=100000)
        with accounts.unit_of_work() as uow:
            uow.balances.add(saved)
            uow.commit()

        with accounts.unit_of_work() as uow:
            assert uow.balances.latest('b') == saved

    def test_missing_balances_stay_missing(self, accounts):
        saved = snap('a', 1, current=500)
        with accounts.unit_of_work() as uow:
            uow.balances.add(saved)

            found = uow.balances.latest('a')

        assert found.available is None and found.limit is None

    def test_keeps_the_currency(self, accounts):
        saved = BalanceSnapshot('a', T0, Money(500, 'EUR'))
        with accounts.unit_of_work() as uow:
            uow.balances.add(saved)

            assert uow.balances.latest('a').current == Money(500, 'EUR')

    def test_latest_is_the_newest_even_when_added_out_of_order(self, accounts):
        with accounts.unit_of_work() as uow:
            uow.balances.add(snap('a', 5, current=300))
            uow.balances.add(snap('a', 1, current=100))

            assert uow.balances.latest('a').current == Money(300)
            assert uow.balances.latest('b') is None

    def test_equal_times_resolve_to_the_last_added(self, accounts):
        with accounts.unit_of_work() as uow:
            uow.balances.add(snap('a', 1, current=100))
            uow.balances.add(snap('a', 1, current=200))

            assert uow.balances.latest('a').current == Money(200)
            assert [b.current for b in uow.balances.latest_all()] == [Money(200)]

    def test_latest_all_has_one_per_account_ordered_by_id(self, accounts):
        with accounts.unit_of_work() as uow:
            uow.balances.add(snap('b', 1, current=10))
            uow.balances.add(snap('a', 1, current=20))
            uow.balances.add(snap('a', 2, current=30))

            latest = uow.balances.latest_all()

        assert [(b.account_id, b.current.cents) for b in latest] == [('a', 30), ('b', 10)]

    def test_history_is_oldest_first_and_filters_by_account_and_time(self, accounts):
        with accounts.unit_of_work() as uow:
            uow.balances.add(snap('a', 3, current=3))
            uow.balances.add(snap('b', 2, current=2))
            uow.balances.add(snap('a', 1, current=1))

            everything = [b.current.cents for b in uow.balances.history()]
            only_a = [b.current.cents for b in uow.balances.history('a')]
            recent = [
                b.current.cents
                for b in uow.balances.history(since=T0 + timedelta(hours=2))
            ]

        assert everything == [1, 2, 3]
        assert only_a == [1, 3]
        assert recent == [2, 3]

    def test_uncommitted_snapshots_are_discarded(self, accounts):
        with accounts.unit_of_work() as uow:
            uow.balances.add(snap('a', 1, current=1))

        with accounts.unit_of_work() as uow:
            assert uow.balances.latest_all() == []

    def test_unknown_account_raises_not_found(self, accounts):
        with accounts.unit_of_work() as uow, pytest.raises(NotFoundError):
            uow.balances.add(snap('nope', 1, current=1))
