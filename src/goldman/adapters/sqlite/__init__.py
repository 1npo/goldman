"""The SQLite backend: `open_database(path)` returns a migrated `SqliteDatabase`."""

import os
import sqlite3
from contextlib import closing
from pathlib import Path

from goldman.adapters.sqlite.analytics import SqliteAnalytics
from goldman.adapters.sqlite.connection import connect, migrate
from goldman.adapters.sqlite.repositories import SqliteUnitOfWork, translate_errors
from goldman.core.errors import RepositoryError


class SqliteDatabase:
    """A `Database` backed by one SQLite file. Each unit of work and each analytics
    query opens its own short-lived connection, so it is safe to share across threads."""

    def __init__(self, path: Path):
        self.path = path

    def unit_of_work(self) -> SqliteUnitOfWork:
        return SqliteUnitOfWork(self.path)

    def analytics(self) -> SqliteAnalytics:
        return SqliteAnalytics(lambda: connect(self.path))


def open_database(path: Path) -> SqliteDatabase:
    """Create the file (and its directory, mode 0700) if needed and migrate it."""
    db, _ = open_and_migrate(path)
    return db


def open_and_migrate(path: Path) -> tuple[SqliteDatabase, tuple[int, int]]:
    """Like `open_database`, also returning `(version_before, version_after)`."""
    path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    with translate_errors(f'Migrating {path}'), closing(connect(path)) as conn:
        versions = migrate(conn)
    return SqliteDatabase(path), versions


def backup_database(source: Path, dest: Path) -> None:
    """Copy `source` to a new file `dest` with SQLite's online backup, which is safe
    while other processes write. The copy is mode 0600. Raises `RepositoryError`."""
    dest.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    if dest.exists():
        raise RepositoryError(f'Backup {dest} already exists')
    try:
        with closing(
            sqlite3.connect(f'{source.resolve().as_uri()}?mode=ro', uri=True)
        ) as src:
            fd = os.open(dest, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600)
            os.close(fd)
            with closing(sqlite3.connect(dest)) as out:
                src.backup(out)
    except sqlite3.Error as e:
        dest.unlink(missing_ok=True)
        raise RepositoryError(f'Cannot back up {source}: {e}') from None


__all__ = ['SqliteDatabase', 'backup_database', 'open_and_migrate', 'open_database']
