from dataclasses import replace
from datetime import UTC, date, datetime, timedelta

import pytest

from goldman.core.errors import ItemLoginRequiredError, PlaidError
from goldman.core.models import (
    AccountId,
    Classification,
    ClassificationSource,
    ItemId,
    ItemStatus,
    SyncCursor,
    TransactionId,
)
from goldman.core.money import Money
from goldman.core.secrets import Secret
from goldman.core.sync import (
    MUTATION_DURING_PAGINATION,
    LinkedItem,
    SyncResult,
    sync_item,
    sync_items,
)
from tests.builders import account_info, plaid_txn, sync_page
from tests.fakes.clock import FixedClock
from tests.fakes.plaid import FAKE_ACCESS_TOKEN, FakeItem, FakePlaidGateway
from tests.fakes.repositories import InMemoryDatabase
from tests.helpers import add_category

NOW = datetime(2026, 11, 22, 12, 0, tzinfo=UTC)
ITEM = LinkedItem(
    item_id=ItemId('item-1'),
    access_token=Secret(FAKE_ACCESS_TOKEN),
    institution_id='ins_109508',
    institution_name='First Platypus Bank',
)


@pytest.fixture
def db() -> InMemoryDatabase:
    return InMemoryDatabase()


@pytest.fixture
def gateway() -> FakePlaidGateway:
    return FakePlaidGateway()


@pytest.fixture
def clock() -> FixedClock:
    return FixedClock(NOW)


class NoSleep:
    def __init__(self) -> None:
        self.calls: list[float] = []

    def __call__(self, seconds: float) -> None:
        self.calls.append(seconds)


def run(db, gateway, clock, item: LinkedItem = ITEM, sleep=None) -> SyncResult:
    return sync_item(db.unit_of_work, gateway, item, clock, sleep=sleep or NoSleep())


def stored(db, transaction_id: str):
    with db.unit_of_work() as uow:
        return uow.transactions.get(TransactionId(transaction_id))


def cursor(db) -> str | None:
    with db.unit_of_work() as uow:
        found = uow.sync_cursors.get(ItemId('item-1'))
    return None if found is None else found.cursor


def balance_item(gateway, *infos) -> None:
    gateway.add_item(FAKE_ACCESS_TOKEN, FakeItem('item-1', accounts=list(infos)))


def checking(current='1000.00', available='900.00', **changes):
    return account_info(
        current_balance=Money.parse(current),
        available_balance=Money.parse(available),
        **changes,
    )


def snapshots(db, account_id='acct-1'):
    with db.unit_of_work() as uow:
        return uow.balances.history(AccountId(account_id))


