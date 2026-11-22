import json
import logging
import stat
import subprocess
from datetime import UTC, datetime
from pathlib import Path

import pytest

from goldman.adapters.token_store import (
    PassBackend,
    TokenAccount,
    TokenEntry,
    TokenStore,
    default_lock_path,
)
from goldman.core.errors import TokenStoreError
from goldman.core.secrets import Secret
from tests.fakes.plaid import FAKE_ACCESS_TOKEN, fake_access_token
from tests.fakes.token_backend import ENTRY, FakeTokenBackend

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
def backend(tmp_path) -> FakeTokenBackend:
    return FakeTokenBackend(tmp_path / 'store')


@pytest.fixture
def store(tmp_path, backend) -> TokenStore:
    return TokenStore(ENTRY, backend, lock_path=tmp_path / 'run' / 'token.lock')


@pytest.fixture
def path(backend) -> Path:
    """The fake entry's plain-text file."""
    path = backend.path(ENTRY)
    path.parent.mkdir(parents=True, exist_ok=True)
    return path


class TestTokenEntry:
    def test_repr_and_str_hide_the_access_token(self):
        e = entry()

        text = repr(e) + str(e)

        assert FAKE_ACCESS_TOKEN not in text
        assert "Secret('***')" in text


class TestLoad:
    def test_missing_file_is_empty(self, store, path):

        result = store.load()

        assert result.version == 1
        assert result.items == {}

    def test_quickstart_shape_is_read(self, store, path):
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

        result = store.load()

        loaded = result.items['item-q']
        assert loaded.access_token == Secret(FAKE_ACCESS_TOKEN)
        assert loaded.environment == 'production'
        assert loaded.institution_name == 'Chase'
        assert loaded.accounts == ()
        assert loaded.linked_at == datetime(2026, 10, 1, 12, tzinfo=UTC)
        assert loaded.updated_at is None

    def test_quickstart_shape_with_null_institution_is_read(self, store, path):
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

        result = store.load()

        assert result.items['item-q'].institution_id is None

    def test_invalid_json_raises_without_echoing_content(self, store, path):
        path.write_text('{"items": {"x": {"access_token": "' + FAKE_ACCESS_TOKEN)

        with pytest.raises(TokenStoreError) as info:
            store.load()

        assert FAKE_ACCESS_TOKEN not in str(info.value)
        assert 'fake entry goldman/token.json' in str(info.value)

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
    def test_malformed_content_raises(self, store, path, data):
        path.write_text(json.dumps(data))

        with pytest.raises(TokenStoreError):
            store.load()

    def test_newer_version_raises(self, store, path):
        path.write_text(json.dumps({'version': 2, 'items': {}}))

        with pytest.raises(TokenStoreError, match='version 2'):
            store.load()


class TestItems:
    def test_filters_by_environment(self, store, path):
        store.upsert(entry('item-s', environment='sandbox'))
        store.upsert(entry('item-p', n=1, environment='production'))

        result = store.items('production')

        assert [e.item_id for e in result] == ['item-p']


class TestUpsert:
    def test_round_trips(self, store, path):
        saved = entry(replaces=('item-old',))

        store.upsert(saved)

        assert store.load().items == {'item-1': saved}

    def test_writes_version_1_shape(self, store, path):
        store.upsert(entry())

        data = json.loads(path.read_text())

        assert data['version'] == 1
        assert data['items']['item-1']['access_token'] == FAKE_ACCESS_TOKEN
        assert data['items']['item-1']['accounts'][0]['mask'] == '0000'
        assert data['items']['item-1']['linked_at'] == '2026-11-22T15:04:05+00:00'

    def test_replaces_entry_with_same_item_id(self, store, path):
        store.upsert(entry(institution_name='Old'))

        store.upsert(entry(institution_name='New'))

        assert store.load().items['item-1'].institution_name == 'New'

    def test_keeps_other_entries(self, store, path):
        store.upsert(entry('item-1'))

        store.upsert(entry('item-2', n=2))

        assert list(store.load().items) == ['item-1', 'item-2']

    def test_upgrades_quickstart_file(self, store, path):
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

        store.upsert(entry('item-2', n=2))

        written = json.loads(path.read_text())
        assert written['version'] == 1
        assert written['items']['item-q']['accounts'] == []

    def test_logs_never_contain_the_token(self, store, path, caplog):

        with caplog.at_level(logging.DEBUG):
            store.upsert(entry(access_token=Secret(FAKE_ACCESS_TOKEN)))
            store.load()

        assert FAKE_ACCESS_TOKEN not in caplog.text


