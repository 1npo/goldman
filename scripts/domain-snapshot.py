"""Print, as JSON, what the Python domain code computes from a goldman database.

The Rust test `crates/goldman/tests/parity.rs` computes the same snapshot with the
Rust domain code and compares. It reads the database and writes nothing: the
reconciliation is a dry run.

    uv run python scripts/domain-snapshot.py DATABASE YYYY-MM-DD

Run it only on a copy of a real database: opening one migrates it.
"""

import json
import sys
from datetime import UTC, date, datetime
from pathlib import Path

from goldman.adapters.sqlite import open_database
from goldman.core import insights as ins
from goldman.core.alerts import ChargeAlert, evaluate_alerts
from goldman.core.budgets import current_budgets
from goldman.core.classification import review_queue
from goldman.core.models import SentLogKey
from goldman.core.money import Money
from goldman.core.periods import PeriodKind, period_containing, previous_period
from goldman.core.reconcile import reconcile_database
from goldman.core.reports import REPORT_KINDS, build_report, due_report
from goldman.core.repositories import TransactionFilter
from goldman.core.transaction_categories import (
    budget_categories_by_transaction_category,
)

THRESHOLDS = (0.5, 0.8, 1.0)
SINGLE_CHARGE_OVER = Money(25000)
CATEGORY_LIMITS = {'dining': Money(5000)}
TREND_MONTHS = 12


class _Clock:
    """Reconciliation stamps links with this; a dry run stores none."""

    def now(self) -> datetime:
        return datetime(2000, 1, 1, tzinfo=UTC)

    def today(self) -> date:
        return date(2000, 1, 1)


def _money(m: Money | None):
    return None if m is None else [m.cents, m.currency]


def _key(k: SentLogKey) -> list:
    return [
        k.kind,
        k.period_start and k.period_start.isoformat(),
        k.category_id,
        k.threshold,
        k.subject_id,
    ]


def _period(p) -> list:
    return [p.kind.value, p.start.isoformat(), p.end.isoformat()]


def _months(today: date) -> list:
    month = period_containing(PeriodKind.MONTH, today)
    out = [month]
    for _ in range(2):
        out.insert(0, previous_period(out[0]))
    return out


def _insight_periods(today: date) -> list:
    return [
        period_containing(PeriodKind.MONTH, today),
        previous_period(period_containing(PeriodKind.MONTH, today)),
        period_containing(PeriodKind.WEEK, today),
        period_containing(PeriodKind.YEAR, today),
    ]


def _report(r) -> dict:
    return {
        'title': r.title,
        'period': _period(r.period),
        'money_in': _money(r.money_in),
        'money_out': _money(r.money_out),
        'spend': _money(r.spend),
        'previous_spend': _money(r.previous_spend),
        'categories': [
            [
                c.name,
                _money(c.spend),
                c.count,
                c.budget
                and [
                    _money(c.budget.cap),
                    _money(c.budget.spent),
                    _money(c.budget.remaining),
                    c.budget.fraction,
                ],
            ]
            for c in r.categories
        ],
        'merchants': [[m.name, _money(m.spend), m.count] for m in r.merchants],
        'largest': [
            [t.date.isoformat(), t.name, t.account, t.category, _money(t.spend)]
            for t in r.largest
        ],
        'budget_period': r.budget_period and _period(r.budget_period),
        'review_count': r.review_count,
        'attention': list(r.attention),
    }


def _entries(uow, since: date, until: date) -> list[ins.Entry]:
    budget_of = budget_categories_by_transaction_category(uow)
    entries = []
    for txn in uow.transactions.list(TransactionFilter(since=since, until=until)):
        current = uow.classifications.current(txn.transaction_id)
        category = (
            budget_of.get(current.transaction_category_id)
            if current is not None and current.transaction_category_id is not None
            else None
        )
        entries.append(
            ins.Entry(
                txn,
                category.name if category else None,
                category.counts_toward_spend if category else True,
            )
        )
    return entries


def _insights(v: ins.Insights) -> dict:
    return {
        'spent': _money(v.spent),
        'income': _money(v.income),
        'savings_rate': v.savings_rate,
        'budget_remaining': _money(v.budget_remaining),
        'pace': [[p.status.category.name, p.level, p.elapsed, p.gap] for p in v.pace],
        'projection': v.projection
        and [
            _money(v.projection.spent),
            _money(v.projection.upcoming),
            _money(v.projection.daily_rate),
            v.projection.days_left,
            _money(v.projection.budget),
            _money(v.projection.total),
        ],
        'months': [
            [f.month.label, _money(f.income), _money(f.spend), f.savings_rate]
            for f in v.months
        ],
        'cumulative': [_money(m) for m in v.cumulative],
        'trends': [
            [
                t.name,
                _money(t.this),
                _money(t.last),
                _money(t.average),
                t.history,
                t.delta,
            ]
            for t in v.trends
        ],
        'split': [[s.bucket, _money(s.spend), s.fraction] for s in v.split],
        'year_over_year': v.year_over_year
        and [
            v.year_over_year.label,
            _money(v.year_over_year.current),
            _money(v.year_over_year.previous),
            _money(v.year_over_year.ytd_current),
            _money(v.year_over_year.ytd_previous),
        ],
        'recurring': [
            [
                r.merchant,
                r.category,
                r.cadence,
                _money(r.amount),
                _money(r.previous),
                r.last.isoformat(),
                r.next.isoformat(),
                _money(r.annual),
                _money(r.increase),
            ]
            for r in v.recurring
        ],
        'anomalies': [
            [
                a.entry.txn.transaction_id,
                _money(a.spend),
                _money(a.typical),
                a.ratio,
                a.first_time,
                a.flag,
            ]
            for a in v.anomalies
        ],
        'weekday': v.weekday,
        'month_day': v.month_day,
        'merchants': [
            [
                m.merchant,
                _money(m.spend),
                m.count,
                _money(m.previous),
                _money(m.average),
                m.change,
            ]
            for m in v.merchants
        ],
        'trend_anchor': v.trend_anchor.label,
    }


