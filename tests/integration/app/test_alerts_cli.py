from datetime import UTC, date, datetime
from pathlib import Path

import pytest
from typer.testing import CliRunner

from goldman.adapters.sqlite import open_database
from goldman.app import container
from goldman.app.cli import app
from goldman.core.errors import NotifierError
from goldman.core.models import (
    Budget,
    Classification,
    ClassificationSource,
    TransactionId,
)
from goldman.core.money import Money
from goldman.core.periods import PeriodKind
from tests import builders
from tests.fakes.clock import FixedClock
from tests.fakes.notifier import FakeNotifier
from tests.helpers import CLEARED_ENV, add_category

runner = CliRunner()
NOW = datetime(2026, 11, 22, 12, 0, tzinfo=UTC)


@pytest.fixture(autouse=True)
def clock(monkeypatch) -> FixedClock:
    fixed = FixedClock(NOW)
    monkeypatch.setattr(container, 'build_clock', lambda config: fixed)
    return fixed


@pytest.fixture
def notifier(monkeypatch) -> FakeNotifier:
    fake = FakeNotifier()
    monkeypatch.setattr(container, 'build_notifier', lambda config, environ=None: fake)
    return fake


@pytest.fixture
def env(tmp_path) -> dict[str, str | None]:
    home = tmp_path / 'home'
    home.mkdir()
    return (
        {'HOME': str(home), 'TZ': 'UTC'}
        | dict.fromkeys(CLEARED_ENV)
        | {'GOLDMAN_DATABASE': str(tmp_path / 'g.db')}
    )


@pytest.fixture
def db(env):
    """The sandbox database: groceries with a $100 monthly budget and $85 spent in
    two charges, dining with no budget, and an unclassified $10 charge."""
    path = Path(env['GOLDMAN_DATABASE'])
    sandbox = path.with_name(f'{path.stem}-sandbox{path.suffix}')
    container.migrate_database(sandbox)
    database = open_database(sandbox)
    with database.unit_of_work() as uow:
        uow.items.upsert(builders.item())
        uow.accounts.upsert(builders.account())
        groceries, groceries_txn = add_category(uow, 'groceries')
        add_category(uow, 'dining')
        uow.budgets.add_version(
            Budget(
                groceries.category_id, PeriodKind.MONTH, Money(10000), date(2026, 1, 1)
            )
        )
        for txn_id, spend in (('g1', '40.00'), ('g2', '45.00')):
            uow.transactions.upsert(builders.transaction(txn_id, spend=spend))
            uow.classifications.add(
                Classification(
                    TransactionId(txn_id),
                    groceries_txn.transaction_category_id,
                    ClassificationSource.RULE,
                    builders.T0,
                )
            )
        uow.transactions.upsert(
            builders.transaction('u1', spend='10.00', merchant_name='Mystery')
        )
        uow.commit()
    return database


def run(env, *args: str):
    return runner.invoke(app, list(args), env=env)


def ok(env, *args: str) -> str:
    result = run(env, *args)
    assert result.exit_code == 0, result.output
    return result.stdout


class TestAlertsCheck:
    def test_sends_the_due_alert(self, env, db, notifier):
        output = ok(env, 'alerts', 'check')

        assert output == 'Sent 1 alert:\n  groceries at 85% of $100 (2026-11)\n'
        assert [n.subject for n in notifier.sent] == [
            'groceries at 85% of $100 (2026-11)'
        ]

    def test_second_run_sends_nothing(self, env, db, notifier):
        ok(env, 'alerts', 'check')

        output = ok(env, 'alerts', 'check')

        assert output == 'No new alerts\n'
        assert len(notifier.sent) == 1

    def test_dry_run_lists_and_sends_nothing(self, env, db, notifier):
        output = ok(env, 'alerts', 'check', '--dry-run')

        assert output == 'Would send 1 alert:\n  groceries at 85% of $100 (2026-11)\n'
        assert notifier.sent == []
        assert ok(env, 'alerts', 'check').startswith('Sent 1 alert')

    def test_unconfigured_email_warns_and_exits_1(self, env, db):
        result = run(env, 'alerts', 'check')

        assert result.exit_code == 1
        assert 'warning: 1 alert not sent' in result.stderr
        assert 'SMTP_PASSWORD' in result.stderr

    def test_send_failure_exits_1_and_retries_later(self, env, db, notifier, clock):
        notifier.fail_with = NotifierError('bridge down')

        result = run(env, 'alerts', 'check')

        assert result.exit_code == 1
        assert 'error: 1 alert not sent: bridge down' in result.stderr
        notifier.fail_with = None
        assert ok(env, 'alerts', 'check') == 'No new alerts\n'


class TestAlertsList:
    def test_lists_every_logged_threshold(self, env, db, notifier):
        with db.unit_of_work() as uow:
            uow.transactions.upsert(builders.transaction('g3', spend='300.00'))
            uow.commit()
        ok(env, 'alerts', 'check')

        output = ok(env, 'alerts', 'list')

        lines = output.splitlines()
        assert lines[0].split() == [
            'WHEN',
            'STATUS',
            'KIND',
            'CATEGORY',
            'THRESHOLD',
            'PERIOD',
            'TRANSACTION',
        ]
        assert [line.split()[3:7] for line in lines[1:3]] == [
            ['budget_threshold', 'groceries', '80%', '2026-11-01'],
            ['budget_threshold', 'groceries', '50%', '2026-11-01'],
        ]
        assert lines[3].split()[3:] == ['single_charge', 'Trader', "Joe's", '$300.00']

    def test_empty_log_says_so(self, env, db):
        assert ok(env, 'alerts', 'list') == 'No alerts\n'

    def test_since_leaves_out_older_alerts(self, env, db, notifier):
        ok(env, 'alerts', 'check')

        assert ok(env, 'alerts', 'list', '--since', '2026-11-23') == 'No alerts\n'

    def test_bad_since_exits_2(self, env, db):
        assert run(env, 'alerts', 'list', '--since', 'soon').exit_code == 2


class TestAlertsTest:
    def test_sends_a_sample_without_logging_it(self, env, db, notifier):
        output = ok(env, 'alerts', 'test')

        assert output.startswith('Sent a sample alert to')
        assert notifier.sent[0].subject.endswith('[test]')
        assert ok(env, 'alerts', 'list') == 'No alerts\n'


class TestCategorizeAlerts:
    def test_recategorizing_into_a_budget_alerts(self, env, db, notifier):
        ok(env, 'alerts', 'check')
        with db.unit_of_work() as uow:
            uow.transactions.upsert(builders.transaction('u2', spend='20.00'))
            uow.commit()

        output = ok(env, 'categorize', 'u2', 'groceries')

        assert output == (
            'u2 -> groceries\nSent 1 alert:\n  groceries at 105% of $100 (2026-11)\n'
        )

    def test_recategorizing_below_a_new_threshold_sends_nothing(self, env, db, notifier):
        ok(env, 'alerts', 'check')

        output = ok(env, 'categorize', 'u1', 'groceries')

        assert output == 'u1 -> groceries\n'
        assert len(notifier.sent) == 1

    def test_recategorizing_without_email_still_succeeds(self, env, db):
        result = run(env, 'categorize', 'u1', 'groceries')

        assert result.exit_code == 0
        assert 'not sent' in result.stderr
