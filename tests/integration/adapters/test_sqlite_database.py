"""The SQLite backend against real files: migrations, pragmas, and locking."""

import sqlite3
import threading
import time
from contextlib import closing
from datetime import date, timedelta

import pytest

from goldman.adapters.sqlite import SqliteDatabase, open_and_migrate, open_database
from goldman.adapters.sqlite.connection import (
    Migration,
    connect,
    load_migrations,
    migrate,
    schema_version,
)
from goldman.core.errors import RepositoryError
from goldman.core.models import (
    BalanceSnapshot,
    Budget,
    Classification,
    ClassificationSource,
    ItemId,
    LinkMethod,
    TransactionId,
    TransactionLink,
)
from goldman.core.money import Money
from goldman.core.periods import PeriodKind
from tests import builders
from tests.helpers import add_category

TABLES = {
    'accounts',
    'balance_snapshots',
    'budgets',
    'categories',
    'classifications',
    'items',
    'rules',
    'sent_log',
    'sync_cursors',
    'transaction_links',
    'transactions',
}
VIEWS = {
    'v_account_balances',
    'v_budget_status',
    'v_review_queue',
    'v_spend_by_category_month',
    'v_spend_by_transaction_category_month',
    'v_transaction_links',
    'v_transactions',
}


def names(conn: sqlite3.Connection, kind: str) -> set[str]:
    rows = conn.execute('SELECT name FROM sqlite_schema WHERE type = ?', (kind,))
    return {r[0] for r in rows}


class TestOpenAndMigrate:
    def test_fresh_file_gets_every_table_and_view(self, tmp_path):
        path = tmp_path / 'sub' / 'goldman.db'

        _, versions = open_and_migrate(path)

        latest = len(load_migrations())
        assert versions == (0, latest)
        with closing(connect(path)) as conn:
            assert schema_version(conn) == latest
            assert names(conn, 'table') >= TABLES
            assert names(conn, 'view') == VIEWS
            assert conn.execute('PRAGMA journal_mode').fetchone()[0] == 'wal'
        assert (path.parent.stat().st_mode & 0o777) == 0o700

    def test_second_run_is_a_no_op(self, tmp_path):
        path = tmp_path / 'goldman.db'
        open_database(path)

        _, versions = open_and_migrate(path)

        latest = len(load_migrations())
        assert versions == (latest, latest)

    def test_database_newer_than_code_raises_repository_error(self, tmp_path):
        path = tmp_path / 'goldman.db'
        with closing(connect(path)) as conn:
            conn.execute('PRAGMA user_version = 999')

        with pytest.raises(RepositoryError, match='newer'):
            open_database(path)


class TestMigrate:
    def test_applies_only_newer_migrations(self, tmp_path):
        steps = [
            Migration(1, '001_a.sql', 'CREATE TABLE a (x);'),
            Migration(2, '002_b.sql', 'CREATE TABLE b (x);'),
        ]
        with closing(connect(tmp_path / 'g.db')) as conn:
            migrate(conn, steps[:1])

            versions = migrate(conn, steps)

            assert versions == (1, 2)
            assert names(conn, 'table') == {'a', 'b'}

    def test_failing_migration_rolls_back_and_keeps_version(self, tmp_path):
        steps = [
            Migration(1, '001_a.sql', 'CREATE TABLE a (x);'),
            Migration(2, '002_b.sql', 'CREATE TABLE b (x); CREATE TABLE a (x);'),
        ]
        with closing(connect(tmp_path / 'g.db')) as conn:
            with pytest.raises(sqlite3.OperationalError):
                migrate(conn, steps)

            assert schema_version(conn) == 1
            assert names(conn, 'table') == {'a'}


