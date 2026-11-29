from dataclasses import replace
from datetime import UTC, date, datetime

import pytest

from goldman.core import insights as ins
from goldman.core.models import BalanceSnapshot, Budget, BudgetStatus, Category
from goldman.core.money import Money
from goldman.core.periods import PeriodKind, period_containing
from tests import builders

NOV = period_containing(PeriodKind.MONTH, date(2026, 11, 1))
TODAY = date(2026, 11, 15)


def spend(on, amount, merchant='Shop', category='dining', *, counts=True, tid=None):
    txn = builders.transaction(
        tid or f'{merchant}-{on}-{amount}',
        spend=amount,
        on=on,
        merchant_name=merchant,
        name=merchant,
    )
    return ins.Entry(txn, category, counts)


def income(on, amount, category='income'):
    txn = builders.transaction(
        f'in-{on}-{amount}', on=on, merchant_name='Employer', name='Employer'
    )
    return ins.Entry(replace(txn, amount=Money.parse(amount)), category, False)


def status(name, cap, spent):
    category = Category(name, category_id=1)
    budget = Budget(1, PeriodKind.MONTH, Money(cap), date(2026, 1, 1))
    return BudgetStatus(category, budget, Money(spent), Money(cap - spent), spent / cap)


class TestPace:
    def test_flags_spending_that_outruns_the_calendar(self):
        # Half the month gone (day 15 of 30).
        lines = ins.pace(
            [
                status('ok', 10000, 4000),
                status('hot', 10000, 7500),
                status('over', 10000, 12000),
            ],
            NOV,
            TODAY,
        )

        assert {p.status.category.name: p.level for p in lines} == {
            'ok': 'ok',
            'hot': 'ahead',
            'over': 'over',
        }

    def test_slightly_ahead_is_a_watch(self):
        (line,) = ins.pace([status('x', 10000, 5200)], NOV, TODAY)

        assert line.level == 'watch'

    def test_orders_the_furthest_ahead_first(self):
        lines = ins.pace([status('a', 10000, 1000), status('b', 10000, 9000)], NOV, TODAY)

        assert [p.status.category.name for p in lines] == ['b', 'a']

    def test_elapsed_is_clamped_outside_the_period(self):
        assert ins.elapsed_fraction(NOV, date(2026, 10, 1)) == 0.0
        assert ins.elapsed_fraction(NOV, date(2026, 12, 1)) == 1.0
        assert ins.elapsed_fraction(NOV, date(2026, 11, 30)) == 1.0


class TestCashflow:
    def test_income_spend_net_savings_rate_and_running_total(self):
        entries = [
            income(date(2026, 10, 1), '1000.00'),
            spend(date(2026, 10, 5), '400.00'),
            income(date(2026, 11, 1), '1000.00'),
            spend(date(2026, 11, 5), '1200.00'),
            spend(date(2026, 11, 6), '50.00', category='transfers', counts=False),
        ]
        months = ins.months_ending(NOV, 2)

        flows = ins.cashflow(entries, months)

        assert [f.month.label for f in flows] == ['2026-10', '2026-11']
        assert [f.net.cents for f in flows] == [60000, -20000]
        assert flows[0].savings_rate == pytest.approx(0.6)
        assert flows[1].savings_rate == pytest.approx(-0.2)
        assert [m.cents for m in ins.running_net(flows)] == [60000, 40000]

    def test_no_income_has_no_savings_rate(self):
        assert ins.savings_rate(Money(0), Money(500)) is None

    def test_money_in_under_another_category_is_not_income(self):
        refund = income(date(2026, 11, 2), '20.00', category='shopping')

        assert ins.income_total([refund], NOV).cents == 0


class TestCategoryTrends:
    def entries(self):
        return [
            spend(date(2026, 8, 5), '100.00', category='groceries'),
            spend(date(2026, 9, 5), '100.00', category='groceries'),
            spend(date(2026, 10, 5), '100.00', category='groceries'),
            spend(date(2026, 11, 5), '142.00', category='groceries'),
            spend(date(2026, 11, 6), '30.00', category='travel'),
            spend(date(2026, 9, 6), '10.00', category='dining'),
            spend(date(2026, 11, 7), '12.00', category='dining'),
        ]

    def test_compares_this_month_to_last_and_the_three_month_average(self):
        trends = {t.name: t for t in ins.category_trends(self.entries(), NOV)}

        groceries = trends['groceries']
        assert groceries.this.cents == 14200
        assert groceries.last.cents == 10000
        assert groceries.average.cents == 10000
        assert groceries.delta == pytest.approx(0.42)
        assert groceries.history[-4:] == [10000, 10000, 10000, 14200]

    def test_new_categories_come_first_then_biggest_change(self):
        names = [t.name for t in ins.category_trends(self.entries(), NOV)]

        assert names == ['travel', 'dining', 'groceries']
        assert ins.category_trends(self.entries(), NOV)[0].delta is None

    def test_income_and_transfers_are_left_out(self):
        entries = [
            income(date(2026, 11, 1), '100.00'),
            spend(date(2026, 11, 2), '9.00', category='transfers', counts=False),
        ]

        assert ins.category_trends(entries, NOV) == []


