import io
import logging
from datetime import UTC, datetime, timedelta

import pytest

from goldman.adapters.token_store import TokenAccount, TokenEntry, TokenStore
from goldman.app.config import load_config
from goldman.app.link.server import create_app
from goldman.core.errors import PlaidError, TokenStoreError
from goldman.core.ports import AccountInfo
from goldman.core.secrets import Secret
from tests.fakes.clock import FixedClock
from tests.fakes.plaid import (
    FAKE_ACCESS_TOKEN,
    FakeItem,
    FakePlaidGateway,
    fake_access_token,
)

KEY = 'test-session-key-0123'
HOST = '127.0.0.1:8765'
NOW = datetime(2026, 11, 22, 15, 4, 5, tzinfo=UTC)
CHECKING = AccountInfo(
    'acc-1', 'Plaid Checking', 'Plaid Gold Checking', '0000', 'depository', 'checking'
)
SAVINGS = AccountInfo('acc-2', 'Plaid Saving', None, '1111', 'depository', 'savings')
METADATA = {
    'institution': {'name': 'First Platypus Bank', 'institution_id': 'ins_109508'},
    'accounts': [
        {'id': 'acc-1', 'name': 'Plaid Checking', 'mask': '0000',
         'type': 'depository', 'subtype': 'checking'},
    ],
    'link_session_id': 'session-1',
}  # fmt: skip


@pytest.fixture
def config(tmp_path):
    config_file = tmp_path / 'config.toml'
    config_file.write_text(
        '[plaid]\nclient_id = "client"\nenvironment = "sandbox"\n[link]\nport = 8765\n'
    )
    return load_config(config_file, {'HOME': str(tmp_path), 'TZ': 'UTC'})


@pytest.fixture
def store(tmp_path):
    return TokenStore(tmp_path / 'goldman' / 'token.json')


@pytest.fixture
def gateway():
    return FakePlaidGateway()


@pytest.fixture
def clock():
    return FixedClock(NOW)


@pytest.fixture
def terminal():
    return io.StringIO()


@pytest.fixture
def client(gateway, store, config, clock, terminal):
    app = create_app(gateway, store, config, clock, session_key=KEY, terminal=terminal)
    return app.test_client()


def post(client, path, body=None, *, key=KEY, host=HOST):
    headers = {'Host': host}
    if key is not None:
        headers['X-Goldman-Key'] = key
    return client.post(path, json=body or {}, headers=headers)


def linked(store, item_id='item-old', n=9, **changes):
    fields = {
        'item_id': item_id,
        'access_token': Secret(fake_access_token(n)),
        'environment': 'sandbox',
        'institution_id': 'ins_109508',
        'institution_name': 'First Platypus Bank',
        'accounts': (TokenAccount('acc-old', 'Plaid Checking', '0000'),),
        'linked_at': NOW - timedelta(days=30),
        'updated_at': NOW - timedelta(days=30),
    }
    entry = TokenEntry(**(fields | changes))
    store.upsert(entry)
    return entry


def new_item(gateway, item_id='item-new', n=1, accounts=(CHECKING,)):
    gateway.add_item(
        fake_access_token(n),
        FakeItem(item_id, accounts=list(accounts)),
        public_token=f'public-sandbox-{n}',
    )


class TestRequestChecks:
    @pytest.mark.parametrize('key', [None, 'wrong-key'], ids=['missing', 'wrong'])
    def test_api_without_the_session_key_is_forbidden(self, client, key):
        response = post(client, '/api/link_token', key=key)

        assert response.status_code == 403
        assert response.json['error']['code'] == 'FORBIDDEN'

    @pytest.mark.parametrize(
        'host',
        ['evil.example:8765', '127.0.0.1:9999', 'localhost.evil.example:8765'],
        ids=['other-host', 'other-port', 'rebinding-name'],
    )
    def test_wrong_host_is_forbidden(self, client, host):
        response = post(client, '/api/link_token', host=host)

        assert response.status_code == 403

    def test_localhost_host_is_allowed(self, client):
        response = post(client, '/api/link_token', host='localhost:8765')

        assert response.status_code == 200

    def test_page_without_key_is_forbidden(self, client):
        response = client.get('/', headers={'Host': HOST})

        assert response.status_code == 403

    def test_page_with_key_sets_cookie_and_cookie_is_enough_later(self, client):
        first = client.get(f'/?k={KEY}', headers={'Host': HOST})

        second = client.get('/', headers={'Host': HOST})

        assert first.status_code == 200
        assert 'HttpOnly' in first.headers['Set-Cookie']
        assert second.status_code == 200

    def test_page_sends_no_referrer_and_no_cache(self, client):
        response = client.get(f'/?k={KEY}', headers={'Host': HOST})

        assert response.headers['Referrer-Policy'] == 'no-referrer'
        assert response.headers['Cache-Control'] == 'no-store'
        assert response.headers['X-Frame-Options'] == 'DENY'

    def test_get_on_api_is_not_allowed(self, client):
        response = client.get(
            '/api/link_token', headers={'Host': HOST, 'X-Goldman-Key': KEY}
        )

        assert response.status_code == 405


