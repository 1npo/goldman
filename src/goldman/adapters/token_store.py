"""Plaid access tokens: one JSON document in the `pass` entry `goldman/token.json`.

`TokenStore` does read-modify-write under an exclusive `flock` on a lock file, so
concurrent writers never lose each other's changes. The document lives in a
`TokenBackend`; `PassBackend` keeps it encrypted in the user's password store,
decrypting with `gpg` and writing a new ciphertext beside the entry and renaming it
over the old one, so a crash leaves either the old document or the new one.

The Quickstart's `tokens.json` (no `version`, no `accounts`) is read as-is and
upgraded to version 1 on the next write.
"""

import fcntl
import json
import logging
import os
import subprocess
from collections.abc import Callable, Iterator, Mapping, Sequence
from contextlib import contextmanager
from dataclasses import dataclass, field, replace
from datetime import datetime
from pathlib import Path
from typing import Any, Protocol

from goldman.core.errors import TokenStoreError
from goldman.core.secrets import Secret, redact

log = logging.getLogger(__name__)

VERSION = 1
ENVIRONMENTS = ('sandbox', 'production')


@dataclass(frozen=True, slots=True)
class TokenAccount:
    account_id: str
    name: str | None = None
    mask: str | None = None
    type: str | None = None
    subtype: str | None = None
    official_name: str | None = None


@dataclass(frozen=True, slots=True)
class TokenEntry:
    """One linked Item. `access_token` is a `Secret`, so reprs show `Secret('***')`."""

    item_id: str
    access_token: Secret
    environment: str
    institution_id: str | None = None
    institution_name: str | None = None
    accounts: tuple[TokenAccount, ...] = ()
    linked_at: datetime | None = None
    updated_at: datetime | None = None
    replaces: tuple[str, ...] = ()
    """Item ids this entry replaced (duplicate relink), for retiring old accounts."""


@dataclass(frozen=True, slots=True)
class TokenFile:
    version: int = VERSION
    items: dict[str, TokenEntry] = field(default_factory=dict)


# --- Parsing -------------------------------------------------------------------------


class _Malformed(Exception):
    pass


def _opt_str(data: dict[str, Any], key: str) -> str | None:
    value = data.get(key)
    if value is not None and not isinstance(value, str):
        raise _Malformed(f'{key} must be a string')
    return value


def _timestamp(data: dict[str, Any], key: str) -> datetime | None:
    value = _opt_str(data, key)
    if value is None:
        return None
    try:
        parsed = datetime.fromisoformat(value)
    except ValueError:
        raise _Malformed(f'{key} is not an ISO timestamp') from None
    if parsed.tzinfo is None:
        raise _Malformed(f'{key} has no time zone')
    return parsed


def _account(data: Any) -> TokenAccount:
    if not isinstance(data, dict) or not isinstance(data.get('account_id'), str):
        raise _Malformed('every account needs an account_id')
    return TokenAccount(
        account_id=data['account_id'],
        name=_opt_str(data, 'name'),
        mask=_opt_str(data, 'mask'),
        type=_opt_str(data, 'type'),
        subtype=_opt_str(data, 'subtype'),
        official_name=_opt_str(data, 'official_name'),
    )


def _entry(item_id: str, data: Any) -> TokenEntry:
    if not isinstance(data, dict):
        raise _Malformed('must be an object')
    token = data.get('access_token')
    if not isinstance(token, str) or not token:
        raise _Malformed('has no access_token')
    environment = data.get('environment')
    if environment not in ENVIRONMENTS:
        raise _Malformed(f'environment must be one of {", ".join(ENVIRONMENTS)}')
    accounts = data.get('accounts', [])
    replaces = data.get('replaces', [])
    if not isinstance(accounts, list):
        raise _Malformed('accounts must be a list')
    if not isinstance(replaces, list) or not all(isinstance(r, str) for r in replaces):
        raise _Malformed('replaces must be a list of item ids')
    return TokenEntry(
        item_id=item_id,
        access_token=Secret(token),
        environment=environment,
        institution_id=_opt_str(data, 'institution_id'),
        institution_name=_opt_str(data, 'institution_name'),
        accounts=tuple(_account(a) for a in accounts),
        linked_at=_timestamp(data, 'linked_at'),
        updated_at=_timestamp(data, 'updated_at'),
        replaces=tuple(replaces),
    )