class TestBalances:
    def test_each_sync_stores_a_snapshot_from_accounts_get(self, db, gateway, clock):
        balance_item(gateway, checking())
        gateway.script_pages(FAKE_ACCESS_TOKEN, [sync_page()])

        run(db, gateway, clock)

        assert gateway.called('get_accounts') == [{'access_token': FAKE_ACCESS_TOKEN}]
        (snap,) = snapshots(db)
        assert snap.taken_at == NOW
        assert (snap.current, snap.available, snap.limit) == (
            Money(100000),
            Money(90000),
            None,
        )

    def test_snapshots_accumulate_even_when_nothing_changed(self, db, gateway, clock):
        balance_item(gateway, checking())
        gateway.script_pages(FAKE_ACCESS_TOKEN, [sync_page()])
        run(db, gateway, clock)
        clock.advance(timedelta(hours=1))
        gateway.script_pages(FAKE_ACCESS_TOKEN, [sync_page(next_cursor='c2')], 'cursor-1')

        run(db, gateway, clock)

        assert [s.taken_at for s in snapshots(db)] == [NOW, NOW + timedelta(hours=1)]

    def test_credit_cards_keep_what_is_owed_and_their_limit(self, db, gateway, clock):
        card = account_info(
            'acct-card',
            type='credit',
            current_balance=Money(42000),
            available_balance=Money(458000),
            credit_limit=Money(500000),
        )
        balance_item(gateway, card)
        gateway.script_pages(FAKE_ACCESS_TOKEN, [sync_page(accounts=(card,))])

        run(db, gateway, clock)

        (snap,) = snapshots(db, 'acct-card')
        assert (snap.current, snap.limit) == (Money(42000), Money(500000))

    def test_accounts_missing_from_the_sync_page_are_still_stored(
        self, db, gateway, clock
    ):
        balance_item(gateway, checking())
        gateway.script_pages(FAKE_ACCESS_TOKEN, [sync_page(accounts=())])

        run(db, gateway, clock)

        with db.unit_of_work() as uow:
            assert uow.accounts.get(AccountId('acct-1')) is not None
        assert len(snapshots(db)) == 1

    def test_retired_accounts_and_empty_balances_get_no_snapshot(
        self, db, gateway, clock
    ):
        balance_item(gateway, checking(), account_info('acct-empty'))
        gateway.script_pages(FAKE_ACCESS_TOKEN, [sync_page()])
        run(db, gateway, clock)
        with db.unit_of_work() as uow:
            uow.accounts.retire(ItemId('item-1'), NOW)
            uow.commit()
        gateway.script_pages(FAKE_ACCESS_TOKEN, [sync_page(next_cursor='c2')], 'cursor-1')

        run(db, gateway, clock)

        assert len(snapshots(db)) == 1
        assert snapshots(db, 'acct-empty') == []

    def test_a_balance_failure_does_not_fail_the_sync(self, db, gateway, clock, caplog):
        balance_item(gateway, checking())
        gateway.failures['get_accounts'] = PlaidError(
            'down', code='INTERNAL_SERVER_ERROR'
        )
        gateway.script_pages(FAKE_ACCESS_TOKEN, [sync_page(added=(plaid_txn(),))])

        result = run(db, gateway, clock)

        assert result.added == 1
        assert snapshots(db) == []
        assert 'could not read balances' in caplog.text

    def test_a_transient_balance_failure_is_retried(self, db, gateway, clock):
        balance_item(gateway, checking())
        gateway.failures['get_accounts'] = PlaidError('busy', transient=True)
        gateway.script_pages(FAKE_ACCESS_TOKEN, [sync_page()])
        sleep = NoSleep()

        run(db, gateway, clock, sleep=sleep)

        assert len(gateway.called('get_accounts')) == 3  # gave up after three tries
        assert len(sleep.calls) == 2


