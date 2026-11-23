"""`goldman recurring`: the subscriptions and other repeating charges Plaid detects."""

import os
from typing import Annotated

import typer

from goldman.app import container
from goldman.app.config import Config
from goldman.app.output import print_json, table
from goldman.core.errors import GoldmanError, PlaidError
from goldman.core.money import Money
from goldman.core.ports import RecurringStream
from goldman.core.recurring import monthly_amount, monthly_total, select

FREQUENCIES = {
    'WEEKLY': 'weekly',
    'BIWEEKLY': 'every 2 weeks',
    'SEMI_MONTHLY': 'twice a month',
    'MONTHLY': 'monthly',
    'ANNUALLY': 'yearly',
}


def _config(ctx: typer.Context) -> Config:
    from goldman.app.cli import load_or_exit

    return load_or_exit(ctx)


def _fail(message: str) -> typer.Exit:
    typer.echo(f'error: {message}', err=True)
    return typer.Exit(1)


def _fetch(config: Config) -> tuple[list[RecurringStream], dict[str, str], bool]:
    """Every Item's streams, the account names, and whether any Item failed.
    Errors for one Item are printed and the others still run."""
    try:
        entries = container.build_token_store(config, os.environ).items(
            config.plaid.environment
        )
        gateway = container.build_plaid_gateway(config, os.environ)
        db = container.build_database(config)
        with db.unit_of_work() as uow:
            accounts = {a.account_id: a for a in uow.accounts.list()}
    except GoldmanError as e:
        raise _fail(str(e)) from None
    names = {a.account_id: a.name for a in accounts.values()}
    streams: list[RecurringStream] = []
    failed = False
    for entry in entries:
        ids = [a.account_id for a in accounts.values() if a.item_id == entry.item_id]
        if not ids:
            continue
        try:
            streams += gateway.recurring_transactions(entry.access_token, ids)
        except PlaidError as e:
            label = entry.institution_name or entry.item_id
            typer.echo(f'error: {label}: {e}', err=True)
            failed = True
    return streams, names, failed


def _row(s: RecurringStream, names: dict[str, str]) -> list[str]:
    monthly = monthly_amount(s)
    return [
        s.name,
        names.get(s.account_id, s.account_id),
        FREQUENCIES.get(s.frequency, 'unknown'),
        s.average_amount.format(),
        '' if monthly is None else monthly.format(),
        s.last_date.isoformat(),
        '' if s.predicted_next_date is None else s.predicted_next_date.isoformat(),
    ]


def _json(s: RecurringStream, names: dict[str, str]) -> dict[str, object]:
    monthly = monthly_amount(s)
    return {
        'name': s.name,
        'account': names.get(s.account_id, s.account_id),
        'frequency': s.frequency,
        'average_amount': str(s.average_amount.to_decimal()),
        'monthly_amount': None if monthly is None else str(monthly.to_decimal()),
        'last_amount': str(s.last_amount.to_decimal()),
        'first_date': s.first_date.isoformat(),
        'last_date': s.last_date.isoformat(),
        'next_date': None
        if s.predicted_next_date is None
        else s.predicted_next_date.isoformat(),
        'active': s.is_active,
        'status': s.status,
    }


def recurring(
    ctx: typer.Context,
    inflows: Annotated[
        bool, typer.Option('--inflows', help='Show repeating deposits, not charges.')
    ] = False,
    include_ended: Annotated[
        bool,
        typer.Option('--all', help='Include streams Plaid thinks have stopped.'),
    ] = False,
    json_output: Annotated[
        bool, typer.Option('--json', help='Print JSON instead of a table.')
    ] = False,
) -> None:
    """List repeating charges (subscriptions, bills) found by Plaid, largest first.

    Asks Plaid on every run (nothing is stored). Needs a linked Item with about
    180 days of history.
    """
    config = _config(ctx)
    streams, names, failed = _fetch(config)
    chosen = select(streams, inflows=inflows, include_ended=include_ended)
    if json_output:
        print_json([_json(s, names) for s in chosen])
    elif not chosen:
        typer.echo('No repeating deposits' if inflows else 'No repeating charges')
    else:
        table(
            ['NAME', 'ACCOUNT', 'EVERY', 'AMOUNT', 'PER MONTH', 'LAST', 'NEXT'],
            [_row(s, names) for s in chosen],
            right=(3, 4),
        )
        total = monthly_total(chosen)
        label = 'deposits' if inflows else 'charges'
        typer.echo(f'\n{len(chosen)} {label}, about {_format_total(total)} a month')
    if failed:
        raise typer.Exit(1)


def _format_total(total: Money) -> str:
    return abs(total).format()
