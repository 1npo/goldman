import json
from datetime import UTC, datetime

import pytest
from typer.testing import CliRunner

from goldman.adapters.token_store import TokenAccount, TokenEntry, TokenStore
from goldman.app import container
from goldman.app.cli import app
from goldman.core.errors import SecretError
from goldman.core.ports import AccountInfo
from goldman.core.secrets import Secret
from tests.fakes.plaid import (
    FAKE_ACCESS_TOKEN,
    FakeItem,
    FakePlaidGateway,
    fake_access_token,
)
from tests.fakes.token_backend import fake_token_store
from tests.helpers import CLEARED_ENV, plain

runner = CliRunner()
LINKED = datetime(2026, 11, 22, 15, 4, 5, tzinfo=UTC)
CHECKING = AccountInfo('acc-1', 'Plaid Checking', None, '0000', 'depository', 'checking')


@pytest.fixture
def store(tmp_path, monkeypatch) -> TokenStore:
    fake = fake_token_store(tmp_path)
    monkeypatch.setattr(container, 'build_token_store', lambda config, environ: fake)
    return fake


@pytest.fixture
def env(tmp_path, store) -> dict[str, str | None]:
    home = tmp_path / 'home'
    home.mkdir()
    config = tmp_path / 'config.toml'
    config.write_text('')
    return (
        {'HOME': str(home), 'TZ': 'UTC'}
        | dict.fromkeys(CLEARED_ENV)
        | {'GOLDMAN_CONFIG': str(config)}
    )


@pytest.fixture
def gateway(monkeypatch) -> FakePlaidGateway:
    fake = FakePlaidGateway()
    monkeypatch.setattr(container, 'build_plaid_gateway', lambda config, environ: fake)
    return fake


def entry(item_id: str, n: int, **changes) -> TokenEntry:
    fields = {
        'item_id': item_id,
        'access_token': Secret(fake_access_token(n)),
        'environment': 'sandbox',
        'institution_id': 'ins_109508',
        'institution_name': 'First Platypus Bank',
        'accounts': (TokenAccount('acc-1', 'Plaid Checking', '0000'),),
        'linked_at': LINKED,
    }
    return TokenEntry(**(fields | changes))


def quickstart_file(tmp_path, items: dict[str, dict]) -> str:
    path = tmp_path / 'tokens.json'
    path.write_text(json.dumps({'items': items}))
    return str(path)


def quickstart_item(token: str, environment: str = 'sandbox') -> dict:
    return {
        'access_token': token,
        'institution_id': 'ins_3',
        'institution_name': 'Chase',
        'environment': environment,
        'linked_at': '2026-10-01T12:00:00+00:00',
    }


class TestLink:
    def test_missing_client_id_exits_1_saying_how_to_set_it(self, env):
        result = runner.invoke(app, ['link'], env=env)

        assert result.exit_code == 1
        assert 'plaid-client-id is not set' in result.stderr
        assert 'PLAID_CLIENT_ID' in result.stderr

    def test_missing_secret_exits_1(self, env, monkeypatch):
        def no_secret(config, environ):
            raise SecretError('plaid-secret is not set.')

        monkeypatch.setattr(container, 'build_plaid_gateway', no_secret)

        result = runner.invoke(app, ['link'], env=env)

        assert result.exit_code == 1
        assert 'plaid-secret is not set' in result.stderr


class TestLinkList:
    def test_no_items_says_so(self, env):
        result = runner.invoke(app, ['link', 'list'], env=env)

        assert result.exit_code == 0
        assert 'No sandbox Items are linked' in result.stdout

    def test_lists_items_of_the_environment_without_tokens(self, env, store):
        store.upsert(entry('item-1', 1))
        store.upsert(
            entry('item-2', 2, environment='production', institution_name='Prod')
        )

        result = runner.invoke(app, ['link', 'list'], env=env)

        lines = plain(result.stdout).splitlines()
        assert result.exit_code == 0
        assert lines[0].split() == ['ITEM', 'INSTITUTION', 'ACCOUNTS', 'LINKED']
        assert 'item-1' in lines[1] and 'First Platypus Bank' in lines[1]
        assert 'Plaid Checking (0000)' in lines[1] and '2026-11-22' in lines[1]
        assert 'Prod' not in result.stdout
        assert 'access-' not in result.stdout

    def test_plaid_env_selects_environment(self, env, store):
        store.upsert(entry('item-2', 2, environment='production'))
        env['PLAID_ENV'] = 'production'

        result = runner.invoke(app, ['link', 'list'], env=env)

        assert 'item-2' in result.stdout


