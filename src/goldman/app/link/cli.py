"""`goldman link` and its subcommands.

Adapters and Flask are imported inside the commands, so `goldman --version` and
other commands don't pay for loading the Plaid SDK.
"""

import os
import socket
import sys
import webbrowser
from pathlib import Path
from typing import Annotated

import typer

from goldman.adapters.token_store import TokenEntry, TokenStore, parse_token_file
from goldman.app import container
from goldman.app.config import Config
from goldman.app.link.service import LinkError, LinkService
from goldman.core.errors import GoldmanError

link_app = typer.Typer(
    help=(
        'Link bank and card accounts through Plaid. With no subcommand, start the Link '
        'page on 127.0.0.1.'
    ),
    invoke_without_command=True,
)


def _config(ctx: typer.Context) -> Config:
    from goldman.app.cli import load_or_exit

    return load_or_exit(ctx)


def _fail(message: str) -> typer.Exit:
    typer.echo(f'error: {message}', err=True)
    return typer.Exit(1)


def _service(config: Config) -> LinkService:
    try:
        gateway = container.build_plaid_gateway(config, os.environ)
    except GoldmanError as e:
        raise _fail(str(e)) from None
    return LinkService(
        gateway,
        container.build_token_store(config, os.environ),
        config.plaid.environment,
        container.build_clock(config),
        sys.stdout,
    )


def _accounts(entry: TokenEntry) -> str:
    if not entry.accounts:
        return '(not recorded)'
    return ', '.join(
        f'{a.name or a.account_id} ({a.mask})' if a.mask else (a.name or a.account_id)
        for a in entry.accounts
    )


def _table(rows: list[list[str]]) -> str:
    widths = [max(len(row[i]) for row in rows) for i in range(len(rows[0]))]
    lines = [
        '  '.join(cell.ljust(width) for cell, width in zip(row, widths, strict=True))
        for row in rows
    ]
    return '\n'.join(line.rstrip() for line in lines)


def _store_entries(store: TokenStore, environment: str) -> list[TokenEntry]:
    try:
        return store.items(environment)
    except GoldmanError as e:
        raise _fail(str(e)) from None


@link_app.callback()
def link(
    ctx: typer.Context,
    open_browser: Annotated[
        bool, typer.Option('--open', help='Open the page in a browser on this machine.')
    ] = False,
) -> None:
    """Start the Link page on 127.0.0.1 (Ctrl-C to stop)."""
    if ctx.invoked_subcommand is not None:
        return
    config = _config(ctx)
    service = _service(config)

    from werkzeug.serving import make_server

    from goldman.app.link.server import create_app

    app = create_app(
        service.gateway, service.store, config, service.clock, terminal=sys.stdout
    )
    port = config.link.port
    try:
        server = make_server('127.0.0.1', port, app, threaded=True)
    except OSError as e:
        raise _fail(f'Cannot listen on 127.0.0.1:{port}: {e.strerror}') from None
    url = f'http://127.0.0.1:{port}/?k={app.config["SESSION_KEY"]}'
    environment = config.plaid.environment.upper()
    typer.echo(f'goldman link ({environment}) on {url}')
    typer.echo(
        f'From another machine: ssh -L {port}:127.0.0.1:{port} {socket.gethostname()}'
        ', then open the URL above.'
    )
    typer.echo('Press Ctrl-C to stop.')
    if open_browser:
        webbrowser.open(url)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        typer.echo('\nStopped.')
    finally:
        server.server_close()


@link_app.command('list')
def link_list(ctx: typer.Context) -> None:
    """List linked Items for the configured Plaid environment (never tokens)."""
    config = _config(ctx)
    store = container.build_token_store(config, os.environ)
    entries = _store_entries(store, config.plaid.environment)
    if not entries:
        typer.echo(f'No {config.plaid.environment} Items are linked. Run goldman link.')
        return
    rows = [['ITEM', 'INSTITUTION', 'ACCOUNTS', 'LINKED']]
    for e in entries:
        linked = e.linked_at.date().isoformat() if e.linked_at else '-'
        rows.append([e.item_id, e.institution_name or '-', _accounts(e), linked])
    typer.echo(_table(rows))