class TestSpendSplit:
    def test_buckets_default_categories_and_treats_unknown_as_variable(self):
        entries = [
            spend(date(2026, 11, 1), '500.00', category='housing'),
            spend(date(2026, 11, 2), '300.00', category='groceries'),
            spend(date(2026, 11, 3), '200.00', category='dining'),
            spend(date(2026, 11, 4), '100.00', category='pets'),
        ]

        split = {s.bucket: s for s in ins.spend_split(entries, NOV)}

        assert split['fixed'].spend.cents == 50000
        assert split['variable'].spend.cents == 40000
        assert split['discretionary'].spend.cents == 20000
        assert split['fixed'].fraction == pytest.approx(500 / 1100)

    def test_empty_period_has_zero_fractions(self):
        assert [s.fraction for s in ins.spend_split([], NOV)] == [0.0, 0.0, 0.0]


class TestRecurring:
    def monthly(self, amounts, merchant='Netflix', day=3):
        months = [(2026, 6), (2026, 7), (2026, 8), (2026, 9), (2026, 10), (2026, 11)]
        return [
            spend(date(y, m, day), a, merchant, 'subscriptions')
            for (y, m), a in zip(months[-len(amounts) :], amounts, strict=True)
        ]

    def test_finds_a_monthly_charge_with_its_next_date_and_annual_cost(self):
        (rec,) = ins.detect_recurring(self.monthly(['15.49'] * 5), TODAY)

        assert (rec.merchant, rec.cadence) == ('Netflix', 'monthly')
        assert rec.amount.cents == 1549
        assert rec.last == date(2026, 11, 3)
        assert rec.next == date(2026, 12, 3)
        assert rec.annual.cents == 1549 * 12
        assert rec.increase is None

    def test_flags_a_price_increase(self):
        (rec,) = ins.detect_recurring(self.monthly(['15.49'] * 4 + ['17.99']), TODAY)

        assert rec.increase == Money(250)

    def test_ignores_erratic_amounts_and_irregular_gaps(self):
        erratic = self.monthly(['10.00', '90.00', '25.00', '60.00'], 'Grocer')
        irregular = [spend(date(2026, 11, d), '12.00', 'Cafe') for d in (1, 2, 9, 11, 14)]

        assert ins.detect_recurring(erratic + irregular, TODAY) == []

    def test_needs_three_charges_and_a_recent_one(self):
        two = self.monthly(['15.00'] * 2)
        stopped = [spend(date(2026, m, 1), '9.00', 'Old') for m in (2, 3, 4)]

        assert ins.detect_recurring(two + stopped, TODAY) == []

    def test_an_annual_charge_needs_only_two(self):
        entries = [
            spend(date(2025, 11, 30), '99.00', 'Prime', 'subscriptions'),
            spend(date(2026, 11, 28), '99.00', 'Prime', 'subscriptions'),
        ]

        (rec,) = ins.detect_recurring(entries, TODAY)

        assert rec.cadence == 'annual'
        assert rec.next == date(2027, 11, 28)

    def test_weekly(self):
        days = [
            date(2026, 10, 18),
            date(2026, 10, 25),
            date(2026, 11, 1),
            date(2026, 11, 8),
        ]

        (rec,) = ins.detect_recurring([spend(d, '5.00', 'W') for d in days], TODAY)

        assert rec.cadence == 'weekly'
        assert rec.next == date(2026, 11, 15)

    def test_month_end_charges_step_to_the_end_of_a_shorter_month(self):
        entries = [
            spend(date(2026, 8, 31), '10.00', 'Gym'),
            spend(date(2026, 9, 30), '10.00', 'Gym'),
            spend(date(2026, 10, 31), '10.00', 'Gym'),
        ]

        (rec,) = ins.detect_recurring(entries, date(2026, 11, 5))

        assert rec.next == date(2026, 11, 30)


