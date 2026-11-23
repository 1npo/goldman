"""`goldman alerts`, and `check_alerts`, which sync and recategorizing commands call."""

import os
from dataclasses import replace
from datetime import date, datetime, time
from enum import Enum
from typing import Annotated

import typer

from goldman.app import container
from goldman.app.config import Config
from goldman.app.output import table
from goldman.core.alerts import (
    ALERT_KINDS,
    ThresholdAlert,
    evaluate_alerts,
    send_alerts,
    unsent,
)
from goldman.core.clock import Clock
from goldman.core.errors import GoldmanError
from goldman.core.models import Budget, Category, SentLogEntry, SentLogKey, TransactionId
from goldman.core.money import Money
from goldman.core.periods import PeriodKind, period_containing
from goldman.core.repositories import Database, UnitOfWork

alerts_app = typer.Typer(help='Budget and large-charge alerts.', no_args_is_help=True)


class AlertCheck(Enum):
    OK = 'ok'
    """Nothing to send, or everything sent (or, with dry run, listed)."""
    NOT_CONFIGURED = 'not configured'
    """Alerts are due but email isn't set up; they wait for a later run."""
    FAILED = 'failed'
    """Sending failed part way; the rest wait for a later run."""


def _plural(n: int) -> str:
    return f'{n} alert' if n == 1 else f'{n} alerts'


def check_alerts(
    config: Config,
    db: Database,
    clock: Clock,
    *,
    dry_run: bool = False,
    quiet: bool = False,
) -> AlertCheck:
    """Evaluate alerts now and send the ones not sent yet, printing what happened.

    `quiet` leaves out the "No new alerts" line. Builds the notifier only when
    there is something to send, so commands work without email until then.
    Raises `GoldmanError` if the database can't be read.
    """
    from goldman.adapters.email import render_alert

    settings = config.alerts
    due = unsent(
        db,
        evaluate_alerts(
            db,
            clock.today(),
            thresholds=settings.thresholds,
            single_charge_over=settings.single_charge_over,
            category_limits=settings.category_limits,
            week_start=config.week_start,
        ),
        clock.now(),
    )
    if not due:
        if not quiet:
            typer.echo('No new alerts')
        return AlertCheck.OK
    if dry_run:
        typer.echo(f'Would send {_plural(len(due))}:')
        for alert in due:
            typer.echo(f'  {render_alert(alert).subject}')
        return AlertCheck.OK
    try:
        notifier = container.build_notifier(config, os.environ)
    except GoldmanError as e:
        typer.echo(f'warning: {_plural(len(due))} not sent: {e}', err=True)
        return AlertCheck.NOT_CONFIGURED
    run = send_alerts(db, notifier, due, render_alert, clock)
    if run.sent:
        typer.echo(f'Sent {_plural(len(run.sent))}:')
        for alert in run.sent:
            typer.echo(f'  {render_alert(alert).subject}')
    if run.error is not None:
        typer.echo(
            f'error: {_plural(run.not_sent)} not sent: {run.error}; '
            'the next sync or goldman alerts check retries',
            err=True,
        )
        return AlertCheck.FAILED
    return AlertCheck.OK


def _fail(error: GoldmanError | str) -> typer.Exit:
    typer.echo(f'error: {error}', err=True)
    return typer.Exit(1)


@alerts_app.command('check')
def check(
    ctx: typer.Context,
    dry_run: Annotated[
        bool,
        typer.Option('--dry-run', help='List the alerts that would be sent; send none.'),
    ] = False,
) -> None:
    """Send any budget or large-charge alert that is due and not sent yet."""
    from goldman.app.cli import load_or_exit

    config = load_or_exit(ctx)
    try:
        db = container.build_database(config)
        result = check_alerts(config, db, container.build_clock(config), dry_run=dry_run)
    except GoldmanError as e:
        raise _fail(e) from None
    if result is not AlertCheck.OK:
        raise typer.Exit(1)


def _since(text: str | None, config: Config) -> datetime | None:
    if text is None:
        return None
    try:
        day = date.fromisoformat(text)
    except ValueError:
        raise typer.BadParameter(
            f'{text!r} is not a date; use YYYY-MM-DD', param_hint='--since'
        ) from None
    return datetime.combine(day, time(), config.zone)


def _subject(uow: UnitOfWork, key: SentLogKey) -> str:
    if key.subject_id is None:
        return ''
    lineage = uow.transactions.by_lineage(TransactionId(key.subject_id))
    if not lineage:
        return key.subject_id
    txn = lineage[-1]
    return f'{txn.merchant_name or txn.name} {txn.spend.format()}'


def _row(uow: UnitOfWork, entry: SentLogEntry, config: Config) -> list[str]:
    key = entry.key
    category = None if key.category_id is None else uow.categories.get(key.category_id)
    return [
        entry.claimed_at.astimezone(config.zone).strftime('%Y-%m-%d %H:%M'),
        entry.status.value,
        key.kind,
        '' if category is None else category.name,
        '' if key.threshold is None else f'{round(key.threshold * 100)}%',
        '' if key.period_start is None else key.period_start.isoformat(),
        _subject(uow, key),
    ]


@alerts_app.command('list')
def list_alerts(
    ctx: typer.Context,
    since: Annotated[
        str | None,
        typer.Option('--since', metavar='YYYY-MM-DD', help='Only alerts from this day.'),
    ] = None,
) -> None:
    """List alerts goldman has sent (or is sending), oldest first."""
    from goldman.app.cli import load_or_exit

    config = load_or_exit(ctx)
    start = _since(since, config)
    try:
        db = container.build_database(config)
        with db.unit_of_work() as uow:
            rows = [
                _row(uow, e, config)
                for e in uow.sent_log.list(start)
                if e.key.kind in ALERT_KINDS
            ]
    except GoldmanError as e:
        raise _fail(e) from None
    if not rows:
        typer.echo('No alerts')
        return
    table(
        ['WHEN', 'STATUS', 'KIND', 'CATEGORY', 'THRESHOLD', 'PERIOD', 'TRANSACTION'],
        rows,
    )


def _sample(today: date) -> ThresholdAlert:
    period = period_containing(PeriodKind.MONTH, today)
    return ThresholdAlert(
        Category('Groceries (sample)'),
        Budget(0, PeriodKind.MONTH, Money(60000), period.start),
        period,
        Money(49200),
        (0.5, 0.8),
    )


@alerts_app.command('test')
def test(ctx: typer.Context) -> None:
    """Send a sample budget alert, to see how alerts look. Not logged."""
    from goldman.adapters.email import render_alert
    from goldman.app.cli import load_or_exit

    config = load_or_exit(ctx)
    try:
        notifier = container.build_notifier(config, os.environ)
        today = container.build_clock(config).today()
        alert = render_alert(_sample(today))
        notifier.send(
            replace(
                alert,
                subject=f'{alert.subject} [test]',
                key=SentLogKey('alert-test', today),
                covers=(),
            )
        )
    except GoldmanError as e:
        raise _fail(e) from None
    typer.echo(f'Sent a sample alert to {", ".join(config.email.to)}')
