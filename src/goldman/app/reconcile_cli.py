"""`goldman reconcile`: link order lines to the charges that paid for them.

`goldman link` already means linking a bank through Plaid, so the manual commands
are `goldman reconcile link` and `goldman reconcile unlink`.
"""

from datetime import date
from typing import Annotated

import typer

from goldman.app import container
from goldman.core.errors import GoldmanError
from goldman.core.models import LinkMethod, TransactionId, TransactionLink
from goldman.core.money import Money
from goldman.core.reconcile import ReconcileResult, reconcile_database

reconcile_app = typer.Typer(
    help='Link order lines to the card charges that paid for them, so each purchase '
    'counts once.',
    invoke_without_command=True,
)


def _config(ctx: typer.Context):
    from goldman.app.cli import load_or_exit

    return load_or_exit(ctx)


def _fail(message: str) -> typer.Exit:
    typer.echo(f'error: {message}', err=True)
    return typer.Exit(1)


def _plural(count: int, noun: str) -> str:
    return f'{count} {noun}' if count == 1 else f'{count} {noun}s'


def _count(result: ReconcileResult, source: str) -> tuple[int, Money]:
    claims = [c for c in result.unmatched_claims if c.source == source]
    return len(claims), Money(sum(abs(c.total.cents) for c in claims))


def describe_reconcile(result: ReconcileResult) -> str:
    """One summary line, then one for PayPal payments that nothing funds."""
    orders, _ = _count(result, 'amazon')
    amazon_charges = [u for u in result.unmatched_charges if u.source == 'amazon']
    parts = [
        f'{_plural(len(result.linked), "purchase")} linked '
        f'({result.linked_dollars.format()})',
        f'{len(result.ambiguous)} ambiguous',
        f'{_plural(orders, "order shipment")} without a charge',
        f'{_plural(len(amazon_charges), "Amazon-looking charge")} without an order',
    ]
    line = 'Reconciled: ' + ', '.join(parts)
    if result.dropped_stale:
        line += f'; {result.dropped_stale} stale links dropped'
    paypal, dollars = _count(result, 'paypal')
    if paypal:
        line += (
            f'\n{_plural(paypal, "PayPal payment")} ({dollars.format()}) have no '
            'charge on a card or bank account; they are the only record of that '
            'spend and stay counted'
        )
    return line


def _verbose(result: ReconcileResult) -> list[str]:
    lines = []
    for a in result.ambiguous:
        ids = ', '.join(a.candidate_ids)
        lines.append(
            f'ambiguous  {a.claim.on}  {a.claim.total.format()}  '
            f'{a.claim.key}  candidates: {ids}'
        )
    for c in result.unmatched_claims:
        if c.source == 'amazon':
            lines.append(f'no charge  {c.on}  {c.total.format()}  {c.key}')
    for u in result.unmatched_charges:
        what = 'no order  ' if u.source == 'amazon' else 'no PayPal '
        lines.append(f'{what} {u.on}  {u.amount.format()}  {u.transaction_id}')
    for settlement_id in result.stale_manual:
        lines.append(f'manual link no longer adds up: {settlement_id}')
    return lines


@reconcile_app.callback()
def reconcile(
    ctx: typer.Context,
    dry_run: Annotated[
        bool, typer.Option('--dry-run', help='Report what would link; write nothing.')
    ] = False,
    since: Annotated[
        str | None,
        typer.Option('--since', metavar='YYYY-MM-DD', help='Only order dates from here.'),
    ] = None,
    verbose: Annotated[
        bool,
        typer.Option('--verbose', help='List the ambiguous and unmatched rows.'),
    ] = False,
) -> None:
    """Link every order shipment to the card charge with exactly its total.

    Only exact totals link, on the card the order was paid with. Anything else is
    left counted and listed with --verbose. Safe to run any time.
    """
    if ctx.invoked_subcommand is not None:
        return
    try:
        start = None if since is None else date.fromisoformat(since)
    except ValueError:
        raise typer.BadParameter(
            f'{since!r} is not a date; use YYYY-MM-DD', param_hint='--since'
        ) from None
    config = _config(ctx)
    try:
        db = container.build_database(config)
        result = reconcile_database(
            db, container.build_clock(config), since=start, dry_run=dry_run
        )
    except GoldmanError as e:
        raise _fail(str(e)) from None
    typer.echo(describe_reconcile(result))
    if verbose:
        for line in _verbose(result):
            typer.echo(line)
    if dry_run:
        typer.echo('Dry run: nothing was written.')


@reconcile_app.command('link')
def link(
    ctx: typer.Context,
    detail_id: Annotated[str, typer.Argument(help='The order line or refund id.')],
    settlement_id: Annotated[str, typer.Argument(help='The card or bank charge id.')],
) -> None:
    """Say by hand that a charge paid for an order line. The charge stops counting."""
    config = _config(ctx)
    try:
        db = container.build_database(config)
        clock = container.build_clock(config)
        with db.unit_of_work() as uow:
            for tid in (detail_id, settlement_id):
                if uow.transactions.get(TransactionId(tid)) is None:
                    raise _fail(f'No transaction {tid}')
            uow.links.add(
                TransactionLink(
                    TransactionId(detail_id),
                    TransactionId(settlement_id),
                    LinkMethod.MANUAL,
                    clock.now(),
                )
            )
            uow.commit()
    except ValueError as e:
        raise _fail(str(e)) from None
    except GoldmanError as e:
        raise _fail(str(e)) from None
    typer.echo(f'Linked {detail_id} to {settlement_id}')


@reconcile_app.command('unlink')
def unlink(
    ctx: typer.Context,
    detail_id: Annotated[str, typer.Argument(help='The order line or refund id.')],
) -> None:
    """Undo a link. The charge counts again. An automatic link that you undo is
    remembered, and reconcile never makes that pair again; linking it by hand
    forgets that."""
    config = _config(ctx)
    try:
        db = container.build_database(config)
        with db.unit_of_work() as uow:
            existing = uow.links.for_detail(TransactionId(detail_id))
            removed = uow.links.remove(TransactionId(detail_id))
            if existing is not None and existing.method is LinkMethod.AUTO:
                uow.links.reject(
                    existing.detail_id,
                    existing.settlement_id,
                    container.build_clock(config).now(),
                )
            uow.commit()
    except GoldmanError as e:
        raise _fail(str(e)) from None
    if not removed:
        raise _fail(f'{detail_id} has no link')
    typer.echo(f'Unlinked {detail_id}')
