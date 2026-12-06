"""Budget categories and effective-dated budgets: the logic behind `goldman budget`.

A budget category groups spend; transactions reach it through their transaction
category (see `transaction_categories`).

Every function takes the unit of work (or analytics repository) to use, and the
dates it needs, so nothing here reads the clock. A budget's history is its rows: a
version applies from its `effective_from`, and a version that starts mid-period takes
effect from the next period (see `BudgetRepository.in_effect`).
"""

from dataclasses import replace
from datetime import date, datetime

from goldman.core.errors import BudgetError
from goldman.core.models import Budget, BudgetStatus, Category, TransactionCategory
from goldman.core.money import Money
from goldman.core.periods import MONDAY, PeriodKind, next_period, period_containing
from goldman.core.repositories import AnalyticsRepository, UnitOfWork
from goldman.core.transaction_categories import init_transaction_categories

DEFAULT_CATEGORIES: tuple[tuple[str, bool], ...] = (
    ('groceries', True),
    ('dining', True),
    ('transport', True),
    ('shopping', True),
    ('utilities', True),
    ('housing', True),
    ('health', True),
    ('entertainment', True),
    ('travel', True),
    ('subscriptions', True),
    ('income', False),
    ('transfers', False),
    ('credit-card-payments', False),
    ('uncategorized', True),
)
"""`(name, counts_toward_spend)` for `goldman budget init`."""


def _find(uow: UnitOfWork, name: str) -> Category:
    category = uow.categories.by_name(name.strip())
    if category is None:
        raise BudgetError(f'No category named "{name}"')
    return category


def _id(category: Category) -> int:
    assert category.category_id is not None
    return category.category_id


def _latest(uow: UnitOfWork, category: Category) -> Budget | None:
    """The newest version of the category's budget, or None if it has none or ended."""
    history = uow.budgets.history(_id(category))
    if not history or history[-1].cap is None:
        return None
    return history[-1]


def init_categories(
    uow: UnitOfWork, *, with_transaction_categories: bool = False
) -> list[Category]:
    """Create the default budget categories that don't exist yet; return them.

    `with_transaction_categories` also gives every budget category without one a
    transaction category of the same name."""
    created = []
    for name, counts in DEFAULT_CATEGORIES:
        if uow.categories.by_name(name) is None:
            created.append(add_category(uow, name, counts_toward_spend=counts))
    if with_transaction_categories:
        init_transaction_categories(uow)
    return created


def add_category(
    uow: UnitOfWork,
    name: str,
    *,
    counts_toward_spend: bool = True,
    with_transaction_category: bool = False,
) -> Category:
    """Add a budget category. `with_transaction_category` also adds a transaction
    category of the same name under it, unless one by that name exists.
    `DuplicateError` if the name is taken (ignoring case)."""
    category = uow.categories.add(
        Category(name.strip(), counts_toward_spend=counts_toward_spend)
    )
    if (
        with_transaction_category
        and uow.transaction_categories.by_name(category.name) is None
    ):
        assert category.category_id is not None
        uow.transaction_categories.add(
            TransactionCategory(category.name, category.category_id)
        )
    return category


def rename_category(uow: UnitOfWork, old: str, new: str) -> Category:
    category = replace(_find(uow, old), name=new.strip())
    uow.categories.update(category)
    return category


def archive_category(
    uow: UnitOfWork,
    name: str,
    *,
    at: datetime,
    today: date,
    force: bool = False,
    week_start: int = MONDAY,
) -> Category:
    """Archive a category. Refuses while it has a budget, unless `force`, which first
    ends the budget from the start of the current period (or from its newest
    version's date, if that is later)."""
    category = _find(uow, name)
    if category.archived_at is not None:
        raise BudgetError(f'Category "{category.name}" is already archived')
    members = uow.transaction_categories.list_for_budget(_id(category))
    if members:
        names = ', '.join(t.name for t in members)
        raise BudgetError(
            f'Category "{category.name}" still has transaction categories ({names}); '
            'assign them to another category or archive them first'
        )
    budget = _latest(uow, category)
    if budget is not None:
        if not force:
            raise BudgetError(
                f'Category "{category.name}" has a budget; end it first or use --force'
            )
        current = period_containing(budget.period_kind, today, week_start)
        start = max(current.start, budget.effective_from)
        uow.budgets.add_version(
            Budget(_id(category), budget.period_kind, None, start, budget.thresholds)
        )
    archived = replace(category, archived_at=at)
    uow.categories.update(archived)
    return archived


def set_budget(
    uow: UnitOfWork,
    name: str,
    kind: PeriodKind,
    cap: Money,
    *,
    today: date,
    effective: date | None = None,
    now: bool = False,
    thresholds: tuple[float, ...] | None = None,
    week_start: int = MONDAY,
) -> Budget:
    """Add a budget version. It takes effect on `effective`, or with `now` from the
    start of the current period, or by default from the start of the next one."""
    if effective is not None and now:
        raise BudgetError('Give either an effective date or --now, not both')
    category = _find(uow, name)
    if category.archived_at is not None:
        raise BudgetError(f'Category "{category.name}" is archived')
    if cap.cents <= 0:
        raise BudgetError('A budget cap must be positive')
    if effective is None:
        current = period_containing(kind, today, week_start)
        effective = current.start if now else next_period(current).start
    return uow.budgets.add_version(
        Budget(_id(category), kind, cap, effective, thresholds)
    )


def end_budget(
    uow: UnitOfWork,
    name: str,
    *,
    today: date,
    effective: date | None = None,
    week_start: int = MONDAY,
) -> Budget:
    """End the category's budget on `effective`, by default at the start of the next
    period of the budget's kind."""
    category = _find(uow, name)
    budget = _latest(uow, category)
    if budget is None:
        raise BudgetError(f'Category "{category.name}" has no budget')
    if effective is None:
        current = period_containing(budget.period_kind, today, week_start)
        effective = next_period(current).start
    return uow.budgets.add_version(
        Budget(_id(category), budget.period_kind, None, effective, budget.thresholds)
    )


def current_budgets(uow: UnitOfWork, today: date) -> list[tuple[Category, Budget]]:
    """Each non-archived category's budget version in effect on `today`, by name."""
    current = []
    for category in uow.categories.list():
        in_effect = [
            b for b in uow.budgets.history(_id(category)) if b.effective_from <= today
        ]
        if in_effect and in_effect[-1].cap is not None:
            current.append((category, in_effect[-1]))
    return current


def budget_history(uow: UnitOfWork, name: str) -> list[Budget]:
    """Every version of the category's budget, oldest first."""
    return uow.budgets.history(_id(_find(uow, name)))


def budget_status(
    analytics: AnalyticsRepository,
    kind: PeriodKind,
    day: date,
    week_start: int = MONDAY,
) -> list[BudgetStatus]:
    """Cap, spend, and remaining for each budget of `kind` in the period holding `day`."""
    return analytics.budget_status(period_containing(kind, day, week_start))
