from dataclasses import replace
from datetime import UTC, date, datetime

import pytest

from goldman.core.budgets import (
    DEFAULT_CATEGORIES,
    add_category,
    archive_category,
    budget_history,
    budget_status,
    current_budgets,
    end_budget,
    init_categories,
    rename_category,
    set_budget,
)
from goldman.core.errors import BudgetError, DuplicateError
from goldman.core.models import TransactionCategory
from goldman.core.money import Money
from goldman.core.periods import PeriodKind
from tests.fakes.repositories import InMemoryDatabase

D = date.fromisoformat
TODAY = D('2026-11-22')
NOW = datetime(2026, 11, 22, 12, 0, tzinfo=UTC)
MONTH = PeriodKind.MONTH


@pytest.fixture
def db() -> InMemoryDatabase:
    return InMemoryDatabase()


def archive_members(uow, name):
    """Archive the transaction categories `add_category` made, so the budget category
    can be archived."""
    parent = uow.categories.by_name(name)
    for t in uow.transaction_categories.list_for_budget(parent.category_id):
        uow.transaction_categories.update(replace(t, archived_at=NOW))


def set_groceries(db, cap='600', **kwargs):
    with db.unit_of_work() as uow:
        if uow.categories.by_name('groceries') is None:
            add_category(uow, 'groceries')
        budget = set_budget(
            uow, 'groceries', MONTH, Money.parse(cap), today=TODAY, **kwargs
        )
        uow.commit()
    return budget


class TestInitCategories:
    def test_creates_the_default_set_and_returns_it(self, db):
        with db.unit_of_work() as uow:
            created = init_categories(uow)
            uow.commit()

        assert [c.name for c in created] == [name for name, _ in DEFAULT_CATEGORIES]
        assert len(created) == 14

    def test_income_transfers_and_card_payments_do_not_count_toward_spend(self, db):
        with db.unit_of_work() as uow:
            init_categories(uow)
            non_spend = sorted(
                c.name for c in uow.categories.list() if not c.counts_toward_spend
            )

        assert non_spend == ['credit-card-payments', 'income', 'transfers']

    def test_second_run_creates_nothing(self, db):
        with db.unit_of_work() as uow:
            init_categories(uow)
            uow.commit()

        with db.unit_of_work() as uow:
            created = init_categories(uow)

        assert created == []

    def test_existing_category_is_kept_as_is(self, db):
        with db.unit_of_work() as uow:
            add_category(uow, 'dining', counts_toward_spend=False)
            created = init_categories(uow)
            dining = uow.categories.by_name('dining')

        assert len(created) == 13
        assert dining.name == 'dining'
        assert dining.counts_toward_spend is False


class TestInitCreatesTransactionCategories:
    def test_none_by_default(self, db):
        with db.unit_of_work() as uow:
            init_categories(uow)

            assert uow.transaction_categories.list() == []

    def test_each_default_category_gets_one_of_its_name_when_asked(self, db):
        with db.unit_of_work() as uow:
            init_categories(uow, with_transaction_categories=True)

            for budget in uow.categories.list():
                twin = uow.transaction_categories.by_name(budget.name)
                assert twin.budget_category_id == budget.category_id


class TestAddCategory:
    def test_returns_the_stored_category(self, db):
        with db.unit_of_work() as uow:
            category = add_category(uow, '  Pets ', counts_toward_spend=False)

        assert category.name == 'Pets'
        assert category.counts_toward_spend is False
        assert category.category_id is not None

    def test_duplicate_name_ignoring_case_raises(self, db):
        with db.unit_of_work() as uow:
            add_category(uow, 'Pets')

            with pytest.raises(DuplicateError):
                add_category(uow, 'pets')

    def test_creates_no_transaction_category_by_default(self, db):
        with db.unit_of_work() as uow:
            add_category(uow, 'Pets')

            assert uow.transaction_categories.by_name('pets') is None

    def test_creates_a_transaction_category_of_the_same_name_when_asked(self, db):
        with db.unit_of_work() as uow:
            category = add_category(uow, 'Pets', with_transaction_category=True)
            twin = uow.transaction_categories.by_name('pets')

        assert twin.budget_category_id == category.category_id

    def test_keeps_an_existing_transaction_category_of_that_name(self, db):
        with db.unit_of_work() as uow:
            parent = add_category(uow, 'bills')
            uow.transaction_categories.add(
                TransactionCategory('Pets', parent.category_id)
            )

            pets = add_category(uow, 'Pets', with_transaction_category=True)

            owner = uow.transaction_categories.by_name('pets').budget_category_id
            assert owner == parent.category_id != pets.category_id


