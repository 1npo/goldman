from datetime import date, timedelta

import pytest

from goldman.core.models import (
    Budget,
    Category,
    CategorySpend,
    Classification,
    ClassificationSource,
    MonthSpend,
    TransactionCategory,
    TransactionId,
)
from goldman.core.money import Money
from goldman.core.periods import MONDAY, PeriodKind, period_containing
from goldman.core.repositories import UNCLASSIFIED
from tests import builders
from tests.builders import T0

NOV = period_containing(PeriodKind.MONTH, date(2026, 11, 1))


@pytest.fixture
def data(db):
    """November 2026 data. Spend in Nov: groceries $130.00 (3 transactions, one a
    refund), dining $40.00 (2), unclassified $7.00 (1), the archived Old $1.00 (1);
    transfers don't count. Monthly budgets: groceries $600, dining $100 ($50 from
    Nov 15), Old $10 (archived); weekly: travel $200."""
    with db.unit_of_work() as uow:
        uow.items.upsert(builders.item())
        uow.accounts.upsert(builders.account())
        ids: dict[str, int] = {}
        tids: dict[str, int] = {}
        for c in (
            Category('groceries'),
            Category('dining'),
            Category('transfers', counts_toward_spend=False),
            Category('travel'),
            Category('Old', archived_at=T0),
        ):
            budget_category = uow.categories.add(c)
            ids[c.name] = budget_category.category_id
            tids[c.name] = uow.transaction_categories.add(
                TransactionCategory(c.name, budget_category.category_id)
            ).transaction_category_id

        def add(txn_id, spend, category, on=date(2026, 11, 10), **changes):
            uow.transactions.upsert(
                builders.transaction(txn_id, spend=spend, on=on, **changes)
            )
            if category is not None:
                uow.classifications.add(
                    Classification(
                        TransactionId(txn_id),
                        tids[category],
                        ClassificationSource.RULE,
                        T0,
                    )
                )

        add('g1', '100.00', 'groceries')
        add('g2', '50.00', 'dining')
        add('g3', '-20.00', 'groceries')
        add('d1', '30.00', 'dining', on=date(2026, 11, 30))
        add(
            'd2',
            '10.00',
            'dining',
            on=date(2026, 12, 1),
            authorized_date=date(2026, 11, 30),
        )
        add('t1', '500.00', 'transfers')
        add('u1', '7.00', None)
        add('r1', '999.00', 'groceries')
        uow.transactions.mark_removed(TransactionId('r1'), T0)
        add('o1', '40.00', 'groceries', on=date(2026, 10, 31))
        add('x1', '1.00', 'Old')
        # g2 was recategorized: only the current classification counts.
        uow.classifications.add(
            Classification(
                TransactionId('g2'),
                tids['groceries'],
                ClassificationSource.MANUAL,
                T0 + timedelta(hours=1),
            )
        )

        def budget(category, kind, cap, effective):
            return uow.budgets.add_version(
                Budget(ids[category], kind, Money.parse(cap), effective)
            )

        budget('groceries', PeriodKind.MONTH, '600', date(2026, 11, 1))
        budget('dining', PeriodKind.MONTH, '100', date(2026, 10, 1))
        budget('dining', PeriodKind.MONTH, '50', date(2026, 11, 15))
        budget('travel', PeriodKind.WEEK, '200', date(2026, 11, 1))
        budget('Old', PeriodKind.MONTH, '10', date(2026, 11, 1))
        uow.commit()
    return db.analytics(), ids


class TestAnalyticsSpendByCategory:
    def test_sums_current_spend_largest_first(self, data):
        analytics, ids = data

        rows = analytics.spend_by_category(NOV)

        assert rows == [
            CategorySpend(ids['groceries'], 'groceries', Money(13000), 3),
            CategorySpend(ids['dining'], 'dining', Money(4000), 2),
            CategorySpend(None, UNCLASSIFIED, Money(700), 1),
            CategorySpend(ids['Old'], 'Old', Money(100), 1),
        ]

    def test_period_with_no_transactions_is_empty(self, data):
        analytics, _ = data

        rows = analytics.spend_by_category(
            period_containing(PeriodKind.MONTH, date(2025, 1, 1))
        )

        assert rows == []


class TestAnalyticsBudgetStatus:
    def test_monthly_budgets_in_effect_at_period_start(self, data):
        analytics, ids = data

        rows = analytics.budget_status(NOV)

        summary = [
            (r.category.name, r.budget.cap, r.spent, r.remaining, r.fraction)
            for r in rows
        ]
        assert summary == [
            ('dining', Money(10000), Money(4000), Money(6000), 0.4),
            ('groceries', Money(60000), Money(13000), Money(47000), 130 / 600),
        ]
        assert rows[0].category.category_id == ids['dining']

    def test_version_effective_mid_month_applies_next_month(self, data):
        analytics, _ = data

        rows = analytics.budget_status(
            period_containing(PeriodKind.MONTH, date(2026, 12, 1))
        )

        dining = next(r for r in rows if r.category.name == 'dining')
        assert dining.budget.cap == Money(5000)
        assert dining.spent == Money(0)

    def test_weekly_period_shows_only_weekly_budgets(self, data):
        analytics, _ = data

        rows = analytics.budget_status(
            period_containing(PeriodKind.WEEK, date(2026, 11, 9), MONDAY)
        )

        assert [(r.category.name, r.spent) for r in rows] == [('travel', Money(0))]


class TestAnalyticsMonthlyTrend:
    def test_months_oldest_first_with_zero_months(self, data):
        analytics, _ = data

        trend = analytics.monthly_trend(3, date(2026, 11, 21))

        assert trend == [
            MonthSpend(period_containing(PeriodKind.MONTH, date(2026, 9, 1)), Money(0)),
            MonthSpend(
                period_containing(PeriodKind.MONTH, date(2026, 10, 1)), Money(4000)
            ),
            MonthSpend(NOV, Money(17800)),
        ]

    def test_zero_months_raises_value_error(self, data):
        analytics, _ = data

        with pytest.raises(ValueError):
            analytics.monthly_trend(0, date(2026, 11, 21))