class TestPage:
    def test_lists_items_for_the_environment_without_tokens(self, client, store):
        linked(store, 'item-sandbox', n=1, institution_name='First Platypus Bank')
        linked(store, 'item-prod', n=2, environment='production',
               institution_name='Production Bank')  # fmt: skip

        page = client.get(f'/?k={KEY}', headers={'Host': HOST}).get_data(as_text=True)

        assert 'First Platypus Bank' in page
        assert 'Plaid Checking' in page and '0000' in page
        assert 'Production Bank' not in page
        assert 'access-' not in page
        assert 'SANDBOX' in page
        assert 'https://cdn.plaid.com/link/v2/stable/link-initialize.js' in page

    def test_institution_names_are_escaped(self, client, store):
        linked(store, institution_name='<script>alert(1)</script>')

        page = client.get(f'/?k={KEY}', headers={'Host': HOST}).get_data(as_text=True)

        assert '<script>alert(1)</script>' not in page


class TestLinkToken:
    def test_new_link(self, client, gateway):
        response = post(client, '/api/link_token')

        assert response.json == {'link_token': 'link-sandbox-1'}
        assert gateway.called('create_link_token') == [
            {'user_id': 'goldman-local', 'access_token': None}
        ]

    def test_update_mode_sends_the_items_access_token(self, client, gateway, store):
        linked(store, 'item-old', n=9)

        response = post(client, '/api/link_token', {'item_id': 'item-old'})

        assert response.status_code == 200
        assert gateway.called('create_link_token')[0]['access_token'] == (
            fake_access_token(9)
        )
        assert 'access-' not in response.get_data(as_text=True)

    def test_unknown_item_is_not_found(self, client):
        response = post(client, '/api/link_token', {'item_id': 'item-x'})

        assert response.status_code == 404
        assert response.json['error']['code'] == 'ITEM_NOT_FOUND'

    def test_item_from_another_environment_is_not_found(self, client, store):
        linked(store, 'item-prod', environment='production')

        response = post(client, '/api/link_token', {'item_id': 'item-prod'})

        assert response.status_code == 404

    def test_plaid_failure_is_reported(self, client, gateway):
        gateway.failures['create_link_token'] = PlaidError(
            'Plaid link/token/create failed', code='INVALID_API_KEYS'
        )

        response = post(client, '/api/link_token')

        assert response.status_code == 502
        assert response.json['error']['code'] == 'INVALID_API_KEYS'


