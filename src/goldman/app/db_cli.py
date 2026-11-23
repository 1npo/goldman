"""`goldman db`: create, migrate, and open the SQLite database."""

import os
import re
import shutil
from pathlib import Path
from typing import Annotated

import typer

from goldman.adapters.sqlite import backup_database
from goldman.app import container
from goldman.app.config import Config
from goldman.core.errors import GoldmanError

db_app = typer.Typer(help='Manage the SQLite database.', no_args_is_help=True)


def _config(ctx: typer.Context) -> Config:
    from goldman.app.cli import load_or_exit

    return load_or_exit(ctx)


def _fail(message: str) -> typer.Exit:
    typer.echo(f'error: {message}', err=True)
    return typer.Exit(1)


def _migrate_all(config: Config) -> list[tuple[str, Path, int, int]]:
    """Migrate every environment's database; `(environment, path, before, after)`."""
    try:
        return [
            (env, path, *container.migrate_database(path))
            for env, path in container.database_paths(config)
        ]
    except GoldmanError as e:
        raise _fail(str(e)) from None


@db_app.command('migrate')
def db_migrate(ctx: typer.Context) -> None:
    """Create the production and sandbox databases if needed and apply any pending
    migrations."""
    for env, path, before, after in _migrate_all(_config(ctx)):
        if before == after:
            typer.echo(f'{path} is up to date (version {after}, {env})')
        else:
            typer.echo(f'Migrated {path} to version {after} ({env})')


@db_app.command('backup')
def db_backup(
    ctx: typer.Context,
    to: Annotated[
        Path | None,
        typer.Option(
            '--to',
            metavar='DIR',
            help='Folder for the copies (default: backups/ beside the database).',
            show_default=False,
        ),
    ] = None,
    keep: Annotated[
        int, typer.Option('--keep', min=1, help='Copies to keep per database.')
    ] = 14,
) -> None:
    """Copy each existing database to a timestamped file, then delete older copies.

    Safe while goldman is running. Backups are named `<database>-YYYYMMDD-HHMMSS.db`.
    """
    config = _config(ctx)
    clock = container.build_clock(config)
    stamp = clock.now().strftime('%Y%m%d-%H%M%S')
    folder = (to or config.database.parent / 'backups').expanduser()
    found = [
        (env, path) for env, path in container.database_paths(config) if path.exists()
    ]
    if not found:
        raise _fail('No database to back up (run goldman db migrate)')
    try:
        for _, path in found:
            dest = folder / f'{path.stem}-{stamp}{path.suffix}'
            backup_database(path, dest)
            typer.echo(f'Backed up {path} to {dest}')
            for old in prune_backups(folder, path, keep):
                typer.echo(f'Deleted old backup {old}')
    except GoldmanError as e:
        raise _fail(str(e)) from None


def prune_backups(folder: Path, database: Path, keep: int) -> list[Path]:
    """Delete all but the newest `keep` backups of `database` in `folder`; returns
    the deleted paths. Only files named `<stem>-YYYYMMDD-HHMMSS<suffix>` count."""
    pattern = re.compile(
        rf'^{re.escape(database.stem)}-\d{{8}}-\d{{6}}{re.escape(database.suffix)}$'
    )
    copies = sorted(p for p in folder.iterdir() if pattern.match(p.name))
    doomed = copies[:-keep] if len(copies) > keep else []
    for path in doomed:
        path.unlink()
    return doomed


@db_app.command('path')
def db_path(ctx: typer.Context) -> None:
    """Print the database path for the configured Plaid environment."""
    typer.echo(str(_config(ctx).active_database))


@db_app.command('shell')
def db_shell(ctx: typer.Context) -> None:
    """Open the configured environment's database in the sqlite3 shell (migrating
    the databases first)."""
    config = _config(ctx)
    sqlite3 = shutil.which('sqlite3')
    if sqlite3 is None:
        raise _fail('sqlite3 is not installed (on Debian: sudo apt install sqlite3)')
    _migrate_all(config)
    os.execv(sqlite3, [sqlite3, str(config.active_database)])
