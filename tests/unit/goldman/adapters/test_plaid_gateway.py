import json
from datetime import date
from typing import Any

import plaid
import pytest
import urllib3
from plaid.model.transactions_recurring_get_response import (
    TransactionsRecurringGetResponse,
)
from plaid.model.transactions_sync_response import TransactionsSyncResponse
from plaid.model_utils import validate_and_convert_types

from goldman.adapters.plaid_gateway import PlaidSdkGateway, build_plaid_api
from goldman.core.errors import ItemLoginRequiredError, PlaidError
from goldman.core.money import Money
from goldman.core.ports import AccountInfo, ItemInfo, PlaidTransaction
from goldman.core.secrets import Secret
from tests.fakes.plaid import FAKE_ACCESS_TOKEN
from tests.helpers import plaid_fixture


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


class TestAccountBalances:
    def accounts(self, *balances):
        return StubApi(
            {
                'accounts_get': {
                    'accounts': [
                        {
                            'account_id': f'acc-{n}',
                            'name': 'Account',
                            'type': 'credit' if n else 'depository',
                            'balances': b,
                        }
                        for n, b in enumerate(balances)
                    ]
                }
            }
        )

    def test_reads_current_available_and_limit_without_flipping_the_sign(self):
        api = self.accounts(
            {
                'current': 110.5,
                'available': 100,
                'limit': None,
                'iso_currency_code': 'USD',
            },
            {'current': 420.0, 'available': 4580.0, 'limit': 5000.0},
        )

        checking, card = gateway(api).get_accounts(TOKEN)

        assert (checking.current_balance, checking.available_balance) == (
            Money(11050),
            Money(10000),
        )
        assert checking.credit_limit is None
        assert (card.current_balance, card.credit_limit) == (Money(42000), Money(500000))

    def test_keeps_a_negative_balance_and_the_currency(self):
        api = self.accounts(
            {'current': -25.1, 'available': None, 'iso_currency_code': 'CAD'}
        )

        (account,) = gateway(api).get_accounts(TOKEN)

        assert account.current_balance == Money(-2510, 'CAD')
        assert account.available_balance is None

    def test_missing_balances_object_means_no_balances(self):
        api = StubApi(
            {
                'accounts_get': {
                    'accounts': [{'account_id': 'a', 'name': 'A', 'type': 'other'}]
                }
            }
        )

        (account,) = gateway(api).get_accounts(TOKEN)

        assert account.current_balance is None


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


class TestUpdateWebhook:
    def test_sends_access_token_and_url(self):
        api = StubApi()

        gateway(api).update_webhook(TOKEN, 'https://relay.example/')

        assert api.request('item_webhook_update') == {
            'access_token': FAKE_ACCESS_TOKEN,
            'webhook': 'https://relay.example/',
        }


class TestSandboxFireWebhook:
    def test_sends_transactions_type_and_code(self):
        api = StubApi()

        gateway(api).sandbox_fire_webhook(TOKEN, 'SYNC_UPDATES_AVAILABLE')

        assert api.request('sandbox_item_fire_webhook') == {
            'access_token': FAKE_ACCESS_TOKEN,
            'webhook_type': 'TRANSACTIONS',
            'webhook_code': 'SYNC_UPDATES_AVAILABLE',
        }

    def test_refuses_outside_sandbox(self):
        api = StubApi()

        with pytest.raises(PlaidError, match='sandbox'):
            gateway(api, environment='production').sandbox_fire_webhook(
                TOKEN, 'SYNC_UPDATES_AVAILABLE'
            )

        assert api.calls == []


def sdk_model(model: type, data: dict[str, Any]) -> Any:
    """`data` deserialized into an SDK model, as the real client would return it."""
    return validate_and_convert_types(
        data, (model,), ['received_data'], True, True, plaid.Configuration()
    )


def sync_api(name: str = 'sync_mixed_page') -> StubApi:
    response = sdk_model(TransactionsSyncResponse, plaid_fixture(name))
    return StubApi({'transactions_sync': response})


