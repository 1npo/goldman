"""Migration 008: categories split into budget categories and transaction categories."""

from contextlib import closing

import pytest

from goldman.adapters.sqlite.connection import connect, load_migrations, migrate

TS = '2026-11-01T12:00:00.000000+00:00'


def _txn(conn, txn_id: str, cents: int, day: str, merchant: str) -> None:
    """A purchase of `cents` (stored as money out, so negative)."""
    conn.execute(
        'INSERT INTO transactions (transaction_id, account_id, lineage_id,'
        ' amount_cents, currency, date, period_date, name, merchant_name, pending,'
        ' raw_json, first_seen_at, updated_at)'
        " VALUES (?, 'acct-1', ?, ?, 'USD', ?, ?, ?, ?, 0, '{}', ?, ?)",
        (txn_id, txn_id, -cents, day, day, merchant, merchant, TS, TS),
    )


def _classify(conn, txn_id, category_id, source, suggested=None, rule_id=None):
    conn.execute(
        'INSERT INTO classifications (transaction_id, category_id, source, confidence,'
        ' rule_id, created_at, is_current, suggested_category_id)'
        ' VALUES (?, ?, ?, 1.0, ?, ?, 1, ?)',
        (txn_id, category_id, source, rule_id, TS, suggested),
    )


def _classify_new(conn, txn_id, transaction_category_id, source):
    conn.execute(
        'INSERT INTO classifications (transaction_id, transaction_category_id, source,'
        ' created_at, is_current) VALUES (?, ?, ?, ?, 1)',
        (txn_id, transaction_category_id, source, TS),
    )


@pytest.fixture
def conn(tmp_path):
    """A database at schema version 7 holding data, as a user's would be."""
    with closing(connect(tmp_path / 'g.db')) as conn:
        migrate(conn, load_migrations()[:7])
        conn.execute(
            "INSERT INTO items (item_id, status, updated_at) VALUES ('item-1', 'ok', ?)",
            (TS,),
        )
        conn.execute(
            'INSERT INTO accounts (account_id, item_id, name, type)'
            " VALUES ('acct-1', 'item-1', 'Checking', 'depository')"
        )
        conn.execute(
            'INSERT INTO categories (category_id, name, counts_toward_spend, archived_at,'
            " description) VALUES (1, 'groceries', 1, NULL, 'Supermarkets'),"
            " (2, 'utilities', 1, NULL, NULL), (3, 'Old', 0, ?, NULL)",
            (TS,),
        )
        conn.execute(
            'INSERT INTO budgets (category_id, period_kind, cap_cents, currency,'
            " effective_from) VALUES (2, 'month', 20000, 'USD', '2000-01-01')"
        )
        conn.execute(
            'INSERT INTO rules (rule_id, priority, field, pattern, match_kind, currency,'
            ' category_id, created_from, enabled)'
            " VALUES (7, 100, 'merchant', 'Trader Joes', 'exact', 'USD', 1, 'user', 1),"
            " (9, 200, 'name', 'PG&E', 'contains', 'USD', 2, 'manual_correction', 0)"
        )
        _txn(conn, 'g1', 2500, '2026-11-05', 'Trader Joes')
        _txn(conn, 'u1', 6000, '2026-11-06', 'PG&E')
        _txn(conn, 'q1', 700, '2026-11-07', 'Mystery')
        _classify(conn, 'g1', 1, 'rule', rule_id=7)
        _classify(conn, 'u1', 2, 'manual')
        _classify(conn, 'q1', None, 'jev', suggested=2)
        migrate(conn, load_migrations()[:8])
        yield conn


class TestMigration008:
    def test_every_category_gets_a_transaction_category_of_the_same_id_and_name(
        self, conn
    ):
        rows = conn.execute(
            'SELECT transaction_category_id, name, budget_category_id, description,'
            ' archived_at FROM transaction_categories ORDER BY 1'
        ).fetchall()

        assert [tuple(r) for r in rows] == [
            (1, 'groceries', 1, 'Supermarkets', None),
            (2, 'utilities', 2, None, None),
            (3, 'Old', 3, None, TS),
        ]

    def test_rules_keep_their_ids_and_point_at_the_transaction_category(self, conn):
        rows = conn.execute(
            'SELECT rule_id, priority, pattern, match_kind, transaction_category_id,'
            ' created_from, enabled FROM rules ORDER BY rule_id'
        ).fetchall()

        assert [tuple(r) for r in rows] == [
            (7, 100, 'Trader Joes', 'exact', 1, 'user', 1),
            (9, 200, 'PG&E', 'contains', 2, 'manual_correction', 0),
        ]

    def test_classifications_keep_their_rule_links_and_suggestions(self, conn):
        rows = conn.execute(
            'SELECT transaction_id, transaction_category_id, source, rule_id,'
            ' suggested_transaction_category_id, is_current'
            ' FROM classifications ORDER BY transaction_id'
        ).fetchall()

        assert [tuple(r) for r in rows] == [
            ('g1', 1, 'rule', 7, None, 1),
            ('q1', None, 'jev', None, 2, 1),
            ('u1', 2, 'manual', None, None, 1),
        ]

    def test_foreign_keys_are_intact(self, conn):
        assert conn.execute('PRAGMA foreign_key_check').fetchall() == []

    def test_one_current_classification_per_transaction_is_still_enforced(self, conn):
        with pytest.raises(Exception, match='UNIQUE'):
            _classify_new(conn, 'g1', 1, 'manual')

    def test_v_transactions_has_budget_and_transaction_category(self, conn):
        rows = conn.execute(
            'SELECT transaction_id, category_id, category_name, transaction_category_id,'
            ' transaction_category_name FROM v_transactions ORDER BY transaction_id'
        ).fetchall()

        assert [tuple(r) for r in rows] == [
            ('g1', 1, 'groceries', 1, 'groceries'),
            ('q1', None, None, None, None),
            ('u1', 2, 'utilities', 2, 'utilities'),
        ]

    def test_v_review_queue_exposes_the_suggested_transaction_category(self, conn):
        rows = conn.execute(
            'SELECT transaction_id, suggested_transaction_category_id,'
            ' suggested_transaction_category_name FROM v_review_queue'
        ).fetchall()

        assert [tuple(r) for r in rows] == [('q1', 2, 'utilities')]

    def test_a_new_split_rolls_up_into_its_budget_category(self, conn):
        conn.execute(
            'INSERT INTO transaction_categories (name, budget_category_id)'
            " VALUES ('utility-gas', 2)"
        )
        gas = conn.execute(
            'SELECT transaction_category_id FROM transaction_categories'
            " WHERE name = 'utility-gas'"
        ).fetchone()[0]
        _txn(conn, 'g2', 1500, '2026-11-08', 'Gas Co')
        _classify_new(conn, 'g2', gas, 'manual')

        by_budget = conn.execute(
            'SELECT category_name, spend_cents, transaction_count'
            " FROM v_spend_by_category_month WHERE category_name = 'utilities'"
        ).fetchall()
        by_txn = conn.execute(
            'SELECT transaction_category_name, category_name, spend_cents'
            ' FROM v_spend_by_transaction_category_month'
            " WHERE category_name = 'utilities' ORDER BY transaction_category_name"
        ).fetchall()

        assert [tuple(r) for r in by_budget] == [('utilities', 7500, 2)]
        assert [tuple(r) for r in by_txn] == [
            ('utilities', 'utilities', 6000),
            ('utility-gas', 'utilities', 1500),
        ]