class TestMigration006:
    VIEW_QUERIES = (
        'SELECT transaction_id, account_id, spend_cents, category_name, name'
        ' FROM v_transactions ORDER BY transaction_id',
        'SELECT * FROM v_spend_by_category_month ORDER BY month, category_name',
        'SELECT * FROM v_budget_status',
        'SELECT transaction_id, spend_cents FROM v_review_queue ORDER BY transaction_id',
    )

    def _populate(self, path):
        db = SqliteDatabase(path)
        with closing(connect(path)) as conn:
            today = conn.execute("SELECT date('now', 'localtime')").fetchone()[0]
        with db.unit_of_work() as uow:
            uow.items.upsert(builders.item())
            uow.accounts.upsert(builders.account())
            budget, groceries_txn = add_category(uow, 'groceries')
            groceries = budget.category_id
            uow.budgets.add_version(
                Budget(groceries, PeriodKind.MONTH, Money(10000), date(2000, 1, 1))
            )
            for txn_id, spend in (('g1', '25.00'), ('u1', '7.00'), ('g2', '3.50')):
                uow.transactions.upsert(
                    builders.transaction(
                        txn_id, spend=spend, on=date.fromisoformat(today)
                    )
                )
            for txn_id in ('g1', 'g2'):
                uow.classifications.add(
                    Classification(
                        TransactionId(txn_id),
                        groceries_txn.transaction_category_id,
                        ClassificationSource.RULE,
                        builders.T0,
                    )
                )
            uow.commit()

    def _view_output(self, path):
        with closing(connect(path)) as conn:
            return [
                [tuple(r) for r in conn.execute(sql).fetchall()]
                for sql in self.VIEW_QUERIES
            ]

    def test_database_at_005_keeps_every_views_output(self, tmp_path):
        steps = load_migrations()
        # Populate through the repositories, which need the newest schema, then copy the
        # rows into a database at 005 and upgrade it.
        newest = tmp_path / 'newest.db'
        open_database(newest)
        self._populate(newest)
        expected = self._view_output(newest)

        old = tmp_path / 'old.db'
        with closing(connect(old)) as conn:
            migrate(conn, steps[:5])
            conn.execute(
                "INSERT INTO items VALUES ('item-1', 'ins_109508', 'First Platypus Bank',"
                " 'ok', NULL, '2026-11-21T12:00:00.000000+00:00')"
            )
        with closing(connect(newest)) as src, closing(connect(old)) as dst:
            for table in ('accounts', 'transactions', 'categories', 'budgets'):
                rows = src.execute(f'SELECT * FROM {table}').fetchall()
                if rows:
                    marks = ', '.join('?' * len(rows[0]))
                    dst.executemany(
                        f'INSERT INTO {table} VALUES ({marks})', [tuple(r) for r in rows]
                    )
            rows = src.execute('SELECT * FROM classifications').fetchall()
            dst.executemany(
                f'INSERT INTO classifications VALUES ({", ".join("?" * len(rows[0]))})',
                [tuple(r) for r in rows],
            )
        before = self._view_output(old)

        open_and_migrate(old)
        after = self._view_output(old)

        assert before == after == expected

    def test_existing_items_become_plaid_sources(self, tmp_path):
        path = tmp_path / 'g.db'
        with closing(connect(path)) as conn:
            migrate(conn, load_migrations()[:5])
            conn.execute(
                "INSERT INTO items VALUES ('item-1', NULL, NULL, 'ok', NULL,"
                " '2026-11-21T12:00:00.000000+00:00')"
            )

        db, _ = open_and_migrate(path)

        with db.unit_of_work() as uow:
            assert [i.source for i in uow.items.list()] == ['plaid']

    def test_v_transactions_exposes_the_link_and_hides_the_settlement(self, tmp_path):
        db = open_database(tmp_path / 'g.db')
        with db.unit_of_work() as uow:
            uow.items.upsert(builders.item())
            uow.accounts.upsert(builders.account())
            uow.transactions.upsert(builders.transaction('charge', spend='25.00'))
            uow.transactions.upsert(builders.transaction('line', spend='25.00'))
            uow.links.add(
                TransactionLink(
                    TransactionId('line'),
                    TransactionId('charge'),
                    LinkMethod.MANUAL,
                    builders.T0,
                )
            )
            uow.commit()

        with closing(connect(db.path)) as conn:
            rows = conn.execute(
                'SELECT transaction_id, linked_settlement_id FROM v_transactions'
            ).fetchall()
            links = conn.execute(
                'SELECT detail_id, settlement_id, method FROM v_transaction_links'
            ).fetchall()

        assert [tuple(r) for r in rows] == [('line', 'charge')]
        assert [tuple(r) for r in links] == [('line', 'charge', 'manual')]


