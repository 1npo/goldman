"""`goldman accounts`: every account goldman has stored, one per line."""

import typer

from goldman.app import container
from goldman.app.config import Config
from goldman.app.output import table
from goldman.core.errors import GoldmanError


def _config(ctx: typer.Context) -> Config:
    from goldman.app.cli import load_or_exit

    return load_or_exit(ctx)


def accounts(ctx: typer.Context) -> None:
    """List accounts with their ids, institution, and last four digits."""
    config = _config(ctx)
    try:
        db = container.build_database(config)
        with db.unit_of_work() as uow:
            institutions = {i.item_id: i.institution_name for i in uow.items.list()}
            found = uow.accounts.list()
    except GoldmanError as e:
        typer.echo(f'error: {e}', err=True)
        raise typer.Exit(1) from None
    if not found:
        typer.echo('No accounts. Run goldman sync.')
        return
    table(
        ['ACCOUNT ID', 'INSTITUTION', 'NAME', 'MASK', 'TYPE', 'ITEM'],
        [
            [
                a.account_id,
                institutions.get(a.item_id) or '-',
                a.name,
                a.mask or '-',
                a.subtype or a.type,
                a.item_id,
            ]
            for a in found
        ],
    )
