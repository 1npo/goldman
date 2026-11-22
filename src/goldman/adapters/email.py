"""Email: render reports from templates and send them through SMTP (Proton Bridge).

Bridge serves STARTTLS with a self-signed certificate, so `email.ca_file` points at
the certificate exported from the Bridge app.
"""

import smtplib
import ssl
from collections.abc import Callable
from email.message import EmailMessage
from typing import Any

from jinja2 import Environment, PackageLoader, StrictUndefined, select_autoescape

from goldman.app.config import EmailConfig
from goldman.core.errors import NotifierError
from goldman.core.models import SentLogKey
from goldman.core.money import Money
from goldman.core.ports import Notification
from goldman.core.reports import ReportData
from goldman.core.secrets import Secret

SMTP_TIMEOUT_SECONDS = 30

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
