"""Calendar periods: half-open date ranges `[start, end)` of a given kind.

Weekdays follow `date.weekday()`: Monday is 0, Sunday is 6.
"""

from dataclasses import dataclass
from datetime import date, timedelta
from enum import StrEnum

MONDAY = 0
SUNDAY = 6
_THURSDAY = 3
_ONE_DAY = timedelta(days=1)


class PeriodKind(StrEnum):
    DAY = 'day'
    WEEK = 'week'
    MONTH = 'month'
    QUARTER = 'quarter'
    YEAR = 'year'


@dataclass(frozen=True, slots=True)
class Period:
    """`start` is the first day in the period; `end` is the first day after it."""

    kind: PeriodKind
    start: date
    end: date

    def __post_init__(self) -> None:
        if self.end <= self.start:
            raise ValueError(f'Period end {self.end} must be after start {self.start}')

    def contains(self, day: date) -> bool:
        return self.start <= day < self.end

    @property
    def days(self) -> int:
        return (self.end - self.start).days

    @property
    def label(self) -> str:
        """`'2026-11-21'`, `'2026-W47'`, `'2026-11'`, `'2026-Q4'`, or `'2026'`.

        A week is labelled with the ISO week that contains its Thursday. For
        Monday-start weeks that is exactly the ISO week; for other week starts it
        gives every week a distinct label and handles ISO week 53 the same way.
        """
        match self.kind:
            case PeriodKind.DAY:
                return self.start.isoformat()
            case PeriodKind.WEEK:
                thursday = self.start + timedelta(
                    days=(_THURSDAY - self.start.weekday()) % 7
                )
                iso = thursday.isocalendar()
                return f'{iso.year}-W{iso.week:02d}'
            case PeriodKind.MONTH:
                return f'{self.start.year}-{self.start.month:02d}'
            case PeriodKind.QUARTER:
                return f'{self.start.year}-Q{(self.start.month - 1) // 3 + 1}'
            case PeriodKind.YEAR:
                return str(self.start.year)


def _first_of_month(year: int, month: int) -> date:
    """The first day of `month` in `year`, where `month` may run past 12."""
    year += (month - 1) // 12
    return date(year, (month - 1) % 12 + 1, 1)


def period_containing(kind: PeriodKind, day: date, week_start: int = MONDAY) -> Period:
    """The period of `kind` that contains `day`. `week_start` only affects weeks."""
    if not 0 <= week_start <= 6:
        raise ValueError(f'week_start must be 0 (Monday) to 6 (Sunday), got {week_start}')
    match kind:
        case PeriodKind.DAY:
            return Period(kind, day, day + _ONE_DAY)
        case PeriodKind.WEEK:
            start = day - timedelta(days=(day.weekday() - week_start) % 7)
            return Period(kind, start, start + timedelta(days=7))
        case PeriodKind.MONTH:
            return Period(
                kind, day.replace(day=1), _first_of_month(day.year, day.month + 1)
            )
        case PeriodKind.QUARTER:
            first_month = (day.month - 1) // 3 * 3 + 1
            start = date(day.year, first_month, 1)
            return Period(kind, start, _first_of_month(day.year, first_month + 3))
        case PeriodKind.YEAR:
            return Period(kind, date(day.year, 1, 1), date(day.year + 1, 1, 1))
    raise ValueError(f'Unknown period kind: {kind!r}')


def previous_period(period: Period) -> Period:
    """The period of the same kind (and week start) just before `period`."""
    return period_containing(period.kind, period.start - _ONE_DAY, period.start.weekday())


def next_period(period: Period) -> Period:
    """The period of the same kind (and week start) just after `period`."""
    return period_containing(period.kind, period.end, period.start.weekday())
