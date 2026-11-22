"""`goldman db migrate` against a real file."""

import sqlite3
from contextlib import closing

import pytest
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
        sandbox = path.with_name('g-sandbox.db')
        assert first.stdout == (
            f'Migrated {path} to version {latest} (production)\n'
            f'Migrated {sandbox} to version {latest} (sandbox)\n'
        )
        assert second.stdout == (
            f'{path} is up to date (version {latest}, production)\n'
            f'{sandbox} is up to date (version {latest}, sandbox)\n'
        )
        for db in (path, sandbox):
            with closing(sqlite3.connect(db)) as conn:
                assert conn.execute('PRAGMA journal_mode').fetchone()[0] == 'wal'
                assert conn.execute('PRAGMA user_version').fetchone()[0] == latest


class TestFirstUse:
    def env(self, tmp_path, plaid_env):
        return (
            {'HOME': str(tmp_path), 'TZ': 'UTC'}
            | dict.fromkeys(CLEARED_ENV)
            | {'PLAID_ENV': plaid_env}
        )

    @pytest.mark.parametrize('plaid_env', ['sandbox', 'production'])
    def test_any_command_creates_both_default_databases(self, tmp_path, plaid_env):
        data = tmp_path / '.local/share/goldman'

        result = runner.invoke(app, ['budget', 'init'], env=self.env(tmp_path, plaid_env))

        assert result.exit_code == 0, result.output
        assert (data / 'goldman.db').is_file()
        assert (data / 'goldman-sandbox.db').is_file()

    def test_each_environment_keeps_its_own_data(self, tmp_path):
        runner.invoke(app, ['budget', 'init'], env=self.env(tmp_path, 'sandbox'))

        result = runner.invoke(
            app, ['budget', 'categories'], env=self.env(tmp_path, 'production')
        )

        assert result.stdout == 'CATEGORY  COUNTS TOWARD SPEND\n'

    def test_a_deleted_sandbox_database_is_created_again(self, tmp_path):
        env = self.env(tmp_path, 'production')
        runner.invoke(app, ['budget', 'init'], env=env)
        sandbox = tmp_path / '.local/share/goldman/goldman-sandbox.db'
        sandbox.unlink()

        runner.invoke(app, ['budget', 'categories'], env=env)

        assert sandbox.is_file()
