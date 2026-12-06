from datetime import date

from goldman.core.models import (
    Budget,
    Classification,
    ClassificationSource,
    ItemStatus,
    LinkMethod,
    TransactionCategory,
    TransactionId,
    TransactionLink,
)
from goldman.core.money import Money
from goldman.core.periods import PeriodKind, period_containing
from goldman.core.reports import INCOME_CATEGORY as INCOME
from goldman.core.reports import build_report, due_report
from tests import builders
from tests.fakes.repositories import InMemoryDatabase
from tests.helpers import add_category

NOV = period_containing(PeriodKind.MONTH, date(2026, 11, 10))


def _classify(uow, txn_id: str, category_id: int) -> None:
    uow.classifications.add(
        Classification(
            TransactionId(txn_id), category_id, ClassificationSource.MANUAL, builders.T0
        )
    )


def _database() -> InMemoryDatabase:
    """November: $60 groceries (2 txns), $25 dining, $500 income, a $200 transfer
    out, one unclassified $5 charge; October: $50 groceries."""
    db = InMemoryDatabase()
    with db.unit_of_work() as uow:
        uow.items.upsert(builders.item())
        uow.accounts.upsert(builders.account())
        groceries, groceries_txn = add_category(uow, 'groceries')
        dining, dining_txn = add_category(uow, 'dining')
        _, transfers_txn = add_category(uow, 'transfers', counts_toward_spend=False)
        _, income_txn = add_category(uow, INCOME, counts_toward_spend=False)
        add_category(uow, 'travel')
        rows = [
            ('g1', '40.00', date(2026, 11, 3), "Trader Joe's", groceries_txn),
            ('g2', '20.00', date(2026, 11, 9), "Trader Joe's", groceries_txn),
            ('d1', '25.00', date(2026, 11, 5), 'Blue Bottle', dining_txn),
            ('t1', '200.00', date(2026, 11, 6), 'Savings', transfers_txn),
            ('u1', '5.00', date(2026, 11, 7), 'Mystery', None),
            ('o1', '50.00', date(2026, 10, 15), "Trader Joe's", groceries_txn),
        ]
        for txn_id, spend, on, merchant, category in rows:
            uow.transactions.upsert(
                builders.transaction(txn_id, spend=spend, on=on, merchant_name=merchant)
            )
            if category is not None:
                _classify(uow, txn_id, category.transaction_category_id)
        uow.transactions.upsert(
            builders.transaction('pay', amount=Money(50000), on=date(2026, 11, 1))
        )
        _classify(uow, 'pay', income_txn.transaction_category_id)
        uow.budgets.add_version(
            Budget(
                groceries.category_id, PeriodKind.MONTH, Money(40000), date(2026, 1, 1)
            )
        )
        uow.budgets.add_version(
            Budget(dining.category_id, PeriodKind.MONTH, Money(10000), date(2026, 1, 1))
        )
        uow.commit()
    return db


class TestDueReport:
    def test_day_is_yesterday(self):
        period = due_report(PeriodKind.DAY, date(2026, 11, 22))

        assert (period.start, period.end) == (date(2026, 11, 21), date(2026, 11, 22))

    def test_week_is_last_full_week(self):
        period = due_report(PeriodKind.WEEK, date(2026, 11, 22))

        assert period.start == date(2026, 11, 9)
        assert period.end == date(2026, 11, 16)

    def test_month_is_last_month(self):
        period = due_report(PeriodKind.MONTH, date(2026, 1, 1))

        assert period.label == '2025-12'

    def test_quarter_is_last_quarter(self):
        period = due_report(PeriodKind.QUARTER, date(2026, 1, 1))

        assert period.label == '2025-Q4'

    def test_year_is_last_year(self):
        period = due_report(PeriodKind.YEAR, date(2026, 1, 1))

        assert period.label == '2025'

    def test_week_start_sunday_shifts_the_week(self):
        period = due_report(PeriodKind.WEEK, date(2026, 11, 22), week_start=6)

        assert period.start == date(2026, 11, 15)


