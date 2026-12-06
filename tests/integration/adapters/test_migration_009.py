"""Migration 009: classifications lose the suggested transaction category."""

from contextlib import closing

import pytest

from goldman.adapters.sqlite.connection import connect, load_migrations, migrate

TS = '2026-11-01T12:00:00.000000+00:00'


def _txn(conn, txn_id: str, merchant: str) -> None:
    conn.execute(
        'INSERT INTO transactions (transaction_id, account_id, lineage_id,'
        ' amount_cents, currency, date, period_date, name, merchant_name, pending,'
        ' raw_json, first_seen_at, updated_at)'
        " VALUES (?, 'acct-1', ?, -1000, 'USD', '2026-11-05', '2026-11-05', ?, ?, 0,"
        " '{}', ?, ?)",
        (txn_id, txn_id, merchant, merchant, TS, TS),
    )


def _classify(conn, txn_id, category_id, source, *, suggested=None, current=1):
    conn.execute(
        'INSERT INTO classifications (transaction_id, transaction_category_id, source,'
        ' confidence, rule_id, model, created_at, is_current,'
        ' suggested_transaction_category_id)'
        ' VALUES (?, ?, ?, 0.4, NULL, ?, ?, ?, ?)',
        (txn_id, category_id, source, 'jev-1', TS, current, suggested),
    )


@pytest.fixture
def conn(tmp_path):
    """A database at schema version 8 holding classifications, some with a
    suggestion."""
    with closing(connect(tmp_path / 'g.db')) as conn:
        migrate(conn, load_migrations()[:8])
        conn.execute(
            "INSERT INTO items (item_id, status, updated_at) VALUES ('item-1', 'ok', ?)",
            (TS,),
        )
        conn.execute(
            'INSERT INTO accounts (account_id, item_id, name, type)'
            " VALUES ('acct-1', 'item-1', 'Checking', 'depository')"
        )
        conn.execute(
            'INSERT INTO categories (category_id, name, counts_toward_spend)'
            " VALUES (1, 'groceries', 1)"
        )
        conn.execute(
            'INSERT INTO transaction_categories'
            " (transaction_category_id, name, budget_category_id) VALUES (5, 'coffee', 1)"
        )
        _txn(conn, 'a1', 'Blue Bottle')
        _txn(conn, 'q1', 'Mystery')
        _classify(conn, 'a1', None, 'jev', suggested=5, current=0)
        _classify(conn, 'a1', 5, 'manual')
        _classify(conn, 'q1', None, 'jev', suggested=5)
        migrate(conn)
        yield conn


class TestMigration009:
    def test_classifications_have_no_suggestion_column(self, conn):
        columns = [r['name'] for r in conn.execute('PRAGMA table_info(classifications)')]

        assert columns == [
            'id',
            'transaction_id',
            'transaction_category_id',
            'source',
            'confidence',
            'rule_id',
            'model',
            'created_at',
            'is_current',
        ]

    def test_every_classification_is_kept(self, conn):
        rows = conn.execute(
            'SELECT transaction_id, transaction_category_id, source, confidence, model,'
            ' is_current FROM classifications ORDER BY id'
        ).fetchall()

        assert [tuple(r) for r in rows] == [
            ('a1', None, 'jev', 0.4, 'jev-1', 0),
            ('a1', 5, 'manual', 0.4, 'jev-1', 1),
            ('q1', None, 'jev', 0.4, 'jev-1', 1),
        ]

    def test_v_review_queue_has_no_suggestion_columns(self, conn):
        cursor = conn.execute('SELECT * FROM v_review_queue')
        rows = cursor.fetchall()

        assert not any('suggest' in d[0] for d in cursor.description)
        assert [r['transaction_id'] for r in rows] == ['q1']

    def test_v_transactions_still_reads_classifications(self, conn):
        rows = conn.execute(
            'SELECT transaction_id, transaction_category_name FROM v_transactions'
            ' ORDER BY transaction_id'
        ).fetchall()

        assert [tuple(r) for r in rows] == [('a1', 'coffee'), ('q1', None)]

    def test_foreign_keys_are_intact(self, conn):
        assert conn.execute('PRAGMA foreign_key_check').fetchall() == []

    def test_one_current_classification_per_transaction_is_still_enforced(self, conn):
        with pytest.raises(Exception, match='UNIQUE'):
            _classify_current(conn, 'a1')


def _classify_current(conn, txn_id):
    conn.execute(
        'INSERT INTO classifications (transaction_id, transaction_category_id, source,'
        " created_at, is_current) VALUES (?, 5, 'manual', ?, 1)",
        (txn_id, TS),
    )
