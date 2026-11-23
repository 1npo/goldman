from dataclasses import replace
from datetime import date

import pytest

from goldman.core.money import Money
from goldman.core.ports import RecurringStream
from goldman.core.recurring import is_current, monthly_amount, monthly_total, select


def stream(
    name: str = 'Netflix', amount: str = '15.49', frequency: str = 'MONTHLY', **changes
) -> RecurringStream:
    base = RecurringStream(
        stream_id=f's-{name}',
        account_id='acct-1',
        description=name.upper(),
        merchant_name=name,
        frequency=frequency,
        average_amount=-Money.parse(amount),
        last_amount=-Money.parse(amount),
        first_date=date(2026, 1, 5),
        last_date=date(2026, 11, 5),
        predicted_next_date=date(2026, 12, 5),
        is_active=True,
        status='MATURE',
        inflow=False,
    )
    return replace(base, **changes)


class TestMonthlyAmount:
    @pytest.mark.parametrize(
        ('frequency', 'amount', 'cents'),
        [
            ('MONTHLY', '15.49', -1549),
            ('ANNUALLY', '1200.00', -10000),
            ('WEEKLY', '10.00', -4333),
            ('BIWEEKLY', '100.00', -21667),
            ('SEMI_MONTHLY', '50.00', -10000),
        ],
    )
    def test_converts_each_frequency_to_a_monthly_average(self, frequency, amount, cents):
        result = monthly_amount(stream(amount=amount, frequency=frequency))

        assert result == Money(cents)

    def test_unknown_frequency_has_no_monthly_amount(self):
        assert monthly_amount(stream(frequency='UNKNOWN')) is None

    def test_keeps_the_currency(self):
        eur = stream(average_amount=Money(-1000, 'EUR'))

        assert monthly_amount(eur) == Money(-1000, 'EUR')


class TestIsCurrent:
    def test_active_mature_stream_is_current(self):
        assert is_current(stream())

    def test_inactive_stream_is_not(self):
        assert not is_current(stream(is_active=False))

    def test_tombstoned_stream_is_not(self):
        assert not is_current(stream(status='TOMBSTONED'))

    def test_early_detection_counts(self):
        assert is_current(stream(status='EARLY_DETECTION'))


class TestSelect:
    def test_orders_by_monthly_cost_largest_first(self):
        small = stream('Netflix', '15.49')
        yearly = stream('Allstate', '1200.00', 'ANNUALLY')  # $100 a month
        weekly = stream('Coffee', '10.00', 'WEEKLY')  # $43.33 a month

        result = select([small, yearly, weekly])

        assert [s.name for s in result] == ['Allstate', 'Coffee', 'Netflix']

    def test_unknown_frequency_sorts_last(self):
        known = stream('A', '1.00')
        unknown = stream('Z', '999.00', 'UNKNOWN')

        assert [s.name for s in select([unknown, known])] == ['A', 'Z']

    def test_equal_costs_sort_by_name(self):
        result = select([stream('beta', '5.00'), stream('Alpha', '5.00')])

        assert [s.name for s in result] == ['Alpha', 'beta']

    def test_outflows_only_by_default(self):
        pay = stream('Payroll', '2400', inflow=True)

        assert select([stream(), pay]) == [stream()]

    def test_inflows_when_asked(self):
        pay = stream('Payroll', '2400', inflow=True)

        assert select([stream(), pay], inflows=True) == [pay]

    def test_ended_streams_hidden_unless_all(self):
        ended = stream('Gym', status='TOMBSTONED', is_active=False)

        assert select([ended]) == []
        assert select([ended], include_ended=True) == [ended]


class TestMonthlyTotal:
    def test_sums_monthly_amounts(self):
        streams = [stream('A', '10.00'), stream('B', '1200.00', 'ANNUALLY')]

        assert monthly_total(streams) == Money(-11000)

    def test_skips_unknown_frequency_and_other_currencies(self):
        streams = [
            stream('A', '10.00'),
            stream('B', '99.00', 'UNKNOWN'),
            stream('C', average_amount=Money(-5000, 'EUR')),
        ]

        assert monthly_total(streams) == Money(-1000)

    def test_empty_is_zero(self):
        assert monthly_total([]) == Money(0)
