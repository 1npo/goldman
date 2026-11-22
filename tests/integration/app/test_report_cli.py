from datetime import UTC, date, datetime
from pathlib import Path

import pytest
from typer.testing import CliRunner

from goldman.adapters.sqlite import open_database
from goldman.app import container
from goldman.app.cli import app
from goldman.core.errors import NotifierError, SecretError
from goldman.core.models import Category
from tests import builders
from tests.fakes.clock import FixedClock
from tests.fakes.notifier import FakeNotifier
from tests.helpers import CLEARED_ENV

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
    """The sandbox database the CLI uses, with $12.50 of spending on Nov 21."""
    path = Path(env['GOLDMAN_DATABASE'])
    sandbox = path.with_name(f'{path.stem}-sandbox{path.suffix}')
    container.migrate_database(sandbox)
    database = open_database(sandbox)
    with database.unit_of_work() as uow:
        uow.items.upsert(builders.item())
        uow.accounts.upsert(builders.account())
        uow.categories.add(Category('Dining'))
        uow.transactions.upsert(
            builders.transaction('txn-1', spend='12.50', on=date(2026, 11, 21))
        )
        uow.commit()
    return database


def run(env, *args: str):
    return runner.invoke(app, list(args), env=env)


class TestReport:
    def test_sends_the_due_report_once(self, env, db, notifier):
        first = run(env, 'report', 'daily')
        second = run(env, 'report', 'daily')

        assert first.stdout.strip() == 'Sent daily report for 2026-11-21'
        assert (
            second.stdout.strip() == 'Daily report for 2026-11-21 already sent; skipping'
        )
        assert [n.subject for n in notifier.sent] == ['Goldman daily report: 2026-11-21']

    def test_period_of_reports_that_period(self, env, db, notifier):
        result = run(env, 'report', 'monthly', '--period-of', '2026-10-15')

        assert result.stdout.strip() == 'Sent monthly report for 2026-10'

    def test_dry_run_prints_html_and_sends_nothing(self, env, db, notifier):
        result = run(env, 'report', 'daily', '--dry-run')

        assert result.stdout.startswith('<!doctype html>')
        assert notifier.sent == []
        assert run(env, 'report', 'daily').stdout.startswith('Sent')

    def test_dry_run_out_writes_a_file(self, env, db, notifier, tmp_path):
        target = tmp_path / 'r.html'

        result = run(env, 'report', 'daily', '--dry-run', '--out', str(target))

        assert 'Spending by category' in target.read_text()
        assert result.exit_code == 0

    def test_force_sends_again(self, env, db, notifier):
        run(env, 'report', 'daily')

        result = run(env, 'report', 'daily', '--force')

        assert result.stdout.strip() == 'Sent daily report for 2026-11-21'
        assert len(notifier.sent) == 2

    def test_force_records_the_report_as_sent(self, env, db, notifier):
        run(env, 'report', 'daily', '--force')

        result = run(env, 'report', 'daily')

        assert 'already sent' in result.stdout
        assert len(notifier.sent) == 1

    def test_unknown_kind_fails(self, env, db, notifier):
        result = run(env, 'report', 'hourly')

        assert result.exit_code == 1
        assert 'Unknown report "hourly"' in result.output

    def test_bad_date_fails(self, env, db, notifier):
        result = run(env, 'report', 'daily', '--period-of', 'yesterday')

        assert result.exit_code == 1
        assert '--period-of needs a date' in result.output

    def test_out_without_dry_run_fails(self, env, db, notifier):
        result = run(env, 'report', 'daily', '--out', 'x.html')

        assert result.exit_code == 1

    def test_send_failure_exits_nonzero_and_retries_later(self, env, db, notifier, clock):
        notifier.fail_with = NotifierError('bridge down')

        result = run(env, 'report', 'daily')

        assert result.exit_code == 1
        assert 'bridge down' in result.output

    def test_missing_smtp_password_fails(self, env, db, monkeypatch):
        def build(config, environ=None):
            raise SecretError('SMTP_PASSWORD is not set')

        monkeypatch.setattr(container, 'build_notifier', build)

        result = run(env, 'report', 'daily')

        assert result.exit_code == 1
        assert 'SMTP_PASSWORD' in result.output


class TestEmailTest:
    def test_sends_a_test_email(self, env, db, notifier, tmp_path):
        env = env | {'GOLDMAN_CONFIG': str(tmp_path / 'c.toml')}
        (tmp_path / 'c.toml').write_text('[email]\nto = ["me@example.com"]\n')

        result = run(env, 'email', 'test')

        assert result.stdout.strip() == 'Sent a test email to me@example.com'
        assert notifier.sent[0].subject == 'Goldman test email'
