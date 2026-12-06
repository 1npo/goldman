"""Transaction categories: the fine-grained level the classifier and rules choose from.

A transaction category (`utility-electric`) belongs to one budget category
(`utilities`). Budgets, alerts, and spend reports use the budget category; the
classifier, the rules, and the review queue use the transaction category. The logic
behind `goldman txn-category`; every function takes the unit of work to use.
"""

from dataclasses import replace
from datetime import datetime

from goldman.core.errors import BudgetError, NotFoundError
from goldman.core.models import Category, TransactionCategory
from goldman.core.repositories import UnitOfWork

__all__ = [
    'add_transaction_category',
    'archive_transaction_category',
    'assign_transaction_category',
    'budget_categories_by_transaction_category',
    'describe_transaction_category',
    'find_active',
    'init_transaction_categories',
    'rename_transaction_category',
]


def _find(uow: UnitOfWork, name: str) -> TransactionCategory:
    found = uow.transaction_categories.by_name(name.strip())
    if found is None:
        raise NotFoundError(f'No transaction category named "{name}"')
    return found


def find_active(uow: UnitOfWork, name: str) -> TransactionCategory:
    """The named transaction category. `NotFoundError` if it doesn't exist or is
    archived."""
    found = uow.transaction_categories.by_name(name.strip())
    if found is None or found.archived_at is not None:
        raise NotFoundError(f'No transaction category named "{name}"')
    return found


def _budget_category(uow: UnitOfWork, name: str) -> Category:
    found = uow.categories.by_name(name.strip())
    if found is None:
        raise BudgetError(f'No budget category named "{name}"')
    if found.archived_at is not None:
        raise BudgetError(f'Budget category "{found.name}" is archived')
    return found


def init_transaction_categories(uow: UnitOfWork) -> list[TransactionCategory]:
    """Give each budget category that has no transaction category of its name one,
    assigned to it; return the new ones. Safe to run again."""
    created = []
    for category in uow.categories.list():
        if uow.transaction_categories.by_name(category.name) is None:
            assert category.category_id is not None
            created.append(
                uow.transaction_categories.add(
                    TransactionCategory(category.name, category.category_id)
                )
            )
    return created


def add_transaction_category(
    uow: UnitOfWork, name: str, budget_category: str, *, description: str | None = None
) -> TransactionCategory:
    """Add a transaction category under a budget category. `BudgetError` if the
    budget category is missing or archived; `DuplicateError` if the name is taken."""
    parent = _budget_category(uow, budget_category)
    assert parent.category_id is not None
    return uow.transaction_categories.add(
        TransactionCategory(
            name.strip(),
            parent.category_id,
            description=(description or '').strip() or None,
        )
    )


def rename_transaction_category(
    uow: UnitOfWork, old: str, new: str
) -> TransactionCategory:
    category = replace(_find(uow, old), name=new.strip())
    uow.transaction_categories.update(category)
    return category


def assign_transaction_category(
    uow: UnitOfWork, name: str, budget_category: str
) -> TransactionCategory:
    """Move a transaction category to another budget category. Its past
    transactions move with it: spend is always counted under the current assignment."""
    parent = _budget_category(uow, budget_category)
    assert parent.category_id is not None
    category = replace(_find(uow, name), budget_category_id=parent.category_id)
    uow.transaction_categories.update(category)
    return category


def describe_transaction_category(
    uow: UnitOfWork, name: str, description: str | None
) -> TransactionCategory:
    """Set the hint the classifier reads (blank clears it)."""
    category = replace(_find(uow, name), description=(description or '').strip() or None)
    uow.transaction_categories.update(category)
    return category


def archive_transaction_category(
    uow: UnitOfWork, name: str, *, at: datetime
) -> TransactionCategory:
    """Archive a transaction category: it is no longer offered to the classifier or
    for new choices; transactions already in it keep it. Refused while an enabled rule
    sends transactions to it."""
    category = _find(uow, name)
    if category.archived_at is not None:
        raise BudgetError(f'Transaction category "{category.name}" is already archived')
    rules = [
        r
        for r in uow.rules.list()
        if r.transaction_category_id == category.transaction_category_id
    ]
    if rules:
        ids = ', '.join(str(r.rule_id) for r in rules)
        raise BudgetError(
            f'Transaction category "{category.name}" is used by rule {ids}; '
            'disable the rule first'
        )
    archived = replace(category, archived_at=at)
    uow.transaction_categories.update(archived)
    return archived


def budget_categories_by_transaction_category(
    uow: UnitOfWork,
) -> dict[int, Category]:
    """Each transaction category's id (archived ones too) to its budget category,
    for turning a classification into what budgets and reports count."""
    budget = {c.category_id: c for c in uow.categories.list(include_archived=True)}
    return {
        t.transaction_category_id: budget[t.budget_category_id]
        for t in uow.transaction_categories.list(include_archived=True)
        if t.transaction_category_id is not None and t.budget_category_id in budget
    }
