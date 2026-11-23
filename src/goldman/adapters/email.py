"""Email: render reports from templates and send them through SMTP (Proton Bridge).

Bridge serves STARTTLS with a self-signed certificate, so `email.ca_file` points at
the certificate exported from the Bridge app.
"""

import smtplib
import ssl
from collections.abc import Callable
from datetime import date
from email.message import EmailMessage
from typing import Any

from jinja2 import Environment, PackageLoader, StrictUndefined, select_autoescape

from goldman.app.config import EmailConfig
from goldman.core.alerts import ChargeAlert, ThresholdAlert
from goldman.core.errors import NotifierError
from goldman.core.models import ItemStatus, SentLogKey, Transaction
from goldman.core.money import Money
from goldman.core.ports import Notification
from goldman.core.reports import REPORT_KINDS, ReportData
from goldman.core.secrets import Secret

SMTP_TIMEOUT_SECONDS = 30
_PERIOD_NAMES = {kind: name for name, kind in REPORT_KINDS.items()}
"""`PeriodKind.MONTH` → `'monthly'`, and so on."""

SmtpFactory = Callable[..., smtplib.SMTP]


def _money(value: Money) -> str:
    return value.format()


def _signed_money(value: Money) -> str:
    return ('+' if value.cents > 0 else '') + value.format()


def _percent(fraction: float) -> str:
    return f'{round(fraction * 100)}%'


def _environment() -> Environment:
    env = Environment(
        loader=PackageLoader('goldman', 'templates/email'),
        autoescape=select_autoescape(['html.j2']),
        undefined=StrictUndefined,
        trim_blocks=True,
        lstrip_blocks=True,
        keep_trailing_newline=True,
    )
    env.filters.update(
        money=_money,
        signed_money=_signed_money,
        percent=_percent,
        ljust=lambda s, n: str(s).ljust(n),
        rjust=lambda s, n: str(s).rjust(n),
    )
    return env


def _period_text(report: ReportData) -> str:
    p = report.period
    last = p.end.fromordinal(p.end.toordinal() - 1)
    if p.days == 1:
        return f'{p.start:%A, %B} {p.start.day}, {p.start.year}'
    return f'{p.label}: {p.start.isoformat()} to {last.isoformat()}'


def _budget_note(report: ReportData) -> str:
    period = report.budget_period
    if period is None:
        return ''
    if period != report.period and report.period.days < period.days:
        return f'Budgets are month to date ({period.label}).'
    return ''


def report_key(report: ReportData) -> SentLogKey:
    return SentLogKey(f'report-{report.name}', report.period.start)


def render_report(report: ReportData) -> Notification:
    """The email for `report`: a plain-text part and an HTML part."""
    env = _environment()
    context: dict[str, Any] = {
        'report': report,
        'title': report.title,
        'period_text': _period_text(report),
        'budget_note': _budget_note(report),
    }
    return Notification(
        subject=report.title,
        text=env.get_template('report.txt.j2').render(context),
        html=env.get_template('report.html.j2').render(context),
        key=report_key(report),
    )


def _short_money(value: Money) -> str:
    """`$600` for whole amounts, `$612.40` otherwise."""
    text = value.format()
    return text.removesuffix('.00')


def _charge_line(txn: Transaction) -> str:
    pending = ' (pending)' if txn.pending else ''
    return (
        f'{txn.period_date.isoformat()}  {txn.merchant_name or txn.name}  '
        f'{txn.spend.format()}{pending}'
    )


def _threshold_context(alert: ThresholdAlert) -> dict[str, Any]:
    name = alert.category.name
    period = alert.period
    kind = _PERIOD_NAMES[period.kind]
    used = _percent(alert.fraction)
    rows = [
        ('Spent', alert.spent.format()),
        ('Budget', f'{alert.cap.format()} {kind} ({period.label})'),
        ('Remaining', alert.remaining.format()),
        ('Thresholds', ', '.join(_percent(t) for t in alert.crossed) + ' reached'),
    ]
    if alert.transaction is not None:
        rows.append(('Latest charge', _charge_line(alert.transaction)))
    return {
        'title': f'{name} at {used} of {_short_money(alert.cap)} ({period.label})',
        'headline': (
            f'{name} has used {used} of its {kind} budget of {alert.cap.format()} '
            f'for {period.label}.'
        ),
        'rows': rows,
        'note': 'Pending charges are included and can still change.',
    }