class TestRemove:
    def test_removes_entry_and_returns_it(self, store, path):
        store.upsert(entry('item-1'))
        store.upsert(entry('item-2', n=2))

        removed = store.remove('item-1')

        assert removed is not None and removed.item_id == 'item-1'
        assert list(store.load().items) == ['item-2']

    def test_missing_item_returns_none(self, store, path):
        store.upsert(entry('item-1'))

        removed = store.remove('item-x')

        assert removed is None
        assert list(store.load().items) == ['item-1']


class TestGet:
    def test_returns_entry(self, store, path):
        store.upsert(entry('item-1'))

        result = store.get('item-1')

        assert result == entry('item-1')

    def test_missing_returns_none(self, store, path):
        result = store.get('item-x')

        assert result is None


class TestFailures:
    def test_failed_write_leaves_old_entry_intact(self, store, backend, path):
        store.upsert(entry(institution_name='Old'))
        before = path.read_bytes()
        backend.fail_writes = True

        with pytest.raises(TokenStoreError):
            store.upsert(entry(institution_name='New'))

        assert path.read_bytes() == before

    def test_failed_read_stops_the_write(self, store, backend):
        store.upsert(entry())
        backend.fail_reads = True
        writes = backend.writes

        with pytest.raises(TokenStoreError):
            store.upsert(entry('item-2', n=2))

        assert backend.writes == writes


class TestLockFile:
    def test_lock_file_is_created_private(self, store, tmp_path):
        store.upsert(entry())

        lock = tmp_path / 'run' / 'token.lock'
        assert mode(lock) == 0o600
        assert mode(lock.parent) == 0o700

    def test_unopenable_lock_raises(self, backend, tmp_path):
        blocker = tmp_path / 'file'
        blocker.write_text('')
        store = TokenStore(ENTRY, backend, lock_path=blocker / 'token.lock')

        with pytest.raises(TokenStoreError, match='lock file'):
            store.upsert(entry())


class TestLocation:
    def test_names_the_backend_entry(self, store):
        assert store.location == 'fake entry goldman/token.json'


class TestDefaultLockPath:
    def test_uses_xdg_runtime_dir(self):
        result = default_lock_path({'XDG_RUNTIME_DIR': '/run/user/1000', 'HOME': '/h'})

        assert result == Path('/run/user/1000/goldman/token.lock')

    def test_falls_back_to_state_dir(self):
        result = default_lock_path({'HOME': '/h'})

        assert result == Path('/h/.local/state/goldman/token.lock')

    def test_relative_runtime_dir_is_ignored(self):
        result = default_lock_path({'XDG_RUNTIME_DIR': 'run', 'HOME': '/h'})

        assert result == Path('/h/.local/state/goldman/token.lock')


class FakeGpg:
    """Stands in for gpg: records argv and input, returns canned results.

    For `--encrypt`, writes `ciphertext:<input>` to the `--output` path.
    """

    def __init__(
        self, stdout: str = '', returncode: int = 0, error: Exception | None = None
    ):
        self.stdout, self.returncode, self.error = stdout, returncode, error
        self.calls: list[tuple[list[str], str | None]] = []

    def __call__(self, argv, *, input, env):
        self.calls.append((list(argv), input))
        if self.error is not None:
            raise self.error
        if '--encrypt' in argv and self.returncode == 0:
            out = Path(argv[argv.index('--output') + 1])
            out.write_text(f'ciphertext:{input}')
        return subprocess.CompletedProcess(list(argv), self.returncode, self.stdout, '')


@pytest.fixture
def pass_dir(tmp_path) -> Path:
    directory = tmp_path / 'password-store'
    directory.mkdir()
    (directory / '.gpg-id').write_text('KEY1\n')
    return directory


def pass_backend(pass_dir: Path, gpg: FakeGpg, **environ: str) -> PassBackend:
    return PassBackend({'PASSWORD_STORE_DIR': str(pass_dir), **environ}, run=gpg)