class TestExchange:
    def test_persists_entry_with_lookups(self, client, gateway, store):
        new_item(gateway, accounts=(CHECKING, SAVINGS))

        response = post(
            client,
            '/api/exchange',
            {'public_token': 'public-sandbox-1', 'metadata': METADATA},
        )

        saved = store.get('item-new')
        assert response.status_code == 200
        assert response.json['item_id'] == 'item-new'
        assert saved is not None
        assert saved.access_token == Secret(fake_access_token(1))
        assert saved.environment == 'sandbox'
        assert saved.institution_name == 'First Platypus Bank'
        assert [a.account_id for a in saved.accounts] == ['acc-1', 'acc-2']
        assert saved.accounts[0].official_name == 'Plaid Gold Checking'
        assert saved.linked_at == NOW and saved.updated_at == NOW
        assert 'access-' not in response.get_data(as_text=True)

    def test_persists_before_institution_lookup(self, client, gateway, store):
        new_item(gateway)
        gateway.failures['get_item'] = PlaidError('Plaid item/get failed', transient=True)

        response = post(
            client,
            '/api/exchange',
            {'public_token': 'public-sandbox-1', 'metadata': METADATA},
        )

        saved = store.get('item-new')
        assert response.status_code == 200
        assert response.json['warnings']
        assert saved is not None
        assert saved.institution_name == 'First Platypus Bank'
        assert [a.mask for a in saved.accounts] == ['0000']

    def test_write_failure_prints_token_to_terminal_only(
        self, client, gateway, store, terminal, monkeypatch, caplog
    ):
        new_item(gateway)

        def fail(entry):
            raise TokenStoreError('Cannot write token.json: disk full')

        monkeypatch.setattr(store, 'upsert', fail)
        with caplog.at_level(logging.DEBUG):
            response = post(
                client,
                '/api/exchange',
                {'public_token': 'public-sandbox-1', 'metadata': METADATA},
            )

        assert response.status_code == 500
        assert response.json['error']['code'] == 'TOKEN_STORE_FAILED'
        assert 'access-' not in response.get_data(as_text=True)
        assert fake_access_token(1) in terminal.getvalue()
        assert terminal.getvalue().count(fake_access_token(1)) == 1
        assert 'item-new' in caplog.text
        assert fake_access_token(1) not in caplog.text

    def test_invalid_public_token_is_reported(self, client):
        response = post(
            client, '/api/exchange', {'public_token': 'public-bad', 'metadata': METADATA}
        )

        assert response.status_code == 502
        assert response.json['error']['code'] == 'INVALID_PUBLIC_TOKEN'

    @pytest.mark.parametrize(
        'body',
        [{}, {'public_token': 7}, {'public_token': 'p', 'metadata': []},
         {'public_token': 'p', 'replaces': 'item-old'}],
        ids=['empty', 'token-not-str', 'metadata-not-object', 'replaces-not-list'],
    )  # fmt: skip
    def test_bad_body_is_rejected(self, client, gateway, body):
        response = post(client, '/api/exchange', body)

        assert response.status_code == 400
        assert gateway.called('exchange_public_token') == []

    def test_replace_removes_the_old_item(self, client, gateway, store):
        old = linked(store, 'item-old', n=9)
        gateway.add_item(old.access_token.reveal(), FakeItem('item-old'))
        new_item(gateway)

        response = post(
            client,
            '/api/exchange',
            {'public_token': 'public-sandbox-1', 'metadata': METADATA,
             'replaces': ['item-old']},
        )  # fmt: skip

        assert response.status_code == 200
        assert gateway.removed == ['item-old']
        assert store.get('item-old') is None
        new = store.get('item-new')
        assert new is not None and new.replaces == ('item-old',)

    def test_replace_keeps_old_entry_when_remove_fails(self, client, gateway, store):
        old = linked(store, 'item-old', n=9)
        gateway.add_item(old.access_token.reveal(), FakeItem('item-old'))
        gateway.failures['remove_item'] = PlaidError('down', transient=True)
        new_item(gateway)

        response = post(
            client,
            '/api/exchange',
            {'public_token': 'public-sandbox-1', 'metadata': METADATA,
             'replaces': ['item-old']},
        )  # fmt: skip

        assert response.status_code == 200
        assert response.json['warnings']
        assert store.get('item-old') is not None
        assert store.get('item-new') is not None

    def test_replace_of_unknown_item_is_rejected_before_exchange(self, client, gateway):
        new_item(gateway)

        response = post(
            client,
            '/api/exchange',
            {'public_token': 'public-sandbox-1', 'metadata': METADATA,
             'replaces': ['item-x']},
        )  # fmt: skip

        assert response.status_code == 404
        assert gateway.called('exchange_public_token') == []


class TestDuplicates:
    def test_same_institution_with_overlapping_mask_is_a_duplicate(self, client, store):
        linked(store, 'item-old', accounts=(TokenAccount('a', 'Checking', '0000'),))

        response = post(client, '/api/duplicates', {'metadata': METADATA})

        assert response.json == {
            'duplicates': [
                {'item_id': 'item-old', 'institution_name': 'First Platypus Bank'}
            ]
        }

    @pytest.mark.parametrize(
        'changes',
        [
            {'accounts': (TokenAccount('a', 'Checking', '9999'),)},
            {'institution_id': 'ins_other'},
            {'environment': 'production'},
        ],
        ids=['other-masks', 'other-institution', 'other-environment'],
    )
    def test_not_a_duplicate(self, client, store, changes):
        linked(store, 'item-old', **changes)

        response = post(client, '/api/duplicates', {'metadata': METADATA})

        assert response.json == {'duplicates': []}

    def test_entry_without_known_accounts_counts_as_duplicate(self, client, store):
        linked(store, 'item-old', accounts=())

        response = post(client, '/api/duplicates', {'metadata': METADATA})

        assert [d['item_id'] for d in response.json['duplicates']] == ['item-old']


class TestRemove:
    def test_removes_item_and_entry(self, client, gateway, store):
        old = linked(store, 'item-old', n=9)
        gateway.add_item(old.access_token.reveal(), FakeItem('item-old'))

        response = post(client, '/api/remove', {'item_id': 'item-old'})

        assert response.status_code == 200
        assert gateway.removed == ['item-old']
        assert store.get('item-old') is None

    def test_item_already_gone_at_plaid_deletes_entry(self, client, store):
        linked(store, 'item-old', n=9)

        response = post(client, '/api/remove', {'item_id': 'item-old'})

        assert response.status_code == 200
        assert store.get('item-old') is None

    def test_other_plaid_error_keeps_entry(self, client, gateway, store):
        old = linked(store, 'item-old', n=9)
        gateway.add_item(old.access_token.reveal(), FakeItem('item-old'))
        gateway.failures['remove_item'] = PlaidError('down', code='INTERNAL_SERVER_ERROR')

        response = post(client, '/api/remove', {'item_id': 'item-old'})

        assert response.status_code == 502
        assert store.get('item-old') is not None

    def test_unknown_item_is_not_found(self, client, gateway):
        response = post(client, '/api/remove', {'item_id': 'item-x'})

        assert response.status_code == 404
        assert gateway.called('remove_item') == []


