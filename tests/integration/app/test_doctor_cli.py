"""`goldman doctor` over a real database file, with the network and `pass` faked."""

import pytest
from typer.testing import CliRunner

from goldman.app import container
from goldman.app.cli import app
from goldman.core.errors import TokenStoreError
from tests.helpers import CLEARED_ENV

runner = CliRunner()


class FakeStore:
    location = 'pass entry goldman/token.json'

    def __init__(self, error=None):
        self.error = error

    def items(self, environment):
        if self.error:
            raise self.error
        return [object()]


@pytest.fixture
def env(tmp_path):
    return (
        {'HOME': str(tmp_path), 'TZ': 'UTC'}
        | dict.fromkeys(CLEARED_ENV)
        | {
            'GOLDMAN_DATABASE': str(tmp_path / 'g.db'),
            'PLAID_CLIENT_ID': 'cid',
            'PLAID_SECRET': 'hunter2-doctor',
        }
    )


@pytest.fixture(autouse=True)
def store(monkeypatch):
    fake = FakeStore()
    monkeypatch.setattr(container, 'build_token_store', lambda *a, **k: fake)
    return fake


def lines(result) -> dict[str, str]:
    return {
        line.split(':')[0].split()[1]: line.split()[0]
        for line in result.stdout.splitlines()
    }


class TestDoctor:
    def test_healthy_setup_exits_0(self, env):
        runner.invoke(app, ['db', 'migrate'], env=env)

        result = runner.invoke(app, ['doctor'], env=env)

        assert result.exit_code == 0
        statuses = lines(result)
        assert statuses['database'] == 'OK'
        assert statuses['token'] == 'OK'
        assert statuses['smtp'] == 'SKIP'

    def test_unmigrated_database_fails(self, env):
        result = runner.invoke(app, ['doctor'], env=env)

        assert result.exit_code == 1
        assert 'FAIL  database' in result.stdout
        assert 'goldman db migrate' in result.stdout

    def test_missing_plaid_secret_fails(self, env):
        runner.invoke(app, ['db', 'migrate'], env=env)
        env['PLAID_SECRET'] = None

        result = runner.invoke(app, ['doctor'], env=env)

        assert result.exit_code == 1
        assert 'FAIL  plaid-secret' in result.stdout

    def test_locked_token_store_fails(self, env, store):
        runner.invoke(app, ['db', 'migrate'], env=env)
        store.error = TokenStoreError('No pinentry: the password store is locked')

        result = runner.invoke(app, ['doctor'], env=env)

        assert result.exit_code == 1
        assert 'FAIL  token store: No pinentry' in result.stdout

    def test_secret_values_never_print(self, env):
        runner.invoke(app, ['db', 'migrate'], env=env)

        result = runner.invoke(app, ['doctor'], env=env)

        assert 'hunter2-doctor' not in result.stdout

    def test_smtp_check_runs_when_email_is_configured(self, env, tmp_path, monkeypatch):
        runner.invoke(app, ['db', 'migrate'], env=env)
        (tmp_path / 'config.toml').write_text(
            '[email]\nhost = "bridge.lan"\nusername = "u"\n'
            'from = "a@b.c"\nto = ["a@b.c"]\n'
        )
        env['GOLDMAN_CONFIG'] = str(tmp_path / 'config.toml')
        env['SMTP_PASSWORD'] = 'pw'
        calls = []

        class Notifier:
            def check(self):
                calls.append('check')

        monkeypatch.setattr(container, 'build_notifier', lambda *a, **k: Notifier())

        result = runner.invoke(app, ['doctor'], env=env)

        assert calls == ['check']
        assert 'OK    smtp: logged in to bridge.lan:1025' in result.stdout

    def test_pubsub_check_runs_when_the_gcp_key_is_set(self, env, monkeypatch):
        runner.invoke(app, ['db', 'migrate'], env=env)
        env['GCP_HOME_KEY'] = '{}'

        class Source:
            def check(self):
                pass

            def describe(self):
                return 'projects/p/subscriptions/goldman-plaid'

        monkeypatch.setattr(container, 'build_message_source', lambda *a, **k: Source())

        result = runner.invoke(app, ['doctor'], env=env)

        assert 'OK    pubsub: projects/p/subscriptions/goldman-plaid' in result.stdout
