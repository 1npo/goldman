import os
import sys
from dataclasses import dataclass
from enum import StrEnum
from importlib.metadata import version
from pathlib import Path
from typing import Annotated

import typer

from goldman.app.accounts_cli import accounts
from goldman.app.alerts_cli import alerts_app
from goldman.app.budget_cli import budget_app
from goldman.app.classify_cli import categorize, reclassify, review, rules_app
from goldman.app.config import Config, load_config, render_config
from goldman.app.db_cli import db_app
from goldman.app.doctor_cli import doctor
from goldman.app.import_cli import import_app
from goldman.app.items_cli import items_app
from goldman.app.link.cli import link_app
from goldman.app.listen_cli import listen
from goldman.app.logging import configure_logging
from goldman.app.reconcile_cli import reconcile_app
from goldman.app.recurring_cli import recurring
from goldman.app.report_cli import email_app, report
from goldman.app.sync_cli import sync, transactions
from goldman.app.txn_category_cli import txn_category_app
from goldman.core.errors import GoldmanError

app = typer.Typer(
    name='goldman',
    help='Personal finance: Plaid transactions, budgets, alerts, and reports.',
    invoke_without_command=True,
    add_completion=False,
)
config_app = typer.Typer(help='Inspect the configuration.', no_args_is_help=True)
app.add_typer(config_app, name='config')
app.add_typer(budget_app, name='budget')
app.add_typer(link_app, name='link')
app.add_typer(db_app, name='db')
app.add_typer(rules_app, name='rules')
app.add_typer(txn_category_app, name='txn-category')
app.add_typer(email_app, name='email')
app.add_typer(alerts_app, name='alerts')
app.add_typer(items_app, name='items')
app.add_typer(import_app, name='import')
app.add_typer(reconcile_app, name='reconcile')
app.command('report')(report)
app.command('categorize')(categorize)
app.command('review')(review)
app.command('reclassify')(reclassify)
app.command('sync')(sync)
app.command('transactions')(transactions)
app.command('listen')(listen)
app.command('doctor')(doctor)
app.command('recurring')(recurring)
app.command('accounts')(accounts)


class LogLevel(StrEnum):
    DEBUG = 'DEBUG'
    INFO = 'INFO'
    WARNING = 'WARNING'
    ERROR = 'ERROR'


@dataclass(slots=True)
class State:
    config_path: Path | None
    log_level_set: bool = False
    """Whether `--log-level` (or `GOLDMAN_LOG_LEVEL`) was given."""


def _show_version(value: bool) -> None:
    if value:
        typer.echo(f'goldman {version("goldman")}')
        raise typer.Exit()


def fail(error: GoldmanError) -> typer.Exit:
    typer.echo(f'error: {error}', err=True)
    return typer.Exit(1)


def log_level_is_default(ctx: typer.Context) -> bool:
    state: State | None = ctx.find_object(State)
    return state is None or not state.log_level_set


def load_or_exit(ctx: typer.Context) -> Config:
    state: State = ctx.find_object(State) or State(None)
    try:
        return load_config(state.config_path, os.environ)
    except GoldmanError as e:
        raise fail(e) from None


@app.callback()
def root(
    ctx: typer.Context,
    show_version: Annotated[
        bool,
        typer.Option(
            '--version',
            callback=_show_version,
            is_eager=True,
            help='Show the version and exit.',
        ),
    ] = False,
    config_path: Annotated[
        Path | None,
        typer.Option(
            '--config',
            metavar='PATH',
            envvar='GOLDMAN_CONFIG',
            help='Config file (default: ~/.config/goldman/config.toml).',
            show_default=False,
        ),
    ] = None,
    log_level: Annotated[
        LogLevel | None,
        typer.Option(
            '--log-level',
            envvar='GOLDMAN_LOG_LEVEL',
            case_sensitive=False,
            help='Log verbosity on stderr [default: WARNING; INFO for listen].',
            show_default=False,
        ),
    ] = None,
) -> None:
    configure_logging((log_level or LogLevel.WARNING).value)
    ctx.obj = State(config_path, log_level_set=log_level is not None)
    if ctx.invoked_subcommand is not None:
        return
    if sys.stdin.isatty() and sys.stdout.isatty():
        run_tui(ctx)
        return
    typer.echo(ctx.get_help())


@app.command('tui')
def tui(ctx: typer.Context) -> None:
    """Open the interactive terminal UI (the default on a terminal)."""
    run_tui(ctx)


def run_tui(ctx: typer.Context) -> None:
    from goldman.app.tui.launch import launch

    config = load_or_exit(ctx)
    try:
        launch(config, os.environ)
    except GoldmanError as e:
        raise fail(e) from None


@config_app.command('show')
def config_show(ctx: typer.Context) -> None:
    """Print the effective configuration as TOML. Secrets show as *** or unset."""
    config = load_or_exit(ctx)
    try:
        typer.echo(render_config(config, os.environ), nl=False)
    except GoldmanError as e:
        raise fail(e) from None


def main() -> None:
    app()
