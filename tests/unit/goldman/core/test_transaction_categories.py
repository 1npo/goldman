from dataclasses import replace
from datetime import UTC, datetime

import pytest

from goldman.core.classification import add_rule, classify_transactions, correct
from goldman.core.errors import (
    BudgetError,
    ClassificationError,
    DuplicateError,
    NotFoundError,
)
from goldman.core.models import (
    Category,
    MatchKind,
    Rule,
    RuleField,
    RuleOrigin,
    TransactionId,
)
from goldman.core.periods import PeriodKind, period_containing
from goldman.core.transaction_categories import (
    add_transaction_category,
    archive_transaction_category,
    assign_transaction_category,
    budget_categories_by_transaction_category,
    describe_transaction_category,
    init_transaction_categories,
    rename_transaction_category,
)
from tests import builders
from tests.builders import T0
from tests.fakes.clock import FixedClock
from tests.fakes.repositories import InMemoryDatabase
from tests.helpers import add_category

NOW = datetime(2026, 11, 22, 12, 0, tzinfo=UTC)


@pytest.fixture
def db() -> InMemoryDatabase:
    db = InMemoryDatabase()
    with db.unit_of_work() as uow:
        uow.categories.add(Category('utilities'))
        uow.categories.add(Category('housing'))
        uow.commit()
    return db


class TestInit:
    def test_gives_each_budget_category_one_of_its_name(self, db):
        with db.unit_of_work() as uow:
            created = init_transaction_categories(uow)

            assert [t.name for t in created] == ['housing', 'utilities']
            for t in created:
                budget = uow.categories.by_name(t.name)
                assert t.budget_category_id == budget.category_id

    def test_second_run_creates_nothing(self, db):
        with db.unit_of_work() as uow:
            init_transaction_categories(uow)

            assert init_transaction_categories(uow) == []

    def test_leaves_an_existing_one_where_it_is(self, db):
        with db.unit_of_work() as uow:
            housing = uow.categories.by_name('housing')
            add_transaction_category(uow, 'utilities', 'housing')

            created = init_transaction_categories(uow)

            assert [t.name for t in created] == ['housing']
            moved = uow.transaction_categories.by_name('utilities')
            assert moved.budget_category_id == housing.category_id


class TestAdd:
    def test_adds_under_a_budget_category_with_a_description(self, db):
        with db.unit_of_work() as uow:
            added = add_transaction_category(
                uow, ' utility-gas ', 'utilities', description=' Gas bills '
            )

            utilities = uow.categories.by_name('utilities')
            assert (added.name, added.description) == ('utility-gas', 'Gas bills')
            assert added.budget_category_id == utilities.category_id
            assert added.transaction_category_id is not None

    def test_missing_budget_category_raises(self, db):
        with db.unit_of_work() as uow, pytest.raises(BudgetError, match='Nope'):
            add_transaction_category(uow, 'utility-gas', 'Nope')

    def test_archived_budget_category_raises(self, db):
        with db.unit_of_work() as uow:
            utilities = uow.categories.by_name('utilities')
            uow.categories.update(replace(utilities, archived_at=NOW))

            with pytest.raises(BudgetError, match='archived'):
                add_transaction_category(uow, 'utility-gas', 'utilities')

    def test_duplicate_name_raises_ignoring_case(self, db):
        with db.unit_of_work() as uow:
            add_transaction_category(uow, 'utility-gas', 'utilities')

            with pytest.raises(DuplicateError):
                add_transaction_category(uow, 'Utility-Gas', 'housing')


class TestRenameAndDescribe:
    def test_rename_keeps_the_id_and_budget_category(self, db):
        with db.unit_of_work() as uow:
            before = add_transaction_category(uow, 'gas', 'utilities')

            after = rename_transaction_category(uow, 'GAS', ' utility-gas ')

            assert after.name == 'utility-gas'
            assert after.transaction_category_id == before.transaction_category_id
            assert uow.transaction_categories.by_name('gas') is None

    def test_rename_unknown_raises_not_found(self, db):
        with db.unit_of_work() as uow, pytest.raises(NotFoundError):
            rename_transaction_category(uow, 'nope', 'other')

    def test_rename_onto_another_name_raises(self, db):
        with db.unit_of_work() as uow:
            add_transaction_category(uow, 'gas', 'utilities')
            add_transaction_category(uow, 'electric', 'utilities')

            with pytest.raises(DuplicateError):
                rename_transaction_category(uow, 'gas', 'Electric')

    def test_describe_sets_and_clears_the_hint(self, db):
        with db.unit_of_work() as uow:
            add_transaction_category(uow, 'gas', 'utilities')

            described = describe_transaction_category(uow, 'gas', '  Natural gas  ')
            assert described.description == 'Natural gas'
            assert uow.transaction_categories.by_name('gas').description == (
                'Natural gas'
            )

            assert describe_transaction_category(uow, 'gas', '  ').description is None


