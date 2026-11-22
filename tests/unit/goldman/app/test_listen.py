import logging
from datetime import UTC, datetime, timedelta

import pytest

from goldman.app.listen import (
    ACK_DEADLINE_SECONDS,
    PULL_MAX_MESSAGES,
    PULL_TIMEOUT_SECONDS,
    SYNC_LEASE_SECONDS,
    Listener,
    SyncOutcome,
)
from goldman.core.errors import MessageSourceError
from goldman.core.models import ItemId, ItemStatus
from goldman.core.ports import InboundMessage
from goldman.core.webhooks import SetItemStatus
from tests.fakes.clock import FixedClock
from tests.fakes.listen import FakeListenHandler
from tests.fakes.messages import FakeMessageSource, webhook_message

NOW = datetime(2026, 11, 22, 12, 0, tzinfo=UTC)
ITEM_1 = ItemId('item-1')
ITEM_2 = ItemId('item-2')


class Sleeper:
    def __init__(self, clock: FixedClock):
        self.clock = clock
        self.calls: list[float] = []

    def __call__(self, seconds: float) -> None:
        self.calls.append(seconds)
        self.clock.advance(timedelta(seconds=seconds))


@pytest.fixture
def clock() -> FixedClock:
    return FixedClock(NOW)


@pytest.fixture
def source(clock) -> FakeMessageSource:
    return FakeMessageSource(clock)


@pytest.fixture
def handler(source) -> FakeListenHandler:
    return FakeListenHandler(source, items=('item-1', 'item-2'))


@pytest.fixture
def sleeper(clock) -> Sleeper:
    return Sleeper(clock)


@pytest.fixture
def listener(source, handler, clock, sleeper) -> Listener:
    return Listener(
        source,
        handler,
        clock,
        environment='sandbox',
        debounce_seconds=15,
        max_wait_seconds=60,
        idle_sync_after=timedelta(hours=6),
        sleep=sleeper,
    )


def steps(listener: Listener, n: int) -> None:
    for _ in range(n):
        listener.step()


def ids(messages: list[InboundMessage]) -> list[str]:
    return [m.ack_id for m in messages]


