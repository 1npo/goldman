from datetime import UTC, date, datetime, timedelta, timezone

import pytest

from goldman.adapters.sqlite import mappers as m
from goldman.core.models import (
    Budget,
    Category,
    Classification,
    ClassificationSource,
    ItemId,
    ItemStatus,
    MatchKind,
    Rule,
    RuleField,
    RuleOrigin,
    SentLogEntry,
    SentLogKey,
    SentStatus,
    SyncCursor,
    TransactionCategory,
    TransactionId,
)
from goldman.core.money import Money
from goldman.core.periods import PeriodKind
from tests import builders
from tests.builders import T0


class TestTs:
    def test_converts_to_utc_text_with_microseconds(self):
        eastern = datetime(2026, 11, 21, 7, 0, tzinfo=timezone(timedelta(hours=-5)))

        assert m.ts(eastern) == '2026-11-21T12:00:00.000000+00:00'

    def test_naive_datetime_raises_value_error(self):
        with pytest.raises(ValueError):
            m.ts(datetime(2026, 11, 21))

    def test_none_stays_none(self):
        assert m.ts(None) is None


class TestToTs:
    def test_reads_back_the_same_instant(self):
        assert m.to_ts(m.ts(T0)) == T0
        assert m.to_ts(m.ts(T0)).tzinfo is not None


class TestItemMapping:
    def test_round_trips(self):
        item = builders.item(status=ItemStatus.LOGIN_REQUIRED, error_code='X')

        assert m.to_item(m.item_row(item)) == item

    def test_status_is_stored_as_its_value(self):
        assert m.item_row(builders.item())['status'] == 'ok'


class TestAccountMapping:
    def test_round_trips(self):
        account = builders.account(retired_at=T0, mask=None)

        assert m.to_account(m.account_row(account)) == account


class TestTransactionMapping:
    def test_round_trips(self):
        txn = builders.transaction(
            authorized_date=date(2026, 11, 19),
            pending_transaction_id=TransactionId('p'),
            pending=True,
            removed_at=T0,
        )

        assert m.to_transaction(m.transaction_row(txn)) == txn

    def test_row_stores_cents_currency_and_period_date(self):
        txn = builders.transaction(
            amount=Money(-1234, 'CAD'),
            on=date(2026, 12, 1),
            authorized_date=date(2026, 11, 30),
        )

        row = m.transaction_row(txn)

        assert (row['amount_cents'], row['currency']) == (-1234, 'CAD')
        assert (row['date'], row['period_date']) == ('2026-12-01', '2026-11-30')
        assert row['pending'] == 0


class TestTransactionCategoryMapping:
    def test_round_trips_with_description_and_archive(self):
        category = TransactionCategory('utility-gas', 4, T0, 8, 'Gas bills')

        row = m.transaction_category_row(category)

        assert row['budget_category_id'] == 4
        assert m.to_transaction_category(row) == category


class TestCategoryMapping:
    def test_round_trips(self):
        category = Category('transfers', False, T0, 7)

        assert m.to_category(m.category_row(category)) == category


class TestBudgetMapping:
    @pytest.mark.parametrize(
        'budget',
        [
            Budget(3, PeriodKind.QUARTER, Money(90000), date(2026, 10, 1), (0.5,), 9),
            Budget(3, PeriodKind.MONTH, None, date(2026, 12, 1), None, 10),
        ],
        ids=['cap-and-thresholds', 'ended'],
    )
    def test_round_trips(self, budget):
        assert m.to_budget(m.budget_row(budget)) == budget


class TestClassificationMapping:
    def test_round_trips(self):
        c = Classification(
            TransactionId('t'),
            None,
            ClassificationSource.JEV,
            T0,
            0.4,
            None,
            'jev',
            False,
            5,
        )

        assert m.to_classification(m.classification_row(c)) == c


class TestRuleMapping:
    @pytest.mark.parametrize(
        ('min_spend', 'max_spend'),
        [(None, None), (Money(100), None), (None, Money(500, 'CAD'))],
        ids=['no-bounds', 'min', 'max-cad'],
    )
    def test_round_trips(self, min_spend, max_spend):
        rule = Rule(
            1,
            RuleField.NAME,
            'UBER',
            MatchKind.CONTAINS,
            4,
            RuleOrigin.USER,
            min_spend,
            max_spend,
            True,
            8,
        )

        assert m.to_rule(m.rule_row(rule)) == rule


class TestSyncCursorMapping:
    def test_round_trips(self):
        cursor = SyncCursor(ItemId('i'), 'abc', T0)

        assert m.to_sync_cursor(m.sync_cursor_row(cursor)) == cursor


class TestSentLogKeyRow:
    def test_missing_parts_become_empty_strings(self):
        row = m.sent_log_key_row(SentLogKey('report_daily'))

        assert row == {
            'kind': 'report_daily',
            'period_start': '',
            'category_id': '',
            'threshold': '',
            'subject_id': '',
        }

    def test_parts_are_text(self):
        row = m.sent_log_key_row(SentLogKey('k', date(2026, 11, 1), 3, 0.8, 'lin'))

        assert row == {
            'kind': 'k',
            'period_start': '2026-11-01',
            'category_id': '3',
            'threshold': '0.8',
            'subject_id': 'lin',
        }


class TestToSentLogEntry:
    @pytest.mark.parametrize(
        'key',
        [SentLogKey('k'), SentLogKey('k', date(2026, 11, 1), 3, 0.8, 'lin')],
        ids=['bare', 'full'],
    )
    def test_round_trips_key_and_status(self, key):
        sent_at = datetime(2026, 11, 21, 13, tzinfo=UTC)
        row = m.sent_log_key_row(key) | {
            'status': 'sent',
            'claimed_at': m.ts(T0),
            'sent_at': m.ts(sent_at),
        }

        assert m.to_sent_log_entry(row) == SentLogEntry(key, SentStatus.SENT, T0, sent_at)
