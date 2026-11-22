"""`PassBackend` against real gpg: a throwaway keyring and password store in tmp_path."""

import os
import shutil
import subprocess
from pathlib import Path

import pytest

from goldman.adapters.token_store import PassBackend, TokenEntry, TokenStore
from goldman.core.errors import TokenStoreError
from goldman.core.secrets import Secret
from tests.fakes.plaid import FAKE_ACCESS_TOKEN

pytestmark = pytest.mark.skipif(shutil.which('gpg') is None, reason='gpg not installed')

ENTRY = 'goldman/token.json'


@pytest.fixture
def environ(tmp_path):
    gnupg = tmp_path / 'gnupg'
    gnupg.mkdir(mode=0o700)
    store = tmp_path / 'password-store'
    store.mkdir()
    env = {**os.environ, 'GNUPGHOME': str(gnupg), 'PASSWORD_STORE_DIR': str(store)}
    env.pop('PASSWORD_STORE_KEY', None)
    env.pop('PASSWORD_STORE_GPG_OPTS', None)
    subprocess.run(
        ['gpg', '--batch', '--passphrase', '', '--quick-generate-key',
         'goldman-test <test@example.invalid>', 'default', 'default', 'never'],
        env=env, check=True, capture_output=True,
    )  # fmt: skip
    (store / '.gpg-id').write_text('test@example.invalid\n')
    yield env
    subprocess.run(['gpgconf', '--kill', 'gpg-agent'], env=env, check=False)


@pytest.fixture
def store(environ, tmp_path):
    return TokenStore(ENTRY, PassBackend(environ), lock_path=tmp_path / 'token.lock')


class TestPassBackendWithGpg:
    def test_round_trips_through_a_real_store(self, store, environ):
        saved = TokenEntry('item-1', Secret(FAKE_ACCESS_TOKEN), 'sandbox')

        store.upsert(saved)

        assert store.load().items == {'item-1': saved}
        ciphertext = (Path(environ['PASSWORD_STORE_DIR']) / f'{ENTRY}.gpg').read_bytes()
        assert FAKE_ACCESS_TOKEN.encode() not in ciphertext

    def test_pass_can_read_what_goldman_wrote(self, store, environ):
        if shutil.which('pass') is None:
            pytest.skip('pass not installed')
        store.upsert(TokenEntry('item-1', Secret(FAKE_ACCESS_TOKEN), 'sandbox'))

        result = subprocess.run(
            ['pass', 'show', ENTRY], env=environ, capture_output=True, text=True
        )

        assert result.returncode == 0
        assert '"item-1"' in result.stdout

    def test_unknown_recipient_raises(self, environ, tmp_path):
        (Path(environ['PASSWORD_STORE_DIR']) / '.gpg-id').write_text('nobody@invalid\n')
        store = TokenStore(ENTRY, PassBackend(environ), lock_path=tmp_path / 'l')

        with pytest.raises(TokenStoreError, match='encamp secrets unlock'):
            store.upsert(TokenEntry('item-1', Secret(FAKE_ACCESS_TOKEN), 'sandbox'))