class TestListenerStep:
    def test_burst_for_one_item_syncs_once_and_acks_all_after(
        self, listener, source, handler
    ):
        burst = [webhook_message('item-1') for _ in range(5)]
        source.script(burst)

        steps(listener, 3)

        assert handler.synced == [ITEM_1]
        assert handler.acked_at_sync == [[]]
        assert source.acked == ids(burst)

    def test_waits_for_quiet_before_syncing(self, listener, source, handler, clock):
        source.script([webhook_message('item-1')])

        steps(listener, 2)

        assert clock.now() == NOW + timedelta(seconds=10)
        assert handler.synced == []
        assert source.acked == []

    def test_pull_waits_no_longer_than_until_the_next_sync(self, listener, source):
        source.script([webhook_message('item-1')])

        steps(listener, 3)

        assert source.pulls == [
            (PULL_MAX_MESSAGES, PULL_TIMEOUT_SECONDS),
            (PULL_MAX_MESSAGES, 10.0),
            (PULL_MAX_MESSAGES, 5.0),
        ]

    def test_steady_messages_sync_after_max_wait(self, listener, source, handler, clock):
        first = webhook_message('item-1')
        source.script([first])
        listener.step()
        for _ in range(6):
            clock.advance(timedelta(seconds=10))
            source.script([webhook_message('item-1')])
            listener.step()

        assert clock.now() == NOW + timedelta(seconds=60)
        assert handler.synced == [ITEM_1]
        assert len(source.acked) == 7

    def test_two_items_sync_independently(self, listener, source, handler):
        one, two = webhook_message('item-1'), webhook_message('item-2')
        source.script([one], [], [two])

        steps(listener, 4)
        assert handler.synced == [ITEM_1]
        assert source.acked == [one.ack_id]

        listener.step()
        assert handler.synced == [ITEM_1, ITEM_2]
        assert source.acked == [one.ack_id, two.ack_id]

    def test_failed_sync_acks_nothing_and_retries_later(
        self, listener, source, handler, clock
    ):
        message = webhook_message('item-1')
        handler.outcomes['item-1'] = [SyncOutcome.FAILED, SyncOutcome.SYNCED]
        source.script([message])

        steps(listener, 3)
        assert handler.synced == [ITEM_1]
        assert source.acked == []

        steps(listener, 6)
        assert clock.now() == NOW + timedelta(seconds=75)
        assert handler.synced == [ITEM_1, ITEM_1]
        assert source.acked == [message.ack_id]

    def test_failed_sync_backs_off_further_each_time(
        self, listener, source, handler, clock
    ):
        handler.outcomes['item-1'] = [SyncOutcome.FAILED]
        source.script([webhook_message('item-1')])
        times = []
        handler.on_sync = lambda item_id: times.append(clock.now() - NOW)

        steps(listener, 30)

        assert times == [
            timedelta(seconds=15),
            timedelta(seconds=75),
            timedelta(seconds=195),
        ]

    def test_failure_of_one_item_does_not_hold_up_another(
        self, listener, source, handler
    ):
        one, two = webhook_message('item-1'), webhook_message('item-2')
        handler.outcomes['item-1'] = [SyncOutcome.FAILED]
        source.script([one, two])

        steps(listener, 3)

        assert handler.synced == [ITEM_1, ITEM_2]
        assert source.acked == [two.ack_id]

    def test_skipped_sync_acks_without_a_result(self, listener, source, handler):
        message = webhook_message('item-1')
        handler.outcomes['item-1'] = [SyncOutcome.SKIPPED]
        source.script([message])

        steps(listener, 3)

        assert source.acked == [message.ack_id]
        assert handler.after == []

    def test_after_sync_gets_every_result_of_the_step(self, listener, source, handler):
        source.script([webhook_message('item-1'), webhook_message('item-2')])

        steps(listener, 3)

        assert [[r.item_id for r in batch] for batch in handler.after] == [
            [ITEM_1, ITEM_2]
        ]

    def test_extends_held_messages_before_they_expire(self, source, handler, clock):
        listener = Listener(
            source,
            handler,
            clock,
            environment='sandbox',
            debounce_seconds=50,
            max_wait_seconds=100,
        )
        message = webhook_message('item-1')
        source.script([message])

        steps(listener, 5)

        assert clock.now() == NOW + timedelta(seconds=40)
        assert source.extended == [((message.ack_id,), ACK_DEADLINE_SECONDS)]

    def test_leases_held_messages_for_the_length_of_a_sync(
        self, listener, source, handler
    ):
        one, two = webhook_message('item-1'), webhook_message('item-2')
        source.script([one, two])

        steps(listener, 3)

        assert handler.synced == [ITEM_1, ITEM_2]
        assert source.extended == [((one.ack_id, two.ack_id), SYNC_LEASE_SECONDS)]

    def test_extend_failure_is_logged_not_raised(self, source, handler, clock, caplog):
        listener = Listener(
            source,
            handler,
            clock,
            environment='sandbox',
            debounce_seconds=50,
            max_wait_seconds=100,
        )
        source.fail_extend = MessageSourceError('down', transient=True)
        source.script([webhook_message('item-1')])

        steps(listener, 5)

        assert 'down' in caplog.text

    def test_ack_failure_is_logged_and_the_item_is_dropped(
        self, listener, source, handler, caplog
    ):
        source.fail_ack = MessageSourceError('ack broke', transient=True)
        source.script([webhook_message('item-1')])

        steps(listener, 6)

        assert handler.synced == [ITEM_1]
        assert 'ack broke' in caplog.text

    @pytest.mark.parametrize(
        'message',
        [
            InboundMessage('bad', b'not json'),
            webhook_message('item-1', 'WEBHOOK_UPDATE_ACKNOWLEDGED', 'ITEM'),
            webhook_message('item-1', 'DEFAULT_UPDATE', 'HOLDINGS'),
            webhook_message('item-1', environment='production'),
            webhook_message(None),
        ],
        ids=['invalid', 'ignored', 'other-product', 'other-environment', 'no-item'],
    )
    def test_messages_with_nothing_to_sync_are_acked_at_once(
        self, listener, source, handler, message
    ):
        source.script([message])

        steps(listener, 3)

        assert source.acked == [message.ack_id]
        assert handler.synced == []

    def test_message_without_environment_is_used(self, listener, source, handler):
        source.script([webhook_message('item-1', environment=None)])

        steps(listener, 3)

        assert handler.synced == [ITEM_1]

    def test_item_status_webhook_goes_to_handler_and_is_acked(
        self, listener, source, handler
    ):
        message = webhook_message(
            'item-1', 'ERROR', 'ITEM', error_code='ITEM_LOGIN_REQUIRED'
        )
        source.script([message])

        listener.step()

        [(webhook, action)] = handler.statuses
        assert webhook.item_id == ITEM_1
        assert action == SetItemStatus(ItemStatus.LOGIN_REQUIRED, 'ITEM_LOGIN_REQUIRED')
        assert source.acked == [message.ack_id]

    def test_item_status_handler_failure_leaves_message_unacked(
        self, listener, source, handler
    ):
        handler.status_result = False
        source.script([webhook_message('item-1', 'PENDING_DISCONNECT', 'ITEM')])

        listener.step()

        assert source.acked == []

    def test_item_status_webhook_without_item_is_acked(self, listener, source, handler):
        message = webhook_message(None, 'LOGIN_REPAIRED', 'ITEM')
        source.script([message])

        listener.step()

        assert handler.statuses == []
        assert source.acked == [message.ack_id]

    def test_received_and_acked_are_logged(self, listener, source, caplog):
        caplog.set_level(logging.INFO, logger='goldman.app.listen')
        source.script([webhook_message('item-1')])

        steps(listener, 3)

        assert 'received TRANSACTIONS/SYNC_UPDATES_AVAILABLE item=item-1' in caplog.text
        assert 'acked 1' in caplog.text

    def test_transient_pull_error_backs_off(self, listener, source, sleeper, caplog):
        source.script(
            MessageSourceError('unavailable', transient=True),
            MessageSourceError('unavailable', transient=True),
        )

        steps(listener, 3)

        assert sleeper.calls == [5.0, 10.0]
        assert 'unavailable' in caplog.text

    def test_backoff_resets_after_a_good_pull(self, listener, source, sleeper):
        source.script(
            MessageSourceError('unavailable', transient=True),
            [],
            MessageSourceError('unavailable', transient=True),
        )

        steps(listener, 3)

        assert sleeper.calls == [5.0, 5.0]

    def test_permanent_pull_error_raises(self, listener, source):
        source.script(MessageSourceError('permission denied'))

        with pytest.raises(MessageSourceError, match='permission denied'):
            listener.step()

    def test_idle_for_long_enough_syncs_every_item(self, source, handler, clock, sleeper):
        listener = Listener(
            source,
            handler,
            clock,
            environment='sandbox',
            debounce_seconds=15,
            max_wait_seconds=60,
            idle_sync_after=timedelta(seconds=30),
            sleep=sleeper,
        )

        steps(listener, 3)

        assert handler.synced == [ITEM_1, ITEM_2]
        assert [len(batch) for batch in handler.after] == [2]
        assert source.acked == []

    def test_messages_postpone_the_idle_sync(self, source, handler, clock):
        listener = Listener(
            source,
            handler,
            clock,
            environment='sandbox',
            debounce_seconds=5,
            max_wait_seconds=5,
            idle_sync_after=timedelta(seconds=30),
        )
        source.script([], [], [webhook_message('item-2', 'LOGIN_REPAIRED', 'ITEM')])

        steps(listener, 5)

        assert clock.now() == NOW + timedelta(seconds=40)
        assert handler.synced == []

    def test_idle_sync_without_readable_items_waits_another_period(
        self, source, handler, clock
    ):
        handler.items = None
        listener = Listener(
            source,
            handler,
            clock,
            environment='sandbox',
            idle_sync_after=timedelta(seconds=30),
        )

        steps(listener, 6)

        assert handler.synced == []


class TestListenerRun:
    def test_stop_while_waiting_leaves_messages_unacked(self, listener, source, handler):
        message = webhook_message('item-1')
        source.script([message])
        source.when_empty = listener.stop

        listener.run()

        assert handler.synced == []
        assert source.acked == []
        assert source.released() == [message.ack_id]

    def test_stop_during_a_sync_finishes_it_and_starts_no_other(
        self, listener, source, handler
    ):
        one, two = webhook_message('item-1'), webhook_message('item-2')
        source.script([one, two])
        handler.on_sync = lambda item_id: listener.stop()

        listener.run()

        assert handler.synced == [ITEM_1]
        assert source.acked == [one.ack_id]
        assert source.released() == [two.ack_id]
        assert len(handler.after) == 1

    def test_release_failure_on_stop_is_logged(self, listener, source, caplog):
        source.script([webhook_message('item-1')])
        source.when_empty = listener.stop
        source.fail_extend = MessageSourceError('gone', transient=True)

        listener.run()

        assert 'gone' in caplog.text
