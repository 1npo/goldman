from datetime import date, datetime

import pytest

from goldman.core.models import (
    Account,
    Budget,
    Category,
    Classification,
    ClassificationSource,
    SentLogKey,
    TransactionCategory,
    TransactionId,
)
from goldman.core.money import Money
from goldman.core.periods import PeriodKind
from tests import builders

NAIVE = datetime(2026, 11, 21, 12, 0)


class TestTransactionPeriodDate:
    def test_authorized_date_wins_when_present(self):
        txn = builders.transaction(
            on=date(2026, 12, 1), authorized_date=date(2026, 11, 30)
        )

        assert txn.period_date == date(2026, 11, 30)

    def test_falls_back_to_date(self):
        txn = builders.transaction(on=date(2026, 12, 1))

        assert txn.period_date == date(2026, 12, 1)


class TestTransactionSpend:
    @pytest.mark.parametrize(
        ('amount', 'spend'),
        [(Money(-1234), Money(1234)), (Money(500), Money(-500))],
        ids=['purchase', 'refund'],
    )
    def test_is_the_negated_amount(self, amount, spend):
        assert builders.transaction(amount=amount).spend == spend


class TestTimestampsMustBeAware:
    @pytest.mark.parametrize(
        'build',
        [
            lambda: builders.item(updated_at=NAIVE),
            lambda: builders.account(retired_at=NAIVE),
            lambda: builders.transaction(first_seen_at=NAIVE),
            lambda: builders.transaction(removed_at=NAIVE),
            lambda: Category('dining', archived_at=NAIVE),
            lambda: Classification(
                TransactionId('t'), None, ClassificationSource.JEV, NAIVE
            ),
        ],
        ids=['item', 'account', 'first-seen', 'removed', 'category', 'classification'],
    )
    def test_naive_datetime_raises_value_error(self, build):
        with pytest.raises(ValueError, match='timezone-aware'):
            build()

    def test_none_is_allowed_for_optional_timestamps(self):
        account = builders.account(retired_at=None)

        assert isinstance(account, Account)


class TestCategory:
    def test_blank_name_raises_value_error(self):
        with pytest.raises(ValueError):
            Category('  ')


class TestTransactionCategory:
    def test_blank_name_raises_value_error(self):
        with pytest.raises(ValueError):
            TransactionCategory('  ', 1)

    def test_naive_archived_at_raises_value_error(self):
        with pytest.raises(ValueError, match='timezone-aware'):
            TransactionCategory('utility-gas', 1, archived_at=NAIVE)


class TestBudget:
    @pytest.mark.parametrize('cents', [0, -100], ids=['zero', 'negative'])
    def test_non_positive_cap_raises_value_error(self, cents):
        with pytest.raises(ValueError):
            Budget(1, PeriodKind.MONTH, Money(cents), date(2026, 11, 1))

    def test_none_cap_ends_the_budget(self):
        budget = Budget(1, PeriodKind.MONTH, None, date(2026, 11, 1))

        assert budget.cap is None

    def test_non_positive_threshold_raises_value_error(self):
        with pytest.raises(ValueError):
            Budget(1, PeriodKind.MONTH, Money(100), date(2026, 11, 1), (0.5, 0))


class TestSentLogKey:
    def test_empty_subject_becomes_none(self):
        assert SentLogKey('alert', subject_id='') == SentLogKey('alert')

    def test_int_threshold_equals_float_threshold(self):
        assert SentLogKey('alert', threshold=1) == SentLogKey('alert', threshold=1.0)

    def test_empty_kind_raises_value_error(self):
        with pytest.raises(ValueError):
            SentLogKey('')
