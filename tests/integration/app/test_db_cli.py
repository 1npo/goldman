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
            app, ['budget', 'category', 'list'], env=self.env(tmp_path, 'production')
        )

        assert result.stdout == 'CATEGORY  COUNTS TOWARD SPEND\n'

    def test_a_deleted_sandbox_database_is_created_again(self, tmp_path):
        env = self.env(tmp_path, 'production')
        runner.invoke(app, ['budget', 'init'], env=env)
        sandbox = tmp_path / '.local/share/goldman/goldman-sandbox.db'
        sandbox.unlink()

        runner.invoke(app, ['budget', 'category', 'list'], env=env)

        assert sandbox.is_file()


class TestDbBackup:
    def env(self, tmp_path):
        return (
            {'HOME': str(tmp_path), 'TZ': 'UTC'}
            | dict.fromkeys(CLEARED_ENV)
            | {'GOLDMAN_DATABASE': str(tmp_path / 'data' / 'g.db')}
        )

    def test_copies_each_database_with_a_timestamp(self, tmp_path):
        env = self.env(tmp_path)
        runner.invoke(app, ['db', 'migrate'], env=env)

        result = runner.invoke(app, ['db', 'backup'], env=env)

        assert result.exit_code == 0
        names = sorted(p.name for p in (tmp_path / 'data' / 'backups').iterdir())
        assert [n.split('-20')[0] for n in names] == ['g', 'g-sandbox']
        assert result.stdout.count('Backed up') == 2

    def test_copy_is_a_complete_private_database(self, tmp_path):
        env = self.env(tmp_path)
        runner.invoke(app, ['db', 'migrate'], env=env)

        runner.invoke(app, ['db', 'backup', '--to', str(tmp_path / 'out')], env=env)

        copy = next(p for p in (tmp_path / 'out').iterdir() if '-sandbox-' not in p.name)
        with closing(sqlite3.connect(copy)) as conn:
            assert conn.execute('PRAGMA user_version').fetchone()[0] == len(
                load_migrations()
            )
            assert conn.execute('PRAGMA integrity_check').fetchone()[0] == 'ok'
        assert copy.stat().st_mode & 0o777 == 0o600

    def test_keeps_only_the_newest_copies(self, tmp_path):
        env = self.env(tmp_path)
        runner.invoke(app, ['db', 'migrate'], env=env)
        folder = tmp_path / 'data' / 'backups'
        folder.mkdir(mode=0o700)
        for day in ('20260101', '20260102', '20260103'):
            (folder / f'g-{day}-000000.db').write_text('old')
        (folder / 'g-notes.txt').write_text('keep me')

        result = runner.invoke(app, ['db', 'backup', '--keep', '2'], env=env)

        left = sorted(p.name for p in folder.iterdir() if p.name.startswith('g-2026'))
        assert len(left) == 2
        assert 'g-20260101-000000.db' not in left
        assert (folder / 'g-notes.txt').exists()
        assert result.stdout.count('Deleted old backup') == 2

    def test_pruning_production_leaves_sandbox_copies_alone(self, tmp_path):
        env = self.env(tmp_path)
        runner.invoke(app, ['db', 'migrate'], env=env)
        folder = tmp_path / 'data' / 'backups'
        folder.mkdir(mode=0o700)
        sandbox = folder / 'g-sandbox-20260101-000000.db'
        sandbox.write_text('sandbox')
        (folder / 'g-20260101-000000.db').write_text('old')

        runner.invoke(app, ['db', 'backup', '--keep', '2'], env=env)

        assert sandbox.exists()

    def test_no_database_fails(self, tmp_path):
        result = runner.invoke(app, ['db', 'backup'], env=self.env(tmp_path))

        assert result.exit_code == 1
        assert 'No database to back up' in result.stderr
