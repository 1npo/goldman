"""The SQLite backend: `open_database(path)` returns a migrated `SqliteDatabase`."""

from contextlib import closing
from pathlib import Path

from goldman.adapters.sqlite.analytics import SqliteAnalytics
from goldman.adapters.sqlite.connection import connect, migrate
from goldman.adapters.sqlite.repositories import SqliteUnitOfWork, translate_errors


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


__all__ = ['SqliteDatabase', 'open_and_migrate', 'open_database']
