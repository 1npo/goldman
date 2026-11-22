from datetime import UTC, date, datetime, timedelta
from zoneinfo import ZoneInfo

import pytest

from goldman.core.clock import SystemClock
from tests.fakes.clock import FixedClock

NEW_YORK = ZoneInfo('America/New_York')


def utc(text: str) -> datetime:
    return datetime.fromisoformat(text).replace(tzinfo=UTC)


class TestSystemClockNow:
    def test_is_aware_and_in_configured_zone(self):
        clock = SystemClock(NEW_YORK, source=lambda: utc('2026-11-21T15:00:00'))

        result = clock.now()

        assert result.tzinfo is NEW_YORK
        assert result == utc('2026-11-21T15:00:00')
        assert result.hour == 10

    def test_naive_source_raises_value_error(self):
        clock = SystemClock(NEW_YORK, source=lambda: datetime(2026, 11, 21))

        with pytest.raises(ValueError):
            clock.now()


class TestSystemClockToday:
    @pytest.mark.parametrize(
        ('instant', 'today'),
        [
            ('2026-11-21T03:30:00', '2026-11-20'),
            ('2026-11-21T05:00:00', '2026-11-21'),
            ('2026-11-22T04:59:59', '2026-11-21'),
            ('2027-01-01T04:59:59', '2026-12-31'),
            ('2027-01-01T05:00:00', '2027-01-01'),
            ('2026-03-08T04:59:59', '2026-03-07'),
            ('2026-03-08T05:00:00', '2026-03-08'),
            ('2026-03-08T06:59:59', '2026-03-08'),
            ('2026-03-08T07:00:00', '2026-03-08'),
            ('2026-03-09T03:59:59', '2026-03-08'),
            ('2026-03-09T04:00:00', '2026-03-09'),
            ('2026-11-01T03:59:59', '2026-10-31'),
            ('2026-11-01T04:00:00', '2026-11-01'),
            ('2026-11-01T05:30:00', '2026-11-01'),
            ('2026-11-01T06:30:00', '2026-11-01'),
            ('2026-11-02T04:59:59', '2026-11-01'),
            ('2026-11-02T05:00:00', '2026-11-02'),
        ],
        ids=[
            'utc-past-midnight-still-yesterday-locally',
            'local-midnight-est',
            'last-second-of-local-day',
            'new-years-eve-local',
            'new-year-local',
            'spring-forward-eve-last-second',
            'spring-forward-day-midnight-est',
            'spring-forward-just-before-gap',
            'spring-forward-just-after-gap',
            'spring-forward-day-last-second-edt',
            'day-after-spring-forward-midnight-edt',
            'fall-back-eve-last-second-edt',
            'fall-back-day-midnight-edt',
            'fall-back-first-1-30-edt',
            'fall-back-second-1-30-est',
            'fall-back-day-last-second-est',
            'day-after-fall-back-midnight-est',
        ],
    )
    def test_follows_configured_zone_not_utc(self, instant, today):
        clock = SystemClock(NEW_YORK, source=lambda: utc(instant))

        assert clock.today() == date.fromisoformat(today)


class TestFixedClock:
    def test_naive_time_raises_value_error(self):
        with pytest.raises(ValueError):
            FixedClock(datetime(2026, 11, 21))

    def test_today_uses_its_own_zone(self):
        clock = FixedClock(utc('2026-11-21T03:30:00').astimezone(NEW_YORK))

        assert clock.today() == date(2026, 11, 20)

    def test_advance_moves_time_forward(self):
        clock = FixedClock(utc('2026-11-21T23:30:00'))

        clock.advance(timedelta(hours=1))

        assert clock.now() == utc('2026-11-22T00:30:00')
        assert clock.today() == date(2026, 11, 22)