class TestLinkImport:
    def test_imports_after_confirmation_without_printing_tokens(
        self, env, store, gateway, tmp_path
    ):
        path = quickstart_file(tmp_path, {'item-q': quickstart_item(FAKE_ACCESS_TOKEN)})
        gateway.add_item(
            FAKE_ACCESS_TOKEN, FakeItem('item-q', 'ins_3', 'Chase', [CHECKING])
        )

        result = runner.invoke(app, ['link', 'import', path], input='y\n', env=env)

        saved = store.get('item-q')
        assert result.exit_code == 0, result.output
        assert 'item-q' in result.stdout and 'Chase' in result.stdout
        assert 'Imported 1 Item(s).' in result.stdout
        assert FAKE_ACCESS_TOKEN not in result.output
        assert saved is not None
        assert saved.access_token == Secret(FAKE_ACCESS_TOKEN)
        assert [a.account_id for a in saved.accounts] == ['acc-1']

    def test_declining_writes_nothing(self, env, store, tmp_path):
        path = quickstart_file(tmp_path, {'item-q': quickstart_item(FAKE_ACCESS_TOKEN)})

        result = runner.invoke(app, ['link', 'import', path], input='n\n', env=env)

        assert result.exit_code == 1
        assert store.load().items == {}

    def test_existing_items_are_skipped(self, env, store, tmp_path):
        store.upsert(entry('item-q', 1, institution_name='Kept'))
        path = quickstart_file(tmp_path, {'item-q': quickstart_item(FAKE_ACCESS_TOKEN)})

        result = runner.invoke(app, ['link', 'import', path, '--yes'], env=env)

        saved = store.get('item-q')
        assert result.exit_code == 0
        assert 'Nothing to import.' in result.stdout
        assert saved is not None and saved.institution_name == 'Kept'

    def test_other_environment_imports_without_lookup(
        self, env, store, gateway, tmp_path
    ):
        token = fake_access_token(5)
        path = quickstart_file(tmp_path, {'item-p': quickstart_item(token, 'production')})

        result = runner.invoke(app, ['link', 'import', path, '--yes'], env=env)

        assert result.exit_code == 0
        assert store.get('item-p') is not None
        assert gateway.calls == []

    def test_lookup_skipped_without_credentials(self, env, store, tmp_path):
        path = quickstart_file(tmp_path, {'item-q': quickstart_item(FAKE_ACCESS_TOKEN)})

        result = runner.invoke(app, ['link', 'import', path, '--yes'], env=env)

        assert result.exit_code == 0
        assert 'Skipped looking up account details' in result.stderr
        assert store.get('item-q') is not None

    def test_missing_file_exits_1(self, env, tmp_path):
        result = runner.invoke(
            app, ['link', 'import', str(tmp_path / 'nope.json')], env=env
        )

        assert result.exit_code == 1
        assert 'Cannot read' in result.stderr

    def test_malformed_file_exits_1_without_echoing(self, env, tmp_path):
        path = tmp_path / 'tokens.json'
        path.write_text('{"items": {"x": "' + FAKE_ACCESS_TOKEN)

        result = runner.invoke(app, ['link', 'import', str(path)], env=env)

        assert result.exit_code == 1
        assert FAKE_ACCESS_TOKEN not in result.output


class TestLinkRemove:
    def test_removes_after_confirmation(self, env, store, gateway):
        store.upsert(entry('item-1', 1))
        gateway.add_item(fake_access_token(1), FakeItem('item-1'))

        result = runner.invoke(app, ['link', 'remove', 'item-1'], input='y\n', env=env)

        assert result.exit_code == 0, result.output
        assert 'Removed First Platypus Bank (item-1).' in result.stdout
        assert gateway.removed == ['item-1']
        assert store.get('item-1') is None

    def test_declining_keeps_the_item(self, env, store, gateway):
        store.upsert(entry('item-1', 1))
        gateway.add_item(fake_access_token(1), FakeItem('item-1'))

        result = runner.invoke(app, ['link', 'remove', 'item-1'], input='n\n', env=env)

        assert result.exit_code == 1
        assert gateway.removed == []
        assert store.get('item-1') is not None

    def test_unknown_item_exits_1(self, env, gateway):
        result = runner.invoke(app, ['link', 'remove', 'item-x', '--yes'], env=env)

        assert result.exit_code == 1
        assert 'No sandbox Item item-x' in result.stderr


class TestLinkResetLogin:
    def test_resets_a_sandbox_item(self, env, store, gateway):
        store.upsert(entry('item-1', 1))
        gateway.add_item(fake_access_token(1), FakeItem('item-1'))

        result = runner.invoke(app, ['link', 'reset-login', 'item-1'], env=env)

        assert result.exit_code == 0, result.output
        assert gateway.items[fake_access_token(1)].error_code == 'ITEM_LOGIN_REQUIRED'

    def test_refuses_in_production(self, env, gateway):
        env['PLAID_ENV'] = 'production'

        result = runner.invoke(app, ['link', 'reset-login', 'item-1'], env=env)

        assert result.exit_code == 1
        assert 'only with plaid.environment = "sandbox"' in result.stderr
        assert gateway.calls == []