class TestSyncItem:
    def test_first_sync_stores_item_accounts_transactions_and_cursor(
        self, db, gateway, clock
    ):
        gateway.script_pages(
            FAKE_ACCESS_TOKEN, [sync_page(added=(plaid_txn('txn-1', spend='12.34'),))]
        )

        result = run(db, gateway, clock)

        assert result == SyncResult(
            item_id=ItemId('item-1'),
            added=1,
            modified=0,
            removed=0,
            new_transaction_ids=(TransactionId('txn-1'),),
            modified_transaction_ids=(),
        )
        with db.unit_of_work() as uow:
            item = uow.items.get(ItemId('item-1'))
            accounts = uow.accounts.list(ItemId('item-1'))
            txn = uow.transactions.get(TransactionId('txn-1'))
            saved_cursor = uow.sync_cursors.get(ItemId('item-1'))
        assert item.institution_name == 'First Platypus Bank'
        assert item.status is ItemStatus.OK
        assert [a.account_id for a in accounts] == ['acct-1']
        assert txn.amount == Money(-1234)
        assert txn.lineage_id == 'txn-1'
        assert txn.first_seen_at == NOW
        assert txn.updated_at == NOW
        assert saved_cursor == SyncCursor(ItemId('item-1'), 'cursor-1', NOW)

    def test_pages_are_followed_until_has_more_is_false(self, db, gateway, clock):
        gateway.script_pages(
            FAKE_ACCESS_TOKEN,
            [
                sync_page(added=(plaid_txn('txn-1'),), next_cursor='c1', has_more=True),
                sync_page(added=(plaid_txn('txn-2'),), next_cursor='c2', has_more=True),
                sync_page(added=(plaid_txn('txn-3'),), next_cursor='c3'),
            ],
        )

        result = run(db, gateway, clock)

        assert result.new_transaction_ids == ('txn-1', 'txn-2', 'txn-3')
        assert [c['cursor'] for c in gateway.called('sync_transactions')] == [
            None,
            'c1',
            'c2',
        ]
        assert cursor(db) == 'c3'

    def test_second_sync_starts_from_the_stored_cursor(self, db, gateway, clock):
        gateway.script_pages(
            FAKE_ACCESS_TOKEN, [sync_page(added=(plaid_txn('txn-1'),), next_cursor='c1')]
        )
        run(db, gateway, clock)
        gateway.script_pages(FAKE_ACCESS_TOKEN, [sync_page(next_cursor='c2')], start='c1')

        result = run(db, gateway, clock)

        assert (result.added, result.modified, result.removed) == (0, 0, 0)
        assert gateway.called('sync_transactions')[-1]['cursor'] == 'c1'
        assert cursor(db) == 'c2'

    def test_mutation_restarts_from_the_first_cursor_not_the_last_page(
        self, db, gateway, clock
    ):
        mutation = PlaidError('changed', code=MUTATION_DURING_PAGINATION)
        gateway.script_sync(
            FAKE_ACCESS_TOKEN,
            None,
            sync_page(added=(plaid_txn('txn-stale'),), next_cursor='c1', has_more=True),
            sync_page(added=(plaid_txn('txn-1'),), next_cursor='c1b', has_more=True),
        )
        gateway.script_sync(FAKE_ACCESS_TOKEN, 'c1', mutation)
        gateway.script_sync(FAKE_ACCESS_TOKEN, 'c1b', sync_page(next_cursor='c2'))

        result = run(db, gateway, clock)

        assert [c['cursor'] for c in gateway.called('sync_transactions')] == [
            None,
            'c1',
            None,
            'c1b',
        ]
        assert result.new_transaction_ids == ('txn-1',)
        assert stored(db, 'txn-stale') is None
        assert cursor(db) == 'c2'

    def test_too_many_mutations_raise_and_store_nothing(self, db, gateway, clock):
        mutation = PlaidError('changed', code=MUTATION_DURING_PAGINATION)
        gateway.script_sync(
            FAKE_ACCESS_TOKEN,
            None,
            sync_page(added=(plaid_txn('txn-1'),), next_cursor='c1', has_more=True),
        )
        gateway.script_sync(FAKE_ACCESS_TOKEN, 'c1', mutation)

        with pytest.raises(PlaidError) as info:
            run(db, gateway, clock)

        assert info.value.code == MUTATION_DURING_PAGINATION
        assert len(gateway.called('sync_transactions')) == 8
        assert stored(db, 'txn-1') is None
        assert cursor(db) is None

    def test_transient_error_is_retried_with_backoff(self, db, gateway, clock):
        busy = PlaidError('rate limited', code='RATE_LIMIT_EXCEEDED', transient=True)
        gateway.script_sync(
            FAKE_ACCESS_TOKEN, None, busy, busy, sync_page(added=(plaid_txn('txn-1'),))
        )
        sleep = NoSleep()

        result = run(db, gateway, clock, sleep=sleep)

        assert result.added == 1
        assert sleep.calls == [2.0, 4.0]

    def test_transient_error_three_times_raises_and_stores_nothing(
        self, db, gateway, clock
    ):
        busy = PlaidError('rate limited', code='RATE_LIMIT_EXCEEDED', transient=True)
        gateway.script_sync(FAKE_ACCESS_TOKEN, None, busy)

        with pytest.raises(PlaidError):
            run(db, gateway, clock)

        assert len(gateway.called('sync_transactions')) == 3
        with db.unit_of_work() as uow:
            assert uow.items.get(ItemId('item-1')) is None

    def test_error_on_a_later_page_stores_nothing(self, db, gateway, clock):
        gateway.script_sync(
            FAKE_ACCESS_TOKEN,
            None,
            sync_page(added=(plaid_txn('txn-1'),), next_cursor='c1', has_more=True),
        )
        gateway.script_sync(FAKE_ACCESS_TOKEN, 'c1', PlaidError('boom', code='X'))

        with pytest.raises(PlaidError):
            run(db, gateway, clock)

        assert stored(db, 'txn-1') is None
        assert cursor(db) is None

    def test_newer_cursor_stored_meanwhile_restarts_from_it(self, db, gateway, clock):
        gateway.script_pages(
            FAKE_ACCESS_TOKEN, [sync_page(added=(plaid_txn('txn-1'),), next_cursor='c1')]
        )
        gateway.script_pages(
            FAKE_ACCESS_TOKEN,
            [sync_page(added=(plaid_txn('txn-2'),), next_cursor='c2')],
            start='c1',
        )
        racing = RacingGateway(gateway, db, clock)

        result = sync_item(db.unit_of_work, racing, ITEM, clock, sleep=NoSleep())

        assert result.new_transaction_ids == ('txn-2',)
        assert cursor(db) == 'c2'

    def test_empty_next_cursor_is_not_stored(self, db, gateway, clock):
        gateway.script_pages(FAKE_ACCESS_TOKEN, [sync_page(next_cursor='')])

        run(db, gateway, clock)

        assert cursor(db) is None

    def test_login_required_status_is_cleared_by_a_good_sync(self, db, gateway, clock):
        gateway.script_pages(FAKE_ACCESS_TOKEN, [sync_page()])
        run(db, gateway, clock)
        with db.unit_of_work() as uow:
            uow.items.set_status(
                ItemId('item-1'), ItemStatus.LOGIN_REQUIRED, 'ITEM_LOGIN_REQUIRED', NOW
            )
            uow.commit()
        gateway.script_pages(FAKE_ACCESS_TOKEN, [sync_page(next_cursor='c2')], 'cursor-1')

        run(db, gateway, clock)

        with db.unit_of_work() as uow:
            item = uow.items.get(ItemId('item-1'))
        assert (item.status, item.error_code) == (ItemStatus.OK, None)

    def test_account_details_update_but_retirement_is_kept(self, db, gateway, clock):
        gateway.script_pages(FAKE_ACCESS_TOKEN, [sync_page()])
        run(db, gateway, clock)
        with db.unit_of_work() as uow:
            uow.accounts.retire(ItemId('item-1'), NOW)
            uow.commit()
        renamed = (account_info(name='Renamed Checking'),)
        gateway.script_pages(
            FAKE_ACCESS_TOKEN, [sync_page(accounts=renamed, next_cursor='c2')], 'cursor-1'
        )

        run(db, gateway, clock)

        with db.unit_of_work() as uow:
            account = uow.accounts.get(AccountId('acct-1'))
        assert account.name == 'Renamed Checking'
        assert account.retired_at == NOW


