from dataclasses import replace
from datetime import date

import pytest

from goldman.app.tui.service import TransactionQuery
from goldman.core.errors import BudgetError, InvalidAmountError, RuleError
from goldman.core.models import ClassificationSource, ItemStatus, MatchKind, RuleField
from goldman.core.money import Money
from goldman.core.periods import PeriodKind
from tests import builders
from tests.fakes.tui import seeded_service


@pytest.fixture
def service():
    return seeded_service()[0]


def merchants(rows) -> list[str]:
    return [r.merchant for r in rows]


class TestCurrentPeriod:
    def test_is_the_month_of_the_clock(self, service):
        period = service.current_period()

        assert period.kind is PeriodKind.MONTH
        assert period.start == date(2026, 11, 1)

    def test_previous_and_next_step_a_month(self, service):
        period = service.current_period()

        assert service.previous(period).start == date(2026, 10, 1)
        assert service.next(period).start == date(2026, 12, 1)


class TestBudgets:
    def test_lists_cap_spent_and_remaining(self, service):
        statuses = {s.category.name: s for s in service.budgets(service.current_period())}

        assert statuses['groceries'].spent.cents == 12000
        assert statuses['groceries'].remaining.cents == 28000
        assert statuses['dining'].fraction > 1.0


class TestTransactions:
    def test_returns_all_newest_first_with_category_and_source(self, service):
        rows = service.transactions(TransactionQuery())

        assert merchants(rows)[:2] == ['Corner Deli', 'Mystery Shop']
        by_name = {r.merchant: r for r in rows}
        assert by_name["Trader Joe's"].category.name == 'groceries'
        assert by_name["Trader Joe's"].source is ClassificationSource.RULE
        assert by_name['Corner Deli'].category is None

    def test_text_filter_matches_ignoring_case(self, service):
        rows = service.transactions(TransactionQuery(text='blue'))

        assert merchants(rows) == ['Blue Bottle']

    def test_review_only_keeps_uncategorized(self, service):
        rows = service.transactions(TransactionQuery(review_only=True))

        assert merchants(rows) == ['Corner Deli', 'Mystery Shop']

    def test_category_filter(self, service):
        groceries = next(c for c in service.categories() if c.name == 'groceries')

        rows = service.transactions(TransactionQuery(category_id=groceries.category_id))

        assert merchants(rows) == ['Whole Foods', "Trader Joe's"]

    def test_account_filter(self, service):
        card = next(a for a, name in service.accounts() if name == 'Card')

        rows = service.transactions(TransactionQuery(account_id=card))

        assert merchants(rows) == ['Mystery Shop', 'Blue Bottle']

    def test_date_range_is_inclusive_at_both_ends(self, service):
        rows = service.transactions(
            TransactionQuery(since=date(2026, 11, 9), until=date(2026, 11, 15))
        )

        assert merchants(rows) == ['Mystery Shop', 'Blue Bottle', 'Whole Foods']

    def test_limit_caps_rows(self, service):
        assert len(service.transactions(TransactionQuery(limit=2))) == 2


class TestAnalytics:
    def test_reports_categories_merchants_and_a_twelve_month_trend(self, service):
        view = service.analytics(service.current_period())

        assert view.by_category[0].name == 'groceries'
        assert view.merchants[0].merchant == 'Blue Bottle'
        assert len(view.trend) == 12
        assert view.trend[-1].spend.cents == 25374


class TestStatus:
    def test_reports_sync_time_attention_and_review_count(self, service):
        status = service.status()

        assert status.environment == 'sandbox'
        assert status.review_count == 2
        assert [i.status for i in status.attention] == [ItemStatus.LOGIN_REQUIRED]
        assert status.last_sync['Second Bank'] is None
        assert status.last_sync['First Platypus Bank'] is not None


