"""`sync_item` on a real SQLite database, fed recorded Plaid sandbox responses."""

from datetime import UTC, datetime, timedelta
from pathlib import Path

import pytest

from goldman.adapters.plaid_gateway import sync_page
from goldman.adapters.sqlite import SqliteDatabase, open_database
from goldman.core.errors import PlaidError
from goldman.core.models import ItemId, TransactionId
from goldman.core.money import Money
from goldman.core.periods import PeriodKind, period_containing
from goldman.core.repositories import TransactionFilter
from goldman.core.secrets import Secret
from goldman.core.sync import MUTATION_DURING_PAGINATION, LinkedItem, sync_item
from tests.fakes.clock import FixedClock
from tests.fakes.plaid import FAKE_ACCESS_TOKEN, FakePlaidGateway
from tests.helpers import FIXTURES, plaid_fixture

NOW = datetime(2026, 11, 22, 12, 0, tzinfo=UTC)
ITEM = LinkedItem(ItemId('item-1'), Secret(FAKE_ACCESS_TOKEN), 'ins_109508', 'Platypus')
RECORDED = sorted(
    (FIXTURES / 'plaid').glob('sandbox_sync_initial_*.json'),
    key=lambda p: int(p.stem.rsplit('_', 1)[1]),
)


def recorded_pages():
    return [sync_page(plaid_fixture(p.stem)) for p in RECORDED]


@pytest.fixture
def db(tmp_path: Path) -> SqliteDatabase:
    return open_database(tmp_path / 'g.db')


@pytest.fixture
def clock() -> FixedClock:
    return FixedClock(NOW)


def no_sleep(seconds: float) -> None:
    pass


def run(db, gateway, clock):
    return sync_item(db.unit_of_work, gateway, ITEM, clock, sleep=no_sleep)


def all_transactions(db, **filter_args):
    with db.unit_of_work() as uow:
        return uow.transactions.list(TransactionFilter(**filter_args))


class TestSyncRecordedSandbox:
    def test_recording_has_several_pages(self):
        assert len(RECORDED) > 1

    def test_first_sync_stores_every_transaction_once(self, db, clock):
        pages = recorded_pages()
        gateway = FakePlaidGateway()
        gateway.script_pages(FAKE_ACCESS_TOKEN, pages)

        result = run(db, gateway, clock)

        expected = {t.transaction_id for p in pages for t in p.added}
        assert result.added == len(expected)
        assert {t.transaction_id for t in all_transactions(db)} == expected
        with db.unit_of_work() as uow:
            assert uow.sync_cursors.get(ITEM.item_id).cursor == pages[-1].next_cursor

    def test_second_sync_is_idempotent(self, db, clock):
        pages = recorded_pages()
        gateway = FakePlaidGateway()
        gateway.script_pages(FAKE_ACCESS_TOKEN, pages)
        run(db, gateway, clock)
        before = all_transactions(db)
        gateway.script_pages(
            FAKE_ACCESS_TOKEN,
            [sync_page({'next_cursor': pages[-1].next_cursor, 'has_more': False})],
            start=pages[-1].next_cursor,
        )
        clock.advance(timedelta(hours=4))

        result = run(db, gateway, clock)

        assert (result.added, result.modified, result.removed) == (0, 0, 0)
        assert all_transactions(db) == before

    def test_spend_matches_plaid_amounts_with_the_sign_flipped(self, db, clock):
        pages = recorded_pages()
        gateway = FakePlaidGateway()
        gateway.script_pages(FAKE_ACCESS_TOKEN, pages)

        run(db, gateway, clock)

        plaid_total = sum(t.amount.cents for p in pages for t in p.added)
        raw_total = sum(
            round(t['amount'] * 100)
            for p in RECORDED
            for t in plaid_fixture(p.stem)['added']
        )
        assert plaid_total == -raw_total
        assert sum(t.amount.cents for t in all_transactions(db)) == plaid_total

    def test_mutation_on_page_two_restarts_from_the_original_cursor(self, db, clock):
        pages = recorded_pages()
        gateway = FakePlaidGateway()
        gateway.script_pages(FAKE_ACCESS_TOKEN, pages)
        mutation = PlaidError('changed', code=MUTATION_DURING_PAGINATION)
        gateway.script_sync(FAKE_ACCESS_TOKEN, pages[0].next_cursor, mutation, pages[1])

        result = run(db, gateway, clock)

        cursors = [c['cursor'] for c in gateway.called('sync_transactions')]
        assert cursors[:3] == [None, pages[0].next_cursor, None]
        assert result.added == len({t.transaction_id for p in pages for t in p.added})

    def test_analytics_see_the_synced_spend(self, db, clock):
        pages = recorded_pages()
        gateway = FakePlaidGateway()
        gateway.script_pages(FAKE_ACCESS_TOKEN, pages)
        run(db, gateway, clock)
        newest = max(t.period_date for t in all_transactions(db))
        month = period_containing(PeriodKind.MONTH, newest)

        spend = db.analytics().spend_by_category(month)

        in_month = [t for t in all_transactions(db) if month.contains(t.period_date)]
        assert [s.name for s in spend] == ['Unclassified']
        assert spend[0].spend == Money.sum(t.spend for t in in_month)


class TestSyncPendingThenPosted:
    def test_posted_replaces_pending_in_the_same_lineage(self, db, clock):
        gateway = FakePlaidGateway()
        pending = sync_page(plaid_fixture('sync_pending_page'))
        mixed = sync_page(plaid_fixture('sync_mixed_page'))
        gateway.script_pages(FAKE_ACCESS_TOKEN, [pending])
        run(db, gateway, clock)
        gateway.script_pages(FAKE_ACCESS_TOKEN, [mixed], start=pending.next_cursor)
        clock.advance(timedelta(days=1))

        result = run(db, gateway, clock)

        assert (result.added, result.modified, result.removed) == (2, 1, 1)
        with db.unit_of_work() as uow:
            posted = uow.transactions.get(TransactionId('txn-posted-1'))
            old = uow.transactions.get(TransactionId('txn-pending-1'))
            coffee = uow.transactions.get(TransactionId('txn-coffee-1'))
        assert posted.lineage_id == 'txn-pending-1'
        assert posted.amount == Money(-1234)
        assert old.removed_at == NOW + timedelta(days=1)
        assert coffee.amount == Money(-450)
        assert coffee.first_seen_at == NOW
        visible = {t.transaction_id for t in all_transactions(db)}
        assert visible == {'txn-posted-1', 'txn-payroll-1', 'txn-coffee-1'}
