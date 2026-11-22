"""`AnalyticsRepository` over the SQLite views, with periods passed as parameters."""

import sqlite3
from collections.abc import Callable
from contextlib import closing
from datetime import date

from goldman.adapters.sqlite import mappers as m
from goldman.adapters.sqlite.repositories import translate_errors
from goldman.core.models import BudgetStatus, CategorySpend, MonthSpend
from goldman.core.money import Money
from goldman.core.periods import Period, PeriodKind, period_containing, previous_period
from goldman.core.repositories import UNCLASSIFIED

_IN_PERIOD = 'period_date >= :start AND period_date < :end AND counts_toward_spend = 1'

_SPEND_BY_CATEGORY = f"""
SELECT category_id, coalesce(category_name, :unclassified) AS name,
       sum(spend_cents) AS spend_cents, count(*) AS n
FROM v_transactions
WHERE {_IN_PERIOD}
GROUP BY category_id
ORDER BY spend_cents DESC, name COLLATE NOCASE
"""

_BUDGET_STATUS = f"""
WITH
    in_effect AS (
        SELECT b.*, row_number() OVER (
            PARTITION BY b.category_id ORDER BY b.effective_from DESC, b.budget_id DESC
        ) AS recency
        FROM budgets AS b
        WHERE b.effective_from <= :start
    ),
    spent AS (
        SELECT category_id, sum(spend_cents) AS cents
        FROM v_transactions
        WHERE {_IN_PERIOD} AND category_id IS NOT NULL
        GROUP BY category_id
    )
SELECT e.budget_id, e.category_id, e.period_kind, e.cap_cents, e.currency,
       e.effective_from, e.thresholds_json,
       c.name, c.counts_toward_spend, c.archived_at, c.description,
       coalesce(s.cents, 0) AS spent_cents
FROM in_effect AS e
JOIN categories AS c ON c.category_id = e.category_id
LEFT JOIN spent AS s ON s.category_id = e.category_id
WHERE e.recency = 1 AND e.cap_cents IS NOT NULL AND e.period_kind = :kind
  AND c.archived_at IS NULL
ORDER BY c.name, c.category_id
"""

_MONTHLY = f"""
SELECT substr(period_date, 1, 7) AS month, sum(spend_cents) AS spend_cents
FROM v_transactions
WHERE {_IN_PERIOD}
GROUP BY month
"""


class SqliteAnalytics:
    def __init__(self, connect: Callable[[], sqlite3.Connection]):
        self._connect = connect

    def _query(self, what: str, sql: str, params: dict) -> list[sqlite3.Row]:
        with translate_errors(what), closing(self._connect()) as conn:
            return conn.execute(sql, params).fetchall()

    @staticmethod
    def _range(period: Period) -> dict[str, str]:
        return {'start': m.day(period.start), 'end': m.day(period.end)}

    def spend_by_category(self, period: Period) -> list[CategorySpend]:
        rows = self._query(
            'Reading spend by category',
            _SPEND_BY_CATEGORY,
            self._range(period) | {'unclassified': UNCLASSIFIED},
        )
        return [
            CategorySpend(r['category_id'], r['name'], Money(r['spend_cents']), r['n'])
            for r in rows
        ]

    def budget_status(self, period: Period) -> list[BudgetStatus]:
        rows = self._query(
            'Reading budget status',
            _BUDGET_STATUS,
            self._range(period) | {'kind': period.kind.value},
        )
        result = []
        for r in rows:
            budget = m.to_budget(r)
            spent = Money(r['spent_cents'], budget.cap.currency)
            result.append(
                BudgetStatus(
                    m.to_category(r),
                    budget,
                    spent,
                    budget.cap - spent,
                    spent.cents / budget.cap.cents,
                )
            )
        return result

    def monthly_trend(self, months: int, today: date) -> list[MonthSpend]:
        if months < 1:
            raise ValueError(f'months must be at least 1, got {months}')
        periods = [period_containing(PeriodKind.MONTH, today)]
        for _ in range(months - 1):
            periods.insert(0, previous_period(periods[0]))
        span = {'start': m.day(periods[0].start), 'end': m.day(periods[-1].end)}
        rows = self._query('Reading the monthly trend', _MONTHLY, span)
        by_month = {r['month']: r['spend_cents'] for r in rows}
        return [MonthSpend(p, Money(by_month.get(p.label, 0))) for p in periods]