class TestPassBackend:
    def test_missing_entry_reads_none_without_running_gpg(self, pass_dir):
        gpg = FakeGpg()

        result = pass_backend(pass_dir, gpg).read(ENTRY)

        assert result is None
        assert gpg.calls == []

    def test_read_decrypts_the_entry_file(self, pass_dir):
        (pass_dir / 'goldman').mkdir()
        (pass_dir / 'goldman' / 'token.json.gpg').write_text('x')
        gpg = FakeGpg(stdout='{"version": 1}')

        result = pass_backend(pass_dir, gpg).read(ENTRY)

        assert result == '{"version": 1}'
        argv = gpg.calls[0][0]
        assert argv[0] == 'gpg'
        assert argv[-2:] == ['--decrypt', str(pass_dir / 'goldman/token.json.gpg')]

    def test_write_encrypts_to_gpg_id_and_renames(self, pass_dir):
        gpg = FakeGpg()

        pass_backend(pass_dir, gpg).write(ENTRY, FAKE_ACCESS_TOKEN)

        target = pass_dir / 'goldman' / 'token.json.gpg'
        assert target.read_text() == f'ciphertext:{FAKE_ACCESS_TOKEN}'
        argv, given = gpg.calls[0]
        assert given == FAKE_ACCESS_TOKEN
        assert FAKE_ACCESS_TOKEN not in ' '.join(argv)
        assert argv[argv.index('-r') + 1] == 'KEY1'
        assert not target.with_name('token.json.gpg.tmp').exists()

    def test_written_entry_is_private(self, pass_dir):
        pass_backend(pass_dir, FakeGpg()).write(ENTRY, '{}')

        assert mode(pass_dir / 'goldman' / 'token.json.gpg') == 0o600

    def test_nearest_gpg_id_wins(self, pass_dir):
        (pass_dir / 'goldman').mkdir()
        (pass_dir / 'goldman' / '.gpg-id').write_text('# comment\nKEY2\nKEY3\n')
        gpg = FakeGpg()

        pass_backend(pass_dir, gpg).write(ENTRY, '{}')

        argv = gpg.calls[0][0]
        assert [argv[i + 1] for i, a in enumerate(argv) if a == '-r'] == ['KEY2', 'KEY3']

    def test_password_store_key_overrides_gpg_id(self, pass_dir):
        gpg = FakeGpg()

        pass_backend(pass_dir, gpg, PASSWORD_STORE_KEY='KEYX').write(ENTRY, '{}')

        argv = gpg.calls[0][0]
        assert argv[argv.index('-r') + 1] == 'KEYX'

    def test_gpg_opts_are_passed(self, pass_dir):
        gpg = FakeGpg()
        opts = {'PASSWORD_STORE_GPG_OPTS': '--pinentry-mode=error'}

        pass_backend(pass_dir, gpg, **opts).write(ENTRY, '{}')

        assert '--pinentry-mode=error' in gpg.calls[0][0]

    def test_no_gpg_id_raises(self, tmp_path):
        empty = tmp_path / 'empty-store'
        empty.mkdir()

        with pytest.raises(TokenStoreError, match='pass init'):
            pass_backend(empty, FakeGpg()).write(ENTRY, '{}')

    def test_failed_encrypt_leaves_old_entry_and_no_tmp(self, pass_dir):
        (pass_dir / 'goldman').mkdir()
        target = pass_dir / 'goldman' / 'token.json.gpg'
        target.write_text('old')

        with pytest.raises(TokenStoreError, match='encamp secrets unlock'):
            pass_backend(pass_dir, FakeGpg(returncode=2)).write(ENTRY, '{}')

        assert target.read_text() == 'old'
        assert not target.with_name('token.json.gpg.tmp').exists()

    @pytest.mark.parametrize(
        ('gpg', 'message'),
        [
            (FakeGpg(returncode=2), 'encamp secrets unlock'),
            (FakeGpg(error=FileNotFoundError(2, 'gpg')), 'gpg is not installed'),
            (FakeGpg(error=subprocess.TimeoutExpired('gpg', 120)), 'Timed out'),
        ],
        ids=['locked', 'no-gpg', 'timeout'],
    )
    def test_read_failures_raise_without_gpg_output(self, pass_dir, gpg, message):
        (pass_dir / 'goldman').mkdir()
        (pass_dir / 'goldman' / 'token.json.gpg').write_text('x')
        gpg.stdout = FAKE_ACCESS_TOKEN

        with pytest.raises(TokenStoreError) as info:
            pass_backend(pass_dir, gpg).read(ENTRY)

        assert message in str(info.value)
        assert FAKE_ACCESS_TOKEN not in str(info.value)

    def test_store_dir_defaults_to_home(self):
        backend = PassBackend({'HOME': '/h'})

        assert backend.path(ENTRY) == Path('/h/.password-store/goldman/token.json.gpg')

    def test_describe_names_the_entry(self, pass_dir):
        assert pass_backend(pass_dir, FakeGpg()).describe(ENTRY) == (
            'pass entry goldman/token.json'
        )
