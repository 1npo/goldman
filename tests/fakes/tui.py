"""Fixed data and a ready `TuiService` for TUI tests."""

from datetime import UTC, date, datetime, timedelta

from goldman.app.tui.service import TuiService
from goldman.core.models import (
    BalanceSnapshot,
    Budget,
    Classification,
    ClassificationSource,
    SyncCursor,
)
from goldman.core.money import Money
from goldman.core.periods import PeriodKind
from tests import builders
from tests.fakes.clock import FixedClock
from tests.fakes.repositories import InMemoryDatabase
from tests.helpers import add_category

NOW = datetime(2026, 11, 22, 12, 0, tzinfo=UTC)


def seeded() -> tuple[InMemoryDatabase, FixedClock]:
    """groceries ($400 cap, $120 spent), dining ($100 cap, $108.50 spent), two
    uncategorized transactions, and one Item that needs a login. Checking holds
    $2,500 and the card owes $430 (both read today and two days ago); Savings was
    never read."""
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
        uow.accounts.upsert(
            builders.account(
                'acct-2', 'item-2', name='Card', type='credit', subtype='credit card'
            )
        )
        groceries, groceries_txn = add_category(uow, 'groceries')
        dining, dining_txn = add_category(uow, 'dining')
        add_category(uow, 'travel')
        uow.budgets.add_version(
            Budget(
                groceries.category_id, PeriodKind.MONTH, Money(40000), date(2026, 1, 1)
            )
        )
        uow.budgets.add_version(
            Budget(dining.category_id, PeriodKind.MONTH, Money(10000), date(2026, 1, 1))
        )
        rows = [
            ('t1', 'acct-1', '80.00', date(2026, 11, 3), "Trader Joe's", groceries_txn),
            ('t2', 'acct-1', '40.00', date(2026, 11, 9), 'Whole Foods', groceries_txn),
            ('t3', 'acct-2', '108.50', date(2026, 11, 12), 'Blue Bottle', dining_txn),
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
                        tid,
                        category.transaction_category_id,
                        ClassificationSource.RULE,
                        NOW,
                        1.0,
                    )
                )
        uow.accounts.upsert(builders.account('acct-3', name='Savings', subtype='savings'))
        for days_ago, checking, card in ((2, 240000, 50000), (0, 250000, 43000)):
            when = NOW - timedelta(days=days_ago)
            uow.balances.add(
                BalanceSnapshot('acct-1', when, Money(checking), Money(checking - 10000))
            )
            uow.balances.add(
                BalanceSnapshot(
                    'acct-2', when, Money(card), Money(500000 - card), Money(500000)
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
