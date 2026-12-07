"""Build the fixture database through the Python repositories, and what the Python
domain code computes from it.

Writes crates/goldman/tests/fixtures/fixture-db/goldman.sql (the database as SQL text)
and expected.json (`scripts/domain-snapshot.py` on it, as of TODAY). The Rust test
`tests/parity.rs` loads the SQL and checks the Rust domain code computes the same.

The data is invented and deterministic: rows in every area, with the edge cases the
domain code treats specially (pending and removed transactions, a pending-to-posted
lineage, refunds, links and rejections, archived categories, ended budgets, queued
classifications, sent and stale sent-log keys).

Run it from the repository root when the schema or the snapshot changes:

    uv run python scripts/make-fixture-db.py
"""

import importlib.util
import sqlite3
import tempfile
from dataclasses import replace
from datetime import UTC, date, datetime, timedelta
from pathlib import Path

from goldman.adapters.sqlite import open_database
from goldman.core.budgets import add_category, init_categories
from goldman.core.models import (
    AMAZON_ACCOUNT_ID,
    AMAZON_ITEM_ID,
    Account,
    BalanceSnapshot,
    Budget,
    Classification,
    ClassificationSource,
    Item,
    ItemSource,
    ItemStatus,
    LinkMethod,
    MatchKind,
    Rule,
    RuleField,
    RuleOrigin,
    SentLogKey,
    SyncCursor,
    Transaction,
    TransactionCategory,
    TransactionLink,
)
from goldman.core.money import Money
from goldman.core.periods import PeriodKind

OUT = Path('crates/goldman/tests/fixtures/fixture-db')
TODAY = date(2026, 11, 22)
T0 = datetime(2026, 11, 21, 12, 0, tzinfo=UTC)


def _snapshot_module():
    spec = importlib.util.spec_from_file_location(
        'domain_snapshot', Path(__file__).with_name('domain-snapshot.py')
    )
    assert spec and spec.loader
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def usd(text: str) -> Money:
    return Money.parse(text)


def txn(
    tid: str,
    account: str,
    spend: str,
    on: date,
    name: str,
    merchant: str | None = None,
    **changes,
) -> Transaction:
    """A purchase of `spend` dollars (negative for money in)."""
    fields = {
        'transaction_id': tid,
        'account_id': account,
        'lineage_id': tid,
        'pending_transaction_id': None,
        'amount': -usd(spend),
        'date': on,
        'authorized_date': None,
        'name': name,
        'merchant_name': merchant,
        'pfc_primary': None,
        'pfc_detailed': None,
        'pending': False,
        'raw_json': '{}',
        'first_seen_at': T0,
        'updated_at': T0,
    }
    fields.update(changes)
    return Transaction(**fields)


def account(aid: str, item: str, name: str, mask, kind: str, subtype, **changes):
    return Account(aid, item, name, None, mask, kind, subtype, **changes)


