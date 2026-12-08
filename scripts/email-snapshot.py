"""Render the email scenario with the Python renderer, for tests/email_parity.rs.

Run with `PYTHONPATH=. uv run python scripts/email-snapshot.py` after changing the scenario or
the Python templates.
"""

import json
from datetime import date
from pathlib import Path

from goldman.adapters.email import render_alert, render_item_status, render_report
from goldman.core.alerts import ChargeAlert, ThresholdAlert
from goldman.core.models import Budget, Category, ItemStatus
from goldman.core.money import Money
from goldman.core.periods import PeriodKind, period_containing
from goldman.core.reports import (
    BudgetLine,
    CategoryLine,
    MerchantLine,
    ReportData,
    TransactionLine,
)
from tests import builders

FIXTURES = Path(__file__).parent.parent / 'crates/goldman/tests/fixtures/email'


def period(kind: str, day: str):
    return period_containing(PeriodKind(kind), date.fromisoformat(day))


def budget_line(b):
    if b is None:
        return None
    return BudgetLine(
        Money(b['cap']), Money(b['spent']), Money(b['remaining']), b['fraction']
    )


def report(r) -> ReportData:
    return ReportData(
        name=r['name'],
        period=period(r['kind'], r['day']),
        money_in=Money(r['money_in']),
        money_out=Money(r['money_out']),
        spend=Money(r['spend']),
        previous_spend=Money(r['previous_spend']),
        categories=tuple(
            CategoryLine(
                c['name'], Money(c['spend']), c['count'], budget_line(c['budget'])
            )
            for c in r['categories']
        ),
        merchants=tuple(
            MerchantLine(m['name'], Money(m['spend']), m['count'])
            for m in r['merchants']
        ),
        largest=tuple(
            TransactionLine(
                date.fromisoformat(t['date']),
                t['name'],
                t['account'],
                t['category'],
                Money(t['spend']),
            )
            for t in r['largest']
        ),
        budget_period=r['budget_month'] and period('month', r['budget_month']),
        review_count=r['review_count'],
        attention=tuple(r['attention']),
    )


def transaction(t):
    return builders.transaction(
        'txn-9', spend=t['spend'], pending=t['pending'], merchant_name=t['merchant']
    )


def threshold(a) -> ThresholdAlert:
    kind = PeriodKind(a['kind'])
    return ThresholdAlert(
        Category(a['category'], category_id=3),
        Budget(3, kind, Money(a['cap']), date(2026, 1, 1)),
        period(a['kind'], a['day']),
        Money(a['spent']),
        tuple(a['crossed']),
        a['transaction'] and transaction(a['transaction']),
    )


def charge(a) -> ChargeAlert:
    category = a['category'] and Category(a['category'], category_id=3)
    return ChargeAlert(transaction(a), a['account'], category, Money(a['limit']))


def item_status(s):
    return render_item_status(
        s['label'],
        s['item_id'],
        ItemStatus(s['status']),
        s['error_code'],
        date.fromisoformat(s['day']),
    )


def main() -> None:
    scenario = json.loads((FIXTURES / 'scenario.json').read_text())
    rendered = [
        *(render_report(report(r)) for r in scenario['reports']),
        *(render_alert(threshold(a)) for a in scenario['thresholds']),
        *(render_alert(charge(a)) for a in scenario['charges']),
        *(item_status(s) for s in scenario['item_statuses']),
    ]
    expected = [
        {'subject': n.subject, 'text': n.text, 'html': n.html} for n in rendered
    ]
    out = FIXTURES / 'expected.json'
    out.write_text(json.dumps(expected, indent=1) + '\n')


if __name__ == '__main__':
    main()
