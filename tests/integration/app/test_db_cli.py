"""`goldman db migrate` against a real file."""

import sqlite3
from contextlib import closing

from typer.testing import CliRunner

from goldman.adapters.sqlite.connection import load_migrations
from goldman.app.cli import app
from tests.helpers import CLEARED_ENV

runner = CliRunner()


class TestDbMigrate:
    def test_creates_a_wal_database_at_the_latest_version(self, tmp_path):
        path = tmp_path / 'data' / 'g.db'
        env = (
            {'HOME': str(tmp_path), 'TZ': 'UTC'}
            | dict.fromkeys(CLEARED_ENV)
            | {'GOLDMAN_DATABASE': str(path)}
        )

        first = runner.invoke(app, ['db', 'migrate'], env=env)
        second = runner.invoke(app, ['db', 'migrate'], env=env)

        latest = len(load_migrations())
        assert first.stdout == f'Migrated {path} to version {latest}\n'
        assert second.stdout == f'{path} is up to date (version {latest})\n'
        with closing(sqlite3.connect(path)) as conn:
            assert conn.execute('PRAGMA journal_mode').fetchone()[0] == 'wal'
            assert conn.execute('PRAGMA user_version').fetchone()[0] == latest
