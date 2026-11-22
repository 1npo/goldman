from datetime import date, timedelta

import pytest

from goldman.core.errors import NotFoundError
from goldman.core.models import ItemId, SentLogEntry, SentLogKey, SentStatus, SyncCursor
from tests import builders
from tests.builders import T0

THRESHOLD = SentLogKey('budget_threshold', date(2026, 11, 1), 3, 0.8)
REPORT = SentLogKey('report_daily', date(2026, 11, 21))


@pytest.fixture
def uow(db):
    with db.unit_of_work() as uow:
        yield uow


class TestSyncCursorRepository:
    def test_set_then_get_and_replace(self, uow):
        uow.items.upsert(builders.item('item-1'))
        first = SyncCursor(ItemId('item-1'), 'c1', T0)
        second = SyncCursor(ItemId('item-1'), 'c2', T0 + timedelta(hours=4))

        uow.sync_cursors.set(first)
        uow.sync_cursors.set(second)

        assert uow.sync_cursors.get(ItemId('item-1')) == second

    def test_missing_cursor_is_none(self, uow):
        assert uow.sync_cursors.get(ItemId('item-1')) is None

    def test_cursor_for_unknown_item_raises_not_found(self, uow):
        with pytest.raises(NotFoundError):
            uow.sync_cursors.set(SyncCursor(ItemId('missing'), 'c1', T0))


class TestSentLogRepositoryClaim:
    def test_first_claim_wins_and_second_loses(self, db):
        with db.unit_of_work() as uow:
            first = uow.sent_log.claim(THRESHOLD, T0)
            uow.commit()

        with db.unit_of_work() as uow:
            second = uow.sent_log.claim(THRESHOLD, T0 + timedelta(minutes=1))

        assert (first, second) == (True, False)

    def test_claim_after_sent_loses(self, uow):
        uow.sent_log.claim(REPORT, T0)
        uow.sent_log.mark_sent(REPORT, T0)

        assert uow.sent_log.claim(REPORT, T0 + timedelta(days=1)) is False

    @pytest.mark.parametrize(
        'other',
        [
            SentLogKey('budget_threshold', date(2026, 11, 1), 3, 1.0),
            SentLogKey('budget_threshold', date(2026, 12, 1), 3, 0.8),
            SentLogKey('budget_threshold', date(2026, 11, 1), 4, 0.8),
            SentLogKey('budget_threshold', date(2026, 11, 1), 3, 0.8, 'txn-1'),
            SentLogKey('single_charge', date(2026, 11, 1), 3, 0.8),
        ],
        ids=['threshold', 'period', 'category', 'subject', 'kind'],
    )
    def test_keys_differing_in_one_part_are_independent(self, uow, other):
        uow.sent_log.claim(THRESHOLD, T0)

        assert uow.sent_log.claim(other, T0) is True

    def test_empty_subject_is_the_same_key_as_none(self, uow):
        uow.sent_log.claim(SentLogKey('single_charge', None, 3, 250.0, None), T0)

        assert (
            uow.sent_log.claim(SentLogKey('single_charge', None, 3, 250, ''), T0) is False
        )

    def test_get_round_trips_the_key(self, uow):
        key = SentLogKey('single_charge', None, None, 250.0, 'lineage-9')
        uow.sent_log.claim(key, T0)

        assert uow.sent_log.get(key) == SentLogEntry(key, SentStatus.CLAIMED, T0)


class TestSentLogRepositoryMarkSent:
    def test_sets_status_and_time(self, uow):
        uow.sent_log.claim(REPORT, T0)

        uow.sent_log.mark_sent(REPORT, T0 + timedelta(seconds=3))

        assert uow.sent_log.get(REPORT) == SentLogEntry(
            REPORT, SentStatus.SENT, T0, T0 + timedelta(seconds=3)
        )

    def test_unclaimed_key_raises_not_found(self, uow):
        with pytest.raises(NotFoundError):
            uow.sent_log.mark_sent(REPORT, T0)


class TestSentLogRepositoryReclaim:
    def test_takes_over_a_stale_claim(self, uow):
        uow.sent_log.claim(REPORT, T0)
        now = T0 + timedelta(hours=1)

        taken = uow.sent_log.reclaim(
            REPORT, now, stale_before=now - timedelta(minutes=30)
        )

        assert taken is True
        assert uow.sent_log.get(REPORT).claimed_at == now

    def test_fresh_claim_is_not_taken(self, uow):
        uow.sent_log.claim(REPORT, T0)
        now = T0 + timedelta(minutes=10)

        taken = uow.sent_log.reclaim(
            REPORT, now, stale_before=now - timedelta(minutes=30)
        )

        assert taken is False
        assert uow.sent_log.get(REPORT).claimed_at == T0

    def test_sent_entry_is_not_taken(self, uow):
        uow.sent_log.claim(REPORT, T0)
        uow.sent_log.mark_sent(REPORT, T0)

        assert (
            uow.sent_log.reclaim(REPORT, T0 + timedelta(days=1), T0 + timedelta(1))
            is False
        )

    def test_unknown_key_is_not_taken(self, uow):
        assert uow.sent_log.reclaim(REPORT, T0, T0) is False


class TestSentLogRepositoryQueries:
    @pytest.fixture
    def logged(self, uow):
        keys = [SentLogKey(f'k{i}') for i in range(4)]
        for i, key in enumerate(keys):
            uow.sent_log.claim(key, T0 + timedelta(minutes=10 * i))
        uow.sent_log.mark_sent(keys[1], T0 + timedelta(minutes=11))
        return uow, keys

    def test_stale_claims_are_unsent_claims_before_the_cutoff(self, logged):
        uow, keys = logged

        stale = uow.sent_log.stale_claims(older_than=T0 + timedelta(minutes=25))

        assert [e.key for e in stale] == [keys[0], keys[2]]

    def test_list_since_includes_the_boundary(self, logged):
        uow, keys = logged

        since = uow.sent_log.list(since=T0 + timedelta(minutes=20))

        assert [e.key for e in since] == [keys[2], keys[3]]
        assert len(uow.sent_log.list()) == 4
