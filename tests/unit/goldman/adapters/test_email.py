import smtplib
from dataclasses import replace
from datetime import date
from pathlib import Path

import pytest

from goldman.adapters import email as email_adapter
from goldman.adapters.email import (
    SmtpNotifier,
    item_status_key,
    render_alert,
    render_item_status,
    render_report,
)
from goldman.app.config import EmailConfig
from goldman.core.alerts import ChargeAlert, ThresholdAlert
from goldman.core.errors import NotifierError
from goldman.core.models import Budget, Category, ItemStatus, SentLogKey
from goldman.core.money import Money
from goldman.core.periods import PeriodKind, period_containing
from goldman.core.ports import Notification
from goldman.core.reports import (
    BudgetLine,
    CategoryLine,
    MerchantLine,
    ReportData,
    TransactionLine,
)
from goldman.core.secrets import Secret
from tests import builders

CONFIG = EmailConfig(
    host='bridge.lan',
    port=1025,
    starttls=True,
    ca_file=Path('/certs/bridge.pem'),
    username='me@proton.me',
    sender='goldman@proton.me',
    to=('me@proton.me', 'you@proton.me'),
)
NOTIFICATION = Notification(
    'Hello', 'plain body', '<p>html body</p>', SentLogKey('test', None)
)


def _report(**changes) -> ReportData:
    base = ReportData(
        name='monthly',
        period=period_containing(PeriodKind.MONTH, date(2026, 10, 15)),
        money_in=Money(500000),
        money_out=Money(123456),
        spend=Money(120000),
        previous_spend=Money(100000),
        categories=(
            CategoryLine(
                'Groceries',
                Money(60000),
                12,
                BudgetLine(Money(80000), Money(60000), Money(20000), 0.75),
            ),
            CategoryLine('Dining & drinks', Money(25000), 4, None),
        ),
        merchants=(MerchantLine("Trader Joe's", Money(40000), 8),),
        largest=(
            TransactionLine(
                date(2026, 10, 3), "Trader Joe's", 'Checking', 'Groceries', Money(15000)
            ),
        ),
        budget_period=period_containing(PeriodKind.MONTH, date(2026, 10, 15)),
        review_count=2,
        attention=('Bank Two: login_required',),
    )
    return replace(base, **changes)


class FakeSmtp:
    instances: list['FakeSmtp'] = []

    def __init__(self, host, port, timeout):
        self.host, self.port, self.timeout = host, port, timeout
        self.calls: list[tuple] = []
        self.fail_on: str | None = None
        FakeSmtp.instances.append(self)

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        return False

    def _call(self, name, *args, **kwargs):
        if self.fail_on == name:
            raise smtplib.SMTPAuthenticationError(535, b'bad credentials')
        self.calls.append((name, args, kwargs))

    def starttls(self, context):
        self._call('starttls', context=context)

    def login(self, user, password):
        self._call('login', user, password)

    def send_message(self, message):
        self._call('send_message', message)


@pytest.fixture(autouse=True)
def fake_smtp(monkeypatch):
    FakeSmtp.instances = []
    cafiles = []
    monkeypatch.setattr(
        email_adapter.ssl,
        'create_default_context',
        lambda cafile=None: cafiles.append(cafile) or 'context',
    )
    return cafiles


class TestRenderReport:
    def test_html_matches_snapshot(self, snapshot):
        assert render_report(_report()).html == snapshot

    def test_text_matches_snapshot(self, snapshot):
        assert render_report(_report()).text == snapshot

    def test_daily_text_matches_snapshot(self, snapshot):
        report = _report(
            name='daily',
            period=period_containing(PeriodKind.DAY, date(2026, 10, 20)),
            attention=(),
            review_count=0,
            categories=(),
            merchants=(),
            largest=(),
        )

        assert render_report(report).text == snapshot

    def test_key_is_the_report_kind_and_period_start(self):
        notification = render_report(_report())

        assert notification.key == SentLogKey('report-monthly', date(2026, 10, 1))

    def test_subject_names_the_report_and_period(self):
        assert render_report(_report()).subject == 'Goldman monthly report: 2026-10'

    def test_html_escapes_names(self):
        report = _report(merchants=(MerchantLine('<b>Evil</b>', Money(100), 1),))

        assert '<b>Evil</b>' not in render_report(report).html
        assert '&lt;b&gt;Evil&lt;/b&gt;' in render_report(report).html