class TestBuildReport:
    def test_totals_leave_out_transfers(self):
        report = build_report(NOV, _database())

        assert report.money_in == Money(50000)
        assert report.money_out == Money(9000)
        assert report.spend == Money(9000)

    def test_linked_charge_counts_once_through_its_detail(self):
        db = _database()
        with db.unit_of_work() as uow:
            uow.transactions.upsert(
                builders.transaction('line', spend='40.00', on=date(2026, 11, 3))
            )
            uow.links.add(
                TransactionLink(
                    TransactionId('line'),
                    TransactionId('g1'),
                    LinkMethod.AUTO,
                    builders.T0,
                )
            )
            uow.commit()

        report = build_report(NOV, db)

        assert report.spend == Money(9000)

    def test_spend_compares_with_the_previous_period(self):
        report = build_report(NOV, _database())

        assert report.previous_spend == Money(5000)
        assert report.spend_change == Money(4000)

    def test_transaction_categories_roll_up_into_one_category_line(self):
        db = _database()
        with db.unit_of_work() as uow:
            groceries = uow.categories.by_name('groceries')
            produce = uow.transaction_categories.add(
                TransactionCategory('produce', groceries.category_id)
            )
            uow.transactions.upsert(
                builders.transaction('p1', spend='10.00', on=date(2026, 11, 8))
            )
            _classify(uow, 'p1', produce.transaction_category_id)
            uow.commit()

        report = build_report(NOV, db)

        lines = [c for c in report.categories if c.name == 'groceries']
        assert len(lines) == 1
        assert lines[0].spend == Money(7000)
        assert lines[0].count == 3
        assert 'produce' not in [c.name for c in report.categories]

    def test_categories_carry_budgets_largest_first(self):
        report = build_report(NOV, _database())

        names = [c.name for c in report.categories]
        groceries = report.categories[0]
        assert names[:3] == ['groceries', 'dining', 'unclassified']
        assert groceries.budget is not None
        assert groceries.budget.remaining == Money(0) + Money(40000) - Money(6000)

    def test_budgeted_category_without_spend_still_shows(self):
        db = _database()
        with db.unit_of_work() as uow:
            travel = uow.categories.by_name('travel')
            uow.budgets.add_version(
                Budget(
                    travel.category_id, PeriodKind.MONTH, Money(9000), date(2026, 1, 1)
                )
            )
            uow.commit()

        report = build_report(NOV, db)

        assert report.categories[-1].name == 'travel'
        assert report.categories[-1].spend == Money.zero()

    def test_merchants_sum_by_merchant(self):
        report = build_report(NOV, _database())

        assert (report.merchants[0].name, report.merchants[0].spend) == (
            "Trader Joe's",
            Money(6000),
        )
        assert report.merchants[0].count == 2

    def test_largest_transactions_exclude_transfers_and_income(self):
        report = build_report(NOV, _database())

        assert [t.spend for t in report.largest] == [
            Money(4000),
            Money(2500),
            Money(2000),
            Money(500),
        ]
        assert report.largest[0].category == 'groceries'
        assert report.largest[0].account == 'Plaid Checking'

    def test_review_count_counts_unclassified(self):
        report = build_report(NOV, _database())

        assert report.review_count == 1

    def test_attention_lists_items_that_need_login(self):
        db = _database()
        with db.unit_of_work() as uow:
            uow.items.upsert(
                builders.item(
                    'item-2',
                    institution_name='Bank Two',
                    status=ItemStatus.LOGIN_REQUIRED,
                )
            )
            uow.commit()

        report = build_report(NOV, db)

        assert report.attention == ('Bank Two: login_required',)

    def test_daily_report_shows_month_to_date_budgets(self):
        day = period_containing(PeriodKind.DAY, date(2026, 11, 9))

        report = build_report(day, _database())

        assert report.budget_period == NOV
        assert report.categories[0].budget is not None

    def test_quarterly_report_sums_monthly_caps(self):
        quarter = period_containing(PeriodKind.QUARTER, date(2026, 11, 10))

        report = build_report(quarter, _database())

        groceries = next(c for c in report.categories if c.name == 'groceries')
        assert groceries.budget is not None
        assert groceries.budget.cap == Money(120000)
        assert groceries.budget.spent == Money(11000)

    def test_empty_period_reports_zeroes(self):
        report = build_report(
            period_containing(PeriodKind.MONTH, date(2025, 1, 1)), _database()
        )

        assert report.spend == Money.zero()
        assert report.categories == ()
        assert report.budget_period is None or report.budget_period.label == '2025-01'
