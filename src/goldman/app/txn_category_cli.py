"""`goldman txn-category`: the transaction categories the classifier and rules choose
from, and which budget category each one counts toward."""

from collections.abc import Callable
from dataclasses import dataclass
from typing import Annotated

import typer

from goldman.app import container
from goldman.app.config import Config
from goldman.app.output import table
from goldman.core import transaction_categories as tcats
from goldman.core.clock import Clock
from goldman.core.errors import GoldmanError
from goldman.core.repositories import Database

txn_category_app = typer.Typer(
    help='Manage transaction categories and which budget category each belongs to.',
    no_args_is_help=True,
)


@dataclass(frozen=True, slots=True)
class Context:
    config: Config
    db: Database
    clock: Clock


def _context(ctx: typer.Context) -> Context:
    from goldman.app.cli import fail, load_or_exit

    config = load_or_exit(ctx)
    try:
        db = container.build_database(config)
    except GoldmanError as e:
        raise fail(e) from None
    return Context(config, db, container.build_clock(config))


def _run[T](ctx: typer.Context, action: Callable[[Context], T]) -> T:
    from goldman.app.cli import fail

    try:
        return action(_context(ctx))
    except GoldmanError as e:
        raise fail(e) from None


def _check_alerts(c: Context) -> None:
    """Moving a transaction category changes what a budget has spent; alert now, not
    next sync. Problems are printed but don't fail the command."""
    from goldman.app.alerts_cli import check_alerts

    check_alerts(c.config, c.db, c.clock, quiet=True)


@txn_category_app.command('list')
def txn_category_list(
    ctx: typer.Context,
    show_all: Annotated[
        bool, typer.Option('--all', help='Include archived transaction categories.')
    ] = False,
) -> None:
    """List transaction categories with their budget category."""

    def action(c: Context):
        with c.db.unit_of_work() as uow:
            budget = {
                b.category_id: b.name for b in uow.categories.list(include_archived=True)
            }
            return [
                (t, budget.get(t.budget_category_id, '?'))
                for t in uow.transaction_categories.list(include_archived=show_all)
            ]

    found = _run(ctx, action)
    if not found:
        typer.echo('No transaction categories (run goldman budget init)')
        return
    headers = ['TRANSACTION CATEGORY', 'BUDGET CATEGORY', 'DESCRIPTION']
    if show_all:
        headers.append('ARCHIVED')
    rows = []
    for t, budget_name in found:
        row = [t.name, budget_name, t.description or '']
        if show_all:
            row.append('yes' if t.archived_at else 'no')
        rows.append(row)
    table(headers, rows)


@txn_category_app.command('add')
def txn_category_add(
    ctx: typer.Context,
    name: Annotated[str, typer.Argument(help='Transaction category name.')],
    budget: Annotated[
        str, typer.Argument(help='Budget category its spend counts toward.')
    ],
    description: Annotated[
        str | None,
        typer.Option('--description', help='What belongs here; the classifier reads it.'),
    ] = None,
) -> None:
    """Add a transaction category, e.g. `utility-electric utilities`."""

    def action(c: Context) -> None:
        with c.db.unit_of_work() as uow:
            tcats.add_transaction_category(uow, name, budget, description=description)
            uow.commit()

    _run(ctx, action)
    typer.echo(f'Added transaction category {name.strip()} under {budget.strip()}')


@txn_category_app.command('rename')
def txn_category_rename(
    ctx: typer.Context,
    old: Annotated[str, typer.Argument(help='Current name.')],
    new: Annotated[str, typer.Argument(help='New name.')],
) -> None:
    """Rename a transaction category."""

    def action(c: Context) -> None:
        with c.db.unit_of_work() as uow:
            tcats.rename_transaction_category(uow, old, new)
            uow.commit()

    _run(ctx, action)
    typer.echo(f'Renamed {old.strip()} to {new.strip()}')


@txn_category_app.command('assign')
def txn_category_assign(
    ctx: typer.Context,
    name: Annotated[str, typer.Argument(help='Transaction category name.')],
    budget: Annotated[str, typer.Argument(help='Budget category to move it to.')],
) -> None:
    """Move a transaction category to another budget category. Its past transactions
    move with it."""

    def action(c: Context) -> None:
        with c.db.unit_of_work() as uow:
            tcats.assign_transaction_category(uow, name, budget)
            uow.commit()
        _check_alerts(c)

    _run(ctx, action)
    typer.echo(f'{name.strip()} now counts toward {budget.strip()}')


@txn_category_app.command('describe')
def txn_category_describe(
    ctx: typer.Context,
    name: Annotated[str, typer.Argument(help='Transaction category name.')],
    description: Annotated[
        str, typer.Argument(help='What belongs here (empty to clear).')
    ] = '',
) -> None:
    """Set the hint the classifier reads for a transaction category."""

    def action(c: Context) -> None:
        with c.db.unit_of_work() as uow:
            tcats.describe_transaction_category(uow, name, description)
            uow.commit()

    _run(ctx, action)
    typer.echo(f'Updated {name.strip()}')


@txn_category_app.command('archive')
def txn_category_archive(
    ctx: typer.Context,
    name: Annotated[str, typer.Argument(help='Transaction category name.')],
) -> None:
    """Archive a transaction category: no new transactions go to it. Refused while a
    rule uses it."""

    def action(c: Context) -> None:
        with c.db.unit_of_work() as uow:
            tcats.archive_transaction_category(uow, name, at=c.clock.now())
            uow.commit()

    _run(ctx, action)
    typer.echo(f'Archived {name.strip()}')
