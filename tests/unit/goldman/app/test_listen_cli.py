import logging
from datetime import UTC, datetime

import pytest

from goldman.adapters.email import item_status_key
from goldman.adapters.token_store import TokenEntry, TokenStore
from goldman.app import container, listen_cli
from goldman.app.config import Config, load_config
from goldman.app.listen import SyncOutcome
from goldman.app.listen_cli import GoldmanListenHandler
from goldman.core.errors import (
    GoldmanError,
    ItemLoginRequiredError,
    NotifierError,
    PlaidError,
    SecretError,
)
from goldman.core.models import ItemId, ItemStatus, SentStatus
from goldman.core.secrets import Secret
from goldman.core.sync import SyncResult
from goldman.core.webhooks import SetItemStatus, Webhook
from tests import builders
from tests.builders import plaid_txn, sync_page
from tests.fakes.clock import FixedClock
from tests.fakes.notifier import FakeNotifier
from tests.fakes.plaid import FakePlaidGateway, fake_access_token
from tests.fakes.repositories import InMemoryDatabase
from tests.fakes.token_backend import fake_token_store

NOW = datetime(2026, 11, 22, 12, 0, tzinfo=UTC)
TOKEN = fake_access_token(1)
ITEM = ItemId('item-1')
LOGIN_REQUIRED = SetItemStatus(ItemStatus.LOGIN_REQUIRED, 'ITEM_LOGIN_REQUIRED')


@pytest.fixture
def config(tmp_path) -> Config:
    path = tmp_path / 'config.toml'
    path.write_text('')
    return load_config(path, {'HOME': str(tmp_path), 'TZ': 'UTC'})


@pytest.fixture
def db() -> InMemoryDatabase:
    return InMemoryDatabase()


@pytest.fixture
def gateway() -> FakePlaidGateway:
    return FakePlaidGateway()


@pytest.fixture
def store(tmp_path) -> TokenStore:
    store = fake_token_store(tmp_path)
    store.upsert(
        TokenEntry(
            item_id='item-1',
            access_token=Secret(TOKEN),
            environment='sandbox',
            institution_id='ins_109508',
            institution_name='First Platypus Bank',
        )
    )
    return store


@pytest.fixture
def clock(monkeypatch) -> FixedClock:
    fixed = FixedClock(NOW)
    monkeypatch.setattr(container, 'build_clock', lambda config: fixed)
    return fixed


@pytest.fixture
def notifier(monkeypatch) -> FakeNotifier:
    fake = FakeNotifier()
    monkeypatch.setattr(container, 'build_notifier', lambda config, environ: fake)
    return fake


@pytest.fixture(autouse=True)
def no_classifier(monkeypatch) -> None:
    monkeypatch.setattr(container, 'build_classifier', lambda config, environ: None)


@pytest.fixture
def handler(config, db, gateway, store, clock, notifier) -> GoldmanListenHandler:
    return GoldmanListenHandler(config, db, gateway, store, clock)


def fail_reads(store: TokenStore) -> None:
    store.backend.fail_reads = True  # type: ignore[attr-defined]


def webhook(code: str = 'ERROR', item_id: str = 'item-1') -> Webhook:
    return Webhook('ITEM', code, ItemId(item_id), 'sandbox')


def stored_status(db: InMemoryDatabase, item_id: str = 'item-1'):
    with db.unit_of_work() as uow:
        item = uow.items.get(ItemId(item_id))
    return None if item is None else (item.status, item.error_code)


def put_item(db: InMemoryDatabase, **changes) -> None:
    with db.unit_of_work() as uow:
        uow.items.upsert(builders.item('item-1', **changes))
        uow.commit()


