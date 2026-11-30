"""`goldman import amazon`: load an Amazon order-history export."""

import os
from datetime import date
from pathlib import Path
from typing import Annotated

import typer

from goldman.adapters.amazon_export import read_amazon_export
from goldman.app import container
from goldman.app.reconcile_cli import describe_reconcile
from goldman.core.classification import classify_transactions, review_queue
from goldman.core.errors import GoldmanError
from goldman.core.models import AMAZON_ACCOUNT_ID
from goldman.core.orders import (
    ID_PREFIX,
    ImportResult,
    apply_amazon_export,
    default_since,
    inherit_refund_categories,
)
from goldman.core.reconcile import reconcile_database

import_app = typer.Typer(help='Import data from files.', no_args_is_help=True)


def _config(ctx: typer.Context):
    from goldman.app.cli import load_or_exit

    return load_or_exit(ctx)


def _fail(message: str) -> typer.Exit:
    typer.echo(f'error: {message}', err=True)
    return typer.Exit(1)


def _parse_since(text: str | None) -> date | None:
    if text is None:
        return None
    try:
        return date.fromisoformat(text)
    except ValueError:
        raise typer.BadParameter(
            f'{text!r} is not a date; use YYYY-MM-DD', param_hint='--since'
        ) from None


def _plural(count: int, noun: str) -> str:
    return f'{count} {noun}' if count == 1 else f'{count} {noun}s'


def describe(
    rows_read: int,
    parse_skipped: dict[str, int],
    result: ImportResult,
    since: date | None,
    waiting: int | None,
) -> list[str]:
    """The report lines. `waiting` is None when nothing was classified (dry run)."""
    lines = [
        f'Read {rows_read} rows'
        + (f' (importing orders from {since} on)' if since is not None else ''),
        f'Order lines: {result.added} added, {result.updated} updated, '
        f'{result.unchanged} unchanged',
        f'Refunds: {result.refunds_added} added, {result.refunds_updated} updated, '
        f'{result.refunds_unchanged} unchanged',
    ]
    skipped = dict(parse_skipped)
    for reason, count in result.skipped.items():
        skipped[reason] = skipped.get(reason, 0) + count
    if skipped:
        detail = ', '.join(f'{n} {reason}' for reason, n in sorted(skipped.items()))
        lines.append(f'Skipped {sum(skipped.values())}: {detail}')
    if waiting is not None:
        lines.append(f'{_plural(waiting, "transaction")} waiting for classification')
    return lines


@import_app.command('amazon')
def import_amazon(
    ctx: typer.Context,
    export: Annotated[
        Path, typer.Argument(metavar='ZIP', help='The "Your Orders.zip" Amazon export.')
    ],
    since: Annotated[
        str | None,
        typer.Option(
            '--since',
            metavar='YYYY-MM-DD',
            help='Skip orders before this day (default: the oldest transaction '
            'goldman has from anywhere else).',
        ),
    ] = None,
    all_history: Annotated[
        bool, typer.Option('--all', help='Import every order, however old.')
    ] = False,
    dry_run: Annotated[
        bool, typer.Option('--dry-run', help='Report what would change; write nothing.')
    ] = False,
) -> None:
    """Import an Amazon order-history export, one transaction per order line.

    Safe to run on every new export: unchanged lines are left alone and orders that
    have since shipped are updated.
    """
    if all_history and since is not None:
        raise _fail('Give --since or --all, not both')
    start = _parse_since(since)
    config = _config(ctx)
    try:
        parsed = read_amazon_export(export)
        db = container.build_database(config)
        clock = container.build_clock(config)
        with db.unit_of_work() as uow:
            if not all_history and start is None:
                start = default_since(uow)
            result = apply_amazon_export(
                uow, list(parsed.lines), list(parsed.refunds), clock, start
            )
            if not dry_run:
                uow.commit()
        waiting = None
        reconciled = None
        if not dry_run:
            reconciled = reconcile_database(db, clock)
            classifier = container.build_classifier(config, os.environ)
            refund_prefix = f'{ID_PREFIX}refund:'
            line_ids_ = [t for t in result.changed_ids if not t.startswith(refund_prefix)]
            refund_ids_ = [t for t in result.changed_ids if t.startswith(refund_prefix)]
            classify_transactions(
                db, line_ids_, classifier, clock, config.classification.min_confidence
            )
            with db.unit_of_work() as uow:
                inherit_refund_categories(uow, refund_ids_, clock)
                uow.commit()
            classify_transactions(
                db, refund_ids_, classifier, clock, config.classification.min_confidence
            )
            with db.unit_of_work() as uow:
                waiting = sum(
                    1
                    for q in review_queue(uow)
                    if q.transaction.account_id == AMAZON_ACCOUNT_ID
                )
    except GoldmanError as e:
        raise _fail(str(e)) from None
    for line in describe(parsed.rows_read, dict(parsed.skipped), result, start, waiting):
        typer.echo(line)
    if reconciled is not None:
        typer.echo(describe_reconcile(reconciled))
    if dry_run:
        typer.echo('Dry run: nothing was written.')