def parse_token_file(text: str, where: str | Path) -> TokenFile:
    """Parse `token.json` (version 1 or the Quickstart shape). Never echoes content."""
    try:
        data = json.loads(text)
    except ValueError:
        raise TokenStoreError(f'{where} is not valid JSON') from None
    if not isinstance(data, dict):
        raise TokenStoreError(f'{where} must hold a JSON object')
    version = data.get('version', VERSION)
    if version != VERSION:
        raise TokenStoreError(
            f'{where} has version {version}; this goldman reads version {VERSION}'
        )
    items = data.get('items', {})
    if not isinstance(items, dict):
        raise TokenStoreError(f'{where}: items must be an object keyed by item_id')
    parsed: dict[str, TokenEntry] = {}
    for item_id, raw in items.items():
        try:
            parsed[item_id] = _entry(item_id, raw)
        except _Malformed as e:
            raise TokenStoreError(f'{where}: item {item_id} {e}') from None
    return TokenFile(VERSION, parsed)


def _iso(value: datetime | None) -> str | None:
    return value.isoformat() if value is not None else None


def _dump(tokens: TokenFile) -> str:
    items = {
        e.item_id: {
            'access_token': e.access_token.reveal(),
            'environment': e.environment,
            'institution_id': e.institution_id,
            'institution_name': e.institution_name,
            'accounts': [
                {
                    'account_id': a.account_id,
                    'name': a.name,
                    'official_name': a.official_name,
                    'mask': a.mask,
                    'type': a.type,
                    'subtype': a.subtype,
                }
                for a in e.accounts
            ],
            'linked_at': _iso(e.linked_at),
            'updated_at': _iso(e.updated_at),
            'replaces': list(e.replaces),
        }
        for e in tokens.items.values()
    }
    return json.dumps({'version': VERSION, 'items': items}, indent=2) + '\n'


# --- Backends ------------------------------------------------------------------------

UNLOCK_HINT = (
    'If the password store is locked, run `encamp secrets unlock` and try again.'
)


class TokenBackend(Protocol):
    """Where the token document is kept. `read` returns None when it doesn't exist."""

    def describe(self, entry: str) -> str: ...

    def read(self, entry: str) -> str | None: ...

    def write(self, entry: str, text: str) -> None: ...


Runner = Callable[..., 'subprocess.CompletedProcess[str]']


def _run(
    argv: Sequence[str], *, input: str | None, env: Mapping[str, str]
) -> 'subprocess.CompletedProcess[str]':
    """Run gpg with no shell in `env`. stderr is captured and never shown."""
    return subprocess.run(
        list(argv),
        input=input,
        env=dict(env),
        stdin=None if input is not None else subprocess.DEVNULL,
        capture_output=True,
        text=True,
        timeout=120,
        check=False,
    )


class PassBackend:
    """A `pass` (password-store) entry, read and written with `gpg` directly.

    Honours `PASSWORD_STORE_DIR`, `PASSWORD_STORE_KEY`, and `PASSWORD_STORE_GPG_OPTS`
    like `pass` does. `pass insert` writes straight over the entry, so writes go to
    `<entry>.gpg.tmp` first and are renamed into place.
    """

    def __init__(self, environ: Mapping[str, str], *, run: Runner = _run):
        self._environ = environ
        self._run = run
        home = Path(environ['HOME']) if environ.get('HOME') else Path.home()
        self.store_dir = Path(
            environ.get('PASSWORD_STORE_DIR') or home / '.password-store'
        )

    def describe(self, entry: str) -> str:
        return f'pass entry {entry}'

    def path(self, entry: str) -> Path:
        return self.store_dir / f'{entry}.gpg'

    def _gpg(self) -> list[str]:
        opts = self._environ.get('PASSWORD_STORE_GPG_OPTS', '').split()
        return [
            'gpg',
            *opts,
            '--quiet',
            '--yes',
            '--compress-algo=none',
            '--no-encrypt-to',
        ]

    def read(self, entry: str) -> str | None:
        path = self.path(entry)
        if not path.exists():
            return None
        result = self._call([*self._gpg(), '--decrypt', str(path)], entry, 'read')
        return result.stdout

    def write(self, entry: str, text: str) -> None:
        path = self.path(entry)
        tmp = path.with_name(path.name + '.tmp')
        recipients = [arg for r in self._recipients(entry) for arg in ('-r', r)]
        try:
            path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
            tmp.unlink(missing_ok=True)
            self._call(
                [*self._gpg(), '--encrypt', *recipients, '--output', str(tmp)],
                entry,
                'write',
                input=text,
            )
            with tmp.open('rb') as f:
                os.fchmod(f.fileno(), 0o600)  # like pass's umask 077
                os.fsync(f.fileno())
            os.replace(tmp, path)
        except OSError as e:
            raise TokenStoreError(
                f'Cannot write the pass entry {entry}: {redact(e.strerror or str(e))}'
            ) from None
        finally:
            tmp.unlink(missing_ok=True)

    def _recipients(self, entry: str) -> list[str]:
        if self._environ.get('PASSWORD_STORE_KEY'):
            return self._environ['PASSWORD_STORE_KEY'].split()
        directory = self.path(entry).parent
        while True:
            gpg_id = directory / '.gpg-id'
            if gpg_id.is_file():
                ids = [
                    line.split('#', 1)[0].strip()
                    for line in gpg_id.read_text().splitlines()
                ]
                if ids := [i for i in ids if i]:
                    return ids
            if directory == self.store_dir or directory == directory.parent:
                break
            directory = directory.parent
        raise TokenStoreError(
            f'No .gpg-id found for the pass entry {entry} in {self.store_dir}. '
            'Run `pass init <gpg-id>` first.'
        )

    def _call(
        self, argv: list[str], entry: str, verb: str, *, input: str | None = None
    ) -> 'subprocess.CompletedProcess[str]':
        try:
            result = self._run(argv, input=input, env=self._environ)
        except FileNotFoundError:
            raise TokenStoreError(
                f'Cannot {verb} the pass entry {entry}: gpg is not installed'
            ) from None
        except subprocess.TimeoutExpired:
            raise TokenStoreError(
                f'Timed out trying to {verb} the pass entry {entry}. {UNLOCK_HINT}'
            ) from None
        if result.returncode != 0:
            raise TokenStoreError(f'Cannot {verb} the pass entry {entry}. {UNLOCK_HINT}')
        return result


