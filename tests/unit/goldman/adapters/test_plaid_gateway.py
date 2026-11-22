import json
from typing import Any

import plaid
import pytest
import urllib3

from goldman.adapters.plaid_gateway import PlaidSdkGateway, build_plaid_api
from goldman.core.errors import ItemLoginRequiredError, PlaidError
from goldman.core.ports import AccountInfo, ItemInfo
from goldman.core.secrets import Secret
from tests.fakes.plaid import FAKE_ACCESS_TOKEN


class StubApi:
    """Stands in for `plaid_api.PlaidApi`: records each request, returns canned data."""

    def __init__(self, responses: dict[str, Any] | None = None, error=None):
        self.responses = responses or {}
        self.error = error
        self.calls: list[tuple[str, Any]] = []

    def __getattr__(self, name: str):
        def call(request):
            self.calls.append((name, request))
            if self.error is not None:
                raise self.error
            return self.responses.get(name, {})

        return call

    def request(self, name: str) -> dict[str, Any]:
        [request] = [r for n, r in self.calls if n == name]
        return request.to_dict()


def gateway(api: StubApi, **options) -> PlaidSdkGateway:
    settings = {
        'environment': 'sandbox',
        'country_codes': ('US', 'CA'),
        'days_requested': 730,
    }
    return PlaidSdkGateway(api, **(settings | options))  # type: ignore[arg-type]


def api_exception(status: int, body: dict[str, Any] | str) -> plaid.ApiException:
    error = plaid.ApiException(status=status, reason='Error')
    error.body = body if isinstance(body, str) else json.dumps(body)
    return error


TOKEN = Secret(FAKE_ACCESS_TOKEN)


class TestCreateLinkToken:
    def test_new_item_requests_transactions(self):
        api = StubApi({'link_token_create': {'link_token': 'link-sandbox-1'}})

        result = gateway(api).create_link_token(user_id='goldman-local')

        request = api.request('link_token_create')
        assert result == 'link-sandbox-1'
        assert request['products'] == ['transactions']
        assert request['transactions'] == {'days_requested': 730}
        assert request['country_codes'] == ['US', 'CA']
        assert request['user'] == {'client_user_id': 'goldman-local'}
        assert request['client_name'] == 'goldman'
        assert request['language'] == 'en'
        assert 'access_token' not in request
        assert 'webhook' not in request
        assert 'redirect_uri' not in request

    def test_update_mode_sends_access_token_and_no_products(self):
        api = StubApi({'link_token_create': {'link_token': 'link-sandbox-2'}})

        gateway(api).create_link_token(user_id='goldman-local', access_token=TOKEN)

        request = api.request('link_token_create')
        assert request['access_token'] == FAKE_ACCESS_TOKEN
        assert 'products' not in request
        assert 'transactions' not in request
        assert request['update'] == {'account_selection_enabled': True}

    def test_webhook_and_redirect_uri_are_sent_when_set(self):
        api = StubApi({'link_token_create': {'link_token': 'link-sandbox-3'}})
        configured = gateway(
            api,
            webhook_url='https://relay.example/plaid',
            redirect_uri='https://host.example.ts.net/oauth-return',
        )

        configured.create_link_token(user_id='goldman-local', access_token=TOKEN)

        request = api.request('link_token_create')
        assert request['webhook'] == 'https://relay.example/plaid'
        assert request['redirect_uri'] == 'https://host.example.ts.net/oauth-return'


class TestExchangePublicToken:
    def test_returns_item_id_and_secret(self):
        api = StubApi(
            {
                'item_public_token_exchange': {
                    'item_id': 'item-1',
                    'access_token': FAKE_ACCESS_TOKEN,
                }
            }
        )

        item_id, token = gateway(api).exchange_public_token('public-sandbox-1')

        assert item_id == 'item-1'
        assert token == TOKEN
        assert isinstance(token, Secret)
        assert api.request('item_public_token_exchange') == {
            'public_token': 'public-sandbox-1'
        }


class TestGetItem:
    def test_maps_item(self):
        api = StubApi(
            {
                'item_get': {
                    'item': {
                        'item_id': 'item-1',
                        'institution_id': 'ins_109508',
                        'error': {'error_code': 'ITEM_LOGIN_REQUIRED'},
                    }
                }
            }
        )

        result = gateway(api).get_item(TOKEN)

        assert result == ItemInfo('item-1', 'ins_109508', 'ITEM_LOGIN_REQUIRED')

    def test_item_without_error_or_institution(self):
        api = StubApi({'item_get': {'item': {'item_id': 'item-1', 'error': None}}})

        result = gateway(api).get_item(TOKEN)

        assert result == ItemInfo('item-1', None, None)