NOV = period_containing(PeriodKind.MONTH, date(2026, 11, 20))
GROCERIES = Category('Groceries', category_id=3)


def _threshold_alert(**changes) -> ThresholdAlert:
    base = ThresholdAlert(
        GROCERIES,
        Budget(3, PeriodKind.MONTH, Money(60000), date(2026, 1, 1)),
        NOV,
        Money(49200),
        (0.5, 0.8),
        builders.transaction('txn-9', spend='84.10', pending=True),
    )
    return replace(base, **changes)


def _charge_alert(**changes) -> ChargeAlert:
    base = ChargeAlert(
        builders.transaction('txn-7', spend='312.40', merchant_name='Best Buy'),
        'Plaid Checking',
        None,
        Money(25000),
    )
    return replace(base, **changes)


class TestRenderAlert:
    def test_threshold_text_matches_snapshot(self, snapshot):
        assert render_alert(_threshold_alert()).text == snapshot

    def test_threshold_html_matches_snapshot(self, snapshot):
        assert render_alert(_threshold_alert()).html == snapshot

    def test_charge_text_matches_snapshot(self, snapshot):
        assert render_alert(_charge_alert()).text == snapshot

    def test_threshold_subject_names_category_use_cap_and_period(self):
        subject = render_alert(_threshold_alert()).subject

        assert subject == 'Groceries at 82% of $600 (2026-11)'

    def test_threshold_subject_keeps_cents_of_an_uneven_cap(self):
        alert = _threshold_alert(
            budget=Budget(3, PeriodKind.MONTH, Money(60050), date(2026, 1, 1))
        )

        assert 'of $600.50' in render_alert(alert).subject

    def test_threshold_without_a_transaction_omits_the_latest_charge(self):
        alert = _threshold_alert(transaction=None)

        assert 'Latest charge' not in render_alert(alert).text

    def test_threshold_keys_come_from_the_alert(self):
        alert = _threshold_alert()

        notification = render_alert(alert)

        assert (notification.key, notification.covers) == (alert.key, alert.covers)

    def test_charge_subject_names_amount_and_merchant(self):
        subject = render_alert(_charge_alert()).subject

        assert subject == 'Large charge: $312.40 at Best Buy'

    def test_pending_charge_says_so(self):
        alert = _charge_alert(
            transaction=builders.transaction('txn-7', spend='312.40', pending=True)
        )

        assert render_alert(alert).subject.endswith('(pending)')

    def test_charge_names_its_category(self):
        alert = _charge_alert(category=GROCERIES)

        assert 'Groceries' in render_alert(alert).text

    def test_html_escapes_merchant(self):
        alert = _charge_alert(
            transaction=builders.transaction('t', spend='300', merchant_name='<i>x</i>')
        )

        assert '<i>x</i>' not in render_alert(alert).html


class TestItemStatusKey:
    def test_names_item_status_and_day(self):
        key = item_status_key('item-1', ItemStatus.LOGIN_REQUIRED, date(2026, 11, 22))

        assert key == SentLogKey(
            'item_status', date(2026, 11, 22), None, None, 'item-1:login_required'
        )