def build(path: Path) -> None:
    db = open_database(path)
    with db.unit_of_work() as uow:
        uow.items.upsert(
            Item('item-1', 'ins_1', 'First Platypus Bank', ItemStatus.OK, None, T0)
        )
        uow.items.upsert(
            Item(
                'item-2',
                'ins_2',
                'Second Bank',
                ItemStatus.LOGIN_REQUIRED,
                'ITEM_LOGIN_REQUIRED',
                T0,
            )
        )
        uow.items.upsert(Item('item-3', None, None, ItemStatus.REMOVED, None, T0))
        uow.items.upsert(
            Item(
                AMAZON_ITEM_ID,
                None,
                'Amazon',
                ItemStatus.OK,
                None,
                T0,
                source=ItemSource.AMAZON,
            )
        )
        for a in (
            account('acct-1', 'item-1', 'Checking', '0000', 'depository', 'checking'),
            account('card-1', 'item-1', 'Visa', '1111', 'credit', 'credit card'),
            account('card-3', 'item-1', 'Mastercard', '3333', 'credit', 'credit card'),
            account('paypal-1', 'item-1', 'PayPal', None, 'depository', 'paypal'),
            account(
                'old-1',
                'item-2',
                'Old card',
                '2222',
                'credit',
                'credit card',
                retired_at=T0 - timedelta(days=30),
            ),
            account(
                AMAZON_ACCOUNT_ID,
                AMAZON_ITEM_ID,
                'Amazon orders',
                None,
                'other',
                'amazon',
            ),
        ):
            uow.accounts.upsert(a)
        for days, cents in ((40, 512000), (10, 498050), (1, 476543)):
            uow.balances.add(
                BalanceSnapshot(
                    'acct-1', T0 - timedelta(days=days), Money(cents), Money(cents - 500)
                )
            )
        uow.balances.add(BalanceSnapshot('card-1', T0, Money(81234), None, Money(500000)))
        uow.sync_cursors.set(SyncCursor('item-1', 'cursor-abc', T0))

        init_categories(uow, with_transaction_categories=True)
        add_category(uow, 'Hobbies', with_transaction_category=True)
        old = add_category(uow, 'old stuff')
        uow.categories.update(replace(old, archived_at=T0))
        tc = {c.name: c for c in uow.transaction_categories.list()}
        cat = {c.name: c for c in uow.categories.list(include_archived=True)}
        coffee = uow.transaction_categories.add(
            TransactionCategory(
                'coffee', cat['dining'].category_id, description='Cafes and coffee'
            )
        )
        produce = uow.transaction_categories.add(
            TransactionCategory('produce', cat['groceries'].category_id)
        )
        retired_tc = uow.transaction_categories.add(
            TransactionCategory('film', cat['entertainment'].category_id, archived_at=T0)
        )
        tc.update(coffee=coffee, produce=produce, film=retired_tc)

        def budget(name, kind, cap, start, thresholds=None):
            uow.budgets.add_version(
                Budget(
                    cat[name].category_id,
                    kind,
                    cap and usd(cap),
                    start,
                    thresholds,
                )
            )

        budget('groceries', PeriodKind.MONTH, '600', date(2026, 1, 1))
        budget('groceries', PeriodKind.MONTH, '500', date(2026, 11, 15))
        budget('dining', PeriodKind.WEEK, '100', date(2026, 1, 1))
        budget('shopping', PeriodKind.MONTH, '300', date(2026, 6, 1), (0.25, 0.75))
        budget('entertainment', PeriodKind.MONTH, '80', date(2026, 1, 1))
        budget('entertainment', PeriodKind.MONTH, None, date(2026, 10, 1))
        budget('travel', PeriodKind.YEAR, '3000', date(2026, 1, 1))
        budget('utilities', PeriodKind.MONTH, '150', date(2026, 12, 1))
        budget('Hobbies', PeriodKind.MONTH, '40', date(2026, 1, 1))

        rule = uow.rules.add(
            Rule(
                10,
                RuleField.MERCHANT,
                'trader joe',
                MatchKind.CONTAINS,
                tc['groceries'].transaction_category_id,
                RuleOrigin.USER,
            )
        )
        uow.rules.add(
            Rule(
                20,
                RuleField.NAME,
                r'^UBER\b',
                MatchKind.REGEX,
                tc['transport'].transaction_category_id,
                RuleOrigin.USER,
                max_spend=usd('80'),
            )
        )
        uow.rules.add(
            Rule(
                100,
                RuleField.MERCHANT,
                'Blue Bottle',
                MatchKind.EXACT,
                coffee.transaction_category_id,
                RuleOrigin.MANUAL_CORRECTION,
                enabled=False,
            )
        )

        rows = [
            # September and October: history for trends and previous periods.
            txn('s1', 'acct-1', '84.10', date(2026, 9, 3), 'TRADER JOES', "Trader Joe's"),
            txn('s2', 'card-1', '1200.00', date(2026, 9, 10), 'DELTA AIR', 'Delta'),
            txn('s3', 'acct-1', '-3100.00', date(2026, 9, 30), 'PAYROLL', 'Employer'),
            txn(
                'o1', 'acct-1', '91.45', date(2026, 10, 4), 'TRADER JOES', "Trader Joe's"
            ),
            txn('o2', 'card-1', '45.00', date(2026, 10, 12), 'AMC THEATRES', 'AMC'),
            txn('o3', 'acct-1', '-3100.00', date(2026, 10, 31), 'PAYROLL', 'Employer'),
            txn('o4', 'acct-1', '1500.00', date(2026, 10, 1), 'RENT', None),
            # November.
            txn(
                'n1', 'acct-1', '210.00', date(2026, 11, 2), 'TRADER JOES', "Trader Joe's"
            ),
            txn(
                'n2',
                'card-1',
                '130.55',
                date(2026, 11, 9),
                'WHOLE FOODS',
                'Whole Foods',
                authorized_date=date(2026, 11, 8),
            ),
            txn('n3', 'card-1', '6.50', date(2026, 11, 17), 'BLUE BOTTLE', 'Blue Bottle'),
            txn('n4', 'card-1', '64.00', date(2026, 11, 18), 'NOPA', 'Nopa'),
            txn('n5', 'acct-1', '500.00', date(2026, 11, 3), 'TRANSFER TO SAVINGS', None),
            txn('n6', 'acct-1', '-3100.00', date(2026, 11, 15), 'PAYROLL', 'Employer'),
            txn(
                'n7',
                'card-1',
                '-25.00',
                date(2026, 11, 12),
                'WHOLE FOODS REFUND',
                'Whole Foods',
            ),
            txn('n8', 'acct-1', '1500.00', date(2026, 11, 1), 'RENT', None),
            txn('n9', 'card-1', '19.99', date(2026, 11, 14), 'MYSTERY CHARGE', None),
            txn('n10', 'card-1', '31.20', date(2026, 11, 19), 'UBER *TRIP', 'Uber'),
            txn('n11', 'card-1', '612.00', date(2026, 11, 20), 'BEST BUY', 'Best Buy'),
            txn('n12', 'card-3', '42.00', date(2026, 11, 16), 'HOBBY SHOP', 'Hobby Shop'),
            # A pending charge, then the posted one that replaced it.
            txn(
                'p1',
                'card-1',
                '58.00',
                date(2026, 11, 19),
                'NOPA',
                'Nopa',
                pending=True,
                removed_at=T0,
            ),
            txn(
                'p2',
                'card-1',
                '61.00',
                date(2026, 11, 21),
                'NOPA',
                'Nopa',
                pending_transaction_id='p1',
                lineage_id='p1',
            ),
            txn(
                'p3',
                'card-1',
                '300.00',
                date(2026, 11, 21),
                'APPLE STORE',
                'Apple',
                pending=True,
            ),
            # A charge on the retired card, and one that was removed.
            txn('r1', 'old-1', '12.00', date(2026, 11, 5), 'OLD SUB', 'Old Sub'),
            txn(
                'x1',
                'card-1',
                '999.00',
                date(2026, 11, 6),
                'DUPLICATE',
                None,
                removed_at=T0,
            ),
            # Amazon: two lines shipped together, charged once on the Visa.
            txn(
                'amazon:111-1:B01:1',
                AMAZON_ACCOUNT_ID,
                '18.00',
                date(2026, 11, 11),
                'Desk lamp',
                'Amazon',
                raw_json='{"Order ID": "111-1", "card_last4": "1111"}',
            ),
            txn(
                'amazon:111-1:B02:1',
                AMAZON_ACCOUNT_ID,
                '7.50',
                date(2026, 11, 11),
                'Bulbs',
                'Amazon',
                raw_json='{"Order ID": "111-1", "card_last4": "1111"}',
            ),
            txn(
                'c-amzn-1',
                'card-1',
                '25.50',
                date(2026, 11, 10),
                'AMZN Mktp US',
                'Amazon',
            ),
            # An order shipped in two parts and charged as one lump.
            txn(
                'amazon:222-2:B03:1',
                AMAZON_ACCOUNT_ID,
                '10.00',
                date(2026, 11, 12),
                'Notebook',
                'Amazon',
                raw_json='{"Order ID": "222-2", "card_last4": "1111"}',
            ),
            txn(
                'amazon:222-2:B04:1',
                AMAZON_ACCOUNT_ID,
                '5.25',
                date(2026, 11, 13),
                'Pens',
                'Amazon',
                raw_json='{"Order ID": "222-2", "card_last4": "1111"}',
            ),
            txn(
                'c-amzn-2', 'card-1', '15.25', date(2026, 11, 12), 'AMAZON.COM', 'Amazon'
            ),
            # A line no card charge explains, and an Amazon charge no line explains.
            txn(
                'amazon:333-3:B05:1',
                AMAZON_ACCOUNT_ID,
                '44.00',
                date(2026, 11, 14),
                'Headphones',
                'Amazon',
                raw_json='{"Order ID": "333-3", "card_last4": "1111"}',
            ),
            txn(
                'c-amzn-3',
                'card-1',
                '12.99',
                date(2026, 11, 15),
                'AMZN Digital',
                'Amazon',
            ),
            # A refund and the card credit for it.
            txn(
                'amazon:refund:111-1:2026-11-18:1',
                AMAZON_ACCOUNT_ID,
                '-7.50',
                date(2026, 11, 18),
                'Refund: Bulbs',
                'Amazon',
                raw_json='{"Order ID": "111-1"}',
            ),
            txn(
                'c-amzn-r',
                'card-1',
                '-7.50',
                date(2026, 11, 20),
                'AMAZON REFUND',
                'Amazon',
            ),
            # Already linked by hand, and still adding up.
            txn(
                'amazon:444-4:B06:1',
                AMAZON_ACCOUNT_ID,
                '33.00',
                date(2026, 11, 4),
                'Book',
                'Amazon',
                raw_json='{"Order ID": "444-4", "card_last4": "1111"}',
            ),
            txn('c-amzn-4', 'card-1', '33.00', date(2026, 11, 3), 'AMAZON', 'Amazon'),
            # PayPal: one payment funded by the Visa, one funding pair rejected, and
            # one payment with two equally good charges.
            txn(
                'pp-1', 'paypal-1', '23.35', date(2026, 11, 17), 'Payment to ETSY', 'Etsy'
            ),
            txn('f-1', 'card-1', '23.35', date(2026, 11, 18), 'PAYPAL *ETSY', None),
            txn(
                'pp-2', 'paypal-1', '9.99', date(2026, 11, 7), 'Payment to Valve', 'Valve'
            ),
            txn('f-2', 'card-1', '9.99', date(2026, 11, 8), 'PAYPAL *VALVE', None),
            txn(
                'pp-3', 'paypal-1', '14.00', date(2026, 11, 9), 'Payment to Shop', 'Shop'
            ),
            txn('f-3a', 'acct-1', '14.00', date(2026, 11, 10), 'SHOP', None),
            txn('f-3b', 'card-3', '14.00', date(2026, 11, 10), 'SHOP', None),
        ]
        for t in rows:
            uow.transactions.upsert(t)

        uow.links.add(
            TransactionLink('amazon:444-4:B06:1', 'c-amzn-4', LinkMethod.MANUAL, T0)
        )
        uow.links.reject('pp-2', 'f-2', T0)

        def classify(tid, name, source=ClassificationSource.RULE, **extra):
            uow.classifications.add(
                Classification(
                    tid,
                    tc[name].transaction_category_id if name else None,
                    source,
                    T0,
                    **extra,
                )
            )

        r = rule.rule_id
        classify('s1', 'groceries', rule_id=r, confidence=1.0)
        classify('s2', 'travel', ClassificationSource.JEV, confidence=0.91, model='m1')
        classify('s3', 'income', ClassificationSource.MANUAL, confidence=1.0)
        classify('o1', 'groceries', rule_id=r, confidence=1.0)
        classify('o2', 'film', ClassificationSource.JEV, confidence=0.8, model='m1')
        classify('o3', 'income', ClassificationSource.MANUAL, confidence=1.0)
        classify('o4', 'housing', ClassificationSource.MANUAL, confidence=1.0)
        classify('n1', 'groceries', rule_id=r, confidence=1.0)
        classify('n2', 'groceries', ClassificationSource.JEV, confidence=0.7, model='m1')
        classify('n2', 'produce', ClassificationSource.MANUAL, confidence=1.0)
        classify('n3', 'coffee', ClassificationSource.JEV, confidence=0.95, model='m1')
        classify('n4', 'dining', ClassificationSource.JEV, confidence=0.88, model='m1')
        classify('n5', 'transfers', ClassificationSource.MANUAL, confidence=1.0)
        classify('n6', 'income', ClassificationSource.MANUAL, confidence=1.0)
        classify('n7', 'groceries', ClassificationSource.JEV, confidence=0.6, model='m1')
        classify('n8', 'housing', ClassificationSource.MANUAL, confidence=1.0)
        classify('n9', None, ClassificationSource.JEV)  # queued for review
        classify('n10', 'transport', ClassificationSource.RULE, confidence=1.0)
        classify('n11', 'shopping', ClassificationSource.JEV, confidence=0.99, model='m1')
        classify('n12', 'Hobbies', ClassificationSource.MANUAL, confidence=1.0)
        classify('p1', 'dining', ClassificationSource.JEV, confidence=0.9, model='m1')
        classify('p2', 'dining', ClassificationSource.INHERITED, confidence=0.9)
        classify(
            'amazon:111-1:B01:1',
            'shopping',
            ClassificationSource.JEV,
            confidence=0.9,
            model='m1',
        )
        classify(
            'c-amzn-1', 'shopping', ClassificationSource.JEV, confidence=0.9, model='m1'
        )
        classify(
            'amazon:444-4:B06:1',
            'entertainment',
            ClassificationSource.MANUAL,
            confidence=1.0,
        )
        classify(
            'c-amzn-4', 'shopping', ClassificationSource.JEV, confidence=0.9, model='m1'
        )
        classify('pp-1', 'shopping', ClassificationSource.MANUAL, confidence=1.0)
        classify('f-1', 'shopping', ClassificationSource.JEV, confidence=0.5, model='m1')

        for key, sent in (
            # The groceries 50% alert for November went out already.
            (
                SentLogKey(
                    'budget_threshold',
                    date(2026, 11, 1),
                    cat['groceries'].category_id,
                    0.5,
                ),
                True,
            ),
            (SentLogKey('report-monthly', date(2026, 10, 1)), True),
            # A run that claimed this charge alert and died.
            (SentLogKey('single_charge', subject_id='n11'), False),
        ):
            uow.sent_log.claim(key, T0 - timedelta(hours=2))
            if sent:
                uow.sent_log.mark_sent(key, T0 - timedelta(hours=2))
        uow.commit()


def dump(path: Path) -> str:
    conn = sqlite3.connect(path)
    try:
        version = conn.execute('PRAGMA user_version').fetchone()[0]
        lines = list(conn.iterdump())
    finally:
        conn.close()
    return '\n'.join(lines) + f'\nPRAGMA user_version = {version};\n'


def main() -> None:
    snapshot = _snapshot_module()
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as scratch:
        path = Path(scratch) / 'goldman.db'
        build(path)
        (OUT / 'goldman.sql').write_text(dump(path), encoding='utf-8')
        data = snapshot.snapshot(path, TODAY)
    (OUT / 'expected.json').write_text(snapshot.dumps(data), encoding='utf-8')
    print(f'wrote {OUT}/goldman.sql and expected.json')


if __name__ == '__main__':
    main()
