"""`/transactions/sync` against the real Plaid sandbox. Opt-in: `pytest -m sandbox`.

Credentials come from `PLAID_CLIENT_ID` and `PLAID_SECRET` (the sandbox secret).
With `GOLDMAN_RECORD_FIXTURES=1` the test also rewrites
`tests/fixtures/plaid/sandbox_sync_*.json` from the responses, with ids and cursors
replaced by stable fakes (see the developer guide, "Plaid fixtures").
"""

import json
import os
import time
from datetime import date, datetime
from pathlib import Path
from typing import Any

import plaid
import pytest
from plaid.model.item_public_token_exchange_request import (
    ItemPublicTokenExchangeRequest,
)
from plaid.model.item_remove_request import ItemRemoveRequest
from plaid.model.products import Products
from plaid.model.sandbox_public_token_create_request import (
    SandboxPublicTokenCreateRequest,
)
from plaid.model.sandbox_public_token_create_request_options import (
    SandboxPublicTokenCreateRequestOptions,
)
from plaid.model.transactions_sync_request import TransactionsSyncRequest

from goldman.adapters.plaid_gateway import PlaidSdkGateway, build_plaid_api, sync_page
from goldman.app.config import resolve_secret, secret_is_set
from goldman.core.secrets import Secret

pytestmark = [pytest.mark.sandbox, pytest.mark.enable_socket]

FIXTURES = Path(__file__).parents[2] / 'fixtures' / 'plaid'
INSTITUTION = 'ins_109508'
PAGE_SIZE = 25
"""Small, so the recording has several pages."""


@pytest.fixture
def api():
    names = ('plaid-client-id', 'plaid-secret')
    if not all(secret_is_set(name, os.environ) for name in names):
        pytest.skip('Plaid sandbox credentials are not configured')
    client_id, secret = (resolve_secret(name, os.environ) for name in names)
    return build_plaid_api('sandbox', client_id, secret)


@pytest.fixture
def access_token(api):
    options = SandboxPublicTokenCreateRequestOptions(
        override_username='user_transactions_dynamic', override_password='any'
    )
    public = api.sandbox_public_token_create(
        SandboxPublicTokenCreateRequest(
            institution_id=INSTITUTION,
            initial_products=[Products('transactions')],
            options=options,
        )
    )
    exchanged = api.item_public_token_exchange(
        ItemPublicTokenExchangeRequest(public_token=public['public_token'])
    )
    token = Secret(exchanged['access_token'])
    yield token
    api.item_remove(ItemRemoveRequest(access_token=token.reveal()))


def _sync_all(api, token: Secret, start: str | None) -> list[dict[str, Any]]:
    """Raw pages until `has_more` is false. Waits (up to a minute) for Plaid to
    finish the historical update first, and restarts from `start` if the data
    changes during pagination."""
    deadline = time.monotonic() + 60
    while True:
        pages: list[dict[str, Any]] = []
        cursor = start
        try:
            while True:
                options: dict[str, Any] = {
                    'access_token': token.reveal(),
                    'count': PAGE_SIZE,
                }
                if cursor:
                    options['cursor'] = cursor
                page = api.transactions_sync(TransactionsSyncRequest(**options)).to_dict()
                status = str(page.get('transactions_update_status'))
                if status != 'HISTORICAL_UPDATE_COMPLETE' and time.monotonic() < deadline:
                    break
                pages.append(page)
                cursor = page['next_cursor']
                if not page['has_more']:
                    # Sandbox sometimes reports the update complete before any
                    # transactions exist; keep waiting for them.
                    empty = not any(p['added'] for p in pages)
                    if not (start is None and empty and time.monotonic() < deadline):
                        return pages
                    break
        except plaid.ApiException as e:
            if 'TRANSACTIONS_SYNC_MUTATION_DURING_PAGINATION' not in (e.body or ''):
                raise
        time.sleep(2)


class _Scrubber:
    """Replaces account ids, transaction ids, and cursors with stable fakes."""

    def __init__(self) -> None:
        self.ids: dict[str, str] = {}

    def _fake(self, prefix: str, value: str | None) -> str | None:
        if not value:
            return value
        key = f'{prefix}:{value}'
        if key not in self.ids:
            count = sum(k.startswith(f'{prefix}:') for k in self.ids) + 1
            self.ids[key] = f'{prefix}-{count}'
        return self.ids[key]

    def page(self, page: dict[str, Any]) -> dict[str, Any]:
        page = dict(page, request_id='req-fixture')
        page['next_cursor'] = self._fake('cursor', page['next_cursor'])
        page['accounts'] = [
            dict(a, account_id=self._fake('acct', a['account_id']))
            for a in page['accounts']
        ]
        for key in ('added', 'modified'):
            page[key] = [self._transaction(t) for t in page[key]]
        page['removed'] = [
            {
                'account_id': self._fake('acct', r.get('account_id')),
                'transaction_id': self._fake('txn', r['transaction_id']),
            }
            for r in page['removed']
        ]
        return page

    def _transaction(self, t: dict[str, Any]) -> dict[str, Any]:
        return dict(
            t,
            account_id=self._fake('acct', t['account_id']),
            transaction_id=self._fake('txn', t['transaction_id']),
            pending_transaction_id=self._fake('txn', t.get('pending_transaction_id')),
        )


def _iso(value: Any) -> Any:
    if isinstance(value, date | datetime):
        return value.isoformat()
    return str(getattr(value, 'value', value))


def _record(name: str, pages: list[dict[str, Any]]) -> None:
    for i, page in enumerate(pages, start=1):
        path = FIXTURES / f'sandbox_sync_{name}_{i}.json'
        path.write_text(json.dumps(page, default=_iso, indent=2, sort_keys=True) + '\n')


class TestSyncTransactionsSandbox:
    def test_initial_sync_converts_and_refresh_is_accepted(self, api, access_token):
        gateway = PlaidSdkGateway(
            api, environment='sandbox', country_codes=('US',), days_requested=730
        )
        scrub = _Scrubber()

        initial = _sync_all(api, access_token, None)
        gateway.refresh_transactions(access_token)

        assert sum(len(p['added']) for p in initial) > 0
        assert len(initial) > 1
        converted = [sync_page(p) for p in initial]
        purchases = [t for p in converted for t in p.added if t.amount.cents < 0]
        assert purchases, 'sandbox returned no purchases'
        if os.environ.get('GOLDMAN_RECORD_FIXTURES') == '1':
            for old in FIXTURES.glob('sandbox_sync_*.json'):
                old.unlink()
            _record('initial', [scrub.page(p) for p in initial])