class TestUpdateDone:
    def test_marks_updated_and_refreshes_accounts(self, client, gateway, store, clock):
        old = linked(store, 'item-old', n=9)
        gateway.add_item(
            old.access_token.reveal(), FakeItem('item-old', accounts=[CHECKING, SAVINGS])
        )

        response = post(client, '/api/update_done', {'item_id': 'item-old'})

        saved = store.get('item-old')
        assert response.status_code == 200
        assert saved is not None
        assert saved.updated_at == NOW
        assert saved.linked_at == old.linked_at
        assert saved.access_token == old.access_token
        assert [a.account_id for a in saved.accounts] == ['acc-1', 'acc-2']
        assert gateway.called('exchange_public_token') == []

    def test_account_refresh_failure_still_marks_updated(self, client, gateway, store):
        old = linked(store, 'item-old', n=9)
        gateway.failures['get_accounts'] = PlaidError('down', transient=True)

        response = post(client, '/api/update_done', {'item_id': 'item-old'})

        saved = store.get('item-old')
        assert response.status_code == 200
        assert response.json['warnings']
        assert saved is not None
        assert saved.updated_at == NOW
        assert saved.accounts == old.accounts


class TestStatus:
    def test_reports_each_items_state(self, client, gateway, store):
        ok = linked(store, 'item-ok', n=1)
        broken = linked(store, 'item-broken', n=2)
        linked(store, 'item-gone', n=3)
        gateway.add_item(ok.access_token.reveal(), FakeItem('item-ok'))
        gateway.add_item(
            broken.access_token.reveal(),
            FakeItem('item-broken', error_code='ITEM_LOGIN_REQUIRED'),
        )

        response = post(client, '/api/status')

        assert response.json == {
            'items': {
                'item-ok': 'ok',
                'item-broken': 'ITEM_LOGIN_REQUIRED',
                'item-gone': 'ITEM_NOT_FOUND',
            }
        }


class TestOAuthReturn:
    def test_reuses_the_last_link_token(self, client):
        client.get(f'/?k={KEY}', headers={'Host': HOST})
        post(client, '/api/link_token')

        response = client.get('/oauth-return?oauth_state_id=abc', headers={'Host': HOST})

        page = response.get_data(as_text=True)
        assert response.status_code == 200
        assert 'link-sandbox-1' in page

    def test_without_session_cookie_is_forbidden(self, client):
        response = client.get('/oauth-return?oauth_state_id=abc', headers={'Host': HOST})

        assert response.status_code == 403

    def test_without_pending_link_explains(self, client):
        client.get(f'/?k={KEY}', headers={'Host': HOST})

        response = client.get('/oauth-return?oauth_state_id=abc', headers={'Host': HOST})

        assert response.status_code == 409


class TestRedirectHost:
    def test_configured_redirect_host_is_allowed(
        self, gateway, store, clock, terminal, tmp_path
    ):
        config_file = tmp_path / 'redirect.toml'
        config_file.write_text(
            '[plaid]\nclient_id = "c"\n'
            'redirect_uri = "https://box.tail1234.ts.net/oauth-return"\n'
        )
        config = load_config(config_file, {'HOME': str(tmp_path), 'TZ': 'UTC'})
        client = create_app(
            gateway, store, config, clock, session_key=KEY, terminal=terminal
        ).test_client()

        response = post(client, '/api/link_token', host='box.tail1234.ts.net')

        assert response.status_code == 200


class TestNoTokenLeaks:
    def test_fake_constant_never_reaches_any_response(self, client, gateway, store):
        old = linked(store, 'item-old', n=0, access_token=Secret(FAKE_ACCESS_TOKEN))
        gateway.add_item(old.access_token.reveal(), FakeItem('item-old'))
        bodies = [
            client.get(f'/?k={KEY}', headers={'Host': HOST}),
            post(client, '/api/link_token', {'item_id': 'item-old'}),
            post(client, '/api/status'),
            post(client, '/api/update_done', {'item_id': 'item-old'}),
            post(client, '/api/remove', {'item_id': 'item-old'}),
        ]

        text = ''.join(b.get_data(as_text=True) for b in bodies)

        assert FAKE_ACCESS_TOKEN not in text