@link_app.command('import')
def link_import(
    ctx: typer.Context,
    path: Annotated[Path, typer.Argument(help='A Plaid Quickstart tokens.json file.')],
    yes: Annotated[
        bool, typer.Option('--yes', '-y', help='Do not ask to confirm.')
    ] = False,
) -> None:
    """Import Items from a Plaid Quickstart tokens.json, so they need no relinking."""
    config = _config(ctx)
    store = container.build_token_store(config, os.environ)
    try:
        incoming = parse_token_file(path.read_text(), str(path))
        existing = store.load().items
    except OSError as e:
        raise _fail(f'Cannot read {path}: {e.strerror}') from None
    except GoldmanError as e:
        raise _fail(str(e)) from None

    new = [e for e in incoming.items.values() if e.item_id not in existing]
    skipped = len(incoming.items) - len(new)
    if skipped:
        typer.echo(f'{skipped} Item(s) already in the {store.location}; skipping them.')
    if not new:
        typer.echo('Nothing to import.')
        return
    rows = [['ITEM', 'ENVIRONMENT', 'INSTITUTION', 'LINKED']]
    for e in new:
        linked = e.linked_at.date().isoformat() if e.linked_at else '-'
        rows.append([e.item_id, e.environment, e.institution_name or '-', linked])
    typer.echo(_table(rows))
    if not yes and not typer.confirm(
        f'Import these {len(new)} Item(s) into the {store.location}?'
    ):
        raise typer.Exit(1)

    try:
        for e in new:
            store.upsert(e)
    except GoldmanError as e:
        raise _fail(str(e)) from None
    typer.echo(f'Imported {len(new)} Item(s).')

    current = [e for e in new if e.environment == config.plaid.environment]
    if not current:
        return
    try:
        gateway = container.build_plaid_gateway(config, os.environ)
    except GoldmanError as e:
        typer.echo(f'Skipped looking up account details: {e}', err=True)
        return
    service = LinkService(
        gateway,
        store,
        config.plaid.environment,
        container.build_clock(config),
        sys.stdout,
    )
    for e in current:
        warnings: list[str] = []
        service.enrich(e, warnings)
        for warning in warnings:
            typer.echo(f'{e.item_id}: {warning}', err=True)


@link_app.command('remove')
def link_remove(
    ctx: typer.Context,
    item_id: Annotated[
        str, typer.Argument(help='The Item to remove (see goldman link list).')
    ],
    yes: Annotated[
        bool, typer.Option('--yes', '-y', help='Do not ask to confirm.')
    ] = False,
) -> None:
    """Remove an Item at Plaid and delete it from token.json."""
    config = _config(ctx)
    service = _service(config)
    try:
        entry = service.entry(item_id)
    except LinkError as e:
        raise _fail(e.message) from None
    name = entry.institution_name or 'this Item'
    if not yes and not typer.confirm(
        f'Remove {name} ({item_id})? It is deleted at Plaid and cannot be undone.'
    ):
        raise typer.Exit(1)
    try:
        service.remove(item_id)
    except LinkError as e:
        raise _fail(e.message) from None
    typer.echo(f'Removed {name} ({item_id}).')


@link_app.command('reset-login')
def link_reset_login(
    ctx: typer.Context,
    item_id: Annotated[str, typer.Argument(help='A sandbox Item.')],
) -> None:
    """Sandbox only: force an Item to need a new login, to try Fix login."""
    config = _config(ctx)
    if config.plaid.environment != 'sandbox':
        raise _fail('reset-login works only with plaid.environment = "sandbox"')
    service = _service(config)
    try:
        service.sandbox_reset_login(item_id)
    except LinkError as e:
        raise _fail(e.message) from None
    typer.echo(f'{item_id} now needs a new login. Use Fix login in goldman link.')
