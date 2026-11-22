"""Opening SQLite connections and applying schema migrations.

Migrations are `migrations/NNN_<name>.sql`, numbered from 001 with no gaps. The
database's `PRAGMA user_version` is the number of the last one applied.
"""

import re
import sqlite3
from dataclasses import dataclass
from importlib import resources
from pathlib import Path

from goldman.core.errors import RepositoryError

BUSY_TIMEOUT_MS = 5000
_MIGRATION_NAME = re.compile(r'^(\d{3})_[a-z0-9_]+\.sql$')


def connect(path: Path | str) -> sqlite3.Connection:
    """A connection in autocommit mode (transactions are explicit `BEGIN`s), WAL,
    `busy_timeout = 5000`, foreign keys on, and `sqlite3.Row` rows."""
    try:
        conn = sqlite3.connect(path, autocommit=True, timeout=BUSY_TIMEOUT_MS / 1000)
    except sqlite3.Error as e:
        raise RepositoryError(f'Cannot open database {path}: {e}') from None
    conn.row_factory = sqlite3.Row
    conn.execute(f'PRAGMA busy_timeout = {BUSY_TIMEOUT_MS}')
    conn.execute('PRAGMA journal_mode = WAL')
    conn.execute('PRAGMA foreign_keys = ON')
    conn.execute('PRAGMA synchronous = NORMAL')
    return conn


@dataclass(frozen=True, slots=True)
class Migration:
    version: int
    name: str
    sql: str


def parse_migration_names(names: list[str]) -> list[tuple[int, str]]:
    """`(version, name)` for each `NNN_name.sql`, sorted. Raises `ValueError` on a
    malformed name or a gap or duplicate in the numbering."""
    found = []
    for name in names:
        match = _MIGRATION_NAME.match(name)
        if match is None:
            raise ValueError(f'Bad migration file name: {name}')
        found.append((int(match[1]), name))
    found.sort()
    versions = [v for v, _ in found]
    if versions != list(range(1, len(found) + 1)):
        raise ValueError(
            f'Migrations must be numbered 001, 002, ... with no gaps: {versions}'
        )
    return found


def load_migrations() -> list[Migration]:
    folder = resources.files('goldman.adapters.sqlite') / 'migrations'
    names = [f.name for f in folder.iterdir() if f.name.endswith('.sql')]
    return [
        Migration(version, name, (folder / name).read_text(encoding='utf-8'))
        for version, name in parse_migration_names(names)
    ]


def schema_version(conn: sqlite3.Connection) -> int:
    return conn.execute('PRAGMA user_version').fetchone()[0]


def migrate(
    conn: sqlite3.Connection, migrations: list[Migration] | None = None
) -> tuple[int, int]:
    """Apply every migration newer than the database, each in its own transaction.

    Safe to run from several processes at once: each step re-reads the version under
    the write lock. Returns `(version_before, version_after)`. Raises
    `RepositoryError` if the database is newer than the newest migration.
    """
    migrations = load_migrations() if migrations is None else migrations
    latest = migrations[-1].version if migrations else 0
    before = schema_version(conn)
    if before > latest:
        raise RepositoryError(
            f'The database is at schema version {before}, newer than this goldman '
            f'supports ({latest}). Upgrade goldman.'
        )
    for migration in migrations:
        conn.execute('BEGIN IMMEDIATE')
        try:
            if schema_version(conn) < migration.version:
                conn.executescript(migration.sql)
                conn.execute(f'PRAGMA user_version = {migration.version}')
            conn.execute('COMMIT')
        except BaseException:
            conn.execute('ROLLBACK')
            raise
    return before, schema_version(conn)
