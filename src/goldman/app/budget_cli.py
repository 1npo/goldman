"""`goldman budget`: budget categories, budgets, and budget status."""

from collections.abc import Callable
from dataclasses import dataclass
from datetime import date
from enum import StrEnum
from typing import Annotated, Any

import typer

from goldman.app import container
from goldman.app.config import Config
from goldman.app.output import print_json, table
from goldman.core import budgets
from goldman.core.clock import Clock
from goldman.core.errors import GoldmanError, InvalidAmountError
from goldman.core.models import Budget
from goldman.core.money import Money
from goldman.core.periods import PeriodKind
from goldman.core.repositories import Database

budget_app = typer.Typer(
    help='Manage budget categories and budgets.', no_args_is_help=True
)
category_app = typer.Typer(
    help='List, add, rename, and archive budget categories.', no_args_is_help=True
)
budget_app.add_typer(category_app, name='category')


class BudgetPeriod(StrEnum):
    WEEK = 'week'
    MONTH = 'month'
    QUARTER = 'quarter'
    YEAR = 'year'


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
    """Run `action` with the app context, turning goldman errors into exit code 1."""
    from goldman.app.cli import fail

    try:
        return action(_context(ctx))
    except GoldmanError as e:
        raise fail(e) from None


# --- Parsing -----------------------------------------------------------------------


def _parse_date(text: str | None, option: str) -> date | None:
    if text is None:
        return None
    try:
        return date.fromisoformat(text)
    except ValueError:
        raise typer.BadParameter(
            f'{text!r} is not a date; use YYYY-MM-DD', param_hint=option
        ) from None


def _parse_amount(text: str, option: str = 'AMOUNT') -> Money:
    try:
        return Money.parse(text)
    except InvalidAmountError as e:
        raise typer.BadParameter(str(e), param_hint=option) from None


def _parse_thresholds(text: str | None) -> tuple[float, ...] | None:
    if text is None:
        return None
    try:
        values = tuple(float(part) for part in text.split(','))
    except ValueError:
        values = ()
    if not values or not all(v > 0 for v in values):
        raise typer.BadParameter(
            f'{text!r} is not a list of positive fractions such as 0.5,0.8,1',
            param_hint='--thresholds',
        )
    return values


# --- Output ------------------------------------------------------------------------


def _percent(fraction: float) -> str:
    return f'{round(fraction * 100)}%'


def _money(m: Money | None) -> str:
    return 'ended' if m is None else m.format()


def _budget_json(name: str, b: Budget) -> dict[str, Any]:
    return {
        'category': name,
        'period': b.period_kind.value,
        'cap_cents': None if b.cap is None else b.cap.cents,
        'effective_from': b.effective_from.isoformat(),
        'thresholds': None if b.thresholds is None else list(b.thresholds),
    }


# --- Commands ----------------------------------------------------------------------


@budget_app.command('init')
def budget_init(
    ctx: typer.Context,
    with_txn_categories: Annotated[
        bool,
        typer.Option(
            '--with-txn-categories',
            help='Also give each budget category a transaction category of its name.',
        ),
    ] = False,
) -> None:
    """Create the default budget categories (safe to run again)."""

    def action(c: Context) -> int:
        with c.db.unit_of_work() as uow:
            created = budgets.init_categories(
                uow, with_transaction_categories=with_txn_categories
            )
            uow.commit()
        return len(created)

    count = _run(ctx, action)
    noun = 'category' if count == 1 else 'categories'
    typer.echo(f'Created {count} {noun}' if count else 'Categories already exist')


@category_app.command('list')
def category_list(
    ctx: typer.Context,
    show_all: Annotated[
        bool, typer.Option('--all', help='Include archived categories.')
    ] = False,
) -> None:
    """List budget categories."""

    def action(c: Context):
        with c.db.unit_of_work() as uow:
            return uow.categories.list(include_archived=show_all)

    categories = _run(ctx, action)
    headers = ['CATEGORY', 'COUNTS TOWARD SPEND']
    if show_all:
        headers.append('ARCHIVED')
    rows = []
    for c in categories:
        row = [c.name, 'yes' if c.counts_toward_spend else 'no']
        if show_all:
            row.append('yes' if c.archived_at else 'no')
        rows.append(row)
    table(headers, rows, right=())


