"""Time as an injected dependency, so code never calls `datetime.now()` directly."""

from collections.abc import Callable
from datetime import UTC, date, datetime
from typing import Protocol
from zoneinfo import ZoneInfo


class Clock(Protocol):
    def now(self) -> datetime:
        """The current time, timezone-aware, in the configured zone."""
        ...

    def today(self) -> date:
        """The current date in the configured zone (not UTC)."""
        ...


def _utc_now() -> datetime:
    return datetime.now(UTC)


class SystemClock:
    """The real clock, seen from `zone`. `source` is for tests and must be aware."""

    def __init__(self, zone: ZoneInfo, source: Callable[[], datetime] = _utc_now):
        self.zone = zone
        self._source = source

    def now(self) -> datetime:
        instant = self._source()
        if instant.tzinfo is None or instant.utcoffset() is None:
            raise ValueError('Clock source returned a naive datetime')
        return instant.astimezone(self.zone)

    def today(self) -> date:
        return self.now().date()
