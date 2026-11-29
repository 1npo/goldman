"""`goldman doctor`: check that everything goldman needs is in place.

Each check returns a `Check` and never raises; a problem becomes a `FAIL` or `WARN`
with something to do about it. Checks that need the network take the thing to call as
an argument, so they are tested without one.
"""

import sqlite3
from collections.abc import Callable, Mapping
from dataclasses import dataclass
from enum import StrEnum
from pathlib import Path

from goldman.app.config import SECRETS, Config, secret_is_set
from goldman.core.errors import GoldmanError
from goldman.core.models import Item, ItemSource, ItemStatus

REQUIRED_SECRETS = ('plaid-client-id', 'plaid-secret')
SECRET_USES = {
    'plaid-client-id': 'syncing and linking',
    'plaid-secret': 'syncing and linking',
    'smtp-password': 'email reports and alerts',
    'typesafe-api-key': 'Jev classification',
    'gcp-home-key': 'goldman listen',
}


class Status(StrEnum):
    OK = 'ok'
    WARN = 'warn'
    FAIL = 'fail'
    SKIP = 'skip'


@dataclass(frozen=True, slots=True)
class Check:
    name: str
    status: Status
    detail: str


def check_config(config: Config) -> Check:
    if config.config_file_found:
        return Check('config', Status.OK, str(config.config_file))
    return Check(
        'config',
        Status.WARN,
        f'{config.config_file} not found; using defaults (see goldman config show)',
    )


def check_secrets(environ: Mapping[str, str]) -> list[Check]:
    """One check per secret. Plaid's are required; the others only matter for the
    feature that uses them. Values are never read into the result."""
    checks = []
    for name, env in SECRETS.items():
        if secret_is_set(name, environ):
            checks.append(Check(name, Status.OK, f'{env} is set'))
            continue
        status = Status.FAIL if name in REQUIRED_SECRETS else Status.WARN
        checks.append(
            Check(name, status, f'{env} is not set (needed for {SECRET_USES[name]})')
        )
    return checks


def check_tokens(load_items: Callable[[], list], where: str, environment: str) -> Check:
    """`load_items` returns the linked Items of `environment`; it fails when the
    password store is locked or the entry is damaged."""
    try:
        items = load_items()
    except GoldmanError as e:
        return Check('token store', Status.FAIL, str(e))
    if not items:
        return Check(
            'token store',
            Status.WARN,
            f'{where} holds no {environment} Items (run goldman link)',
        )
    return Check(
        'token store', Status.OK, f'{len(items)} {environment} Item(s) in {where}'
    )


def check_database(path: Path, latest_version: int) -> Check:
    """The file exists, is at the newest schema version, and is in WAL mode.
    Opens it read-only."""
    name = 'database'
    if not path.exists():
        return Check(name, Status.FAIL, f'{path} does not exist (run goldman db migrate)')
    try:
        conn = sqlite3.connect(f'{path.resolve().as_uri()}?mode=ro', uri=True, timeout=5)
        try:
            version = conn.execute('PRAGMA user_version').fetchone()[0]
            mode = conn.execute('PRAGMA journal_mode').fetchone()[0]
        finally:
            conn.close()
    except sqlite3.Error as e:
        return Check(name, Status.FAIL, f'cannot read {path}: {e}')
    if version != latest_version:
        return Check(
            name,
            Status.FAIL,
            f'{path} is at schema version {version}, expected {latest_version} '
            '(run goldman db migrate)',
        )
    if mode.lower() != 'wal':
        return Check(name, Status.FAIL, f'{path} is in {mode} mode, not WAL')
    return Check(name, Status.OK, f'{path} (schema {version}, WAL)')


def check_items(items: list[Item]) -> Check:
    live = [
        i
        for i in items
        if i.status != ItemStatus.REMOVED and i.source is ItemSource.PLAID
    ]
    if not live:
        return Check('items', Status.WARN, 'no linked Items in the database')
    bad = [i for i in live if i.status != ItemStatus.OK]
    if bad:
        names = ', '.join(
            f'{i.institution_name or i.item_id} ({i.status.value})' for i in bad
        )
        return Check(
            'items',
            Status.WARN,
            f'needs attention: {names} (see goldman link reset-login)',
        )
    return Check('items', Status.OK, f'{len(live)} Item(s), all ok')


def check_service(name: str, test: Callable[[], str] | None, skipped: str) -> Check:
    """Run `test` (returning a short detail, raising `GoldmanError` on failure), or
    SKIP with `skipped` when the service isn't set up."""
    if test is None:
        return Check(name, Status.SKIP, skipped)
    try:
        return Check(name, Status.OK, test())
    except GoldmanError as e:
        return Check(name, Status.FAIL, str(e))


def exit_code(checks: list[Check]) -> int:
    return 1 if any(c.status is Status.FAIL for c in checks) else 0


def render(check: Check) -> str:
    return f'{check.status.value.upper():<5} {check.name}: {check.detail}'
