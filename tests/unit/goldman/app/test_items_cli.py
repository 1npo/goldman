import pytest
from typer.testing import CliRunner

from goldman.adapters.token_store import TokenEntry, TokenStore
from goldman.app import container
from goldman.app.cli import app
from goldman.core.errors import PlaidError, SecretError
from goldman.core.secrets import Secret
from tests.fakes.plaid import FakeItem, FakePlaidGateway, fake_access_token
from tests.fakes.token_backend import fake_token_store
from tests.helpers import CLEARED_ENV, plain

runner = CliRunner()
RELAY = 'https://goldman-relay-test.a.run.app/'


@pytest.fixture
def store(tmp_path, monkeypatch) -> TokenStore:
    fake = fake_token_store(tmp_path)
    monkeypatch.setattr(container, 'build_token_store', lambda config, environ: fake)
    return fake


@pytest.fixture
def gateway(monkeypatch) -> FakePlaidGateway:
    fake = FakePlaidGateway()
    monkeypatch.setattr(container, 'build_plaid_gateway', lambda config, environ: fake)
    return fake


def make_env(tmp_path, config_text: str) -> dict[str, str | None]:
    home = tmp_path / 'home'
    home.mkdir(exist_ok=True)
    config = tmp_path / 'config.toml'
    config.write_text(config_text)
    return (
        {'HOME': str(home), 'TZ': 'UTC'}
        | dict.fromkeys(CLEARED_ENV)
        | {'GOLDMAN_CONFIG': str(config)}
    )


@pytest.fixture
def env(tmp_path, store) -> dict[str, str | None]:
    return make_env(tmp_path, f'[plaid]\nwebhook_url = "{RELAY}"\n')


def link(
    store: TokenStore,
    gateway: FakePlaidGateway,
    item_id: str,
    n: int,
    environment: str = 'sandbox',
) -> None:
    token = fake_access_token(n)
    store.upsert(
        TokenEntry(
            item_id=item_id,
            access_token=Secret(token),
            environment=environment,
            institution_name='First Platypus Bank',
        )
    )
    gateway.add_item(token, FakeItem(item_id))


class TestSetWebhook:
    def test_all_updates_every_item_in_environment(self, env, store, gateway):
        link(store, gateway, 'item-1', 1)
        link(store, gateway, 'item-2', 2)
        link(store, gateway, 'item-prod', 3, environment='production')

        result = runner.invoke(app, ['items', 'set-webhook', '--all'], env=env)

        assert result.exit_code == 0, result.output
        assert gateway.called('update_webhook') == [
            {'access_token': fake_access_token(1), 'url': RELAY},
            {'access_token': fake_access_token(2), 'url': RELAY},
        ]
        assert f'Updated webhook for 2 Items to {RELAY}' in result.output
        assert 'access-' not in result.output

    def test_item_updates_only_that_item(self, env, store, gateway):
        link(store, gateway, 'item-1', 1)
        link(store, gateway, 'item-2', 2)

        result = runner.invoke(app, ['items', 'set-webhook', '--item', 'item-2'], env=env)

        assert result.exit_code == 0, result.output
        assert [c['access_token'] for c in gateway.called('update_webhook')] == [
            fake_access_token(2)
        ]
        assert 'First Platypus Bank (item-2): webhook set' in result.output
        assert 'Updated webhook for 1 Item to' in result.output

    def test_unknown_item_fails_before_calling_plaid(self, env, store, gateway):
        link(store, gateway, 'item-1', 1)

        result = runner.invoke(
            app, ['items', 'set-webhook', '--item', 'item-1', '--item', 'nope'], env=env
        )

        assert result.exit_code == 1
        assert 'No sandbox Item nope' in result.output
        assert gateway.called('update_webhook') == []

    @pytest.mark.parametrize(
        'args', [[], ['--all', '--item', 'item-1']], ids=['neither', 'both']
    )
    def test_needs_exactly_one_of_item_and_all(self, env, store, gateway, args):
        result = runner.invoke(app, ['items', 'set-webhook', *args], env=env)

        assert result.exit_code == 1
        assert 'Give --item ID (one or more) or --all' in result.output

    def test_unset_webhook_url_fails(self, tmp_path, store, gateway):
        env = make_env(tmp_path, '')

        result = runner.invoke(app, ['items', 'set-webhook', '--all'], env=env)

        assert result.exit_code == 1
        assert 'plaid.webhook_url is not set' in result.output

    def test_no_items_says_so(self, env, store, gateway):
        result = runner.invoke(app, ['items', 'set-webhook', '--all'], env=env)

        assert result.exit_code == 0
        assert 'No sandbox Items are linked' in result.output

    def test_plaid_failure_continues_and_exits_1(self, env, store, gateway):
        link(store, gateway, 'item-1', 1)
        link(store, gateway, 'item-2', 2)
        del gateway.items[fake_access_token(1)]

        result = runner.invoke(app, ['items', 'set-webhook', '--all'], env=env)

        assert result.exit_code == 1
        assert 'error: First Platypus Bank (item-1): ' in result.output
        assert 'Updated webhook for 1 Item to' in result.output
        assert len(gateway.called('update_webhook')) == 2

    def test_missing_plaid_credentials_fails(self, env, store, monkeypatch):
        link(store, FakePlaidGateway(), 'item-1', 1)

        def no_secret(config, environ):
            raise SecretError('plaid-secret is not set (env PLAID_SECRET)')

        monkeypatch.setattr(container, 'build_plaid_gateway', no_secret)

        result = runner.invoke(app, ['items', 'set-webhook', '--all'], env=env)

        assert result.exit_code == 1
        assert 'PLAID_SECRET' in result.output


