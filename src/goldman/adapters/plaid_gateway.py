"""`PlaidGateway` on top of `plaid-python`.

SDK models stay inside this module. Every call goes through `_call`, which turns
SDK and network failures into `PlaidError` without the request (it holds secrets)
and with any secret value in Plaid's message redacted.
"""

import json
import logging
from collections.abc import Callable, Sequence
from typing import Any

import plaid
import urllib3
from plaid.api import plaid_api
from plaid.model.accounts_get_request import AccountsGetRequest
from plaid.model.country_code import CountryCode
from plaid.model.institutions_get_by_id_request import InstitutionsGetByIdRequest
from plaid.model.item_get_request import ItemGetRequest
from plaid.model.item_public_token_exchange_request import (
    ItemPublicTokenExchangeRequest,
)
from plaid.model.item_remove_request import ItemRemoveRequest
from plaid.model.link_token_create_request import LinkTokenCreateRequest
from plaid.model.link_token_create_request_update import LinkTokenCreateRequestUpdate
from plaid.model.link_token_create_request_user import LinkTokenCreateRequestUser
from plaid.model.link_token_transactions import LinkTokenTransactions
from plaid.model.products import Products
from plaid.model.sandbox_item_reset_login_request import SandboxItemResetLoginRequest

from goldman.core.errors import ItemLoginRequiredError, PlaidError
from goldman.core.ports import AccountInfo, ItemInfo
from goldman.core.secrets import Secret, redact

log = logging.getLogger(__name__)

HOSTS = {
    'sandbox': plaid.Environment.Sandbox,
    'production': plaid.Environment.Production,
}
CLIENT_NAME = 'goldman'
TRANSIENT_ERROR_TYPES = frozenset(
    {'RATE_LIMIT_EXCEEDED', 'API_ERROR', 'INSTITUTION_ERROR'}
)


def build_plaid_api(
    environment: str, client_id: Secret, secret: Secret
) -> plaid_api.PlaidApi:
    """A `PlaidApi` client for `environment` (`sandbox` or `production`)."""
    if environment not in HOSTS:
        raise ValueError(f'Unknown Plaid environment: {environment!r}')
    configuration = plaid.Configuration(
        host=HOSTS[environment],
        api_key={'clientId': client_id.reveal(), 'secret': secret.reveal()},
    )
    return plaid_api.PlaidApi(plaid.ApiClient(configuration))


def _text(value: Any) -> str | None:
    """A plain `str` from an SDK string or enum (`AccountType` etc.)."""
    if value is None:
        return None
    return str(getattr(value, 'value', value))


def _error_body(error: plaid.ApiException) -> dict[str, Any]:
    try:
        body = json.loads(error.body or '')
    except (TypeError, ValueError):
        return {}
    return body if isinstance(body, dict) else {}


def _plaid_error(operation: str, error: plaid.ApiException) -> PlaidError:
    body = _error_body(error)
    code = body.get('error_code')
    error_type = body.get('error_type')
    detail = body.get('error_message') or error.reason or 'no details'
    message = redact(f'Plaid {operation} failed ({code or error.status}): {detail}')
    if code == 'ITEM_LOGIN_REQUIRED':
        return ItemLoginRequiredError(message)
    status = error.status or 0
    transient = status == 429 or status >= 500 or error_type in TRANSIENT_ERROR_TYPES
    return PlaidError(message, code=code, transient=transient)