class RacingGateway:
    """Lets another sync of the same Item commit while this one is fetching."""

    def __init__(self, gateway: FakePlaidGateway, db, clock):
        self._gateway, self._db, self._clock = gateway, db, clock
        self._raced = False

    def get_accounts(self, access_token):
        return self._gateway.get_accounts(access_token)

    def sync_transactions(self, access_token, cursor):
        if not self._raced:
            self._raced = True
            sync_item(self._db.unit_of_work, self._gateway, ITEM, self._clock)
        return self._gateway.sync_transactions(access_token, cursor)


def seed(db, gateway, clock, *txns, next_cursor='c1') -> None:
    """Run a first sync that stores `txns`."""
    gateway.script_pages(
        FAKE_ACCESS_TOKEN, [sync_page(added=tuple(txns), next_cursor=next_cursor)]
    )
    run(db, gateway, clock)


def then_sync(db, gateway, clock, after='c1', **page) -> SyncResult:
    """Run a later sync whose one page is `sync_page(**page)`."""
    page.setdefault('next_cursor', f'{after}+')
    gateway.script_pages(FAKE_ACCESS_TOKEN, [sync_page(**page)], start=after)
    return run(db, gateway, clock)


class TestSyncItemPendingToPosted:
    def test_posted_joins_the_pending_lineage_and_pending_is_removed(
        self, db, gateway, clock
    ):
        seed(db, gateway, clock, plaid_txn('txn-p', pending=True, spend='20.00'))
        clock.advance(timedelta(hours=1))
        posted = plaid_txn('txn-q', spend='22.50', pending_transaction_id='txn-p')

        result = then_sync(db, gateway, clock, added=(posted,), removed=('txn-p',))

        assert (result.added, result.modified, result.removed) == (1, 0, 1)
        assert stored(db, 'txn-q').lineage_id == 'txn-p'
        assert stored(db, 'txn-q').amount == Money(-2250)
        assert stored(db, 'txn-p').removed_at == NOW + timedelta(hours=1)

    def test_pending_is_removed_even_if_plaid_does_not_remove_it(
        self, db, gateway, clock
    ):
        seed(db, gateway, clock, plaid_txn('txn-p', pending=True))
        posted = plaid_txn('txn-q', pending_transaction_id='txn-p')

        result = then_sync(db, gateway, clock, added=(posted,))

        assert result.removed == 0
        assert stored(db, 'txn-p').removed_at == NOW

    def test_lineage_follows_a_chain_back_to_its_root(self, db, gateway, clock):
        seed(db, gateway, clock, plaid_txn('txn-a', pending=True))
        then_sync(
            db,
            gateway,
            clock,
            added=(plaid_txn('txn-b', pending=True, pending_transaction_id='txn-a'),),
        )

        then_sync(
            db,
            gateway,
            clock,
            after='c1+',
            added=(plaid_txn('txn-c', pending_transaction_id='txn-b'),),
        )

        assert stored(db, 'txn-c').lineage_id == 'txn-a'

    def test_unknown_pending_id_becomes_the_lineage(self, db, gateway, clock):
        posted = plaid_txn('txn-q', pending_transaction_id='txn-never-seen')

        seed(db, gateway, clock, posted)

        assert stored(db, 'txn-q').lineage_id == 'txn-never-seen'

    def test_posted_inherits_the_pending_category(self, db, gateway, clock):
        seed(db, gateway, clock, plaid_txn('txn-p', pending=True))
        with db.unit_of_work() as uow:
            groceries = add_category(uow, 'groceries')[1]
            uow.classifications.add(
                Classification(
                    TransactionId('txn-p'),
                    groceries.transaction_category_id,
                    ClassificationSource.JEV,
                    NOW,
                    confidence=0.91,
                )
            )
            uow.commit()
        clock.advance(timedelta(minutes=5))

        then_sync(
            db,
            gateway,
            clock,
            added=(plaid_txn('txn-q', pending_transaction_id='txn-p'),),
            removed=('txn-p',),
        )

        with db.unit_of_work() as uow:
            inherited = uow.classifications.current(TransactionId('txn-q'))
        assert inherited.transaction_category_id == groceries.transaction_category_id
        assert inherited.source is ClassificationSource.INHERITED
        assert inherited.confidence == 0.91
        assert inherited.created_at == NOW + timedelta(minutes=5)

    def test_pending_waiting_for_review_passes_on_nothing(self, db, gateway, clock):
        seed(db, gateway, clock, plaid_txn('txn-p', pending=True))
        with db.unit_of_work() as uow:
            uow.classifications.add(
                Classification(
                    TransactionId('txn-p'), None, ClassificationSource.JEV, NOW
                )
            )
            uow.commit()

        then_sync(
            db,
            gateway,
            clock,
            added=(plaid_txn('txn-q', pending_transaction_id='txn-p'),),
        )

        with db.unit_of_work() as uow:
            assert uow.classifications.current(TransactionId('txn-q')) is None


