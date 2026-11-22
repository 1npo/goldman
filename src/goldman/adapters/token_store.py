"""`token.json`: the only place access tokens live.

Writes are read-modify-write under an exclusive `flock` on `<path>.lock`, go to a
`0600` temp file that is fsynced and renamed over the original, and then fsync the
directory, so a crash leaves either the old file or the new one. Under systemd,
`$CREDENTIALS_DIRECTORY/token.json` is read instead and the store is read-only.

The Quickstart's `tokens.json` (no `version`, no `accounts`) is read as-is and
upgraded to version 1 on the next write.
"""

import fcntl
import json
import logging
import os
import stat
from collections.abc import Callable, Iterator
from contextlib import contextmanager
from dataclasses import dataclass, field, replace
from datetime import datetime
from pathlib import Path
from typing import Any

from goldman.core.errors import TokenStoreError
from goldman.core.secrets import Secret, redact

log = logging.getLogger(__name__)

VERSION = 1
ENVIRONMENTS = ('sandbox', 'production')
FILE_NAME = 'token.json'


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


def parse_token_file(text: str, where: Path) -> TokenFile:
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


# --- Store ---------------------------------------------------------------------------


def _os_message(e: OSError) -> str:
    return redact(e.strerror or str(e))


class TokenStore:
    """Read and write `token.json` at `path`.

    If `credentials_dir/token.json` exists (systemd `LoadCredential=`), it is read
    instead and every write raises `TokenStoreError`.
    """

    def __init__(self, path: Path, *, credentials_dir: Path | None = None):
        self.path = path
        credential = credentials_dir / FILE_NAME if credentials_dir else None
        self._credential = credential if credential and credential.exists() else None

    @property
    def source(self) -> Path:
        """The file reads come from."""
        return self._credential or self.path

    @property
    def read_only(self) -> bool:
        return self._credential is not None

    def load(self) -> TokenFile:
        """The whole file; an empty `TokenFile` if it doesn't exist yet."""
        if not self.read_only:
            self._tighten_mode()
        try:
            text = self.source.read_text()
        except FileNotFoundError:
            return TokenFile()
        except OSError as e:
            raise TokenStoreError(
                f'Cannot read {self.source}: {_os_message(e)}'
            ) from None
        return parse_token_file(text, self.source)

    def items(self, environment: str) -> list[TokenEntry]:
        """Entries for one Plaid environment, in file order."""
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
        if self.read_only:
            raise TokenStoreError(
                f'token.json is read-only here (loaded from {self._credential}). '
                'Run goldman link outside the service to change linked Items.'
            )
        self._ensure_directory()
        with self._locked():
            current = self.load()
            items = dict(current.items)
            change(items)
            self._write(replace(current, items=items))

    def _ensure_directory(self) -> None:
        directory = self.path.parent
        if directory.is_dir():
            return
        try:
            directory.mkdir(mode=0o700, parents=True)
            directory.chmod(0o700)
        except OSError as e:
            raise TokenStoreError(
                f'Cannot create {directory}: {_os_message(e)}'
            ) from None

    @contextmanager
    def _locked(self) -> Iterator[None]:
        lock_path = self.path.with_name(self.path.name + '.lock')
        try:
            fd = os.open(lock_path, os.O_RDWR | os.O_CREAT | os.O_NOFOLLOW, 0o600)
        except OSError as e:
            raise TokenStoreError(f'Cannot open {lock_path}: {_os_message(e)}') from None
        try:
            fcntl.flock(fd, fcntl.LOCK_EX)
            yield
        finally:
            os.close(fd)  # closing releases the lock

    def _write(self, tokens: TokenFile) -> None:
        tmp = self.path.with_name(self.path.name + '.tmp')
        try:
            fd = os.open(
                tmp, os.O_WRONLY | os.O_CREAT | os.O_TRUNC | os.O_NOFOLLOW, 0o600
            )
            with os.fdopen(fd, 'w') as f:
                os.fchmod(f.fileno(), 0o600)  # a leftover tmp keeps its own mode
                f.write(_dump(tokens))
                f.flush()
                os.fsync(f.fileno())
            os.replace(tmp, self.path)
            self._fsync_directory()
        except OSError as e:
            tmp.unlink(missing_ok=True)
            raise TokenStoreError(f'Cannot write {self.path}: {_os_message(e)}') from None
        log.debug('Wrote %d Items to %s', len(tokens.items), self.path)

    def _fsync_directory(self) -> None:
        fd = os.open(self.path.parent, os.O_RDONLY | os.O_DIRECTORY)
        try:
            os.fsync(fd)
        finally:
            os.close(fd)

    def _tighten_mode(self) -> None:
        try:
            mode = stat.S_IMODE(self.path.stat().st_mode)
        except FileNotFoundError:
            return
        except OSError as e:
            raise TokenStoreError(f'Cannot read {self.path}: {_os_message(e)}') from None
        if mode & 0o077:
            log.warning(
                '%s was readable by other users (mode %o); changing it to 600',
                self.path,
                mode,
            )
            try:
                self.path.chmod(0o600)
            except OSError as e:
                raise TokenStoreError(
                    f'Cannot chmod {self.path}: {_os_message(e)}'
                ) from None