@category_app.command('add')
def category_add(
    ctx: typer.Context,
    name: Annotated[str, typer.Argument(help='Category name.')],
    no_spend: Annotated[
        bool,
        typer.Option('--no-spend', help="Don't count it toward spending (e.g. Income)."),
    ] = False,
    with_txn_category: Annotated[
        bool,
        typer.Option(
            '--with-txn-category',
            help='Also add a transaction category of the same name under it.',
        ),
    ] = False,
) -> None:
    """Add a budget category."""

    def action(c: Context) -> None:
        with c.db.unit_of_work() as uow:
            budgets.add_category(
                uow,
                name,
                counts_toward_spend=not no_spend,
                with_transaction_category=with_txn_category,
            )
            uow.commit()

    _run(ctx, action)
    typer.echo(f'Added category {name.strip()}')


@category_app.command('rename')
def category_rename(
    ctx: typer.Context,
    old: Annotated[str, typer.Argument(help='Current name.')],
    new: Annotated[str, typer.Argument(help='New name.')],
) -> None:
    """Rename a category."""

    def action(c: Context) -> None:
        with c.db.unit_of_work() as uow:
            budgets.rename_category(uow, old, new)
            uow.commit()

    _run(ctx, action)
    typer.echo(f'Renamed {old.strip()} to {new.strip()}')


@category_app.command('archive')
def category_archive(
    ctx: typer.Context,
    name: Annotated[str, typer.Argument(help='Category name.')],
    force: Annotated[
        bool, typer.Option('--force', help='End its budget first, then archive.')
    ] = False,
) -> None:
    """Archive a category (refused while it has a budget, unless --force)."""

    def action(c: Context) -> None:
        with c.db.unit_of_work() as uow:
            budgets.archive_category(
                uow,
                name,
                at=c.clock.now(),
                today=c.clock.today(),
                force=force,
                week_start=c.config.week_start,
            )
            uow.commit()

    _run(ctx, action)
    typer.echo(f'Archived {name.strip()}')


@budget_app.command('set')
def budget_set(
    ctx: typer.Context,
    category: Annotated[str, typer.Argument(help='Category name.')],
    amount: Annotated[str, typer.Argument(help='Cap per period, e.g. 600 or 49.99.')],
    period: Annotated[
        BudgetPeriod, typer.Option('--period', help='Budget period.')
    ] = BudgetPeriod.MONTH,
    effective: Annotated[
        str | None,
        typer.Option(
            '--effective', metavar='YYYY-MM-DD', help='First day the cap applies.'
        ),
    ] = None,
    now: Annotated[
        bool, typer.Option('--now', help='Apply from the start of the current period.')
    ] = False,
    thresholds: Annotated[
        str | None,
        typer.Option(help='Alert fractions, e.g. 0.5,0.8,1 (default: from config).'),
    ] = None,
) -> None:
    """Set a category's budget. By default it starts with the next period."""
    cap = _parse_amount(amount)
    effective_date = _parse_date(effective, '--effective')
    parsed_thresholds = _parse_thresholds(thresholds)
    if effective_date is not None and now:
        raise typer.BadParameter('use either --effective or --now', param_hint='--now')

    def action(c: Context) -> Budget:
        with c.db.unit_of_work() as uow:
            budget = budgets.set_budget(
                uow,
                category,
                PeriodKind(period.value),
                cap,
                today=c.clock.today(),
                effective=effective_date,
                now=now,
                thresholds=parsed_thresholds,
                week_start=c.config.week_start,
            )
            uow.commit()
        return budget

    budget = _run(ctx, action)
    typer.echo(
        f'{category.strip()}: {cap.format()} per {period.value}, '
        f'from {budget.effective_from.isoformat()}'
    )


