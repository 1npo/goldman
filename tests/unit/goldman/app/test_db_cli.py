from pathlib import Path

import pytest
from typer.testing import CliRunner

from goldman.app import container, db_cli
from goldman.app.cli import app
from goldman.core.errors import RepositoryError
from tests.helpers import CLEARED_ENV

runner = CliRunner()


@pytest.fixture
def env(tmp_path) -> dict[str, str | None]:
    home = tmp_path / 'home'
    home.mkdir()
    return (
        {'HOME': str(home), 'TZ': 'UTC'}
        | dict.fromkeys(CLEARED_ENV)
        | {'GOLDMAN_DATABASE': str(tmp_path / 'g.db')}
    )


@pytest.fixture
def migrations(monkeypatch) -> list[Path]:
    """Replaces the real migration with a recorder: (0, 2) the first time a path is
    seen, (2, 2) after that."""
    calls: list[Path] = []

    def fake(path: Path) -> tuple[int, int]:
        calls.append(path)
        return (0, 2) if calls.count(path) == 1 else (2, 2)

    monkeypatch.setattr(container, 'migrate_database', fake)
    return calls


class TestDbMigrate:
    def test_migrates_production_and_sandbox(self, tmp_path, env, migrations):
        result = runner.invoke(app, ['db', 'migrate'], env=env)

        assert result.exit_code == 0
        assert result.stdout == (
            f'Migrated {tmp_path / "g.db"} to version 2 (production)\n'
            f'Migrated {tmp_path / "g-sandbox.db"} to version 2 (sandbox)\n'
        )
        assert migrations == [tmp_path / 'g.db', tmp_path / 'g-sandbox.db']

    def test_up_to_date_databases_say_so(self, tmp_path, env, migrations):
        runner.invoke(app, ['db', 'migrate'], env=env)

        result = runner.invoke(app, ['db', 'migrate'], env=env)

        assert result.stdout == (
            f'{tmp_path / "g.db"} is up to date (version 2, production)\n'
            f'{tmp_path / "g-sandbox.db"} is up to date (version 2, sandbox)\n'
        )

    def test_repository_error_exits_1_with_message(self, env, monkeypatch):
        def broken(path):
            raise RepositoryError('database is too new')

        monkeypatch.setattr(container, 'migrate_database', broken)

        result = runner.invoke(app, ['db', 'migrate'], env=env)

        assert result.exit_code == 1
        assert 'error: database is too new' in result.stderr


class TestDbPath:
    def test_sandbox_prints_the_sandbox_database(self, tmp_path, env):
        result = runner.invoke(app, ['db', 'path'], env=env)

        assert result.exit_code == 0
        assert result.stdout == f'{tmp_path / "g-sandbox.db"}\n'

    def test_production_prints_the_configured_path(self, tmp_path, env):
        env['PLAID_ENV'] = 'production'

        result = runner.invoke(app, ['db', 'path'], env=env)

        assert result.stdout == f'{tmp_path / "g.db"}\n'


class TestDbShell:
    def test_missing_sqlite3_exits_1(self, env, monkeypatch, migrations):
        monkeypatch.setattr(db_cli.shutil, 'which', lambda name: None)

        result = runner.invoke(app, ['db', 'shell'], env=env)

        assert result.exit_code == 1
        assert 'sqlite3 is not installed' in result.stderr
        assert migrations == []

    def test_migrates_then_execs_sqlite3_on_the_database(
        self, tmp_path, env, monkeypatch, migrations
    ):
        execs = []
        monkeypatch.setattr(db_cli.shutil, 'which', lambda name: '/usr/bin/sqlite3')
        monkeypatch.setattr(db_cli.os, 'execv', lambda *args: execs.append(args))

        result = runner.invoke(app, ['db', 'shell'], env=env)

        assert result.exit_code == 0
        assert migrations == [tmp_path / 'g.db', tmp_path / 'g-sandbox.db']
        assert execs == [
            ('/usr/bin/sqlite3', ['/usr/bin/sqlite3', str(tmp_path / 'g-sandbox.db')])
        ]
