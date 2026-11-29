"""`PlaidGateway` on top of `plaid-python`.

SDK models stay inside this module. Every call goes through `_call`, which turns
SDK and network failures into `PlaidError` without the request (it holds secrets)
and with any secret value in Plaid's message redacted.
"""

import json
import logging
from collections.abc import Callable, Mapping, Sequence
from datetime import date, datetime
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
from plaid.model.item_webhook_update_request import ItemWebhookUpdateRequest
from plaid.model.link_token_create_request import LinkTokenCreateRequest
from plaid.model.link_token_create_request_update import LinkTokenCreateRequestUpdate
from plaid.model.link_token_create_request_user import LinkTokenCreateRequestUser
from plaid.model.link_token_transactions import LinkTokenTransactions
from plaid.model.products import Products
from plaid.model.sandbox_item_fire_webhook_request import SandboxItemFireWebhookRequest
from plaid.model.sandbox_item_reset_login_request import SandboxItemResetLoginRequest
from plaid.model.transactions_recurring_get_request import (
    TransactionsRecurringGetRequest,
)
from plaid.model.transactions_refresh_request import TransactionsRefreshRequest
from plaid.model.transactions_sync_request import TransactionsSyncRequest
from plaid.model.webhook_type import WebhookType

from goldman.core.errors import ItemLoginRequiredError, PlaidError
from goldman.core.money import Money
from goldman.core.ports import (
    AccountInfo,
    ItemInfo,
    PlaidTransaction,
    RecurringStream,
    SyncPage,
)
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
SYNC_PAGE_SIZE = 500
"""Transactions per `/transactions/sync` page (Plaid's maximum)."""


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


def _as_dict(response: Any) -> Mapping[str, Any]:
    """A plain mapping from an SDK model (dates stay `date`s) or a dict."""
    return response.to_dict() if hasattr(response, 'to_dict') else response


def _json_default(value: Any) -> str:
    if isinstance(value, date | datetime):
        return value.isoformat()
    return str(getattr(value, 'value', value))


def _day(value: Any) -> date | None:
    if value is None or isinstance(value, date):
        return value
    return date.fromisoformat(str(value))


def _balance(value: Any, currency: str) -> Money | None:
    """A balance as Plaid reports it. `Money.from_plaid` flips the sign for
    transaction amounts, so flip it back."""
    return None if value is None else -Money.from_plaid(value, currency)


def _account_info(a: Mapping[str, Any]) -> AccountInfo:
    balances = a.get('balances') or {}
    currency = _text(balances.get('iso_currency_code')) or 'USD'
    return AccountInfo(
        account_id=str(a['account_id']),
        name=str(a['name']),
        official_name=_text(a.get('official_name')),
        mask=_text(a.get('mask')),
        type=str(_text(a['type'])),
        subtype=_text(a.get('subtype')),
        current_balance=_balance(balances.get('current'), currency),
        available_balance=_balance(balances.get('available'), currency),
        credit_limit=_balance(balances.get('limit'), currency),
    )


def _transaction(t: Mapping[str, Any]) -> PlaidTransaction:
    pfc = t.get('personal_finance_category') or {}
    currency = _text(t.get('iso_currency_code'))
    if currency is None:
        log.warning(
            'Transaction %s has no ISO currency code; assuming USD', t['transaction_id']
        )
        currency = 'USD'
    return PlaidTransaction(
        transaction_id=str(t['transaction_id']),
        account_id=str(t['account_id']),
        pending_transaction_id=_text(t.get('pending_transaction_id')),
        amount=Money.from_plaid(t['amount'], currency),
        date=_day(t['date']),  # type: ignore[arg-type]
        authorized_date=_day(t.get('authorized_date')),
        name=str(t['name']),
        merchant_name=_text(t.get('merchant_name')),
        pfc_primary=_text(pfc.get('primary')),
        pfc_detailed=_text(pfc.get('detailed')),
        pending=bool(t['pending']),
        raw_json=json.dumps(t, default=_json_default, sort_keys=True),
    )