def _charge_context(alert: ChargeAlert) -> dict[str, Any]:
    txn = alert.transaction
    merchant = txn.merchant_name or txn.name
    pending = ' (pending)' if txn.pending else ''
    category = alert.category.name if alert.category else 'Not categorized yet'
    rows = [
        ('Amount', txn.spend.format() + pending),
        ('Merchant', merchant),
        ('Date', txn.period_date.isoformat()),
        ('Account', alert.account_name),
        ('Category', category),
    ]
    return {
        'title': f'Large charge: {txn.spend.format()} at {merchant}{pending}',
        'headline': (
            f'A charge of {txn.spend.format()} at {merchant} is over your '
            f'{alert.limit.format()} single-charge limit.'
        ),
        'rows': rows,
        'note': 'You get one alert per charge, even after a pending charge posts.',
    }


def render_alert(alert: ThresholdAlert | ChargeAlert) -> Notification:
    """The email for one alert. Its key and covered keys come from the alert."""
    env = _environment()
    if isinstance(alert, ThresholdAlert):
        context = _threshold_context(alert)
    else:
        context = _charge_context(alert)
    return Notification(
        subject=context['title'],
        text=env.get_template('alert.txt.j2').render(context),
        html=env.get_template('alert.html.j2').render(context),
        key=alert.key,
        covers=alert.covers,
    )


ITEM_STATUS_KIND = 'item_status'
_FIX_LOGIN = (
    'Run goldman link, open the page it prints, and choose Fix login for this bank.'
)


def item_status_key(item_id: str, status: ItemStatus, day: date) -> SentLogKey:
    """One email per Item, status, and day the status was reported."""
    return SentLogKey(ITEM_STATUS_KIND, day, None, None, f'{item_id}:{status.value}')


def render_item_status(
    label: str, item_id: str, status: ItemStatus, error_code: str | None, day: date
) -> Notification:
    """The email saying an Item needs attention (a new login, or renewed consent)."""
    if status is ItemStatus.LOGIN_REQUIRED:
        title = f'{label} needs you to log in again'
        headline = (
            f'Plaid can no longer reach {label}: the bank wants you to log in again. '
            'goldman gets no new transactions from it until you do.'
        )
    elif status is ItemStatus.PENDING_DISCONNECT:
        title = f'{label} will disconnect soon'
        headline = (
            f'Plaid says the connection to {label} will stop working soon, usually '
            'because its consent expires. Renew it to keep transactions arriving.'
        )
    else:
        raise ValueError(f'No email for Item status {status.value!r}')
    context = {
        'title': title,
        'headline': headline,
        'rows': [('Bank', label), ('Item', item_id), ('Plaid code', error_code or '')],
        'note': _FIX_LOGIN,
    }
    env = _environment()
    return Notification(
        subject=title,
        text=env.get_template('alert.txt.j2').render(context),
        html=env.get_template('alert.html.j2').render(context),
        key=item_status_key(item_id, status, day),
    )


class SmtpNotifier:
    """Sends mail through an SMTP server with STARTTLS and a login."""

    def __init__(
        self,
        config: EmailConfig,
        password: Secret,
        smtp_factory: SmtpFactory = smtplib.SMTP,
    ):
        missing = [
            name
            for name, value in (
                ('host', config.host),
                ('username', config.username),
                ('from', config.sender),
                ('to', config.to),
            )
            if not value
        ]
        if missing:
            raise NotifierError(
                f'Email is not configured: set {", ".join(missing)} under [email] '
                'in config.toml'
            )
        self._config = config
        self._password = password
        self._smtp_factory = smtp_factory

    def _context(self) -> ssl.SSLContext:
        ca_file = self._config.ca_file
        return ssl.create_default_context(cafile=str(ca_file) if ca_file else None)

    def check(self) -> None:
        """Connect, start TLS, and log in without sending anything.
        Raises `NotifierError` if the server can't be reached or refuses the login."""
        config = self._config
        try:
            with self._smtp_factory(
                config.host, config.port, timeout=SMTP_TIMEOUT_SECONDS
            ) as smtp:
                if config.starttls:
                    smtp.starttls(context=self._context())
                smtp.login(config.username, self._password.reveal())
        except (smtplib.SMTPException, OSError) as e:
            raise NotifierError(f'Could not reach {config.host}: {e}') from e

    def send(self, notification: Notification) -> None:
        config = self._config
        message = _message(config, notification)
        try:
            with self._smtp_factory(
                config.host, config.port, timeout=SMTP_TIMEOUT_SECONDS
            ) as smtp:
                if config.starttls:
                    smtp.starttls(context=self._context())
                smtp.login(config.username, self._password.reveal())
                smtp.send_message(message)
        except (smtplib.SMTPException, OSError) as e:
            raise NotifierError(f'Could not send email via {config.host}: {e}') from e


def _message(config: EmailConfig, notification: Notification) -> EmailMessage:
    message = EmailMessage()
    message['Subject'] = notification.subject
    message['From'] = config.sender
    message['To'] = ', '.join(config.to)
    message.set_content(notification.text)
    message.add_alternative(notification.html, subtype='html')
    return message
