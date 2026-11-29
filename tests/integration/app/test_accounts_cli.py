"""`goldman accounts` against a real SQLite file."""

from pathlib import Path

import pytest
from typer.testing import CliRunner

from goldman.adapters.sqlite import open_database
from goldman.app.cli import app
from tests import builders
from tests.helpers import CLEARED_ENV

runner = CliRunner()


@pytest.fixture
def env(tmp_path) -> dict[str, str | None]:
    config = tmp_path / 'config.toml'
    config.write_text('')
    return (
        {'HOME': str(tmp_path), 'TZ': 'UTC'}
        | dict.fromkeys(CLEARED_ENV)
        | {'GOLDMAN_CONFIG': str(config), 'GOLDMAN_DATABASE': str(tmp_path / 'g.db')}
    )


def sandbox_db(env):
    return open_database(Path(env['GOLDMAN_DATABASE']).with_name('g-sandbox.db'))


class TestAccounts:
    def test_lists_each_account_of_an_item_on_its_own_line(self, env):
        with sandbox_db(env).unit_of_work() as uow:
            uow.items.upsert(builders.item('item-1'))
            uow.accounts.upsert(builders.account('acct-1', name='Checking'))
            uow.accounts.upsert(builders.account('acct-2', name='Savings'))
            uow.commit()

        result = runner.invoke(app, ['accounts'], env=env)

        assert result.exit_code == 0
        lines = result.stdout.splitlines()
        assert lines[0].split() == [
            'ACCOUNT',
            'ID',
            'INSTITUTION',
            'NAME',
            'MASK',
            'TYPE',
            'ITEM',
        ]
        assert [line.split()[0] for line in lines[1:]] == ['acct-1', 'acct-2']
        assert 'Checking' in lines[1]
        assert 'Savings' in lines[2]
        assert lines[1].split()[-1] == 'item-1'

    def test_no_accounts_says_so(self, env):
        result = runner.invoke(app, ['accounts'], env=env)

        assert result.exit_code == 0
        assert result.stdout == 'No accounts. Run goldman sync.\n'