@budget_app.command('end')
def budget_end(
    ctx: typer.Context,
    category: Annotated[str, typer.Argument(help='Category name.')],
    effective: Annotated[
        str | None,
        typer.Option(
            '--effective', metavar='YYYY-MM-DD', help='First day without the budget.'
        ),
    ] = None,
) -> None:
    """End a category's budget. By default it ends with the current period."""
    effective_date = _parse_date(effective, '--effective')

    def action(c: Context) -> Budget:
        with c.db.unit_of_work() as uow:
            budget = budgets.end_budget(
                uow,
                category,
                today=c.clock.today(),
                effective=effective_date,
                week_start=c.config.week_start,
            )
            uow.commit()
        return budget

    budget = _run(ctx, action)
    typer.echo(f'{category.strip()}: budget ends {budget.effective_from.isoformat()}')


@budget_app.command('list')
def budget_list(
    ctx: typer.Context,
    as_json: Annotated[bool, typer.Option('--json', help='Print JSON.')] = False,
) -> None:
    """List the budgets in effect today."""

    def action(c: Context):
        with c.db.unit_of_work() as uow:
            return budgets.current_budgets(uow, c.clock.today())

    current = _run(ctx, action)
    if as_json:
        print_json([_budget_json(cat.name, b) for cat, b in current])
    elif not current:
        typer.echo('No budgets set')
    else:
        rows = [
            [cat.name, _money(b.cap), b.period_kind.value, b.effective_from.isoformat()]
            for cat, b in current
        ]
        table(['CATEGORY', 'CAP', 'PERIOD', 'EFFECTIVE'], rows, right=(1,))


@budget_app.command('history')
def budget_history(
    ctx: typer.Context,
    category: Annotated[str, typer.Argument(help='Category name.')],
    as_json: Annotated[bool, typer.Option('--json', help='Print JSON.')] = False,
) -> None:
    """Show every version of a category's budget."""

    def action(c: Context):
        with c.db.unit_of_work() as uow:
            return budgets.budget_history(uow, category)

    history = _run(ctx, action)
    if as_json:
        print_json([_budget_json(category.strip(), b) for b in history])
    elif not history:
        typer.echo(f'{category.strip()} has never had a budget')
    else:
        rows = [
            [b.effective_from.isoformat(), _money(b.cap), b.period_kind.value]
            for b in history
        ]
        table(['EFFECTIVE', 'CAP', 'PERIOD'], rows, right=(1,))


@budget_app.command('status')
def budget_status(
    ctx: typer.Context,
    period: Annotated[
        BudgetPeriod, typer.Option('--period', help='Budget period.')
    ] = BudgetPeriod.MONTH,
    on: Annotated[
        str | None,
        typer.Option(
            '--date', metavar='YYYY-MM-DD', help='Any day in the period (default: today).'
        ),
    ] = None,
    as_json: Annotated[bool, typer.Option('--json', help='Print JSON.')] = False,
) -> None:
    """Show cap, spend, and what's left for each budget in a period."""
    day = _parse_date(on, '--date')

    def action(c: Context):
        return budgets.budget_status(
            c.db.analytics(),
            PeriodKind(period.value),
            day or c.clock.today(),
            c.config.week_start,
        )

    statuses = _run(ctx, action)
    if as_json:
        print_json(
            [
                {
                    'category': s.category.name,
                    'cap_cents': s.budget.cap.cents if s.budget.cap else None,
                    'spent_cents': s.spent.cents,
                    'remaining_cents': s.remaining.cents,
                    'fraction': s.fraction,
                }
                for s in statuses
            ]
        )
    elif not statuses:
        typer.echo(f'No {period.value}ly budgets in effect for that period')
    else:
        rows = [
            [
                s.category.name,
                _money(s.budget.cap),
                s.spent.format(),
                s.remaining.format(),
                _percent(s.fraction),
            ]
            for s in statuses
        ]
        table(['CATEGORY', 'CAP', 'SPENT', 'REMAINING', 'USED'], rows, right=(1, 2, 3, 4))
