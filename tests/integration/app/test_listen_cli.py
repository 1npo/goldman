import os
import signal
from datetime import UTC, datetime
from pathlib import Path

import pytest
from typer.testing import CliRunner

from goldman.adapters.sqlite import open_database
from goldman.adapters.token_store import TokenEntry, TokenStore
from goldman.app import container
from goldman.app.cli import app
from goldman.core.errors import ConfigError, MessageSourceError
from goldman.core.secrets import Secret
from tests.builders import plaid_txn, sync_page
from tests.fakes.clock import FixedClock
from tests.fakes.messages import FakeMessageSource, webhook_message
from tests.fakes.plaid import FakePlaidGateway, fake_access_token
from tests.fakes.token_backend import fake_token_store
from tests.helpers import CLEARED_ENV

runner = CliRunner()
NOW = datetime(2026, 11, 22, 12, 0, tzinfo=UTC)
TOKEN = fake_access_token(1)


@pytest.fixture
def clock(monkeypatch) -> FixedClock:
    fixed = FixedClock(NOW)
    monkeypatch.setattr(container, 'build_clock', lambda config: fixed)
    return fixed


@pytest.fixture
def store(tmp_path, monkeypatch) -> TokenStore:
    fake = fake_token_store(tmp_path)
    fake.upsert(
        TokenEntry(
            'item-1',
            Secret(TOKEN),
            environment='sandbox',
            institution_name='First Platypus Bank',
        )
    )
    monkeypatch.setattr(container, 'build_token_store', lambda config, environ: fake)
    return fake


@pytest.fixture
def gateway(monkeypatch) -> FakePlaidGateway:
    fake = FakePlaidGateway()
    monkeypatch.setattr(container, 'build_plaid_gateway', lambda config, environ: fake)
    monkeypatch.setattr(container, 'build_classifier', lambda config, environ: None)
    return fake


@pytest.fixture
def source(clock, monkeypatch) -> FakeMessageSource:
    fake = FakeMessageSource(clock)
    monkeypatch.setattr(container, 'build_message_source', lambda config, environ: fake)
    return fake


@pytest.fixture
def env(tmp_path, store) -> dict[str, str | None]:
    config = tmp_path / 'config.toml'
    config.write_text('')
    home = tmp_path / 'home'
    home.mkdir()
    return (
        {'HOME': str(home), 'TZ': 'UTC'}
        | dict.fromkeys(CLEARED_ENV)
        | {'GOLDMAN_CONFIG': str(config), 'GOLDMAN_DATABASE': str(tmp_path / 'g.db')}
    )


def sigterm_after(empty_pulls: int):
    """A `when_empty` hook that sends this process SIGTERM on the nth empty pull."""
    count = 0

    def hook() -> None:
        nonlocal count
        count += 1
        if count == empty_pulls:
            os.kill(os.getpid(), signal.SIGTERM)

    return hook


def sandbox_db(env):
    path = Path(env['GOLDMAN_DATABASE'])
    return open_database(path.with_name(f'{path.stem}-sandbox{path.suffix}'))


class TestListen:
    def test_syncs_acks_and_stops_on_sigterm(self, env, gateway, source):
        message = webhook_message('item-1')
        source.script([message])
        source.when_empty = sigterm_after(3)
        gateway.script_pages(TOKEN, [sync_page(added=(plaid_txn('a'),))])

        result = runner.invoke(app, ['listen'], env=env)

        assert result.exit_code == 0, result.output
        assert 'received TRANSACTIONS/SYNC_UPDATES_AVAILABLE item=item-1' in result.stderr
        assert 'synced First Platypus Bank +1 ~0 -0' in result.stderr
        assert 'acked 1' in result.stderr
        assert 'SIGTERM: stopping' in result.stderr
        assert source.acked == [message.ack_id]
        with sandbox_db(env).unit_of_work() as uow:
            assert uow.transactions.get('a') is not None

    def test_restores_signal_handlers(self, env, gateway, source):
        before = signal.getsignal(signal.SIGTERM)
        source.when_empty = sigterm_after(1)

        runner.invoke(app, ['listen'], env=env)

        assert signal.getsignal(signal.SIGTERM) is before

    def test_explicit_log_level_is_kept(self, env, gateway, source):
        source.script([webhook_message('item-1')])
        source.when_empty = sigterm_after(3)
        gateway.script_pages(TOKEN, [sync_page()])

        result = runner.invoke(app, ['--log-level', 'WARNING', 'listen'], env=env)

        assert result.exit_code == 0, result.output
        assert 'acked' not in result.stderr

    def test_queue_setup_error_exits_1(self, env, gateway, monkeypatch):
        def broken(config, environ):
            raise ConfigError('No Google Cloud credentials')

        monkeypatch.setattr(container, 'build_message_source', broken)

        result = runner.invoke(app, ['listen'], env=env)

        assert result.exit_code == 1
        assert 'error: No Google Cloud credentials' in result.stderr

    def test_permanent_queue_error_exits_1(self, env, gateway, source):
        source.script(MessageSourceError('PermissionDenied: no'))

        result = runner.invoke(app, ['listen'], env=env)

        assert result.exit_code == 1
        assert 'error: PermissionDenied: no' in result.stderr

    def test_missing_plaid_secret_exits_1(self, env, source, monkeypatch):
        result = runner.invoke(app, ['listen'], env=env)

        assert result.exit_code == 1
        assert 'PLAID_CLIENT_ID' in result.stderr
