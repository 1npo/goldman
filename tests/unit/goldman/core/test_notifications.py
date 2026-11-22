from datetime import date, timedelta

import pytest

from goldman.core.errors import NotifierError
from goldman.core.models import SentLogKey, SentStatus
from goldman.core.notifications import CLAIM_TTL, SendOutcome, send_once
from goldman.core.ports import Notification
from tests.builders import T0
from tests.fakes.clock import FixedClock
from tests.fakes.notifier import FakeNotifier
from tests.fakes.repositories import InMemoryDatabase

KEY = SentLogKey('report-daily', date(2026, 11, 21))


@pytest.fixture
def db() -> InMemoryDatabase:
    return InMemoryDatabase()


@pytest.fixture
def clock() -> FixedClock:
    return FixedClock(T0)


@pytest.fixture
def notification() -> Notification:
    return Notification('Subject', 'text', '<p>html</p>', KEY)


def _status(db: InMemoryDatabase):
    with db.unit_of_work() as uow:
        entry = uow.sent_log.get(KEY)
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
