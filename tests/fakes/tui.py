"""Fixed data and a ready `TuiService` for TUI tests."""

from datetime import UTC, date, datetime

from goldman.app.tui.service import TuiService
from goldman.core.models import (
    Budget,
    Category,
    Classification,
    ClassificationSource,
    SyncCursor,
)
from goldman.core.money import Money
from goldman.core.periods import PeriodKind
from tests import builders
from tests.fakes.clock import FixedClock
from tests.fakes.repositories import InMemoryDatabase

NOW = datetime(2026, 11, 22, 12, 0, tzinfo=UTC)


def seeded() -> tuple[InMemoryDatabase, FixedClock]:
    """groceries ($400 cap, $120 spent), dining ($100 cap, $108.50 spent), two
    uncategorized transactions, and one Item that needs a login."""
    db = InMemoryDatabase()
    clock = FixedClock(NOW)
    with db.unit_of_work() as uow:
        uow.items.upsert(builders.item('item-1'))
        uow.items.upsert(
            builders.item(
                'item-2', institution_name='Second Bank', status=_login_required()
            )
        )
        uow.accounts.upsert(builders.account('acct-1', name='Checking'))
        uow.accounts.upsert(builders.account('acct-2', 'item-2', name='Card'))
        groceries = uow.categories.add(Category('groceries'))
        dining = uow.categories.add(Category('dining'))
        uow.categories.add(Category('travel'))
        uow.budgets.add_version(
            Budget(
                groceries.category_id, PeriodKind.MONTH, Money(40000), date(2026, 1, 1)
            )
        )
        uow.budgets.add_version(
            Budget(dining.category_id, PeriodKind.MONTH, Money(10000), date(2026, 1, 1))
        )
        rows = [
            ('t1', 'acct-1', '80.00', date(2026, 11, 3), "Trader Joe's", groceries),
            ('t2', 'acct-1', '40.00', date(2026, 11, 9), 'Whole Foods', groceries),
            ('t3', 'acct-2', '108.50', date(2026, 11, 12), 'Blue Bottle', dining),
            ('t4', 'acct-2', '19.99', date(2026, 11, 15), 'Mystery Shop', None),
            ('t5', 'acct-1', '5.25', date(2026, 11, 18), 'Corner Deli', None),
        ]
        for tid, acct, spend, day, merchant, category in rows:
            uow.transactions.upsert(
                builders.transaction(
                    tid, acct, spend=spend, on=day, merchant_name=merchant, name=merchant
                )
            )
            if category is not None:
                uow.classifications.add(
                    Classification(
                        tid, category.category_id, ClassificationSource.RULE, NOW, 1.0
                    )
                )
        uow.sync_cursors.set(SyncCursor('item-1', 'c', NOW))
        uow.commit()
    return db, clock


def _login_required():
    from goldman.core.models import ItemStatus

    return ItemStatus.LOGIN_REQUIRED


def seeded_service(**kwargs) -> tuple[TuiService, InMemoryDatabase]:
    db, clock = seeded()
    return TuiService(db, clock, environment='sandbox', **kwargs), db