class TestRenameCategory:
    def test_renames_and_keeps_the_id(self, db):
        with db.unit_of_work() as uow:
            before = add_category(uow, 'Pets')

            after = rename_category(uow, 'pets', 'Animals')

        assert after.category_id == before.category_id
        assert after.name == 'Animals'

    def test_unknown_category_raises_budget_error(self, db):
        with (
            db.unit_of_work() as uow,
            pytest.raises(BudgetError, match='No category named "Nope"'),
        ):
            rename_category(uow, 'Nope', 'Other')

    def test_name_taken_raises_duplicate_error(self, db):
        with db.unit_of_work() as uow:
            add_category(uow, 'Pets')
            add_category(uow, 'Animals')

            with pytest.raises(DuplicateError):
                rename_category(uow, 'Pets', 'animals')


class TestArchiveCategory:
    def test_archives_a_category_without_a_budget(self, db):
        with db.unit_of_work() as uow:
            add_category(uow, 'Pets')
            archive_members(uow, 'Pets')

            archived = archive_category(uow, 'Pets', at=NOW, today=TODAY)

        assert archived.archived_at == NOW

    def test_refuses_while_a_budget_exists(self, db):
        set_groceries(db)

        with db.unit_of_work() as uow:
            archive_members(uow, 'groceries')
            with pytest.raises(BudgetError, match='has a budget'):
                archive_category(uow, 'groceries', at=NOW, today=TODAY)

    def test_force_ends_the_budget_from_the_current_period_then_archives(self, db):
        set_groceries(db, now=True)

        with db.unit_of_work() as uow:
            archive_members(uow, 'groceries')
            archive_category(uow, 'groceries', at=NOW, today=TODAY, force=True)
            history = budget_history(uow, 'groceries')

        assert history[-1].cap is None
        assert history[-1].effective_from == D('2026-11-01')

    def test_force_with_a_future_version_ends_it_from_that_version(self, db):
        set_groceries(db)

        with db.unit_of_work() as uow:
            archive_members(uow, 'groceries')
            archive_category(uow, 'groceries', at=NOW, today=TODAY, force=True)
            history = budget_history(uow, 'groceries')
            current = current_budgets(uow, D('2026-12-05'))

        assert history[-1].effective_from == D('2026-12-01')
        assert current == []

    def test_already_archived_category_raises(self, db):
        with db.unit_of_work() as uow:
            add_category(uow, 'Pets')
            archive_members(uow, 'Pets')
            archive_category(uow, 'Pets', at=NOW, today=TODAY)

            with pytest.raises(BudgetError, match='already archived'):
                archive_category(uow, 'Pets', at=NOW, today=TODAY)

    def test_refuses_while_it_has_transaction_categories(self, db):
        with db.unit_of_work() as uow:
            add_category(uow, 'utilities')
            parent = add_category(uow, 'bills')
            uow.transaction_categories.add(
                TransactionCategory('utility-gas', parent.category_id)
            )
            archive_members(uow, 'bills')
            uow.transaction_categories.add(
                TransactionCategory('utility-gas2', parent.category_id)
            )

            with pytest.raises(BudgetError, match='utility-gas2'):
                archive_category(uow, 'bills', at=NOW, today=TODAY)

    def test_allowed_once_its_transaction_categories_are_reassigned(self, db):
        with db.unit_of_work() as uow:
            add_category(uow, 'utilities')
            pets = add_category(uow, 'pets')
            uow.transaction_categories.add(TransactionCategory('vet', pets.category_id))
            for t in uow.transaction_categories.list_for_budget(pets.category_id):
                uow.transaction_categories.update(
                    replace(
                        t,
                        budget_category_id=uow.categories.by_name(
                            'utilities'
                        ).category_id,
                    )
                )

            archived = archive_category(uow, 'pets', at=NOW, today=TODAY)

        assert archived.archived_at == NOW


class TestSetBudget:
    def test_default_effective_date_is_the_next_period_start(self, db):
        budget = set_groceries(db)

        assert budget.effective_from == D('2026-12-01')
        assert budget.cap == Money(60000)
        assert budget.period_kind is MONTH

    def test_now_uses_the_current_period_start(self, db):
        budget = set_groceries(db, now=True)

        assert budget.effective_from == D('2026-11-01')

    def test_explicit_effective_date_is_kept(self, db):
        budget = set_groceries(db, effective=D('2026-12-15'))

        assert budget.effective_from == D('2026-12-15')

    def test_effective_and_now_together_raise(self, db):
        with db.unit_of_work() as uow:
            add_category(uow, 'groceries')

            with pytest.raises(BudgetError, match='either'):
                set_budget(
                    uow, 'groceries', MONTH, Money(100), today=TODAY,
                    effective=D('2026-12-01'), now=True,
                )  # fmt: skip

    def test_thresholds_are_stored(self, db):
        budget = set_groceries(db, thresholds=(0.5, 1.0))

        assert budget.thresholds == (0.5, 1.0)

    def test_week_budget_next_period_follows_week_start(self, db):
        with db.unit_of_work() as uow:
            add_category(uow, 'groceries')

            budget = set_budget(
                uow, 'groceries', PeriodKind.WEEK, Money(100), today=TODAY, week_start=6
            )

        assert budget.effective_from == D('2026-11-29')

    def test_unknown_category_raises_budget_error(self, db):
        with (
            db.unit_of_work() as uow,
            pytest.raises(BudgetError, match='No category named "Nope"'),
        ):
            set_budget(uow, 'Nope', MONTH, Money(100), today=TODAY)

    def test_archived_category_raises_budget_error(self, db):
        with db.unit_of_work() as uow:
            add_category(uow, 'Pets')
            archive_members(uow, 'Pets')
            archive_category(uow, 'Pets', at=NOW, today=TODAY)

            with pytest.raises(BudgetError, match='archived'):
                set_budget(uow, 'Pets', MONTH, Money(100), today=TODAY)

    def test_non_positive_cap_raises_budget_error(self, db):
        with db.unit_of_work() as uow:
            add_category(uow, 'Pets')

            with pytest.raises(BudgetError, match='positive'):
                set_budget(uow, 'Pets', MONTH, Money(0), today=TODAY)


