"""`goldman db`: create, migrate, and open the SQLite database."""

import os
import shutil
from pathlib import Path

import typer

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


def _migrate(path: Path) -> tuple[int, int]:
    try:
        return container.migrate_database(path)
    except GoldmanError as e:
        raise _fail(str(e)) from None


@db_app.command('migrate')
def db_migrate(ctx: typer.Context) -> None:
    """Create the database if needed and apply any pending migrations."""
    path = _config(ctx).database
    before, after = _migrate(path)
    if before == after:
        typer.echo(f'{path} is up to date (version {after})')
    else:
        typer.echo(f'Migrated {path} to version {after}')


@db_app.command('path')
def db_path(ctx: typer.Context) -> None:
    """Print the database file's path."""
    typer.echo(str(_config(ctx).database))


@db_app.command('shell')
def db_shell(ctx: typer.Context) -> None:
    """Open the database in the sqlite3 shell (migrating it first)."""
    path = _config(ctx).database
    sqlite3 = shutil.which('sqlite3')
    if sqlite3 is None:
        raise _fail('sqlite3 is not installed (on Debian: sudo apt install sqlite3)')
    _migrate(path)
    os.execv(sqlite3, [sqlite3, str(path)])