# --- Store ---------------------------------------------------------------------------


def default_lock_path(environ: Mapping[str, str]) -> Path:
    """`$XDG_RUNTIME_DIR/goldman/token.lock`, else under `~/.local/state/goldman/`."""
    runtime = environ.get('XDG_RUNTIME_DIR', '')
    if runtime and Path(runtime).is_absolute():
        return Path(runtime) / 'goldman' / 'token.lock'
    home = Path(environ['HOME']) if environ.get('HOME') else Path.home()
    return home / '.local' / 'state' / 'goldman' / 'token.lock'


class TokenStore:
    """Read and write the token document `entry` in `backend`."""

    def __init__(self, entry: str, backend: TokenBackend, *, lock_path: Path):
        self.entry = entry
        self.backend = backend
        self.lock_path = lock_path

    @property
    def location(self) -> str:
        """Where the tokens live, for messages (`pass entry goldman/token.json`)."""
        return self.backend.describe(self.entry)

    def load(self) -> TokenFile:
        """The whole document; an empty `TokenFile` if it doesn't exist yet."""
        text = self.backend.read(self.entry)
        if text is None:
            return TokenFile()
        return parse_token_file(text, self.location)

    def items(self, environment: str) -> list[TokenEntry]:
        """Entries for one Plaid environment, in document order."""
        return [e for e in self.load().items.values() if e.environment == environment]

    def get(self, item_id: str) -> TokenEntry | None:
        return self.load().items.get(item_id)

    def upsert(self, entry: TokenEntry) -> None:
        """Add `entry`, or replace the entry with the same `item_id`."""

        def change(items: dict[str, TokenEntry]) -> None:
            items[entry.item_id] = entry

        self._modify(change)

    def remove(self, item_id: str) -> TokenEntry | None:
        """Delete the entry for `item_id` and return it; None if there was none."""
        removed: list[TokenEntry] = []

        def change(items: dict[str, TokenEntry]) -> None:
            if item_id in items:
                removed.append(items.pop(item_id))

        self._modify(change)
        return removed[0] if removed else None

    # --- internals ---

    def _modify(self, change: Callable[[dict[str, TokenEntry]], None]) -> None:
        with self._locked():
            current = self.load()
            items = dict(current.items)
            change(items)
            self.backend.write(self.entry, _dump(replace(current, items=items)))
        log.debug('Wrote %d Items to %s', len(items), self.location)

    @contextmanager
    def _locked(self) -> Iterator[None]:
        try:
            self.lock_path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
            fd = os.open(self.lock_path, os.O_RDWR | os.O_CREAT, 0o600)
        except OSError as e:
            raise TokenStoreError(
                f'Cannot open the lock file {self.lock_path}: {e.strerror}'
            ) from None
        try:
            fcntl.flock(fd, fcntl.LOCK_EX)
            yield
        finally:
            os.close(fd)  # closing releases the lock