class TestGetAccounts:
    def test_maps_accounts(self):
        api = StubApi(
            {
                'accounts_get': {
                    'accounts': [
                        {
                            'account_id': 'acc-1',
                            'name': 'Plaid Checking',
                            'official_name': 'Plaid Gold Standard 0% Interest Checking',
                            'mask': '0000',
                            'type': 'depository',
                            'subtype': 'checking',
                        },
                        {
                            'account_id': 'acc-2',
                            'name': 'Plaid Credit Card',
                            'mask': '3333',
                            'type': 'credit',
                            'subtype': None,
                        },
                    ]
                }
            }
        )

        result = gateway(api).get_accounts(TOKEN)

        assert result == [
            AccountInfo(
                'acc-1',
                'Plaid Checking',
                'Plaid Gold Standard 0% Interest Checking',
                '0000',
                'depository',
                'checking',
            ),
            AccountInfo('acc-2', 'Plaid Credit Card', None, '3333', 'credit', None),
        ]


class TestGetInstitutionName:
    def test_returns_name(self):
        api = StubApi(
            {'institutions_get_by_id': {'institution': {'name': 'First Platypus Bank'}}}
        )

        result = gateway(api).get_institution_name('ins_109508')

        assert result == 'First Platypus Bank'
        assert api.request('institutions_get_by_id') == {
            'institution_id': 'ins_109508',
            'country_codes': ['US', 'CA'],
        }


class TestRemoveItem:
    def test_sends_access_token(self):
        api = StubApi()

        gateway(api).remove_item(TOKEN)

        assert api.request('item_remove') == {'access_token': FAKE_ACCESS_TOKEN}


class TestSandboxResetLogin:
    def test_sends_access_token(self):
        api = StubApi()

        gateway(api).sandbox_reset_login(TOKEN)

        assert api.request('sandbox_item_reset_login') == {
            'access_token': FAKE_ACCESS_TOKEN
        }

    def test_refuses_outside_sandbox(self):
        api = StubApi()

        with pytest.raises(PlaidError, match='sandbox'):
            gateway(api, environment='production').sandbox_reset_login(TOKEN)

        assert api.calls == []


class TestErrorMapping:
    def test_plaid_error_body_gives_code(self):
        body = {
            'error_type': 'INVALID_INPUT',
            'error_code': 'INVALID_PUBLIC_TOKEN',
            'error_message': 'provided public token is expired',
        }
        api = StubApi(error=api_exception(400, body))

        with pytest.raises(PlaidError) as info:
            gateway(api).exchange_public_token('public-sandbox-1')

        assert info.value.code == 'INVALID_PUBLIC_TOKEN'
        assert info.value.transient is False
        assert 'provided public token is expired' in str(info.value)

    def test_item_login_required_has_its_own_type(self):
        body = {'error_type': 'ITEM_ERROR', 'error_code': 'ITEM_LOGIN_REQUIRED'}
        api = StubApi(error=api_exception(400, body))

        with pytest.raises(ItemLoginRequiredError):
            gateway(api).get_item(TOKEN)

    @pytest.mark.parametrize(
        ('status', 'body'),
        [
            (429, {'error_type': 'RATE_LIMIT_EXCEEDED', 'error_code': 'RATE_LIMIT'}),
            (500, {'error_type': 'API_ERROR', 'error_code': 'INTERNAL_SERVER_ERROR'}),
            (400, {'error_type': 'INSTITUTION_ERROR',
                   'error_code': 'INSTITUTION_DOWN'}),
            (502, 'Bad gateway'),
        ],
        ids=['rate-limit', 'api-error', 'institution-down', 'non-json-5xx'],
    )  # fmt: skip
    def test_transient_errors_are_marked(self, status, body):
        api = StubApi(error=api_exception(status, body))

        with pytest.raises(PlaidError) as info:
            gateway(api).get_item(TOKEN)

        assert info.value.transient is True

    def test_network_error_is_transient(self):
        api = StubApi(error=urllib3.exceptions.MaxRetryError(None, '/item/get'))

        with pytest.raises(PlaidError) as info:
            gateway(api).get_item(TOKEN)

        assert info.value.transient is True

    def test_message_never_contains_the_access_token(self):
        body = {
            'error_type': 'INVALID_INPUT',
            'error_code': 'INVALID_ACCESS_TOKEN',
            'error_message': f'bad token {FAKE_ACCESS_TOKEN}',
        }
        api = StubApi(error=api_exception(400, body))

        with pytest.raises(PlaidError) as info:
            gateway(api).get_item(TOKEN)

        assert FAKE_ACCESS_TOKEN not in str(info.value)
        assert info.value.__cause__ is None
        assert info.value.__suppress_context__ is True


class TestBuildPlaidApi:
    @pytest.mark.parametrize(
        ('environment', 'host'),
        [
            ('sandbox', 'https://sandbox.plaid.com'),
            ('production', 'https://production.plaid.com'),
        ],
        ids=['sandbox', 'production'],
    )
    def test_host_follows_environment(self, environment, host):
        api = build_plaid_api(
            environment, Secret('fake-client-id'), Secret('fake-plaid-secret')
        )

        assert api.api_client.configuration.host == host

    def test_unknown_environment_raises(self):
        with pytest.raises(ValueError):
            build_plaid_api(
                'development', Secret('fake-client-id'), Secret('fake-plaid-secret')
            )
