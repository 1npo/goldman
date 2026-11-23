"""`goldman recurring` with a fake Plaid gateway and a real SQLite file."""

import json
from dataclasses import replace
from datetime import date
from pathlib import Path

import pytest
from typer.testing import CliRunner

from goldman.adapters.sqlite import open_database
from goldman.adapters.token_store import TokenEntry, TokenStore
from goldman.app import container
from goldman.app.cli import app
from goldman.core.errors import PlaidError
from goldman.core.money import Money
from goldman.core.ports import RecurringStream
from goldman.core.secrets import Secret
from tests import builders
from tests.fakes.plaid import FakeItem, FakePlaidGateway, fake_access_token
from tests.fakes.token_backend import fake_token_store
from tests.helpers import CLEARED_ENV

runner = CliRunner()
TOKEN = fake_access_token(1)


def stream(name, amount, frequency='MONTHLY', **changes) -> RecurringStream:
    base = RecurringStream(
        stream_id=f's-{name}',
        account_id='acct-1',
        description=name.upper(),
        merchant_name=name,
        frequency=frequency,
        average_amount=-Money.parse(amount),
        last_amount=-Money.parse(amount),
        first_date=date(2026, 1, 5),
        last_date=date(2026, 11, 5),
        predicted_next_date=date(2026, 12, 5),
        is_active=True,
        status='MATURE',
        inflow=False,
    )
    return replace(base, **changes)


@pytest.fixture
def store(tmp_path, monkeypatch) -> TokenStore:
    fake = fake_token_store(tmp_path)
    fake.upsert(
        TokenEntry(
            item_id='item-1',
            access_token=Secret(TOKEN),
            environment='sandbox',
            institution_name='First Platypus Bank',
        )
    )
    monkeypatch.setattr(container, 'build_token_store', lambda config, environ: fake)
    return fake


@pytest.fixture
def gateway(monkeypatch) -> FakePlaidGateway:
    fake = FakePlaidGateway()
    fake.add_item(TOKEN, FakeItem('item-1'))
    monkeypatch.setattr(container, 'build_plaid_gateway', lambda config, environ: fake)
    return fake


@pytest.fixture
def env(tmp_path, store, gateway) -> dict[str, str | None]:
    config = tmp_path / 'config.toml'
    config.write_text('')
    env = (
        {'HOME': str(tmp_path), 'TZ': 'UTC'}
        | dict.fromkeys(CLEARED_ENV)
        | {'GOLDMAN_CONFIG': str(config), 'GOLDMAN_DATABASE': str(tmp_path / 'g.db')}
    )
    sandbox = Path(env['GOLDMAN_DATABASE']).with_name('g-sandbox.db')
    with open_database(sandbox).unit_of_work() as uow:
        uow.items.upsert(builders.item('item-1'))
        uow.accounts.upsert(builders.account('acct-1', name='Checking'))
        uow.commit()
    return env


def run(env, *args: str):
    return runner.invoke(app, list(args), env=env)


class TestRecurring:
    def test_lists_charges_largest_monthly_cost_first_with_a_total(self, env, gateway):
        gateway.recurring[TOKEN] = [
            stream('Netflix', '15.49'),
            stream('Allstate', '1200.00', 'ANNUALLY'),
        ]

        result = run(env, 'recurring')

        assert result.exit_code == 0
        lines = result.stdout.splitlines()
        assert lines[0].split() == [
            'NAME',
            'ACCOUNT',
            'EVERY',
            'AMOUNT',
            'PER',
            'MONTH',
            'LAST',
            'NEXT',
        ]
        assert lines[1].split()[:3] == ['Allstate', 'Checking', 'yearly']
        assert lines[2].split()[:3] == ['Netflix', 'Checking', 'monthly']
        assert lines[-1] == '2 charges, about $115.49 a month'

    def test_asks_plaid_for_the_items_accounts_only(self, env, gateway):
        run(env, 'recurring')

        assert gateway.calls[-1] == (
            'recurring_transactions',
            {'access_token': TOKEN, 'account_ids': ['acct-1']},
        )

    def test_hides_ended_streams_unless_all(self, env, gateway):
        gateway.recurring[TOKEN] = [
            stream('Netflix', '15.49'),
            stream('Gym', '40.00', is_active=False, status='TOMBSTONED'),
        ]

        shown = run(env, 'recurring').stdout
        everything = run(env, 'recurring', '--all').stdout

        assert 'Gym' not in shown
        assert 'Gym' in everything

    def test_inflows_lists_deposits(self, env, gateway):
        gateway.recurring[TOKEN] = [
            stream('Netflix', '15.49'),
            stream('Payroll', '2400.00', 'BIWEEKLY', inflow=True),
        ]

        result = run(env, 'recurring', '--inflows')

        assert 'Payroll' in result.stdout
        assert 'Netflix' not in result.stdout
        assert result.stdout.splitlines()[-1].startswith('1 deposits')

    def test_json_prints_a_list_of_objects(self, env, gateway):
        gateway.recurring[TOKEN] = [stream('Netflix', '15.49')]

        result = run(env, 'recurring', '--json')

        [row] = json.loads(result.stdout)
        assert row['name'] == 'Netflix'
        assert row['monthly_amount'] == '-15.49'
        assert row['next_date'] == '2026-12-05'

    def test_nothing_found_says_so(self, env):
        result = run(env, 'recurring')

        assert result.exit_code == 0
        assert result.stdout == 'No repeating charges\n'

    def test_plaid_error_is_reported_and_exits_1(self, env, gateway):
        gateway.failures['recurring_transactions'] = PlaidError(
            'Plaid transactions/recurring/get failed: NOT ENOUGH HISTORY'
        )

        result = run(env, 'recurring')

        assert result.exit_code == 1
        assert 'First Platypus Bank: Plaid transactions/recurring/get failed' in (
            result.stderr
        )