class TestAnomalies:
    def history(self):
        return [spend(date(2026, 10, d), '20.00', f'Cafe{d}') for d in (1, 5, 9, 13)]

    def test_flags_a_purchase_far_above_the_categorys_typical_size(self):
        entries = self.history() + [spend(date(2026, 11, 3), '70.00', 'Cafe1')]

        (a,) = ins.anomalies(entries, NOV)

        assert a.typical == Money(2000)
        assert a.ratio == pytest.approx(3.5)
        assert a.flag == '3.5x typical'

    def test_flags_a_large_first_time_merchant(self):
        entries = self.history() + [spend(date(2026, 11, 3), '250.00', 'Brand New')]

        (a,) = ins.anomalies(entries, NOV)

        assert a.first_time
        assert 'first-time merchant' in a.flag

    def test_no_first_time_flag_without_any_history(self):
        (a,) = ins.anomalies([spend(date(2026, 11, 3), '250.00', 'Brand New')], NOV)

        assert not a.first_time and not a.flagged

    def test_lists_the_largest_first_and_keeps_small_flagged_ones(self):
        entries = (
            self.history()
            + [
                spend(date(2026, 11, 2), '500.00', 'Cafe1', 'housing'),
                spend(date(2026, 11, 3), '60.00', 'Cafe2'),
            ]
            + [
                spend(date(2026, 11, 4), f'{100 + n}.00', f'Big{n}', 'housing')
                for n in range(20)
            ]
        )

        rows = ins.anomalies(entries, NOV)

        amounts = [a.spend.cents for a in rows]
        assert amounts == sorted(amounts, reverse=True)
        assert any(a.entry.merchant == 'Cafe2' and a.flagged for a in rows)
        assert len(rows) <= ins.TOP_TRANSACTIONS * 2


class TestCalendar:
    def test_weekday_and_day_of_month_totals(self):
        entries = [
            spend(date(2026, 11, 2), '10.00'),  # Monday
            spend(date(2026, 11, 9), '5.00'),  # Monday
            spend(date(2026, 11, 8), '7.00'),  # Sunday
        ]

        weekday = ins.weekday_spend(entries, NOV)
        month_day = ins.month_day_spend(entries, NOV)

        assert weekday[0] == 1500 and weekday[6] == 700 and sum(weekday) == 2200
        assert month_day[1] == 1000 and month_day[8] == 500 and month_day[7] == 700


class TestMerchants:
    def test_counts_visits_average_ticket_and_change_from_the_prior_period(self):
        entries = [
            spend(date(2026, 10, 5), '100.00', 'Cafe'),
            spend(date(2026, 11, 1), '10.00', 'Cafe'),
            spend(date(2026, 11, 2), '20.00', 'cafe'),
            spend(date(2026, 11, 3), '300.00', 'Store'),
        ]

        store, cafe = ins.merchant_stats(entries, NOV)

        assert store.merchant == 'Store' and store.count == 1
        assert cafe.count == 2 and cafe.spend.cents == 3000
        assert cafe.average.cents == 1500
        assert cafe.change == pytest.approx(-0.7)
        assert store.change is None


class TestProjection:
    def test_adds_upcoming_recurring_and_the_recent_daily_rate(self):
        recurring = ins.detect_recurring(
            [spend(date(2026, m, 20), '10.00', 'Netflix') for m in (7, 8, 9, 10)], TODAY
        )
        entries = [spend(date(2026, 11, d), '10.00', f'S{d}') for d in range(2, 16)]

        p = ins.project(entries, NOV, TODAY, recurring, Money(90000))

        assert p.spent.cents == 14000
        assert p.upcoming.cents == 1000  # Netflix due the 20th
        assert p.daily_rate.cents == 1000  # $140 over the last 14 days
        assert p.days_left == 15
        assert p.total.cents == 14000 + 1000 + p.daily_rate.cents * 15
        assert p.budget == Money(90000)

    def test_none_when_today_is_outside_the_period(self):
        assert ins.project([], NOV, date(2026, 12, 2), [], None) is None