class TestSyncTransactions:
    def test_first_call_sends_no_cursor_and_500_per_page(self):
        api = sync_api()

        gateway(api).sync_transactions(TOKEN, None)

        request = api.request('transactions_sync')
        assert request['access_token'] == FAKE_ACCESS_TOKEN
        assert request['count'] == 500
        assert 'cursor' not in request

    def test_later_call_sends_the_cursor(self):
        api = sync_api()

        gateway(api).sync_transactions(TOKEN, 'cursor-1')

        assert api.request('transactions_sync')['cursor'] == 'cursor-1'

    def test_purchase_becomes_negative_money_with_dates_and_pfc(self):
        page = gateway(sync_api()).sync_transactions(TOKEN, None)

        purchase = page.added[0]
        assert purchase == PlaidTransaction(
            transaction_id='txn-posted-1',
            account_id='acct-checking',
            pending_transaction_id='txn-pending-1',
            amount=Money(-1234),
            date=date(2026, 11, 20),
            authorized_date=date(2026, 11, 19),
            name='TRADER JOES #123',
            merchant_name="Trader Joe's",
            pfc_primary='FOOD_AND_DRINK',
            pfc_detailed='FOOD_AND_DRINK_GROCERIES',
            pending=False,
            raw_json=purchase.raw_json,
        )

    def test_deposit_becomes_positive_money_and_missing_fields_none(self):
        page = gateway(sync_api()).sync_transactions(TOKEN, None)

        deposit = page.added[1]
        assert deposit.amount == Money(50000)
        assert deposit.authorized_date is None
        assert deposit.merchant_name is None
        assert deposit.pfc_primary is None
        assert deposit.pfc_detailed is None

    def test_raw_json_is_the_whole_record_with_iso_dates(self):
        page = gateway(sync_api()).sync_transactions(TOKEN, None)

        raw = json.loads(page.added[0].raw_json)
        assert raw['date'] == '2026-11-20'
        assert raw['authorized_date'] == '2026-11-19'
        assert raw['amount'] == 12.34
        assert raw['payment_channel'] == 'in store'

    def test_modified_removed_accounts_and_paging_fields(self):
        page = gateway(sync_api()).sync_transactions(TOKEN, None)

        assert [t.transaction_id for t in page.modified] == ['txn-coffee-1']
        assert page.modified[0].pending is True
        assert page.removed == ('txn-pending-1',)
        assert page.accounts == (
            AccountInfo(
                account_id='acct-checking',
                name='Plaid Checking',
                official_name='Plaid Gold Standard 0% Interest Checking',
                mask='0000',
                type='depository',
                subtype='checking',
                current_balance=Money(11000),
                available_balance=Money(10000),
            ),
        )
        assert page.next_cursor == 'cursor-after-mixed-page'
        assert page.has_more is False

    def test_other_currency_is_kept(self):
        data = plaid_fixture('sync_mixed_page')
        data['added'][0]['iso_currency_code'] = 'CAD'
        api = StubApi({'transactions_sync': sdk_model(TransactionsSyncResponse, data)})

        page = gateway(api).sync_transactions(TOKEN, None)

        assert page.added[0].amount == Money(-1234, 'CAD')

    def test_mutation_during_pagination_keeps_plaid_code(self):
        body = {
            'error_type': 'TRANSACTIONS_ERROR',
            'error_code': 'TRANSACTIONS_SYNC_MUTATION_DURING_PAGINATION',
            'error_message': 'Underlying transaction data changed',
        }
        api = StubApi(error=api_exception(400, body))

        with pytest.raises(PlaidError) as info:
            gateway(api).sync_transactions(TOKEN, 'cursor-1')

        assert info.value.code == 'TRANSACTIONS_SYNC_MUTATION_DURING_PAGINATION'
        assert info.value.transient is False


class TestRefreshTransactions:
    def test_sends_the_access_token(self):
        api = StubApi()

        gateway(api).refresh_transactions(TOKEN)

        assert api.request('transactions_refresh') == {'access_token': FAKE_ACCESS_TOKEN}


def recurring_api() -> StubApi:
    response = sdk_model(TransactionsRecurringGetResponse, plaid_fixture('recurring_get'))
    return StubApi({'transactions_recurring_get': response})


class TestRecurringTransactions:
    def test_sends_the_token_and_account_ids(self):
        api = recurring_api()

        gateway(api).recurring_transactions(TOKEN, ['acct-1', 'acct-2'])

        assert api.request('transactions_recurring_get') == {
            'access_token': FAKE_ACCESS_TOKEN,
            'account_ids': ['acct-1', 'acct-2'],
        }

    def test_returns_outflows_then_inflows(self):
        streams = gateway(recurring_api()).recurring_transactions(TOKEN, ['acct-1'])

        assert [(s.name, s.inflow) for s in streams] == [
            ('Netflix', False),
            ('Allstate', False),
            ('OLD GYM', False),
            ('ACME PAYROLL', True),
        ]

    def test_charge_is_negative_money_and_deposit_is_positive(self):
        streams = gateway(recurring_api()).recurring_transactions(TOKEN, ['acct-1'])

        by_id = {s.stream_id: s for s in streams}
        assert by_id['stream-netflix'].average_amount == Money(-1549)
        assert by_id['stream-pay'].average_amount == Money(240000)

    def test_converts_frequency_status_and_dates(self):
        streams = gateway(recurring_api()).recurring_transactions(TOKEN, ['acct-1'])

        netflix, _, gym, _ = streams
        assert netflix.frequency == 'MONTHLY'
        assert netflix.status == 'MATURE'
        assert netflix.is_active is True
        assert netflix.first_date == date(2026, 1, 5)
        assert netflix.predicted_next_date == date(2026, 12, 5)
        assert gym.status == 'TOMBSTONED'
        assert gym.is_active is False
        assert gym.predicted_next_date is None

    def test_plaid_error_becomes_plaid_error(self):
        api = StubApi(error=api_exception(400, {'error_code': 'PRODUCTS_NOT_SUPPORTED'}))

        with pytest.raises(PlaidError) as info:
            gateway(api).recurring_transactions(TOKEN, ['acct-1'])

        assert info.value.code == 'PRODUCTS_NOT_SUPPORTED'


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
