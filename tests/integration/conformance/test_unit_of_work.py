import pytest

from goldman.core.errors import RepositoryError
from goldman.core.models import ItemId
from tests import builders


class TestUnitOfWork:
    def test_commit_persists_changes(self, db):
        with db.unit_of_work() as uow:
            uow.items.upsert(builders.item('item-1'))
            uow.commit()

        with db.unit_of_work() as uow:
            assert uow.items.get(ItemId('item-1')) == builders.item('item-1')

    def test_exit_without_commit_rolls_back(self, db):
        with db.unit_of_work() as uow:
            uow.items.upsert(builders.item('item-1'))

        with db.unit_of_work() as uow:
            assert uow.items.get(ItemId('item-1')) is None

    def test_exception_rolls_back_and_propagates(self, db):
        with pytest.raises(RuntimeError, match='boom'), db.unit_of_work() as uow:
            uow.items.upsert(builders.item('item-1'))
            raise RuntimeError('boom')

        with db.unit_of_work() as uow:
            assert uow.items.get(ItemId('item-1')) is None

    def test_changes_are_visible_inside_the_same_unit_of_work(self, db):
        with db.unit_of_work() as uow:
            uow.items.upsert(builders.item('item-1'))

            assert uow.items.get(ItemId('item-1')) is not None

    def test_use_after_commit_raises_repository_error(self, db):
        with db.unit_of_work() as uow:
            uow.commit()

            with pytest.raises(RepositoryError):
                uow.items.list()

    def test_use_after_exit_raises_repository_error(self, db):
        with db.unit_of_work() as uow:
            pass

        with pytest.raises(RepositoryError):
            uow.items.list()

    def test_commit_twice_raises_repository_error(self, db):
        with db.unit_of_work() as uow:
            uow.commit()

            with pytest.raises(RepositoryError):
                uow.commit()

    def test_committed_data_survives_a_later_rollback(self, db):
        with db.unit_of_work() as uow:
            uow.items.upsert(builders.item('item-1'))
            uow.commit()
        with db.unit_of_work() as uow:
            uow.items.upsert(builders.item('item-2'))

        with db.unit_of_work() as uow:
            ids = [i.item_id for i in uow.items.list()]

        assert ids == ['item-1']
