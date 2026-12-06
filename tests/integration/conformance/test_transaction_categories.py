from dataclasses import replace
from datetime import date

import pytest

from goldman.core.errors import DuplicateError, NotFoundError
from goldman.core.models import (
    Budget,
    Category,
    Classification,
    ClassificationSource,
    TransactionCategory,
    TransactionId,
)
from goldman.core.money import Money
from goldman.core.periods import PeriodKind, period_containing
from tests import builders
from tests.builders import T0

NOV = period_containing(PeriodKind.MONTH, date(2026, 11, 1))


@pytest.fixture
def uow(db):
    with db.unit_of_work() as uow:
        yield uow


@pytest.fixture
def utilities(uow) -> Category:
    return uow.categories.add(Category('utilities'))


class TestTransactionCategoryRepository:
    def test_add_assigns_an_id_and_round_trips(self, uow, utilities):
        added = uow.transaction_categories.add(
            TransactionCategory(
                'utility-gas', utilities.category_id, description='Gas bill'
            )
        )

        assert added.transaction_category_id is not None
        assert uow.transaction_categories.get(added.transaction_category_id) == added
        assert added.budget_category_id == utilities.category_id
        assert added.description == 'Gas bill'

    def test_get_unknown_is_none(self, uow):
        assert uow.transaction_categories.get(999) is None

    def test_by_name_ignores_case(self, uow, utilities):
        added = uow.transaction_categories.add(
            TransactionCategory('utility-gas', utilities.category_id)
        )

        assert uow.transaction_categories.by_name('UTILITY-GAS') == added
        assert uow.transaction_categories.by_name('nope') is None

    def test_name_clash_ignoring_case_raises_duplicate(self, uow, utilities):
        uow.transaction_categories.add(TransactionCategory('gas', utilities.category_id))

        with pytest.raises(DuplicateError):
            uow.transaction_categories.add(
                TransactionCategory('GAS', utilities.category_id)
            )

    def test_missing_budget_category_raises_not_found(self, uow):
        with pytest.raises(NotFoundError):
            uow.transaction_categories.add(TransactionCategory('gas', 999))

    def test_list_is_ordered_by_name_and_hides_archived(self, uow, utilities):
        b = uow.transaction_categories.add(
            TransactionCategory('b', utilities.category_id)
        )
        a = uow.transaction_categories.add(
            TransactionCategory('A', utilities.category_id)
        )
        old = uow.transaction_categories.add(
            TransactionCategory('old', utilities.category_id, archived_at=T0)
        )

        assert uow.transaction_categories.list() == [a, b]
        assert uow.transaction_categories.list(include_archived=True) == [a, b, old]

    def test_list_for_budget_returns_only_its_active_members(self, uow, utilities):
        other = uow.categories.add(Category('dining'))
        gas = uow.transaction_categories.add(
            TransactionCategory('utility-gas', utilities.category_id)
        )
        uow.transaction_categories.add(
            TransactionCategory('utility-old', utilities.category_id, archived_at=T0)
        )
        uow.transaction_categories.add(TransactionCategory('cafe', other.category_id))

        assert uow.transaction_categories.list_for_budget(utilities.category_id) == [gas]

    def test_update_renames_describes_archives_and_reassigns(self, uow, utilities):
        dining = uow.categories.add(Category('dining'))
        added = uow.transaction_categories.add(
            TransactionCategory('gas', utilities.category_id)
        )

        changed = replace(
            added,
            name='natural-gas',
            description='Heating',
            budget_category_id=dining.category_id,
            archived_at=T0,
        )
        uow.transaction_categories.update(changed)

        assert uow.transaction_categories.get(added.transaction_category_id) == changed

    def test_update_unknown_raises_not_found(self, uow, utilities):
        with pytest.raises(NotFoundError):
            uow.transaction_categories.update(
                TransactionCategory(
                    'gas', utilities.category_id, transaction_category_id=999
                )
            )

    def test_update_to_a_taken_name_raises_duplicate(self, uow, utilities):
        uow.transaction_categories.add(TransactionCategory('a', utilities.category_id))
        b = uow.transaction_categories.add(
            TransactionCategory('b', utilities.category_id)
        )

        with pytest.raises(DuplicateError):
            uow.transaction_categories.update(replace(b, name='A'))


class TestSpendRollsUpToTheBudgetCategory:
    @pytest.fixture
    def setup(self, db):
        with db.unit_of_work() as uow:
            uow.items.upsert(builders.item())
            uow.accounts.upsert(builders.account())
            utilities = uow.categories.add(Category('utilities'))
            dining = uow.categories.add(Category('dining'))
            uow.budgets.add_version(
                Budget(
                    utilities.category_id,
                    PeriodKind.MONTH,
                    Money(10000),
                    date(2026, 11, 1),
                )
            )
            tcats = {
                name: uow.transaction_categories.add(
                    TransactionCategory(name, parent.category_id)
                )
                for name, parent in (
                    ('utility-electric', utilities),
                    ('utility-gas', utilities),
                    ('cafe', dining),
                )
            }
            for txn_id, spend, name in (
                ('e1', '40.00', 'utility-electric'),
                ('g1', '25.00', 'utility-gas'),
            ):
                uow.transactions.upsert(
                    builders.transaction(txn_id, spend=spend, on=date(2026, 11, 10))
                )
                uow.classifications.add(
                    Classification(
                        TransactionId(txn_id),
                        tcats[name].transaction_category_id,
                        ClassificationSource.RULE,
                        T0,
                    )
                )
            uow.commit()
        return db, utilities, dining, tcats

    def test_two_transaction_categories_sum_under_one_budget_category(self, setup):
        db, utilities, _, _ = setup

        spend = db.analytics().spend_by_category(NOV)
        status = db.analytics().budget_status(NOV)

        assert [(s.category_id, s.name, s.spend, s.count) for s in spend] == [
            (utilities.category_id, 'utilities', Money(6500), 2)
        ]
        assert [(s.category.name, s.spent) for s in status] == [
            ('utilities', Money(6500))
        ]

    def test_reassigning_a_transaction_category_moves_its_spend(self, setup):
        db, utilities, dining, tcats = setup

        with db.unit_of_work() as uow:
            uow.transaction_categories.update(
                replace(tcats['utility-gas'], budget_category_id=dining.category_id)
            )
            uow.commit()

        spend = {s.name: s.spend for s in db.analytics().spend_by_category(NOV)}
        status = db.analytics().budget_status(NOV)
        assert spend == {'utilities': Money(4000), 'dining': Money(2500)}
        assert [(s.category.name, s.spent) for s in status] == [
            ('utilities', Money(4000))
        ]