class TestConnect:
    def test_sets_pragmas(self, tmp_path):
        with closing(connect(tmp_path / 'g.db')) as conn:
            pragmas = {
                p: conn.execute(f'PRAGMA {p}').fetchone()[0]
                for p in ('journal_mode', 'busy_timeout', 'foreign_keys', 'synchronous')
            }

        assert pragmas == {
            'journal_mode': 'wal',
            'busy_timeout': 5000,
            'foreign_keys': 1,
            'synchronous': 1,
        }


class TestConcurrency:
    @pytest.fixture
    def db(self, tmp_path) -> SqliteDatabase:
        return open_database(tmp_path / 'goldman.db')

    def test_second_writer_waits_for_the_first_instead_of_failing(self, db):
        holding = threading.Event()
        errors: list[BaseException] = []

        def first_writer():
            try:
                with db.unit_of_work() as uow:
                    uow.items.upsert(builders.item('first'))
                    holding.set()
                    time.sleep(0.5)
                    uow.commit()
            except BaseException as e:  # surfaced by the assertion below
                errors.append(e)

        thread = threading.Thread(target=first_writer)
        thread.start()
        assert holding.wait(5)
        started = time.monotonic()

        with db.unit_of_work() as uow:
            waited = time.monotonic() - started
            uow.items.upsert(builders.item('second'))
            uow.commit()
        thread.join()

        assert errors == []
        assert waited >= 0.3
        with db.unit_of_work() as uow:
            assert [i.item_id for i in uow.items.list()] == ['first', 'second']

    def test_readers_are_not_blocked_by_an_open_writer(self, db):
        with db.unit_of_work() as uow:
            uow.items.upsert(builders.item('committed'))
            uow.commit()

        with db.unit_of_work() as writer:
            writer.items.upsert(builders.item('uncommitted'))
            started = time.monotonic()

            with closing(connect(db.path)) as reader:
                seen = [r[0] for r in reader.execute('SELECT item_id FROM items')]
            spend = db.analytics().monthly_trend(1, builders.T0.date())

            assert time.monotonic() - started < 1
            assert seen == ['committed']
            assert len(spend) == 1

    def test_writer_gives_up_with_repository_error_after_busy_timeout(
        self, db, monkeypatch
    ):
        monkeypatch.setattr('goldman.adapters.sqlite.connection.BUSY_TIMEOUT_MS', 100)
        with closing(connect(db.path)) as blocker:
            blocker.execute('BEGIN IMMEDIATE')

            with pytest.raises(RepositoryError, match='busy'), db.unit_of_work():
                pass

            blocker.execute('ROLLBACK')
        with db.unit_of_work() as uow:
            assert uow.items.get(ItemId('x')) is None