class TestAssign:
    def test_moves_past_spend_to_the_new_budget_category(self):
        db = InMemoryDatabase()
        with db.unit_of_work() as uow:
            uow.items.upsert(builders.item())
            uow.accounts.upsert(builders.account())
            uow.categories.add(Category('utilities'))
            uow.categories.add(Category('housing'))
            gas = add_transaction_category(uow, 'utility-gas', 'utilities')
            uow.transactions.upsert(builders.transaction('t1', spend='40.00'))
            correct(uow, TransactionId('t1'), gas, T0)
            uow.commit()
        period = period_containing(PeriodKind.MONTH, builders.transaction().period_date)
        before = db.analytics().spend_by_category(period)

        with db.unit_of_work() as uow:
            moved = assign_transaction_category(uow, 'utility-gas', 'housing')
            housing = uow.categories.by_name('housing')
            assert moved.budget_category_id == housing.category_id
            uow.commit()
        after = db.analytics().spend_by_category(period)

        assert [(c.name, c.spend.cents) for c in before] == [('utilities', 4000)]
        assert [(c.name, c.spend.cents) for c in after] == [('housing', 4000)]

    def test_missing_budget_category_raises(self, db):
        with db.unit_of_work() as uow:
            add_transaction_category(uow, 'gas', 'utilities')

            with pytest.raises(BudgetError):
                assign_transaction_category(uow, 'gas', 'Nope')

    def test_unknown_transaction_category_raises_not_found(self, db):
        with db.unit_of_work() as uow, pytest.raises(NotFoundError):
            assign_transaction_category(uow, 'nope', 'housing')


class TestArchive:
    def test_archived_category_is_no_longer_listed_but_still_found(self, db):
        with db.unit_of_work() as uow:
            add_transaction_category(uow, 'gas', 'utilities')

            archived = archive_transaction_category(uow, 'gas', at=NOW)

            assert archived.archived_at == NOW
            assert uow.transaction_categories.list() == []
            assert uow.transaction_categories.by_name('gas') is not None

    def test_refused_while_an_enabled_rule_uses_it(self, db):
        with db.unit_of_work() as uow:
            gas = add_transaction_category(uow, 'gas', 'utilities')
            rule = add_rule(
                uow,
                Rule(
                    100,
                    RuleField.MERCHANT,
                    'Gas Co',
                    MatchKind.EXACT,
                    gas.transaction_category_id,
                    RuleOrigin.USER,
                ),
            )

            with pytest.raises(BudgetError, match=f'rule {rule.rule_id}'):
                archive_transaction_category(uow, 'gas', at=NOW)

            uow.rules.set_enabled(rule.rule_id, False)
            assert archive_transaction_category(uow, 'gas', at=NOW).archived_at == NOW

    def test_archiving_twice_raises(self, db):
        with db.unit_of_work() as uow:
            add_transaction_category(uow, 'gas', 'utilities')
            archive_transaction_category(uow, 'gas', at=NOW)

            with pytest.raises(BudgetError, match='already archived'):
                archive_transaction_category(uow, 'gas', at=NOW)

    def test_archived_category_is_not_offered_to_the_classifier(self, db):
        offered = []

        class Spy:
            def classify(self, txn, categories, account):
                offered.extend(c.name for c in categories)
                raise ClassificationError('stop')

        with db.unit_of_work() as uow:
            uow.items.upsert(builders.item())
            uow.accounts.upsert(builders.account())
            add_transaction_category(uow, 'gas', 'utilities')
            add_transaction_category(uow, 'electric', 'utilities')
            archive_transaction_category(uow, 'gas', at=NOW)
            uow.transactions.upsert(builders.transaction('t1'))
            uow.commit()

        classify_transactions(db, [TransactionId('t1')], Spy(), FixedClock(T0), 0.7)

        assert offered == ['electric']


class TestBudgetCategoriesByTransactionCategory:
    def test_maps_every_transaction_category_to_its_budget_category(self, db):
        with db.unit_of_work() as uow:
            gas = add_transaction_category(uow, 'gas', 'utilities')
            rent = add_transaction_category(uow, 'rent', 'housing')
            archive_transaction_category(uow, 'rent', at=NOW)

            found = budget_categories_by_transaction_category(uow)

            assert {k: v.name for k, v in found.items()} == {
                gas.transaction_category_id: 'utilities',
                rent.transaction_category_id: 'housing',
            }

    def test_includes_archived_budget_categories(self, db):
        with db.unit_of_work() as uow:
            _, twin = add_category(uow, 'pets')
            pets = uow.categories.by_name('pets')
            uow.transaction_categories.update(replace(twin, archived_at=NOW))
            uow.categories.update(replace(pets, archived_at=NOW))

            found = budget_categories_by_transaction_category(uow)

            assert found[twin.transaction_category_id].archived_at == NOW
