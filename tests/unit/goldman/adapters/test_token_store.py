import json
import logging
import os
import stat
from datetime import UTC, datetime

import pytest

from goldman.adapters import token_store
from goldman.adapters.token_store import TokenAccount, TokenEntry, TokenStore
from goldman.core.errors import TokenStoreError
from goldman.core.secrets import Secret
from tests.fakes.plaid import FAKE_ACCESS_TOKEN, fake_access_token

LINKED = datetime(2026, 11, 22, 15, 4, 5, tzinfo=UTC)
CHECKING = TokenAccount(
    account_id='acc-1', name='Plaid Checking', mask='0000', type='depository',
    subtype='checking',
)  # fmt: skip


def entry(item_id: str = 'item-1', n: int = 0, **changes) -> TokenEntry:
    fields = {
        'item_id': item_id,
        'access_token': Secret(fake_access_token(n)),
        'environment': 'sandbox',
        'institution_id': 'ins_109508',
        'institution_name': 'First Platypus Bank',
        'accounts': (CHECKING,),
        'linked_at': LINKED,
        'updated_at': LINKED,
    }
    return TokenEntry(**(fields | changes))


def mode(path) -> int:
    return stat.S_IMODE(path.stat().st_mode)


@pytest.fixture
def path(tmp_path):
    return tmp_path / 'config' / 'goldman' / 'token.json'


class TestTokenEntry:
    def test_repr_and_str_hide_the_access_token(self):
        e = entry()

        text = repr(e) + str(e)

        assert FAKE_ACCESS_TOKEN not in text
        assert "Secret('***')" in text


class TestLoad:
    def test_missing_file_is_empty(self, path):
        store = TokenStore(path)

        result = store.load()

        assert result.version == 1
        assert result.items == {}

    def test_quickstart_shape_is_read(self, path):
        path.parent.mkdir(parents=True)
        path.write_text(
            json.dumps(
                {
                    'items': {
                        'item-q': {
                            'access_token': FAKE_ACCESS_TOKEN,
                            'institution_id': 'ins_3',
                            'institution_name': 'Chase',
                            'environment': 'production',
                            'linked_at': '2026-10-01T12:00:00+00:00',
                        }
                    }
                }
            )
        )

        result = TokenStore(path).load()

        loaded = result.items['item-q']
        assert loaded.access_token == Secret(FAKE_ACCESS_TOKEN)
        assert loaded.environment == 'production'
        assert loaded.institution_name == 'Chase'
        assert loaded.accounts == ()
        assert loaded.linked_at == datetime(2026, 10, 1, 12, tzinfo=UTC)
        assert loaded.updated_at is None

    def test_quickstart_shape_with_null_institution_is_read(self, path):
        path.parent.mkdir(parents=True)
        data = {
            'items': {
                'item-q': {
                    'access_token': FAKE_ACCESS_TOKEN,
                    'institution_id': None,
                    'institution_name': None,
                    'environment': 'sandbox',
                    'linked_at': '2026-10-01T12:00:00+00:00',
                }
            }
        }
        path.write_text(json.dumps(data))

        result = TokenStore(path).load()

        assert result.items['item-q'].institution_id is None

    def test_invalid_json_raises_without_echoing_content(self, path):
        path.parent.mkdir(parents=True)
        path.write_text('{"items": {"x": {"access_token": "' + FAKE_ACCESS_TOKEN)

        with pytest.raises(TokenStoreError) as info:
            TokenStore(path).load()

        assert FAKE_ACCESS_TOKEN not in str(info.value)
        assert str(path) in str(info.value)

    @pytest.mark.parametrize(
        'data',
        [
            [],
            {'items': []},
            {'items': {'x': {'environment': 'sandbox'}}},
            {'items': {'x': {'access_token': 7, 'environment': 'sandbox'}}},
            {'items': {'x': {'access_token': 'a', 'environment': 'mars'}}},
            {'items': {'x': {'access_token': 'a', 'environment': 'sandbox',
                             'linked_at': 'yesterday'}}},
            {'items': {'x': {'access_token': 'a', 'environment': 'sandbox',
                             'accounts': [{'name': 'no id'}]}}},
        ],
        ids=[
            'not-object', 'items-not-object', 'no-token', 'token-not-str',
            'bad-environment', 'bad-timestamp', 'account-without-id',
        ],
    )  # fmt: skip
    def test_malformed_content_raises(self, path, data):
        path.parent.mkdir(parents=True)
        path.write_text(json.dumps(data))

        with pytest.raises(TokenStoreError):
            TokenStore(path).load()

    def test_newer_version_raises(self, path):
        path.parent.mkdir(parents=True)
        path.write_text(json.dumps({'version': 2, 'items': {}}))

        with pytest.raises(TokenStoreError, match='version 2'):
            TokenStore(path).load()

    def test_credentials_directory_copy_is_preferred(self, path, tmp_path):
        TokenStore(path).upsert(entry('item-home'))
        creds = tmp_path / 'creds'
        TokenStore(creds / 'token.json').upsert(entry('item-cred'))

        result = TokenStore(path, credentials_dir=creds).load()

        assert list(result.items) == ['item-cred']

    def test_credentials_directory_without_file_falls_back(self, path, tmp_path):
        TokenStore(path).upsert(entry('item-home'))

        result = TokenStore(path, credentials_dir=tmp_path / 'empty').load()

        assert list(result.items) == ['item-home']