class TestFireWebhook:
    def test_fires_sync_updates_available_by_default(self, env, store, gateway):
        link(store, gateway, 'item-1', 1)

        result = runner.invoke(app, ['items', 'fire-webhook', 'item-1'], env=env)

        assert result.exit_code == 0, result.output
        assert gateway.called('sandbox_fire_webhook') == [
            {
                'access_token': fake_access_token(1),
                'webhook_code': 'SYNC_UPDATES_AVAILABLE',
            }
        ]
        assert (
            'Plaid fired TRANSACTIONS/SYNC_UPDATES_AVAILABLE for '
            'First Platypus Bank (item-1)'
        ) in result.output

    def test_code_option_is_sent(self, env, store, gateway):
        link(store, gateway, 'item-1', 1)

        result = runner.invoke(
            app,
            ['items', 'fire-webhook', 'item-1', '--code', 'DEFAULT_UPDATE'],
            env=env,
        )

        assert result.exit_code == 0, result.output
        assert gateway.called('sandbox_fire_webhook')[0]['webhook_code'] == (
            'DEFAULT_UPDATE'
        )

    def test_unknown_code_fails(self, env, store, gateway):
        link(store, gateway, 'item-1', 1)

        result = runner.invoke(
            app, ['items', 'fire-webhook', 'item-1', '--code', 'ERROR'], env=env
        )

        assert result.exit_code == 1
        assert '--code must be one of' in plain(result.output)
        assert gateway.called('sandbox_fire_webhook') == []

    def test_production_refuses(self, tmp_path, store, gateway):
        env = make_env(tmp_path, '[plaid]\nenvironment = "production"\n')
        link(store, gateway, 'item-1', 1, environment='production')

        result = runner.invoke(app, ['items', 'fire-webhook', 'item-1'], env=env)

        assert result.exit_code == 1
        assert 'works only with plaid.environment = "sandbox"' in result.output
        assert gateway.calls == []

    def test_unknown_item_fails(self, env, store, gateway):
        result = runner.invoke(app, ['items', 'fire-webhook', 'nope'], env=env)

        assert result.exit_code == 1
        assert 'No sandbox Item nope' in result.output

    def test_plaid_failure_fails(self, env, store, gateway):
        link(store, gateway, 'item-1', 1)
        gateway.failures['sandbox_fire_webhook'] = PlaidError(
            'Plaid sandbox/item/fire_webhook failed (SANDBOX_PRODUCT_NOT_ENABLED)'
        )

        result = runner.invoke(app, ['items', 'fire-webhook', 'item-1'], env=env)

        assert result.exit_code == 1
        assert 'SANDBOX_PRODUCT_NOT_ENABLED' in result.output
