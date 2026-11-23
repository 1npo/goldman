"""`goldman doctor`: wires the checks in `app.doctor` to the real config and services."""

import os

import typer

from goldman.adapters.sqlite import SqliteDatabase
from goldman.adapters.sqlite.connection import load_migrations
from goldman.app import container
from goldman.app.config import Config, secret_is_set
from goldman.app.doctor import (
    Check,
    Status,
    check_config,
    check_database,
    check_items,
    check_secrets,
    check_service,
    check_tokens,
    exit_code,
    render,
)
from goldman.core.errors import GoldmanError


def _smtp_test(config: Config) -> str:
    container.build_notifier(config, os.environ).check()
    return f'logged in to {config.email.host}:{config.email.port}'


def _pubsub_test(config: Config) -> str:
    source = container.build_message_source(config, os.environ)
    source.check()
    return f'{source.describe()} exists and can be pulled'


def run_checks(config: Config) -> list[Check]:
    environ = os.environ
    checks = [check_config(config), *check_secrets(environ)]

    store = container.build_token_store(config, environ)
    checks.append(
        check_tokens(
            lambda: store.items(config.plaid.environment),
            store.location,
            config.plaid.environment,
        )
    )

    path = config.active_database
    database = check_database(path, load_migrations()[-1].version)
    checks.append(database)
    if database.status is Status.OK:
        try:
            with SqliteDatabase(path).unit_of_work() as uow:
                checks.append(check_items(uow.items.list()))
        except GoldmanError as e:
            checks.append(Check('items', Status.FAIL, str(e)))

    checks.append(
        check_service(
            'smtp',
            None if config.email.host is None else lambda: _smtp_test(config),
            'no [email] host in config.toml',
        )
    )
    has_gcp = secret_is_set('gcp-home-key', environ)
    checks.append(
        check_service(
            'pubsub',
            (lambda: _pubsub_test(config)) if has_gcp else None,
            'GCP_HOME_KEY is not set (only goldman listen needs it)',
        )
    )
    return checks


def doctor(ctx: typer.Context) -> None:
    """Check config, secrets, the token store, the database, Items, SMTP, and Pub/Sub.

    Prints one line per check (OK, WARN, FAIL, or SKIP). Exits 1 if any check fails.
    """
    from goldman.app.cli import load_or_exit

    config = load_or_exit(ctx)
    checks = run_checks(config)
    for check in checks:
        typer.echo(render(check))
    if exit_code(checks):
        raise typer.Exit(1)
