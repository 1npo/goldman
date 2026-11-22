"""`goldman items`: point Items' webhooks at the relay, and fire test webhooks."""

import os
from typing import Annotated

import typer

from goldman.adapters.token_store import TokenEntry
from goldman.app import container
from goldman.app.config import Config
from goldman.core.errors import GoldmanError
from goldman.core.ports import PlaidGateway

items_app = typer.Typer(help='Plaid Items: webhooks.', no_args_is_help=True)

FIRE_CODES = ('SYNC_UPDATES_AVAILABLE', 'DEFAULT_UPDATE')
"""`TRANSACTIONS` webhook codes `fire-webhook` accepts."""


def _config(ctx: typer.Context) -> Config:
    from goldman.app.cli import load_or_exit

    return load_or_exit(ctx)


def _fail(message: str) -> typer.Exit:
    typer.echo(f'error: {message}', err=True)
    return typer.Exit(1)


def _name(entry: TokenEntry) -> str:
    return f'{entry.institution_name or "Item"} ({entry.item_id})'


def _entries(config: Config, item_ids: list[str] | None) -> list[TokenEntry]:
    """The Items in the configured environment, or just `item_ids` (each must exist)."""
    store = container.build_token_store(config, os.environ)
    environment = config.plaid.environment
    try:
        entries = store.items(environment)
    except GoldmanError as e:
        raise _fail(str(e)) from None
    if item_ids is None:
        return entries
    by_id = {e.item_id: e for e in entries}
    unknown = [i for i in item_ids if i not in by_id]
    if unknown:
        raise _fail(f'No {environment} Item {", ".join(unknown)} (see goldman link list)')
    return [by_id[i] for i in dict.fromkeys(item_ids)]


def _gateway(config: Config) -> PlaidGateway:
    try:
        return container.build_plaid_gateway(config, os.environ)
    except GoldmanError as e:
        raise _fail(str(e)) from None


@items_app.command('set-webhook')
def set_webhook(
    ctx: typer.Context,
    item: Annotated[
        list[str] | None,
        typer.Option('--item', help='An Item to update (repeatable).'),
    ] = None,
    all_items: Annotated[
        bool,
        typer.Option('--all', help='Update every Item in the configured environment.'),
    ] = False,
) -> None:
    """Send Items' webhooks to plaid.webhook_url (the relay)."""
    if bool(item) == all_items:
        raise _fail('Give --item ID (one or more) or --all')
    config = _config(ctx)
    url = config.plaid.webhook_url
    if not url:
        raise _fail('plaid.webhook_url is not set in the config file')
    entries = _entries(config, item if item else None)
    if not entries:
        typer.echo(f'No {config.plaid.environment} Items are linked. Run goldman link.')
        return
    gateway = _gateway(config)
    updated = 0
    for entry in entries:
        try:
            gateway.update_webhook(entry.access_token, url)
        except GoldmanError as e:
            typer.echo(f'error: {_name(entry)}: {e}', err=True)
            continue
        updated += 1
        typer.echo(f'{_name(entry)}: webhook set')
    noun = 'Item' if updated == 1 else 'Items'
    typer.echo(f'Updated webhook for {updated} {noun} to {url}')
    if updated < len(entries):
        raise typer.Exit(1)


@items_app.command('fire-webhook')
def fire_webhook(
    ctx: typer.Context,
    item_id: Annotated[str, typer.Argument(help='A sandbox Item.')],
    code: Annotated[
        str,
        typer.Option(
            '--code',
            help=f'The TRANSACTIONS webhook code ({", ".join(FIRE_CODES)}).',
        ),
    ] = 'SYNC_UPDATES_AVAILABLE',
) -> None:
    """Sandbox only: make Plaid send an Item a TRANSACTIONS webhook."""
    config = _config(ctx)
    if config.plaid.environment != 'sandbox':
        raise _fail('fire-webhook works only with plaid.environment = "sandbox"')
    if code not in FIRE_CODES:
        raise _fail(f'--code must be one of {", ".join(FIRE_CODES)}')
    [entry] = _entries(config, [item_id])
    try:
        _gateway(config).sandbox_fire_webhook(entry.access_token, code)
    except GoldmanError as e:
        raise _fail(str(e)) from None
    typer.echo(f'Plaid fired TRANSACTIONS/{code} for {_name(entry)}')