def _stream(s: Mapping[str, Any], *, inflow: bool) -> RecurringStream:
    def money(field: str) -> Money:
        amount = s[field]
        return Money.from_plaid(
            amount['amount'], _text(amount.get('iso_currency_code')) or 'USD'
        )

    return RecurringStream(
        stream_id=str(s['stream_id']),
        account_id=str(s['account_id']),
        description=str(s['description']),
        merchant_name=_text(s.get('merchant_name')),
        frequency=str(s['frequency']),
        average_amount=money('average_amount'),
        last_amount=money('last_amount'),
        first_date=_day(s['first_date']),  # type: ignore[arg-type]
        last_date=_day(s['last_date']),  # type: ignore[arg-type]
        predicted_next_date=_day(s.get('predicted_next_date')),
        is_active=bool(s['is_active']),
        status=str(s.get('status') or 'UNKNOWN'),
        inflow=inflow,
    )


def recurring_streams(response: Any) -> list[RecurringStream]:
    """The streams of a `/transactions/recurring/get` response: outflows, then inflows."""
    data = _as_dict(response)
    return [
        *(_stream(s, inflow=False) for s in data.get('outflow_streams', ())),
        *(_stream(s, inflow=True) for s in data.get('inflow_streams', ())),
    ]


def sync_page(response: Any) -> SyncPage:
    """A `SyncPage` from a `/transactions/sync` response (SDK model or JSON dict)."""
    data = _as_dict(response)
    return SyncPage(
        added=tuple(_transaction(t) for t in data.get('added', ())),
        modified=tuple(_transaction(t) for t in data.get('modified', ())),
        removed=tuple(str(r['transaction_id']) for r in data.get('removed', ())),
        accounts=tuple(_account_info(a) for a in data.get('accounts', ())),
        next_cursor=str(data.get('next_cursor') or ''),
        has_more=bool(data.get('has_more', False)),
    )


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
    """`PlaidGateway` through a `PlaidApi` client."""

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
        return [_account_info(a) for a in response['accounts']]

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

    def update_webhook(self, access_token: Secret, url: str) -> None:
        self._call(
            'item/webhook/update',
            self._api.item_webhook_update,
            ItemWebhookUpdateRequest(access_token=access_token.reveal(), webhook=url),
        )

    def sandbox_fire_webhook(self, access_token: Secret, webhook_code: str) -> None:
        if self.environment != 'sandbox':
            raise PlaidError('sandbox/item/fire_webhook works only in the sandbox')
        self._call(
            'sandbox/item/fire_webhook',
            self._api.sandbox_item_fire_webhook,
            SandboxItemFireWebhookRequest(
                access_token=access_token.reveal(),
                webhook_type=WebhookType('TRANSACTIONS'),
                webhook_code=webhook_code,
            ),
        )

    def sync_transactions(self, access_token: Secret, cursor: str | None) -> SyncPage:
        options: dict[str, Any] = {
            'access_token': access_token.reveal(),
            'count': SYNC_PAGE_SIZE,
        }
        if cursor:
            options['cursor'] = cursor
        response = self._call(
            'transactions/sync',
            self._api.transactions_sync,
            TransactionsSyncRequest(**options),
        )
        return sync_page(response)

    def recurring_transactions(
        self, access_token: Secret, account_ids: Sequence[str]
    ) -> list[RecurringStream]:
        response = self._call(
            'transactions/recurring/get',
            self._api.transactions_recurring_get,
            TransactionsRecurringGetRequest(
                access_token=access_token.reveal(), account_ids=list(account_ids)
            ),
        )
        return recurring_streams(response)

    def refresh_transactions(self, access_token: Secret) -> None:
        self._call(
            'transactions/refresh',
            self._api.transactions_refresh,
            TransactionsRefreshRequest(access_token=access_token.reveal()),
        )