class TestYearOverYear:
    def test_compares_the_period_and_the_year_to_date_with_a_year_earlier(self):
        entries = [
            spend(date(2025, 1, 10), '50.00'),
            spend(date(2025, 11, 10), '100.00'),
            spend(date(2025, 12, 1), '999.00'),
            spend(date(2026, 1, 10), '60.00'),
            spend(date(2026, 11, 10), '150.00'),
        ]

        y = ins.year_over_year(entries, NOV, TODAY)

        assert (y.current.cents, y.previous.cents) == (15000, 10000)
        assert y.label == '2025-11'
        assert (y.ytd_current.cents, y.ytd_previous.cents) == (21000, 15000)
        assert y.change(y.current, y.previous) == pytest.approx(0.5)

    def test_needs_data_from_the_year_before(self):
        assert ins.year_over_year([spend(date(2026, 6, 1), '5.00')], NOV, TODAY) is None
        assert ins.year_over_year([], NOV, TODAY) is None


class TestBuildInsights:
    def test_summarizes_the_period(self):
        entries = [
            income(date(2026, 11, 1), '1000.00'),
            spend(date(2026, 11, 2), '250.00'),
        ]

        view = ins.build_insights(entries, [status('dining', 10000, 4000)], NOV, TODAY)

        assert view.spent.cents == 25000
        assert view.income.cents == 100000
        assert view.savings_rate == pytest.approx(0.75)
        assert view.budget_remaining == Money(6000)
        assert len(view.months) == ins.TREND_MONTHS
        assert view.months[-1].month.label == '2026-11'
        assert view.projection is not None

    def test_a_past_period_anchors_trends_on_its_own_month_and_has_no_projection(self):
        october = period_containing(PeriodKind.MONTH, date(2026, 10, 1))

        view = ins.build_insights([], [], october, TODAY)

        assert view.months[-1].month.label == '2026-10'
        assert view.projection is None
        assert view.budget_remaining is None

    def test_history_reaches_two_years_back(self):
        assert ins.history_start(NOV, TODAY) == date(2024, 11, 1)


def snap(account, day, current=None, available=None, hour=12, currency='USD'):
    return BalanceSnapshot(
        account,
        datetime(2026, 11, day, hour, tzinfo=UTC),
        None if current is None else Money(current, currency),
        None if available is None else Money(available, currency),
    )


class TestNetWorth:
    def test_assets_minus_what_is_owed_on_credit_and_loans(self):
        worth = ins.net_worth(
            [
                ('depository', snap('a', 1, 100000)),
                ('investment', snap('b', 1, 50000)),
                ('credit', snap('c', 1, 20000, 480000)),
                ('loan', snap('d', 1, 300000)),
            ]
        )

        assert (worth.assets, worth.liabilities, worth.net) == (
            Money(150000),
            Money(320000),
            Money(-170000),
        )

    def test_an_asset_without_a_current_balance_uses_available(self):
        assert ins.worth('depository', snap('a', 1, None, 7000)) == Money(7000)
        assert ins.worth('credit', snap('a', 1, None, 7000)) is None

    def test_other_currencies_and_empty_snapshots_are_left_out(self):
        worth = ins.net_worth(
            [
                ('depository', snap('a', 1, 500, currency='EUR')),
                ('depository', snap('b', 1)),
            ]
        )

        assert worth.net == Money(0)

    def test_liabilities_count_negative_per_account(self):
        assert ins.worth('credit', snap('c', 1, 20000)) == Money(-20000)


class TestNetWorthSeries:
    def accounts(self):
        return [
            builders.account('a'),
            builders.account('c', type='credit'),
        ]

    def test_carries_each_account_forward_to_days_it_was_not_read(self):
        history = [
            snap('a', 1, 100000),
            snap('c', 1, 30000),
            snap('a', 3, 120000),
        ]

        series = ins.net_worth_series(self.accounts(), history)

        assert [(p.day.day, p.worth.net.cents) for p in series] == [
            (1, 70000),
            (3, 90000),
        ]

    def test_the_last_snapshot_of_a_day_wins(self):
        history = [
            snap('a', 1, 100, hour=8),
            snap('a', 1, 300, hour=20),
            snap('a', 1, 200, hour=9),
        ]

        (point,) = ins.net_worth_series(self.accounts(), history)

        assert point.worth.assets == Money(300)

    def test_ignores_accounts_that_are_not_listed(self):
        history = [snap('gone', 1, 999999), snap('a', 1, 100)]

        (point,) = ins.net_worth_series(self.accounts(), history)

        assert point.worth.net == Money(100)

    def test_no_history_has_no_points(self):
        assert ins.net_worth_series(self.accounts(), []) == []
