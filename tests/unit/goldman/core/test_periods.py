from datetime import date

import pytest

from goldman.core.periods import (
    MONDAY,
    SUNDAY,
    Period,
    PeriodKind,
    next_period,
    period_containing,
    previous_period,
)

D = date.fromisoformat


def period(kind: str, start: str, end: str) -> Period:
    return Period(PeriodKind(kind), D(start), D(end))


class TestPeriod:
    def test_end_not_after_start_raises_value_error(self):
        with pytest.raises(ValueError):
            Period(PeriodKind.DAY, D('2026-01-02'), D('2026-01-02'))

    def test_kind_is_a_string_enum(self):
        assert PeriodKind('quarter') is PeriodKind.QUARTER
        assert str(PeriodKind.WEEK) == 'week'


class TestPeriodContaining:
    @pytest.mark.parametrize(
        ('kind', 'day', 'week_start', 'start', 'end'),
        [
            ('day', '2026-11-21', MONDAY, '2026-11-21', '2026-11-22'),
            ('day', '2026-12-31', MONDAY, '2026-12-31', '2027-01-01'),
            ('day', '2028-02-29', MONDAY, '2028-02-29', '2028-03-01'),
            ('week', '2026-11-21', MONDAY, '2026-11-16', '2026-11-23'),
            ('week', '2026-11-16', MONDAY, '2026-11-16', '2026-11-23'),
            ('week', '2026-11-22', MONDAY, '2026-11-16', '2026-11-23'),
            ('week', '2026-11-21', SUNDAY, '2026-11-15', '2026-11-22'),
            ('week', '2026-11-22', SUNDAY, '2026-11-22', '2026-11-29'),
            ('week', '2026-12-02', MONDAY, '2026-11-30', '2026-12-07'),
            ('week', '2027-01-01', MONDAY, '2026-12-28', '2027-01-04'),
            ('week', '2027-01-03', MONDAY, '2026-12-28', '2027-01-04'),
            ('week', '2027-01-03', SUNDAY, '2027-01-03', '2027-01-10'),
            ('week', '2027-01-02', SUNDAY, '2026-12-27', '2027-01-03'),
            ('week', '2028-03-01', MONDAY, '2028-02-28', '2028-03-06'),
            ('month', '2026-11-21', MONDAY, '2026-11-01', '2026-12-01'),
            ('month', '2026-12-31', MONDAY, '2026-12-01', '2027-01-01'),
            ('month', '2028-02-29', MONDAY, '2028-02-01', '2028-03-01'),
            ('month', '2027-02-28', MONDAY, '2027-02-01', '2027-03-01'),
            ('quarter', '2026-03-31', MONDAY, '2026-01-01', '2026-04-01'),
            ('quarter', '2026-04-01', MONDAY, '2026-04-01', '2026-07-01'),
            ('quarter', '2026-09-30', MONDAY, '2026-07-01', '2026-10-01'),
            ('quarter', '2026-12-31', MONDAY, '2026-10-01', '2027-01-01'),
            ('quarter', '2027-01-01', MONDAY, '2027-01-01', '2027-04-01'),
            ('year', '2026-11-21', MONDAY, '2026-01-01', '2027-01-01'),
            ('year', '2028-02-29', MONDAY, '2028-01-01', '2029-01-01'),
        ],
        ids=[
            'day',
            'day-new-years-eve',
            'day-leap-day',
            'week-mid',
            'week-on-monday-start',
            'week-sunday-is-last-day-of-monday-week',
            'week-sunday-start-saturday',
            'week-sunday-start-on-sunday',
            'week-spans-month-boundary',
            'week-spans-year-boundary',
            'week-spans-year-boundary-last-day',
            'week-sunday-start-new-year',
            'week-sunday-start-spans-year',
            'week-spans-leap-day',
            'month',
            'month-december',
            'month-leap-february',
            'month-common-february',
            'quarter-q1-last-day',
            'quarter-q2-first-day',
            'quarter-q3-last-day',
            'quarter-q4-last-day',
            'quarter-q1-next-year',
            'year',
            'year-leap',
        ],
    )
    def test_returns_half_open_period_around_day(self, kind, day, week_start, start, end):
        result = period_containing(PeriodKind(kind), D(day), week_start)

        assert result == period(kind, start, end)

    def test_week_start_defaults_to_monday(self):
        assert period_containing(PeriodKind.WEEK, D('2026-11-22')).start == D(
            '2026-11-16'
        )

    @pytest.mark.parametrize('week_start', [-1, 7], ids=repr)
    def test_bad_week_start_raises_value_error(self, week_start):
        with pytest.raises(ValueError):
            period_containing(PeriodKind.WEEK, D('2026-11-21'), week_start)