class TestRecategorize:
    def test_records_a_manual_classification(self):
        service, db = seeded_service()
        travel = next(c for c in service.categories() if c.name == 'travel')

        service.recategorize('t4', travel)

        with db.unit_of_work() as uow:
            current = uow.classifications.current('t4')
        assert current.category_id == travel.category_id
        assert current.source is ClassificationSource.MANUAL

    def test_with_a_rule_stores_it_and_calls_back(self):
        calls = []
        service, db = seeded_service(on_categorized=lambda: calls.append(1))
        travel = next(c for c in service.categories() if c.name == 'travel')
        rule = service.proposed_rule('t4', travel)

        result = service.recategorize('t4', travel, rule)

        with db.unit_of_work() as uow:
            rules = uow.rules.list()
        assert [r.pattern for r in rules] == ['Mystery Shop']
        assert rules[0].field is RuleField.MERCHANT
        assert result.rule is not None
        assert calls == [1]

    def test_rule_categorizes_other_matching_review_items(self):
        service, db = seeded_service()
        travel = next(c for c in service.categories() if c.name == 'travel')
        with db.unit_of_work() as uow:
            uow.transactions.upsert(
                builders.transaction(
                    't6',
                    spend='9.00',
                    on=date(2026, 11, 19),
                    merchant_name='Mystery Shop',
                    name='Mystery Shop',
                )
            )
            uow.commit()
        rule = service.proposed_rule('t4', travel)

        result = service.recategorize('t4', travel, rule)

        assert result.also_categorized == 1

    def test_invalid_rule_raises_and_changes_nothing(self):
        service, db = seeded_service()
        travel = next(c for c in service.categories() if c.name == 'travel')
        rule = service.proposed_rule('t4', travel)
        with pytest.raises(RuleError):
            service.recategorize('t4', travel, replace(rule, pattern=''))

        with db.unit_of_work() as uow:
            assert uow.classifications.current('t4') is None


class TestSetBudget:
    def test_edit_applies_from_the_start_of_this_period(self, service):
        dining = next(c for c in service.categories() if c.name == 'dining')

        service.set_budget(dining, PeriodKind.MONTH, '150.00')

        statuses = {s.category.name: s for s in service.budgets(service.current_period())}
        assert statuses['dining'].budget.cap == Money(15000)

    def test_adds_a_budget_of_another_kind(self, service):
        dining = next(c for c in service.categories() if c.name == 'dining')

        service.set_budget(dining, PeriodKind.WEEK, '30')

        week = service.current_period(PeriodKind.WEEK)
        assert [s.category.name for s in service.budgets(week)] == ['dining']

    def test_bad_amount_raises(self, service):
        dining = next(c for c in service.categories() if c.name == 'dining')

        with pytest.raises(InvalidAmountError):
            service.set_budget(dining, PeriodKind.MONTH, 'lots')

    def test_zero_cap_raises(self, service):
        dining = next(c for c in service.categories() if c.name == 'dining')

        with pytest.raises(BudgetError):
            service.set_budget(dining, PeriodKind.MONTH, '0')


class TestRuleOptions:
    def test_merchant_transaction_offers_exact_contains_and_name(self, service):
        travel = next(c for c in service.categories() if c.name == 'travel')

        options = service.rule_options('t4', travel)

        assert [o.label for o in options] == [
            'No rule',
            "Exact merchant 'Mystery Shop'",
            "Merchant contains 'Mystery Shop'",
            "Exact name 'Mystery Shop'",
        ]
        assert options[0].rule is None
        assert [o.rule.match_kind for o in options[1:]] == [
            MatchKind.EXACT,
            MatchKind.CONTAINS,
            MatchKind.EXACT,
        ]

    def test_transaction_without_a_merchant_offers_name_rules_only(self, service):
        travel = next(c for c in service.categories() if c.name == 'travel')
        with service._db.unit_of_work() as uow:
            uow.transactions.upsert(
                builders.transaction('t9', merchant_name=None, name='ACH PAYMENT')
            )
            uow.commit()

        options = service.rule_options('t9', travel)

        assert [o.label for o in options] == [
            'No rule',
            "Exact name 'ACH PAYMENT'",
            "Name contains 'ACH PAYMENT'",
        ]


class TestCurrentPeriodKinds:
    def test_week_period_starts_on_the_week_start(self, service):
        period = service.current_period(PeriodKind.WEEK)

        assert period.start == date(2026, 11, 16)