class TestSyncItemModifiedAndRemoved:
    def test_modified_updates_fields_and_keeps_first_seen_and_category(
        self, db, gateway, clock
    ):
        seed(db, gateway, clock, plaid_txn('txn-1', spend='4.50', pending=True))
        with db.unit_of_work() as uow:
            coffee = add_category(uow, 'Coffee')[1]
            uow.classifications.add(
                Classification(
                    TransactionId('txn-1'),
                    coffee.transaction_category_id,
                    ClassificationSource.MANUAL,
                    NOW,
                )
            )
            uow.commit()
        clock.advance(timedelta(days=1))
        changed = plaid_txn('txn-1', spend='5.25', on=date(2026, 11, 21))

        result = then_sync(db, gateway, clock, modified=(changed,))

        txn = stored(db, 'txn-1')
        assert (result.added, result.modified) == (0, 1)
        assert result.modified_transaction_ids == ('txn-1',)
        assert txn.amount == Money(-525)
        assert txn.date == date(2026, 11, 21)
        assert txn.pending is False
        assert txn.first_seen_at == NOW
        assert txn.updated_at == NOW + timedelta(days=1)
        with db.unit_of_work() as uow:
            current = uow.classifications.current(TransactionId('txn-1'))
        assert current.transaction_category_id == coffee.transaction_category_id

    def test_modified_for_an_unknown_transaction_is_stored_as_new(
        self, db, gateway, clock
    ):
        result = then_sync(db, gateway, clock, after=None, modified=(plaid_txn('t'),))

        assert (result.added, result.modified) == (1, 0)
        assert result.new_transaction_ids == ('t',)

    def test_added_then_modified_in_one_sync_counts_once_as_new(self, db, gateway, clock):
        gateway.script_pages(
            FAKE_ACCESS_TOKEN,
            [
                sync_page(
                    added=(plaid_txn('t', spend='1.00'),), next_cursor='c1', has_more=True
                ),
                sync_page(modified=(plaid_txn('t', spend='2.00'),), next_cursor='c2'),
            ],
        )

        result = run(db, gateway, clock)

        assert (result.added, result.modified) == (1, 0)
        assert stored(db, 't').amount == Money(-200)

    def test_removed_is_a_soft_delete(self, db, gateway, clock):
        seed(db, gateway, clock, plaid_txn('txn-1'))
        clock.advance(timedelta(hours=2))

        result = then_sync(db, gateway, clock, removed=('txn-1',))

        assert result.removed == 1
        assert stored(db, 'txn-1').removed_at == NOW + timedelta(hours=2)

    def test_removing_an_unknown_transaction_is_ignored(self, db, gateway, clock):
        result = then_sync(db, gateway, clock, after=None, removed=('txn-ghost',))

        assert result.removed == 0
        assert cursor(db) == 'None+'

    def test_a_removed_transaction_stays_removed_if_plaid_modifies_it(
        self, db, gateway, clock
    ):
        seed(db, gateway, clock, plaid_txn('txn-1'))
        then_sync(db, gateway, clock, removed=('txn-1',))

        then_sync(db, gateway, clock, after='c1+', modified=(plaid_txn('txn-1'),))

        assert stored(db, 'txn-1').removed_at == NOW


