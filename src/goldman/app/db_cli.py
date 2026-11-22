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
