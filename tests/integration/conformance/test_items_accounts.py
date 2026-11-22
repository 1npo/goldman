from datetime import timedelta

import pytest

from goldman.core.errors import NotFoundError
from goldman.core.models import AccountId, ItemId, ItemStatus
from tests import builders
from tests.builders import T0


class TestItemRepository:
    def test_upsert_twice_replaces_fields(self, db):
        with db.unit_of_work() as uow:
            uow.items.upsert(builders.item('item-1'))
            uow.items.upsert(builders.item('item-1', institution_name='Renamed'))
            uow.commit()

        with db.unit_of_work() as uow:
            items = uow.items.list()

        assert items == [builders.item('item-1', institution_name='Renamed')]

    def test_list_orders_by_item_id(self, db):
        with db.unit_of_work() as uow:
            for item_id in ('b', 'c', 'a'):
                uow.items.upsert(builders.item(item_id))

            ids = [i.item_id for i in uow.items.list()]

        assert ids == ['a', 'b', 'c']

    def test_set_status_updates_status_error_and_time(self, db):
        later = T0 + timedelta(hours=1)
        with db.unit_of_work() as uow:
            uow.items.upsert(builders.item('item-1'))

            uow.items.set_status(
                ItemId('item-1'), ItemStatus.LOGIN_REQUIRED, 'ITEM_LOGIN_REQUIRED', later
            )

            assert uow.items.get(ItemId('item-1')) == builders.item(
                'item-1',
                status=ItemStatus.LOGIN_REQUIRED,
                error_code='ITEM_LOGIN_REQUIRED',
                updated_at=later,
            )

    def test_set_status_of_missing_item_raises_not_found(self, db):
        with db.unit_of_work() as uow, pytest.raises(NotFoundError):
            uow.items.set_status(ItemId('nope'), ItemStatus.OK, None, T0)


class TestAccountRepository:
    def test_upsert_round_trips_every_field(self, db):
        acct = builders.account('acct-1', official_name=None, mask=None, subtype=None)
        with db.unit_of_work() as uow:
            uow.items.upsert(builders.item('item-1'))
            uow.accounts.upsert(acct)
            uow.commit()

        with db.unit_of_work() as uow:
            assert uow.accounts.get(AccountId('acct-1')) == acct

    def test_upsert_without_its_item_raises_not_found(self, db):
        with db.unit_of_work() as uow, pytest.raises(NotFoundError):
            uow.accounts.upsert(builders.account('acct-1', item_id='missing'))

    def test_list_filters_by_item(self, db):
        with db.unit_of_work() as uow:
            uow.items.upsert(builders.item('item-1'))
            uow.items.upsert(builders.item('item-2'))
            uow.accounts.upsert(builders.account('a2', 'item-2'))
            uow.accounts.upsert(builders.account('a1', 'item-1'))
            uow.accounts.upsert(builders.account('a0', 'item-1'))

            ids = [a.account_id for a in uow.accounts.list(ItemId('item-1'))]
            every = [a.account_id for a in uow.accounts.list()]

        assert ids == ['a0', 'a1']
        assert every == ['a0', 'a1', 'a2']

    def test_retire_hides_accounts_unless_asked_and_counts_them(self, db):
        with db.unit_of_work() as uow:
            uow.items.upsert(builders.item('item-1'))
            uow.accounts.upsert(builders.account('a1'))
            uow.accounts.upsert(builders.account('a2'))

            first = uow.accounts.retire(ItemId('item-1'), T0)
            second = uow.accounts.retire(ItemId('item-1'), T0 + timedelta(days=1))

            assert (first, second) == (2, 0)
            assert uow.accounts.list() == []
            assert [a.retired_at for a in uow.accounts.list(include_retired=True)] == [
                T0,
                T0,
            ]