class TestSyncItemReplacement:
    OLD = ItemId('item-old')

    def seed_old_item(self, db, gateway, clock):
        old = LinkedItem(ItemId('item-old'), Secret('access-sandbox-00000009-test'))
        gateway.script_pages(
            'access-sandbox-00000009-test',
            [
                sync_page(
                    accounts=(account_info('acct-old'),),
                    added=(
                        plaid_txn('old-1', 'acct-old', on=date(2026, 9, 30)),
                        plaid_txn('old-2', 'acct-old', on=date(2026, 10, 1)),
                        plaid_txn('old-3', 'acct-old', on=date(2026, 11, 5)),
                    ),
                )
            ],
        )
        run(db, gateway, clock, item=old)

    def test_old_item_is_removed_its_accounts_retired_and_overlap_hidden(
        self, db, gateway, clock
    ):
        self.seed_old_item(db, gateway, clock)
        clock.advance(timedelta(days=1))
        new = replace_item(ITEM, replaces=(self.OLD,))
        gateway.script_pages(
            FAKE_ACCESS_TOKEN,
            [
                sync_page(
                    added=(
                        plaid_txn('new-1', on=date(2026, 10, 1)),
                        plaid_txn('new-2', on=date(2026, 11, 5)),
                    )
                )
            ],
        )

        run(db, gateway, clock, item=new)

        later = NOW + timedelta(days=1)
        with db.unit_of_work() as uow:
            old = uow.items.get(self.OLD)
            old_account = uow.accounts.get(AccountId('acct-old'))
        assert old.status is ItemStatus.REMOVED
        assert old_account.retired_at == later
        assert stored(db, 'old-1').removed_at is None
        assert stored(db, 'old-2').removed_at == later
        assert stored(db, 'old-3').removed_at == later

    def test_earlier_history_on_a_later_sync_hides_more(self, db, gateway, clock):
        self.seed_old_item(db, gateway, clock)
        new = replace_item(ITEM, replaces=(self.OLD,))
        gateway.script_pages(
            FAKE_ACCESS_TOKEN,
            [sync_page(added=(plaid_txn('new-2', on=date(2026, 11, 5)),))],
        )
        run(db, gateway, clock, item=new)
        assert stored(db, 'old-2').removed_at is None
        gateway.script_pages(
            FAKE_ACCESS_TOKEN,
            [
                sync_page(
                    added=(plaid_txn('new-0', on=date(2026, 9, 1)),), next_cursor='c2'
                )
            ],
            start='cursor-1',
        )

        run(db, gateway, clock, item=new)

        assert stored(db, 'old-1').removed_at == NOW
        assert stored(db, 'old-2').removed_at == NOW

    def test_new_item_without_transactions_hides_nothing_yet(self, db, gateway, clock):
        self.seed_old_item(db, gateway, clock)
        new = replace_item(ITEM, replaces=(self.OLD,))
        gateway.script_pages(FAKE_ACCESS_TOKEN, [sync_page(next_cursor='')])

        run(db, gateway, clock, item=new)

        with db.unit_of_work() as uow:
            assert uow.items.get(self.OLD).status is ItemStatus.REMOVED
        assert stored(db, 'old-3').removed_at is None

    def test_unknown_replaced_item_is_ignored(self, db, gateway, clock):
        new = replace_item(ITEM, replaces=(ItemId('item-never-synced'),))
        gateway.script_pages(FAKE_ACCESS_TOKEN, [sync_page(added=(plaid_txn('t'),))])

        result = run(db, gateway, clock, item=new)

        assert result.added == 1