class PlaidSdkGateway:
    """The Link and Item calls of `PlaidGateway`, through a `PlaidApi` client."""

    def __init__(
        self,
        api: plaid_api.PlaidApi,
        *,
        environment: str,
        country_codes: Sequence[str],
        days_requested: int,
        webhook_url: str = '',
        redirect_uri: str = '',
    ):
        self._api = api
        self.environment = environment
        self._country_codes = tuple(country_codes)
        self._days_requested = days_requested
        self._webhook_url = webhook_url
        self._redirect_uri = redirect_uri

    def _call(self, operation: str, method: Callable[[Any], Any], request: Any) -> Any:
        try:
            return method(request)
        except plaid.ApiException as e:
            raise _plaid_error(operation, e) from None
        except urllib3.exceptions.HTTPError as e:
            raise PlaidError(
                f'Plaid {operation} failed: network error ({type(e).__name__})',
                transient=True,
            ) from None
        except (plaid.ApiTypeError, plaid.ApiValueError) as e:
            raise PlaidError(f'Plaid {operation} failed: {redact(str(e))}') from None

    def _countries(self) -> list[CountryCode]:
        return [CountryCode(c) for c in self._country_codes]

    def create_link_token(
        self, *, user_id: str, access_token: Secret | None = None
    ) -> str:
        options: dict[str, Any] = {
            'client_name': CLIENT_NAME,
            'language': 'en',
            'country_codes': self._countries(),
            'user': LinkTokenCreateRequestUser(client_user_id=user_id),
        }
        if access_token is None:
            options['products'] = [Products('transactions')]
            options['transactions'] = LinkTokenTransactions(
                days_requested=self._days_requested
            )
        else:
            # Update mode: no products or product options (Plaid's rule). Account
            # selection lets the user add accounts opened since the first link.
            options['access_token'] = access_token.reveal()
            options['update'] = LinkTokenCreateRequestUpdate(
                account_selection_enabled=True
            )
        if self._webhook_url:
            options['webhook'] = self._webhook_url
        if self._redirect_uri:
            options['redirect_uri'] = self._redirect_uri
        response = self._call(
            'link/token/create',
            self._api.link_token_create,
            LinkTokenCreateRequest(**options),
        )
        return str(response['link_token'])

    def exchange_public_token(self, public_token: str) -> tuple[str, Secret]:
        response = self._call(
            'item/public_token/exchange',
            self._api.item_public_token_exchange,
            ItemPublicTokenExchangeRequest(public_token=public_token),
        )
        return str(response['item_id']), Secret(str(response['access_token']))

    def get_item(self, access_token: Secret) -> ItemInfo:
        response = self._call(
            'item/get',
            self._api.item_get,
            ItemGetRequest(access_token=access_token.reveal()),
        )
        item = response['item']
        error = item.get('error')
        return ItemInfo(
            item_id=str(item['item_id']),
            institution_id=_text(item.get('institution_id')),
            error_code=_text(error.get('error_code')) if error else None,
        )

    def get_accounts(self, access_token: Secret) -> list[AccountInfo]:
        response = self._call(
            'accounts/get',
            self._api.accounts_get,
            AccountsGetRequest(access_token=access_token.reveal()),
        )
        return [
            AccountInfo(
                account_id=str(a['account_id']),
                name=str(a['name']),
                official_name=_text(a.get('official_name')),
                mask=_text(a.get('mask')),
                type=str(_text(a['type'])),
                subtype=_text(a.get('subtype')),
            )
            for a in response['accounts']
        ]

    def get_institution_name(self, institution_id: str) -> str | None:
        response = self._call(
            'institutions/get_by_id',
            self._api.institutions_get_by_id,
            InstitutionsGetByIdRequest(
                institution_id=institution_id, country_codes=self._countries()
            ),
        )
        return _text(response['institution'].get('name'))

    def remove_item(self, access_token: Secret) -> None:
        self._call(
            'item/remove',
            self._api.item_remove,
            ItemRemoveRequest(access_token=access_token.reveal()),
        )

    def sandbox_reset_login(self, access_token: Secret) -> None:
        if self.environment != 'sandbox':
            raise PlaidError('sandbox/item/reset_login works only in the sandbox')
        self._call(
            'sandbox/item/reset_login',
            self._api.sandbox_item_reset_login,
            SandboxItemResetLoginRequest(access_token=access_token.reveal()),
        )
