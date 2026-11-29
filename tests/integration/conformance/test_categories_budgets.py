from dataclasses import replace
from datetime import date

import pytest

from goldman.core.errors import DuplicateError, NotFoundError
from goldman.core.models import Budget, Category
from goldman.core.money import Money
from goldman.core.periods import PeriodKind, period_containing
from tests.builders import T0

NOV = period_containing(PeriodKind.MONTH, date(2026, 11, 1))
DEC = period_containing(PeriodKind.MONTH, date(2026, 12, 1))


@pytest.fixture
def uow(db):
    with db.unit_of_work() as uow:
        yield uow


def monthly(category_id: int, cap: str | None, effective: date, **changes) -> Budget:
    money = Money.parse(cap) if cap is not None else None
    return Budget(category_id, PeriodKind.MONTH, money, effective, **changes)


class TestCategoryRepositoryAdd:
    def test_description_round_trips_and_updates(self, uow):
        added = uow.categories.add(Category('dining', description='Restaurants, coffee'))

        uow.categories.update(replace(added, description='Eating out'))

        assert added.description == 'Restaurants, coffee'
        assert uow.categories.get(added.category_id).description == 'Eating out'

    def test_assigns_an_id_and_round_trips(self, uow):
        added = uow.categories.add(Category('transfers', counts_toward_spend=False))

        assert added.category_id is not None
        assert uow.categories.get(added.category_id) == added
        assert added == Category('transfers', False, None, added.category_id)

    def test_name_clash_ignoring_case_raises_duplicate(self, uow):
        uow.categories.add(Category('groceries'))

        with pytest.raises(DuplicateError):
            uow.categories.add(Category('GROCERIES'))


class TestCategoryRepositoryByName:
    def test_matches_ignoring_case_including_archived(self, uow):
        added = uow.categories.add(Category('dining', archived_at=T0))

        assert uow.categories.by_name('dINING') == added
        assert uow.categories.by_name('travel') is None


class TestCategoryRepositoryList:
    def test_orders_by_name_and_hides_archived(self, uow):
        for name in ('travel', 'dining', 'groceries'):
            uow.categories.add(Category(name))
        uow.categories.add(Category('Archived', archived_at=T0))

        names = [c.name for c in uow.categories.list()]
        every = [c.name for c in uow.categories.list(include_archived=True)]

        assert names == ['dining', 'groceries', 'travel']
        assert every == ['Archived', 'dining', 'groceries', 'travel']


class TestCategoryRepositoryUpdate:
    def test_renames_and_archives(self, uow):
        added = uow.categories.add(Category('Food'))
        changed = replace(added, name='dining', archived_at=T0, counts_toward_spend=False)

        uow.categories.update(changed)

        assert uow.categories.get(added.category_id) == changed

    def test_rename_onto_another_name_raises_duplicate(self, uow):
        uow.categories.add(Category('dining'))
        food = uow.categories.add(Category('Food'))

        with pytest.raises(DuplicateError):
            uow.categories.update(replace(food, name='dining'))

    def test_changing_only_case_of_own_name_is_allowed(self, uow):
        food = uow.categories.add(Category('Food'))

        uow.categories.update(replace(food, name='FOOD'))

        assert uow.categories.get(food.category_id).name == 'FOOD'

    def test_missing_category_raises_not_found(self, uow):
        with pytest.raises(NotFoundError):
            uow.categories.update(Category('Ghost', category_id=999))


class TestBudgetRepositoryAddVersion:
    def test_assigns_an_id_and_round_trips_thresholds(self, uow):
        cat = uow.categories.add(Category('groceries'))

        added = uow.budgets.add_version(
            monthly(cat.category_id, '600', date(2026, 11, 1), thresholds=(0.5, 0.9))
        )

        assert added.budget_id is not None
        assert uow.budgets.history(cat.category_id) == [added]
        assert added.thresholds == (0.5, 0.9)

    def test_unknown_category_raises_not_found(self, uow):
        with pytest.raises(NotFoundError):
            uow.budgets.add_version(monthly(999, '600', date(2026, 11, 1)))


class TestBudgetRepositoryInEffect:
    @pytest.fixture
    def groceries(self, uow) -> int:
        return uow.categories.add(Category('groceries')).category_id

    def test_no_versions_gives_none(self, uow, groceries):
        assert uow.budgets.in_effect(groceries, NOV) is None

    def test_version_effective_on_period_start_applies(self, uow, groceries):
        added = uow.budgets.add_version(monthly(groceries, '600', date(2026, 11, 1)))

        assert uow.budgets.in_effect(groceries, NOV) == added

    def test_version_effective_mid_period_applies_from_next_period(self, uow, groceries):
        first = uow.budgets.add_version(monthly(groceries, '600', date(2026, 11, 1)))
        mid = uow.budgets.add_version(monthly(groceries, '650', date(2026, 11, 15)))

        assert uow.budgets.in_effect(groceries, NOV) == first
        assert uow.budgets.in_effect(groceries, DEC) == mid

    def test_ended_budget_gives_none(self, uow, groceries):
        uow.budgets.add_version(monthly(groceries, '600', date(2026, 10, 1)))
        uow.budgets.add_version(monthly(groceries, None, date(2026, 11, 1)))

        assert uow.budgets.in_effect(groceries, NOV) is None

    def test_later_version_wins_a_tie_on_effective_date(self, uow, groceries):
        uow.budgets.add_version(monthly(groceries, '600', date(2026, 11, 1)))
        second = uow.budgets.add_version(monthly(groceries, '700', date(2026, 11, 1)))

        assert uow.budgets.in_effect(groceries, NOV) == second

    def test_version_of_another_kind_is_returned_for_the_caller_to_judge(
        self, uow, groceries
    ):
        weekly = uow.budgets.add_version(
            Budget(groceries, PeriodKind.WEEK, Money(15000), date(2026, 10, 1))
        )

        assert uow.budgets.in_effect(groceries, NOV) == weekly


class TestBudgetRepositoryHistory:
    def test_orders_by_effective_date_then_id(self, uow):
        cat = uow.categories.add(Category('groceries')).category_id
        other = uow.categories.add(Category('dining')).category_id
        dec = uow.budgets.add_version(monthly(cat, '650', date(2026, 12, 1)))
        nov = uow.budgets.add_version(monthly(cat, '600', date(2026, 11, 1)))
        end = uow.budgets.add_version(monthly(cat, None, date(2026, 12, 1)))
        uow.budgets.add_version(monthly(other, '100', date(2026, 11, 1)))

        assert uow.budgets.history(cat) == [nov, dec, end]