def _worth(w: ins.NetWorth) -> list:
    return [_money(w.assets), _money(w.liabilities), _money(w.net)]


def snapshot(path: Path, today: date) -> dict:
    db = open_database(path)
    analytics = db.analytics()
    out: dict = {'today': today.isoformat()}

    with db.unit_of_work() as uow:
        out['review_queue'] = [
            [
                q.transaction.transaction_id,
                q.account_name,
                q.classification and q.classification.source.value,
            ]
            for q in review_queue(uow)
        ]
        out['current_budgets'] = [
            [c.name, b.budget_id, _money(b.cap)] for c, b in current_budgets(uow, today)
        ]

    with db.unit_of_work() as uow:
        types = {a.account_id: a.type for a in uow.accounts.list()}
        accounts = uow.accounts.list()
        latest = uow.balances.latest_all()
        history = uow.balances.history()
        start = min(ins.history_start(p, today) for p in _insight_periods(today))
        entries = _entries(uow, start, date(2100, 1, 1))
    out['net_worth'] = _worth(
        ins.net_worth((types[b.account_id], b) for b in latest if b.account_id in types)
    )
    out['net_worth_series'] = [
        [p.day.isoformat(), _worth(p.worth)]
        for p in ins.net_worth_series(accounts, history)
    ]
    out['insights'] = {
        p.label: _insights(
            ins.build_insights(
                [e for e in entries if ins.history_start(p, today) <= e.day < p.end],
                analytics.budget_status(p),
                p,
                today,
            )
        )
        for p in _insight_periods(today)
    }

    periods = [
        *_months(today),
        period_containing(PeriodKind.WEEK, today),
        period_containing(PeriodKind.YEAR, today),
    ]
    out['spend_by_category'] = {
        p.label: [
            [c.category_id, c.name, _money(c.spend), c.count]
            for c in analytics.spend_by_category(p)
        ]
        for p in periods
    }
    out['budget_status'] = {
        p.label: [
            [
                s.category.name,
                s.budget.budget_id,
                _money(s.spent),
                _money(s.remaining),
                s.fraction,
            ]
            for s in analytics.budget_status(p)
        ]
        for p in periods
    }
    out['monthly_trend'] = [
        [m.month.label, _money(m.spend)]
        for m in analytics.monthly_trend(TREND_MONTHS, today)
    ]

    reports = {}
    for name, kind in REPORT_KINDS.items():
        # The report due today, and one of the period so far.
        for label, period in (
            (name, due_report(kind, today)),
            (f'{name} so far', period_containing(kind, today)),
        ):
            reports[label] = _report(build_report(period, db))
    out['reports'] = reports

    alerts = evaluate_alerts(
        db,
        today,
        thresholds=THRESHOLDS,
        single_charge_over=SINGLE_CHARGE_OVER,
        category_limits=CATEGORY_LIMITS,
    )
    out['alerts'] = [
        [
            _key(a.key),
            [_key(k) for k in a.covers],
            a.transaction and a.transaction.transaction_id,
            _money(a.limit) if isinstance(a, ChargeAlert) else _money(a.spent),
        ]
        for a in alerts
    ]

    result = reconcile_database(db, _Clock(), dry_run=True)
    out['reconcile'] = {
        'linked': [
            [x.claim.key, list(x.claim.detail_ids), x.settlement_id, x.confidence]
            for x in result.linked
        ],
        'ambiguous': [[x.claim.key, list(x.candidate_ids)] for x in result.ambiguous],
        'unmatched_claims': [c.key for c in result.unmatched_claims],
        'unmatched_charges': [
            [u.transaction_id, _money(u.amount), u.on.isoformat(), u.source]
            for u in result.unmatched_charges
        ],
        'dropped_stale': result.dropped_stale,
        'stale_manual': list(result.stale_manual),
    }
    return out


def dumps(data: dict) -> str:
    return json.dumps(data, indent=1, ensure_ascii=False) + '\n'


def main() -> None:
    if len(sys.argv) != 3:
        sys.exit('usage: domain-snapshot.py DATABASE YYYY-MM-DD')
    path, today = Path(sys.argv[1]), date.fromisoformat(sys.argv[2])
    sys.stdout.write(dumps(snapshot(path, today)))


if __name__ == '__main__':
    main()