class TestSync:
    def test_synced_item_returns_its_result(self, handler, gateway, db):
        gateway.script_pages(TOKEN, [sync_page(added=(plaid_txn('a'),))])

        attempt = handler.sync(ITEM)

        assert attempt.outcome is SyncOutcome.SYNCED
        assert attempt.result is not None
        assert attempt.result.new_transaction_ids == ('a',)
        with db.unit_of_work() as uow:
            assert uow.transactions.get('a') is not None

    def test_logs_the_summary(self, handler, gateway, caplog):
        caplog.set_level(logging.INFO, logger='goldman.app.listen_cli')
        gateway.script_pages(TOKEN, [sync_page(added=(plaid_txn('a'),))])

        handler.sync(ITEM)

        assert 'synced First Platypus Bank +1 ~0 -0' in caplog.text

    def test_item_not_linked_is_skipped(self, handler, gateway):
        attempt = handler.sync(ItemId('item-9'))

        assert attempt.outcome is SyncOutcome.SKIPPED
        assert gateway.called('sync_transactions') == []

    def test_item_of_another_environment_is_skipped(self, handler, store):
        store.upsert(
            TokenEntry('item-p', Secret(fake_access_token(2)), environment='production')
        )

        assert handler.sync(ItemId('item-p')).outcome is SyncOutcome.SKIPPED

    def test_unreadable_token_store_fails_and_logs_once(self, handler, store, caplog):
        fail_reads(store)

        first = handler.sync(ITEM)
        second = handler.sync(ITEM)

        assert (first.outcome, second.outcome) == (SyncOutcome.FAILED,) * 2
        errors = [r for r in caplog.records if r.levelno == logging.ERROR]
        assert len(errors) == 1
        assert 'Cannot read the fake entry' in errors[0].getMessage()

    def test_token_store_readable_again_is_logged(self, handler, store, gateway, caplog):
        caplog.set_level(logging.INFO, logger='goldman.app.listen_cli')
        gateway.script_pages(TOKEN, [sync_page()])
        fail_reads(store)
        handler.sync(ITEM)
        store.backend.fail_reads = False  # type: ignore[attr-defined]

        attempt = handler.sync(ITEM)

        assert attempt.outcome is SyncOutcome.SYNCED
        assert 'readable again' in caplog.text

    def test_plaid_error_fails(self, handler, gateway):
        gateway.script_sync(TOKEN, None, PlaidError('boom', code='INTERNAL_SERVER_ERROR'))

        attempt = handler.sync(ITEM)

        assert attempt.outcome is SyncOutcome.FAILED

    def test_login_required_is_skipped_recorded_and_emailed(
        self, handler, gateway, db, notifier
    ):
        gateway.script_sync(TOKEN, None, ItemLoginRequiredError('log in'))

        attempt = handler.sync(ITEM)

        assert attempt.outcome is SyncOutcome.SKIPPED
        assert stored_status(db) == (ItemStatus.LOGIN_REQUIRED, 'ITEM_LOGIN_REQUIRED')
        [sent] = notifier.sent
        assert sent.subject == 'First Platypus Bank needs you to log in again'


class TestAfterSync:
    def test_sends_a_large_charge_alert(self, handler, gateway, notifier):
        gateway.script_pages(
            TOKEN, [sync_page(added=(plaid_txn('a', spend='900.00', on=NOW.date()),))]
        )
        result = handler.sync(ITEM).result

        handler.after_sync([result])

        assert [n.kind for n in notifier.sent] == ['single_charge']

    def test_classification_failure_is_logged_not_raised(
        self, handler, monkeypatch, caplog
    ):
        def broken(*args, **kwargs):
            raise GoldmanError('jev down')

        monkeypatch.setattr(listen_cli, 'classify_synced', broken)

        handler.after_sync([SyncResult(ITEM, 1, 0, 0, ('a',))])

        assert 'jev down' in caplog.text

    def test_alert_failure_is_logged_not_raised(self, handler, monkeypatch, caplog):
        def broken(*args, **kwargs):
            raise GoldmanError('db locked')

        monkeypatch.setattr(listen_cli, 'check_alerts', broken)

        handler.after_sync([SyncResult(ITEM, 0, 0, 0)])

        assert 'db locked' in caplog.text


