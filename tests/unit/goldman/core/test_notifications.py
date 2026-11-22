from datetime import date, timedelta

import pytest

from goldman.core.errors import NotifierError
from goldman.core.models import SentLogKey, SentStatus
from goldman.core.notifications import CLAIM_TTL, SendOutcome, force_send, send_once
from goldman.core.ports import Notification
from tests.builders import T0
from tests.fakes.clock import FixedClock
from tests.fakes.notifier import FakeNotifier
from tests.fakes.repositories import InMemoryDatabase

KEY = SentLogKey('report-daily', date(2026, 11, 21))
LOWER = SentLogKey('budget_threshold', date(2026, 11, 1), 1, 0.5)
OTHER = SentLogKey('budget_threshold', date(2026, 11, 1), 1, 0.8)


@pytest.fixture
def db() -> InMemoryDatabase:
    return InMemoryDatabase()


@pytest.fixture
def clock() -> FixedClock:
    return FixedClock(T0)


@pytest.fixture
def notification() -> Notification:
    return Notification('Subject', 'text', '<p>html</p>', KEY)


def _status(db: InMemoryDatabase, key: SentLogKey = KEY):
    with db.unit_of_work() as uow:
        entry = uow.sent_log.get(key)
    return entry.status if entry else None


class TestSendOnce:
    def test_first_send_delivers_and_marks_sent(self, db, clock, notification):
        notifier = FakeNotifier()

        outcome = send_once(db.unit_of_work, notifier, notification, clock)

        assert outcome is SendOutcome.SENT
        assert notifier.sent == [notification]
        assert _status(db) is SentStatus.SENT

    def test_second_send_is_skipped(self, db, clock, notification):
        notifier = FakeNotifier()
        send_once(db.unit_of_work, notifier, notification, clock)

        outcome = send_once(db.unit_of_work, notifier, notification, clock)

        assert outcome is SendOutcome.ALREADY_SENT
        assert len(notifier.sent) == 1

    def test_failed_send_leaves_the_key_claimed(self, db, clock, notification):
        notifier = FakeNotifier(fail_with=NotifierError('bridge down'))

        with pytest.raises(NotifierError):
            send_once(db.unit_of_work, notifier, notification, clock)

        assert _status(db) is SentStatus.CLAIMED

    def test_fresh_claim_is_left_alone(self, db, clock, notification):
        with db.unit_of_work() as uow:
            uow.sent_log.claim(KEY, clock.now())
            uow.commit()
        clock.advance(CLAIM_TTL - timedelta(seconds=1))
        notifier = FakeNotifier()

        outcome = send_once(db.unit_of_work, notifier, notification, clock)

        assert outcome is SendOutcome.IN_PROGRESS
        assert notifier.sent == []

    def test_crash_between_send_and_mark_retries_after_the_ttl(
        self, db, clock, notification
    ):
        with db.unit_of_work() as uow:
            uow.sent_log.claim(KEY, clock.now())
            uow.commit()
        clock.advance(CLAIM_TTL + timedelta(seconds=1))
        notifier = FakeNotifier()

        outcome = send_once(db.unit_of_work, notifier, notification, clock)

        assert outcome is SendOutcome.SENT
        assert notifier.sent == [notification]
        assert _status(db) is SentStatus.SENT

    def test_retry_after_failure_succeeds_once_the_claim_is_stale(
        self, db, clock, notification
    ):
        with pytest.raises(NotifierError):
            send_once(
                db.unit_of_work,
                FakeNotifier(fail_with=NotifierError('down')),
                notification,
                clock,
            )
        clock.advance(CLAIM_TTL + timedelta(minutes=1))
        notifier = FakeNotifier()

        outcome = send_once(db.unit_of_work, notifier, notification, clock)

        assert outcome is SendOutcome.SENT

    def test_covered_keys_are_marked_sent(self, db, clock):
        notifier = FakeNotifier()
        notification = Notification('S', 't', 'h', KEY, covers=(LOWER, OTHER))

        send_once(db.unit_of_work, notifier, notification, clock)

        assert [_status(db, k) for k in (KEY, LOWER, OTHER)] == [SentStatus.SENT] * 3

    def test_covered_key_already_sent_keeps_its_sent_time(self, db, clock):
        with db.unit_of_work() as uow:
            uow.sent_log.claim(LOWER, clock.now())
            uow.sent_log.mark_sent(LOWER, clock.now())
            uow.commit()
        sent_at = clock.now()
        clock.advance(timedelta(hours=1))
        notification = Notification('S', 't', 'h', KEY, covers=(LOWER,))

        send_once(db.unit_of_work, FakeNotifier(), notification, clock)

        with db.unit_of_work() as uow:
            assert uow.sent_log.get(LOWER).sent_at == sent_at

    def test_failed_send_leaves_covered_keys_unlogged(self, db, clock):
        notification = Notification('S', 't', 'h', KEY, covers=(LOWER,))
        notifier = FakeNotifier(fail_with=NotifierError('down'))

        with pytest.raises(NotifierError):
            send_once(db.unit_of_work, notifier, notification, clock)

        assert _status(db, LOWER) is None


class TestForceSend:
    def test_sends_even_when_already_sent(self, db, clock, notification):
        notifier = FakeNotifier()
        send_once(db.unit_of_work, notifier, notification, clock)

        force_send(db.unit_of_work, notifier, notification, clock)

        assert len(notifier.sent) == 2
        assert _status(db) is SentStatus.SENT

    def test_marks_a_claimed_key_and_its_covers_sent(self, db, clock):
        with db.unit_of_work() as uow:
            uow.sent_log.claim(KEY, clock.now())
            uow.commit()
        notification = Notification('S', 't', 'h', KEY, covers=(LOWER,))

        force_send(db.unit_of_work, FakeNotifier(), notification, clock)

        assert [_status(db, k) for k in (KEY, LOWER)] == [SentStatus.SENT] * 2