def replace_item(item: LinkedItem, **changes) -> LinkedItem:
    return replace(item, **changes)


SECOND = LinkedItem(
    ItemId('item-2'), Secret('access-sandbox-00000002-test'), institution_name='Ally'
)


class TestSyncItems:
    def test_every_item_is_synced_in_order(self, db, gateway, clock):
        gateway.script_pages(FAKE_ACCESS_TOKEN, [sync_page(added=(plaid_txn('a'),))])
        gateway.script_pages(
            'access-sandbox-00000002-test',
            [
                sync_page(
                    accounts=(account_info('acct-2'),), added=(plaid_txn('b', 'acct-2'),)
                )
            ],
        )

        outcomes = sync_items(
            db.unit_of_work, gateway, [ITEM, SECOND], clock, sleep=NoSleep()
        )

        assert [(o.item.item_id, o.result.added, o.error) for o in outcomes] == [
            ('item-1', 1, None),
            ('item-2', 1, None),
        ]
        assert all(o.ok for o in outcomes)

    def test_login_required_marks_the_item_and_moves_on(self, db, gateway, clock):
        gateway.script_sync(
            FAKE_ACCESS_TOKEN, None, ItemLoginRequiredError('Plaid says log in again')
        )
        gateway.script_pages('access-sandbox-00000002-test', [sync_page()])

        outcomes = sync_items(
            db.unit_of_work, gateway, [ITEM, SECOND], clock, sleep=NoSleep()
        )

        assert isinstance(outcomes[0].error, ItemLoginRequiredError)
        assert outcomes[0].result is None
        assert not outcomes[0].ok
        assert outcomes[1].ok
        with db.unit_of_work() as uow:
            item = uow.items.get(ItemId('item-1'))
        assert item.status is ItemStatus.LOGIN_REQUIRED
        assert item.error_code == 'ITEM_LOGIN_REQUIRED'
        assert item.institution_name == 'First Platypus Bank'
        assert item.updated_at == NOW

    def test_login_required_on_a_known_item_keeps_its_details(self, db, gateway, clock):
        gateway.script_pages(FAKE_ACCESS_TOKEN, [sync_page()])
        sync_items(db.unit_of_work, gateway, [ITEM], clock, sleep=NoSleep())
        gateway.script_sync(FAKE_ACCESS_TOKEN, 'cursor-1', ItemLoginRequiredError('x'))
        clock.advance(timedelta(hours=4))

        sync_items(db.unit_of_work, gateway, [ITEM], clock, sleep=NoSleep())

        with db.unit_of_work() as uow:
            item = uow.items.get(ItemId('item-1'))
            saved = uow.sync_cursors.get(ItemId('item-1'))
        assert item.status is ItemStatus.LOGIN_REQUIRED
        assert item.updated_at == NOW + timedelta(hours=4)
        assert saved.cursor == 'cursor-1'

    def test_other_plaid_errors_are_reported_and_the_rest_still_sync(
        self, db, gateway, clock
    ):
        broken = PlaidError(
            'Plaid transactions/sync failed (ITEM_NOT_FOUND)', code='ITEM_NOT_FOUND'
        )
        gateway.script_sync(FAKE_ACCESS_TOKEN, None, broken)
        gateway.script_pages('access-sandbox-00000002-test', [sync_page()])

        outcomes = sync_items(
            db.unit_of_work, gateway, [ITEM, SECOND], clock, sleep=NoSleep()
        )

        assert outcomes[0].error is broken
        assert outcomes[1].ok
        with db.unit_of_work() as uow:
            assert uow.items.get(ItemId('item-1')) is None