class TestSetItemStatus:
    def test_login_required_sets_status_and_emails(self, handler, db, notifier):
        put_item(db)

        done = handler.set_item_status(webhook(), LOGIN_REQUIRED)

        assert done is True
        assert stored_status(db) == (ItemStatus.LOGIN_REQUIRED, 'ITEM_LOGIN_REQUIRED')
        [sent] = notifier.sent
        assert sent.key == item_status_key(
            'item-1', ItemStatus.LOGIN_REQUIRED, NOW.date()
        )
        with db.unit_of_work() as uow:
            assert uow.sent_log.get(sent.key).status is SentStatus.SENT

    def test_same_status_again_sends_nothing(self, handler, db, notifier):
        put_item(db, status=ItemStatus.LOGIN_REQUIRED, error_code='ITEM_LOGIN_REQUIRED')

        done = handler.set_item_status(webhook(), LOGIN_REQUIRED)

        assert done is True
        assert notifier.sent == []

    def test_login_repaired_sets_ok_without_email(self, handler, db, notifier):
        put_item(db, status=ItemStatus.LOGIN_REQUIRED, error_code='ITEM_LOGIN_REQUIRED')

        done = handler.set_item_status(
            webhook('LOGIN_REPAIRED'), SetItemStatus(ItemStatus.OK, None)
        )

        assert done is True
        assert stored_status(db) == (ItemStatus.OK, None)
        assert notifier.sent == []

    def test_linked_item_not_yet_stored_is_created(self, handler, db):
        done = handler.set_item_status(
            webhook('PENDING_EXPIRATION'),
            SetItemStatus(ItemStatus.PENDING_DISCONNECT, 'PENDING_EXPIRATION'),
        )

        assert done is True
        assert stored_status(db) == (ItemStatus.PENDING_DISCONNECT, 'PENDING_EXPIRATION')
        with db.unit_of_work() as uow:
            assert uow.items.get(ITEM).institution_name == 'First Platypus Bank'

    def test_unknown_item_is_ignored(self, handler, db, notifier):
        done = handler.set_item_status(webhook(item_id='item-9'), LOGIN_REQUIRED)

        assert done is True
        assert stored_status(db, 'item-9') is None
        assert notifier.sent == []

    def test_unreadable_store_for_an_unstored_item_is_not_done(self, handler, store):
        fail_reads(store)

        assert handler.set_item_status(webhook(), LOGIN_REQUIRED) is False

    def test_stored_item_needs_no_token_store(self, handler, db, store, notifier):
        put_item(db)
        fail_reads(store)

        assert handler.set_item_status(webhook(), LOGIN_REQUIRED) is True
        assert len(notifier.sent) == 1

    def test_email_failure_is_not_done_and_keeps_old_status(self, handler, db, notifier):
        put_item(db)
        notifier.fail_with = NotifierError('bridge down')

        done = handler.set_item_status(webhook(), LOGIN_REQUIRED)

        assert done is False
        assert stored_status(db) == (ItemStatus.OK, None)

    def test_email_not_configured_still_sets_status(
        self, handler, db, monkeypatch, caplog
    ):
        def unset(config, environ):
            raise SecretError('smtp-password is not set')

        monkeypatch.setattr(container, 'build_notifier', unset)
        put_item(db)

        done = handler.set_item_status(webhook(), LOGIN_REQUIRED)

        assert done is True
        assert stored_status(db) == (ItemStatus.LOGIN_REQUIRED, 'ITEM_LOGIN_REQUIRED')
        assert 'smtp-password is not set' in caplog.text

    def test_removed_item_is_left_alone(self, handler, db, notifier):
        put_item(db, status=ItemStatus.REMOVED)

        done = handler.set_item_status(webhook(), LOGIN_REQUIRED)

        assert done is True
        assert stored_status(db) == (ItemStatus.REMOVED, None)
        assert notifier.sent == []


class TestLinkedItems:
    def test_lists_items_of_the_environment(self, handler, store):
        store.upsert(
            TokenEntry('item-p', Secret(fake_access_token(2)), environment='production')
        )

        assert handler.linked_items() == [ITEM]

    def test_unreadable_store_gives_none(self, handler, store):
        fail_reads(store)

        assert handler.linked_items() is None
