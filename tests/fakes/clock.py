from datetime import date, datetime, timedelta


class FixedClock:
    """A `Clock` that stays at one instant until `advance()` moves it."""

    def __init__(self, at: datetime):
        if at.tzinfo is None or at.utcoffset() is None:
            raise ValueError('FixedClock needs a timezone-aware datetime')
        self._at = at

    def now(self) -> datetime:
        return self._at

    def today(self) -> date:
        return self._at.date()

    def advance(self, delta: timedelta) -> None:
        self._at = self._at + delta