class TestEndBudget:
    def test_default_ends_at_the_next_period_start(self, db):
        set_groceries(db, now=True)

        with db.unit_of_work() as uow:
            ended = end_budget(uow, 'groceries', today=TODAY)

        assert ended.cap is None
        assert ended.effective_from == D('2026-12-01')

    def test_explicit_effective_date_is_kept(self, db):
        set_groceries(db, now=True)

        with db.unit_of_work() as uow:
            ended = end_budget(uow, 'groceries', today=TODAY, effective=D('2027-01-01'))

        assert ended.effective_from == D('2027-01-01')

    def test_category_without_a_budget_raises(self, db):
        with db.unit_of_work() as uow:
            add_category(uow, 'Pets')

            with pytest.raises(BudgetError, match='has no budget'):
                end_budget(uow, 'Pets', today=TODAY)

    def test_already_ended_budget_raises(self, db):
        set_groceries(db, now=True)
        with db.unit_of_work() as uow:
            end_budget(uow, 'groceries', today=TODAY)
            uow.commit()

        with db.unit_of_work() as uow, pytest.raises(BudgetError, match='has no budget'):
            end_budget(uow, 'groceries', today=TODAY)


class TestCurrentBudgets:
    def test_lists_the_version_in_effect_today_by_category_name(self, db):
        set_groceries(db, now=True)
        set_groceries(db, cap='650', effective=D('2026-12-01'))
        with db.unit_of_work() as uow:
            add_category(uow, 'dining')
            set_budget(uow, 'dining', MONTH, Money(20000), today=TODAY, now=True)
            uow.commit()

        with db.unit_of_work() as uow:
            current = current_budgets(uow, TODAY)

        assert [(c.name, b.cap) for c, b in current] == [
            ('dining', Money(20000)),
            ('groceries', Money(60000)),
        ]

    def test_future_only_budget_is_not_current(self, db):
        set_groceries(db)

        with db.unit_of_work() as uow:
            current = current_budgets(uow, TODAY)

        assert current == []

    def test_ended_budget_is_not_current(self, db):
        set_groceries(db, now=True)
        with db.unit_of_work() as uow:
            end_budget(uow, 'groceries', today=TODAY, effective=D('2026-11-15'))
            uow.commit()

        with db.unit_of_work() as uow:
            current = current_budgets(uow, TODAY)

        assert current == []


class TestBudgetHistory:
    def test_returns_versions_oldest_first(self, db):
        set_groceries(db, now=True)
        set_groceries(db, cap='650', effective=D('2026-12-01'))

        with db.unit_of_work() as uow:
            history = budget_history(uow, 'groceries')

        assert [(b.effective_from, b.cap) for b in history] == [
            (D('2026-11-01'), Money(60000)),
            (D('2026-12-01'), Money(65000)),
        ]

    def test_unknown_category_raises(self, db):
        with db.unit_of_work() as uow, pytest.raises(BudgetError):
            budget_history(uow, 'Nope')


class TestBudgetStatus:
    def test_zero_spend_leaves_the_whole_cap(self, db):
        set_groceries(db, now=True)

        status = budget_status(db.analytics(), MONTH, TODAY)

        assert [(s.category.name, s.spent, s.remaining, s.fraction) for s in status] == [
            ('groceries', Money(0), Money(60000), 0.0)
        ]

    def test_effective_on_the_15th_applies_from_the_next_month(self, db):
        set_groceries(db, effective=D('2026-11-15'))

        november = budget_status(db.analytics(), MONTH, D('2026-11-20'))
        december = budget_status(db.analytics(), MONTH, D('2026-12-02'))

        assert november == []
        assert [s.category.name for s in december] == ['groceries']

    def test_other_period_kinds_are_not_shown(self, db):
        set_groceries(db, now=True)

        status = budget_status(db.analytics(), PeriodKind.WEEK, TODAY)

        assert status == []