class TestRenderItemStatus:
    def test_login_required_text_matches_snapshot(self, snapshot):
        notification = render_item_status(
            'First Platypus Bank',
            'item-1',
            ItemStatus.LOGIN_REQUIRED,
            'ITEM_LOGIN_REQUIRED',
            date(2026, 11, 22),
        )

        assert notification.text == snapshot

    def test_pending_disconnect_subject_says_it_will_disconnect(self):
        notification = render_item_status(
            'Chase',
            'item-1',
            ItemStatus.PENDING_DISCONNECT,
            'PENDING_EXPIRATION',
            date(2026, 11, 22),
        )

        assert notification.subject == 'Chase will disconnect soon'
        assert notification.key == item_status_key(
            'item-1', ItemStatus.PENDING_DISCONNECT, date(2026, 11, 22)
        )

    def test_ok_status_raises_value_error(self):
        with pytest.raises(ValueError):
            render_item_status('Chase', 'i', ItemStatus.OK, None, date(2026, 11, 22))

    def test_html_escapes_the_bank_name(self):
        notification = render_item_status(
            '<b>Bank</b>', 'i', ItemStatus.LOGIN_REQUIRED, None, date(2026, 11, 22)
        )

        assert '<b>Bank</b>' not in notification.html


class TestSmtpNotifier:
    def test_sends_over_starttls_with_login_and_both_parts(self, fake_smtp):
        notifier = SmtpNotifier(CONFIG, Secret('hunter2-secret'), FakeSmtp)

        notifier.send(NOTIFICATION)

        smtp = FakeSmtp.instances[0]
        assert (smtp.host, smtp.port, smtp.timeout) == ('bridge.lan', 1025, 30)
        assert [c[0] for c in smtp.calls] == ['starttls', 'login', 'send_message']
        assert smtp.calls[1][1] == ('me@proton.me', 'hunter2-secret')
        message = smtp.calls[2][1][0]
        assert message['Subject'] == 'Hello'
        assert message['From'] == 'goldman@proton.me'
        assert message['To'] == 'me@proton.me, you@proton.me'
        assert message.get_body(('plain',)).get_content().strip() == 'plain body'
        assert message.get_body(('html',)).get_content().strip() == '<p>html body</p>'

    def test_trusts_the_configured_ca_file(self, fake_smtp):
        SmtpNotifier(CONFIG, Secret('hunter2-secret'), FakeSmtp).send(NOTIFICATION)

        assert fake_smtp == ['/certs/bridge.pem']

    def test_skips_starttls_when_disabled(self):
        config = replace(CONFIG, starttls=False)

        SmtpNotifier(config, Secret('hunter2-secret'), FakeSmtp).send(NOTIFICATION)

        assert [c[0] for c in FakeSmtp.instances[0].calls] == ['login', 'send_message']

    def test_login_failure_raises_notifier_error_without_the_password(self):
        def factory(host, port, timeout):
            smtp = FakeSmtp(host, port, timeout)
            smtp.fail_on = 'login'
            return smtp

        notifier = SmtpNotifier(CONFIG, Secret('hunter2-secret'), factory)

        with pytest.raises(NotifierError) as error:
            notifier.send(NOTIFICATION)

        assert 'hunter2-secret' not in str(error.value)

    def test_connection_failure_raises_notifier_error(self):
        def factory(host, port, timeout):
            raise ConnectionRefusedError('nope')

        notifier = SmtpNotifier(CONFIG, Secret('hunter2-secret'), factory)

        with pytest.raises(NotifierError, match='bridge.lan'):
            notifier.send(NOTIFICATION)

    def test_unconfigured_email_raises_notifier_error(self):
        with pytest.raises(NotifierError, match='host'):
            SmtpNotifier(EmailConfig(), Secret('hunter2-secret'), FakeSmtp)


class TestSmtpNotifierCheck:
    def notifier(self, fail_on=None):
        def factory(host, port, timeout):
            smtp = FakeSmtp(host, port, timeout)
            smtp.fail_on = fail_on
            return smtp

        return SmtpNotifier(CONFIG, Secret('pw'), smtp_factory=factory)

    def test_logs_in_without_sending(self):
        self.notifier().check()

        [smtp] = FakeSmtp.instances
        assert [c[0] for c in smtp.calls] == ['starttls', 'login']

    def test_refused_login_raises_notifier_error(self):
        with pytest.raises(NotifierError, match='Could not reach bridge.lan'):
            self.notifier(fail_on='login').check()