class TestViews:
    @pytest.fixture
    def conn(self, tmp_path):
        """A database with, in the database host's current month: groceries $25.00
        (budget $100), one unclassified $7.00, and one removed $99.00."""
        db = open_database(tmp_path / 'goldman.db')
        with closing(connect(db.path)) as conn:
            today = conn.execute("SELECT date('now', 'localtime')").fetchone()[0]
        on = date.fromisoformat(today)
        with db.unit_of_work() as uow:
            uow.items.upsert(builders.item())
            uow.accounts.upsert(builders.account())
            budget, groceries_txn = add_category(uow, 'groceries')
            groceries = budget.category_id
            uow.budgets.add_version(
                Budget(groceries, PeriodKind.MONTH, Money(10000), date(2000, 1, 1))
            )
            uow.transactions.upsert(builders.transaction('g1', spend='25.00', on=on))
            uow.classifications.add(
                Classification(
                    TransactionId('g1'),
                    groceries_txn.transaction_category_id,
                    ClassificationSource.RULE,
                    builders.T0,
                )
            )
            uow.transactions.upsert(builders.transaction('u1', spend='7.00', on=on))
            uow.transactions.upsert(builders.transaction('r1', spend='99.00', on=on))
            uow.transactions.mark_removed(TransactionId('r1'), builders.T0)
            uow.commit()
        with closing(connect(db.path)) as conn:
            yield conn, today[:7]

    def test_v_transactions_hides_removed_and_adds_category(self, conn):
        conn, _ = conn

        rows = conn.execute(
            'SELECT transaction_id, spend_cents, category_name FROM v_transactions'
            ' ORDER BY transaction_id'
        ).fetchall()

        assert [tuple(r) for r in rows] == [('g1', 2500, 'groceries'), ('u1', 700, None)]

    def test_v_spend_by_category_month_groups_by_month(self, conn):
        conn, month = conn

        rows = conn.execute(
            'SELECT month, category_name, spend_cents, transaction_count'
            ' FROM v_spend_by_category_month ORDER BY spend_cents DESC'
        ).fetchall()

        assert [tuple(r) for r in rows] == [
            (month, 'groceries', 2500, 1),
            (month, 'unclassified', 700, 1),
        ]

    def test_v_budget_status_covers_the_current_month(self, conn):
        conn, month = conn

        row = conn.execute(
            'SELECT period_start, category_name, cap_cents, spent_cents,'
            ' remaining_cents, fraction FROM v_budget_status'
        ).fetchone()

        assert tuple(row) == (f'{month}-01', 'groceries', 10000, 2500, 7500, 0.25)

    def test_v_review_queue_lists_unclassified(self, conn):
        conn, _ = conn

        rows = conn.execute('SELECT transaction_id FROM v_review_queue').fetchall()

        assert [r[0] for r in rows] == ['u1']

    def test_v_review_queue_shows_the_suggestion(self, conn):
        conn, _ = conn
        columns = [c[1] for c in conn.execute('PRAGMA table_info(v_review_queue)')]

        assert columns[-2:] == [
            'suggested_transaction_category_id',
            'suggested_transaction_category_name',
        ]

    def test_v_account_balances_shows_the_newest_snapshot_of_live_accounts(
        self, tmp_path
    ):
        db = open_database(tmp_path / 'goldman.db')
        with db.unit_of_work() as uow:
            uow.items.upsert(builders.item(institution_name='First Platypus Bank'))
            uow.accounts.upsert(builders.account('chk'))
            uow.accounts.upsert(builders.account('card', name='Card', type='credit'))
            uow.accounts.upsert(builders.account('old', name='Old'))
            uow.accounts.upsert(builders.account('none', name='No data'))
            for account, day, current in [
                ('chk', 1, 100_00),
                ('chk', 2, 150_00),
                ('card', 2, 40_00),
                ('old', 2, 5_00),
            ]:
                uow.balances.add(
                    BalanceSnapshot(
                        account,
                        builders.T0 + timedelta(days=day),
                        Money(current),
                        Money(current - 1_00) if account == 'chk' else None,
                    )
                )
            uow.accounts.upsert(
                builders.account('old', name='Old', retired_at=builders.T0)
            )
            uow.commit()

        with closing(connect(db.path)) as conn:
            rows = conn.execute(
                'SELECT account_id, institution_name, is_liability, current_cents,'
                ' available_cents FROM v_account_balances ORDER BY account_id'
            ).fetchall()

        assert [tuple(r) for r in rows] == [
            ('card', 'First Platypus Bank', 1, 4000, None),
            ('chk', 'First Platypus Bank', 0, 15000, 14900),
        ]
