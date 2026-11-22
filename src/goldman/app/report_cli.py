"""`goldman report` and `goldman email test`."""

import os
import sys
from datetime import date
from pathlib import Path
from typing import Annotated

import typer

from goldman.app import container
from goldman.core.errors import GoldmanError
from goldman.core.models import SentLogKey
from goldman.core.notifications import SendOutcome, force_send, send_once
from goldman.core.periods import Period, period_containing
from goldman.core.ports import Notification
from goldman.core.reports import REPORT_KINDS, build_report, due_report

email_app = typer.Typer(help='Check the email setup.', no_args_is_help=True)


def _fail(error: GoldmanError | str) -> typer.Exit:
    typer.echo(f'error: {error}', err=True)
    return typer.Exit(1)


def _period(
    kind_name: str, period_of: date | None, today: date, week_start: int
) -> Period:
    kind = REPORT_KINDS[kind_name]
    if period_of is not None:
        return period_containing(kind, period_of, week_start)
    return due_report(kind, today, week_start)


def report(
    ctx: typer.Context,
    kind: Annotated[
        str, typer.Argument(help='daily, weekly, monthly, quarterly, or annual.')
    ],
    period_of: Annotated[
        str | None,
        typer.Option(
            '--period-of',
            metavar='DATE',
            help='Report the period containing DATE (YYYY-MM-DD) instead of the one '
            'that just ended.',
        ),
    ] = None,
    dry_run: Annotated[
        bool,
        typer.Option(
            '--dry-run',
            help='Write the HTML report instead of sending it. Sends nothing.',
        ),
    ] = False,
    out: Annotated[
        Path | None,
        typer.Option('--out', metavar='FILE', help='With --dry-run, write HTML to FILE.'),
    ] = None,
    force: Annotated[
        bool, typer.Option('--force', help='Send even if this report was already sent.')
    ] = False,
) -> None:
    """Email the report for the period that just ended, once per period."""
    from goldman.adapters.email import render_report
    from goldman.app.cli import load_or_exit

    if kind not in REPORT_KINDS:
        raise _fail(f'Unknown report "{kind}"; choose from {", ".join(REPORT_KINDS)}')
    if out is not None and not dry_run:
        raise _fail('--out only works with --dry-run')
    if dry_run and force:
        raise _fail('--dry-run and --force cannot be used together')
    try:
        day = date.fromisoformat(period_of) if period_of else None
    except ValueError:
        raise _fail(
            f'--period-of needs a date like 2026-11-21, not "{period_of}"'
        ) from None

    config = load_or_exit(ctx)
    try:
        database = container.build_database(config)
        clock = container.build_clock(config)
        period = _period(kind, day, clock.today(), config.week_start)
        notification = render_report(build_report(period, database))
        if dry_run:
            _write(notification, out)
            return
        if force and sys.stdin.isatty():
            typer.confirm(f'Send the {kind} report for {period.label} again?', abort=True)
        notifier = container.build_notifier(config, os.environ)
        if force:
            force_send(database.unit_of_work, notifier, notification, clock)
            outcome = SendOutcome.SENT
        else:
            outcome = send_once(database.unit_of_work, notifier, notification, clock)
    except GoldmanError as e:
        raise _fail(e) from None

    label = f'{kind.capitalize()} report for {period.label}'
    match outcome:
        case SendOutcome.SENT:
            typer.echo(f'Sent {kind} report for {period.label}')
        case SendOutcome.ALREADY_SENT:
            typer.echo(f'{label} already sent; skipping')
        case SendOutcome.IN_PROGRESS:
            typer.echo(f'{label} is already being sent; skipping')


def _write(notification: Notification, out: Path | None) -> None:
    if out is None:
        typer.echo(notification.html, nl=False)
        return
    out.write_text(notification.html, encoding='utf-8')
    typer.echo(f'Wrote {out}', err=True)


@email_app.command('test')
def email_test(ctx: typer.Context) -> None:
    """Send a one-line test email to the configured address."""
    from goldman.app.cli import load_or_exit

    config = load_or_exit(ctx)
    try:
        notifier = container.build_notifier(config, os.environ)
        clock = container.build_clock(config)
        notifier.send(
            Notification(
                'Goldman test email',
                'This is a test email from goldman. Email is working.',
                '<p>This is a test email from goldman. Email is working.</p>',
                SentLogKey('email-test', clock.today()),
            )
        )
    except GoldmanError as e:
        raise _fail(e) from None
    typer.echo(f'Sent a test email to {", ".join(config.email.to)}')