class TestItems:
    def test_filters_by_environment(self, path):
        store = TokenStore(path)
        store.upsert(entry('item-s', environment='sandbox'))
        store.upsert(entry('item-p', n=1, environment='production'))

        result = store.items('production')

        assert [e.item_id for e in result] == ['item-p']


class TestUpsert:
    def test_round_trips(self, path):
        store = TokenStore(path)
        saved = entry(replaces=('item-old',))

        store.upsert(saved)

        assert store.load().items == {'item-1': saved}

    def test_writes_version_1_shape(self, path):
        TokenStore(path).upsert(entry())

        data = json.loads(path.read_text())

        assert data['version'] == 1
        assert data['items']['item-1']['access_token'] == FAKE_ACCESS_TOKEN
        assert data['items']['item-1']['accounts'][0]['mask'] == '0000'
        assert data['items']['item-1']['linked_at'] == '2026-11-22T15:04:05+00:00'

    def test_file_mode_is_0600_and_directory_0700(self, path):
        TokenStore(path).upsert(entry())

        assert mode(path) == 0o600
        assert mode(path.parent) == 0o700

    def test_replaces_entry_with_same_item_id(self, path):
        store = TokenStore(path)
        store.upsert(entry(institution_name='Old'))

        store.upsert(entry(institution_name='New'))

        assert store.load().items['item-1'].institution_name == 'New'

    def test_keeps_other_entries(self, path):
        store = TokenStore(path)
        store.upsert(entry('item-1'))

        store.upsert(entry('item-2', n=2))

        assert list(store.load().items) == ['item-1', 'item-2']

    def test_upgrades_quickstart_file(self, path):
        path.parent.mkdir(parents=True)
        data = {
            'items': {
                'item-q': {
                    'access_token': FAKE_ACCESS_TOKEN,
                    'institution_id': None,
                    'institution_name': None,
                    'environment': 'sandbox',
                    'linked_at': '2026-10-01T12:00:00+00:00',
                }
            }
        }
        path.write_text(json.dumps(data))

        TokenStore(path).upsert(entry('item-2', n=2))

        written = json.loads(path.read_text())
        assert written['version'] == 1
        assert written['items']['item-q']['accounts'] == []

    def test_tightens_loose_permissions_with_warning(self, path, caplog):
        store = TokenStore(path)
        store.upsert(entry())
        path.chmod(0o644)

        with caplog.at_level(logging.WARNING):
            store.upsert(entry(institution_name='New'))

        assert mode(path) == 0o600
        assert 'readable by other users' in caplog.text

    def test_failed_replace_leaves_old_file_intact(self, path, monkeypatch):
        store = TokenStore(path)
        store.upsert(entry(institution_name='Old'))
        before = path.read_bytes()

        def boom(src, dst):
            raise OSError(28, 'No space left on device')

        monkeypatch.setattr(token_store.os, 'replace', boom)
        with pytest.raises(TokenStoreError):
            store.upsert(entry(institution_name='New'))

        assert path.read_bytes() == before
        assert not path.with_name('token.json.tmp').exists()

    def test_error_message_never_contains_the_token(self, path, monkeypatch):
        store = TokenStore(path)

        def boom(src, dst):
            raise OSError(13, f'Permission denied: {FAKE_ACCESS_TOKEN}')

        monkeypatch.setattr(token_store.os, 'replace', boom)
        with pytest.raises(TokenStoreError) as info:
            store.upsert(entry(access_token=Secret(FAKE_ACCESS_TOKEN)))

        assert FAKE_ACCESS_TOKEN not in str(info.value)

    def test_read_only_when_using_credentials_directory(self, path, tmp_path):
        creds = tmp_path / 'creds'
        TokenStore(creds / 'token.json').upsert(entry('item-cred'))
        store = TokenStore(path, credentials_dir=creds)

        with pytest.raises(TokenStoreError, match='goldman link'):
            store.upsert(entry('item-2'))

    def test_logs_never_contain_the_token(self, path, caplog):
        store = TokenStore(path)

        with caplog.at_level(logging.DEBUG):
            store.upsert(entry(access_token=Secret(FAKE_ACCESS_TOKEN)))
            store.load()

        assert FAKE_ACCESS_TOKEN not in caplog.text


class TestRemove:
    def test_removes_entry_and_returns_it(self, path):
        store = TokenStore(path)
        store.upsert(entry('item-1'))
        store.upsert(entry('item-2', n=2))

        removed = store.remove('item-1')

        assert removed is not None and removed.item_id == 'item-1'
        assert list(store.load().items) == ['item-2']

    def test_missing_item_returns_none(self, path):
        store = TokenStore(path)
        store.upsert(entry('item-1'))

        removed = store.remove('item-x')

        assert removed is None
        assert list(store.load().items) == ['item-1']


class TestGet:
    def test_returns_entry(self, path):
        store = TokenStore(path)
        store.upsert(entry('item-1'))

        result = store.get('item-1')

        assert result == entry('item-1')

    def test_missing_returns_none(self, path):
        result = TokenStore(path).get('item-x')

        assert result is None


class TestLockFile:
    def test_lock_file_is_private(self, path):
        TokenStore(path).upsert(entry())

        lock = path.with_name('token.json.lock')
        assert lock.exists()
        assert mode(lock) == 0o600

    def test_existing_directory_mode_is_left_alone(self, tmp_path):
        directory = tmp_path / 'shared'
        directory.mkdir(mode=0o755)
        os.chmod(directory, 0o755)

        TokenStore(directory / 'token.json').upsert(entry())

        assert mode(directory) == 0o755