class TestPreviousPeriod:
    @pytest.mark.parametrize(
        ('current', 'previous'),
        [
            (('day', '2027-01-01', '2027-01-02'), ('day', '2026-12-31', '2027-01-01')),
            (('day', '2028-03-01', '2028-03-02'), ('day', '2028-02-29', '2028-03-01')),
            (('week', '2027-01-04', '2027-01-11'), ('week', '2026-12-28', '2027-01-04')),
            (('week', '2027-01-03', '2027-01-10'), ('week', '2026-12-27', '2027-01-03')),
            (
                ('month', '2027-01-01', '2027-02-01'),
                ('month', '2026-12-01', '2027-01-01'),
            ),
            (
                ('month', '2028-03-01', '2028-04-01'),
                ('month', '2028-02-01', '2028-03-01'),
            ),
            (
                ('quarter', '2027-01-01', '2027-04-01'),
                ('quarter', '2026-10-01', '2027-01-01'),
            ),
            (
                ('quarter', '2026-04-01', '2026-07-01'),
                ('quarter', '2026-01-01', '2026-04-01'),
            ),
            (('year', '2027-01-01', '2028-01-01'), ('year', '2026-01-01', '2027-01-01')),
        ],
        ids=[
            'day-across-year',
            'day-to-leap-day',
            'week-monday-across-year',
            'week-sunday-keeps-sunday-start',
            'january-to-prior-december',
            'march-to-leap-february',
            'q1-to-prior-q4',
            'q2-to-q1',
            'year',
        ],
    )
    def test_returns_period_just_before(self, current, previous):
        assert previous_period(period(*current)) == period(*previous)


class TestNextPeriod:
    @pytest.mark.parametrize(
        ('current', 'following'),
        [
            (('day', '2028-02-28', '2028-02-29'), ('day', '2028-02-29', '2028-03-01')),
            (('week', '2026-12-28', '2027-01-04'), ('week', '2027-01-04', '2027-01-11')),
            (('week', '2026-12-27', '2027-01-03'), ('week', '2027-01-03', '2027-01-10')),
            (
                ('month', '2026-12-01', '2027-01-01'),
                ('month', '2027-01-01', '2027-02-01'),
            ),
            (
                ('month', '2028-01-01', '2028-02-01'),
                ('month', '2028-02-01', '2028-03-01'),
            ),
            (
                ('quarter', '2026-10-01', '2027-01-01'),
                ('quarter', '2027-01-01', '2027-04-01'),
            ),
            (('year', '2026-01-01', '2027-01-01'), ('year', '2027-01-01', '2028-01-01')),
        ],
        ids=[
            'day-to-leap-day',
            'week-monday-across-year',
            'week-sunday-keeps-sunday-start',
            'december-to-january',
            'january-to-leap-february',
            'q4-to-next-q1',
            'year',
        ],
    )
    def test_returns_period_just_after(self, current, following):
        assert next_period(period(*current)) == period(*following)

    def test_next_then_previous_is_identity(self):
        start = period('week', '2026-12-27', '2027-01-03')

        assert previous_period(next_period(start)) == start


class TestContains:
    def test_start_is_inside(self):
        assert period('month', '2026-11-01', '2026-12-01').contains(D('2026-11-01'))

    def test_last_day_is_inside(self):
        assert period('month', '2026-11-01', '2026-12-01').contains(D('2026-11-30'))

    def test_end_is_outside(self):
        assert not period('month', '2026-11-01', '2026-12-01').contains(D('2026-12-01'))

    def test_day_before_start_is_outside(self):
        assert not period('month', '2026-11-01', '2026-12-01').contains(D('2026-10-31'))


class TestDays:
    @pytest.mark.parametrize(
        ('value', 'days'),
        [
            (('day', '2026-11-21', '2026-11-22'), 1),
            (('week', '2026-11-16', '2026-11-23'), 7),
            (('month', '2028-02-01', '2028-03-01'), 29),
            (('month', '2027-02-01', '2027-03-01'), 28),
            (('quarter', '2026-01-01', '2026-04-01'), 90),
            (('year', '2028-01-01', '2029-01-01'), 366),
        ],
        ids=['day', 'week', 'leap-february', 'february', 'q1', 'leap-year'],
    )
    def test_counts_days_in_period(self, value, days):
        assert period(*value).days == days


class TestLabel:
    @pytest.mark.parametrize(
        ('value', 'label'),
        [
            (('day', '2026-11-21', '2026-11-22'), '2026-11-21'),
            (('month', '2026-11-01', '2026-12-01'), '2026-11'),
            (('quarter', '2026-10-01', '2027-01-01'), '2026-Q4'),
            (('quarter', '2026-01-01', '2026-04-01'), '2026-Q1'),
            (('year', '2026-01-01', '2027-01-01'), '2026'),
            (('week', '2026-11-16', '2026-11-23'), '2026-W47'),
            (('week', '2025-12-29', '2026-01-05'), '2026-W01'),
            (('week', '2026-12-28', '2027-01-04'), '2026-W53'),
            (('week', '2027-01-04', '2027-01-11'), '2027-W01'),
            (('week', '2024-12-30', '2025-01-06'), '2025-W01'),
            (('week', '2026-12-27', '2027-01-03'), '2026-W53'),
            (('week', '2027-01-03', '2027-01-10'), '2027-W01'),
            (('week', '2026-11-15', '2026-11-22'), '2026-W47'),
        ],
        ids=[
            'day',
            'month',
            'quarter-4',
            'quarter-1',
            'year',
            'week',
            'week-1-starts-in-prior-year',
            'week-53',
            'week-after-53',
            'week-1-of-next-iso-year',
            'sunday-week-labelled-by-its-thursday-53',
            'sunday-week-labelled-by-its-thursday-01',
            'sunday-week-mid-year',
        ],
    )
    def test_formats_period_label(self, value, label):
        assert period(*value).label == label
