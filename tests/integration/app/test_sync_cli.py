from datetime import UTC, date, datetime
from pathlib import Path

import pytest
from typer.testing import CliRunner

from goldman.adapters.sqlite import open_database
from goldman.adapters.token_store import TokenEntry, TokenStore
from goldman.app import container
from goldman.app.cli import app
from goldman.core.errors import (
    ItemLoginRequiredError,
    NotifierError,
    PlaidError,
    SecretError,
)
from goldman.core.models import (
    Budget,
    Category,
    Classification,
    ClassificationSource,
    ItemId,
    ItemStatus,
    TransactionId,
)
from goldman.core.money import Money
from goldman.core.periods import PeriodKind
from goldman.core.secrets import Secret
from tests.builders import account_info, plaid_txn, sync_page
from tests.fakes.clock import FixedClock
from tests.fakes.notifier import FakeNotifier
from tests.fakes.plaid import FakeItem, FakePlaidGateway, fake_access_token
from tests.fakes.token_backend import fake_token_store
from tests.helpers import CLEARED_ENV, plain

runner = CliRunner()
NOW = datetime(2026, 11, 22, 12, 0, tzinfo=UTC)
TOKEN_1 = fake_access_token(1)
TOKEN_2 = fake_access_token(2)


@pytest.fixture
def store(tmp_path, monkeypatch) -> TokenStore:
    fake = fake_token_store(tmp_path)
    monkeypatch.setattr(container, 'build_token_store', lambda config, environ: fake)
    return fake


@pytest.fixture
def gateway(monkeypatch) -> FakePlaidGateway:
    fake = FakePlaidGateway()
    monkeypatch.setattr(container, 'build_plaid_gateway', lambda config, environ: fake)
    return fake


@pytest.fixture(autouse=True)
def clock(monkeypatch) -> FixedClock:
    fixed = FixedClock(NOW)
    monkeypatch.setattr(container, 'build_clock', lambda config: fixed)
    return fixed


@pytest.fixture
def config_file(tmp_path):
    path = tmp_path / 'config.toml'
    path.write_text('')
    return path


@pytest.fixture
def env(tmp_path, store, config_file) -> dict[str, str | None]:
    home = tmp_path / 'home'
    home.mkdir()
    return (
        {'HOME': str(home), 'TZ': 'UTC'}
        | dict.fromkeys(CLEARED_ENV)
        | {'GOLDMAN_CONFIG': str(config_file), 'GOLDMAN_DATABASE': str(tmp_path / 'g.db')}
    )


def link(store: TokenStore, item_id: str, token: str, name: str, **changes) -> None:
    fields = {
        'item_id': item_id,
        'access_token': Secret(token),
        'environment': 'sandbox',
        'institution_id': 'ins_109508',
        'institution_name': name,
    }
    store.upsert(TokenEntry(**(fields | changes)))


def run(env, *args: str):
    return runner.invoke(app, list(args), env=env)


def ok(env, *args: str) -> str:
    result = run(env, *args)
    assert result.exit_code == 0, result.output
    return result.stdout


def database(env):
    """The sandbox database the CLI uses (`GOLDMAN_DATABASE` names production)."""
    path = Path(env['GOLDMAN_DATABASE'])
    return open_database(path.with_name(f'{path.stem}-sandbox{path.suffix}'))


class TestSync:
    def test_prints_a_summary_line_per_item(self, env, store, gateway):
        link(store, 'item-1', TOKEN_1, 'First Platypus Bank')
        link(store, 'item-2', TOKEN_2, 'Ally Bank')
        gateway.script_pages(
            TOKEN_1,
            [sync_page(added=(plaid_txn('a'), plaid_txn('b')), removed=('gone',))],
        )
        gateway.script_pages(
            TOKEN_2,
            [
                sync_page(
                    accounts=(account_info('acct-2'),), added=(plaid_txn('c', 'acct-2'),)
                )
            ],
        )

        output = ok(env, 'sync')

        assert output == 'First Platypus Bank: +2 ~0 -0\nAlly Bank: +1 ~0 -0\n'

    def test_second_run_is_idempotent(self, env, store, gateway):
        link(store, 'item-1', TOKEN_1, 'First Platypus Bank')
        gateway.script_pages(TOKEN_1, [sync_page(added=(plaid_txn('a'),))])
        ok(env, 'sync')
        gateway.script_pages(TOKEN_1, [sync_page()], start='cursor-1')

        output = ok(env, 'sync')

        assert output == 'First Platypus Bank: +0 ~0 -0\n'

    def test_only_items_of_the_configured_environment_are_synced(
        self, env, store, gateway
    ):
        link(store, 'item-1', TOKEN_1, 'First Platypus Bank')
        link(store, 'item-prod', TOKEN_2, 'Ally Bank', environment='production')
        gateway.script_pages(TOKEN_1, [sync_page()])

        output = ok(env, 'sync')

        assert output == 'First Platypus Bank: +0 ~0 -0\n'
        assert [c['access_token'] for c in gateway.called('sync_transactions')] == [
            TOKEN_1
        ]

    def test_item_option_syncs_just_that_item(self, env, store, gateway):
        link(store, 'item-1', TOKEN_1, 'First Platypus Bank')
        link(store, 'item-2', TOKEN_2, 'Ally Bank')
        gateway.script_pages(TOKEN_2, [sync_page()])

        output = ok(env, 'sync', '--item', 'item-2')

        assert output == 'Ally Bank: +0 ~0 -0\n'

    def test_unknown_item_exits_1(self, env, store, gateway):
        link(store, 'item-1', TOKEN_1, 'First Platypus Bank')

        result = run(env, 'sync', '--item', 'item-x')

        assert result.exit_code == 1
        assert 'No linked Item item-x in the sandbox environment' in result.stderr

    def test_no_linked_items_says_how_to_link(self, env, gateway):
        result = run(env, 'sync')

        assert result.exit_code == 0
        assert 'No linked Items for the sandbox environment' in result.stdout
        assert 'goldman link' in result.stdout

    def test_login_required_is_reported_recorded_and_exits_1(self, env, store, gateway):
        link(store, 'item-1', TOKEN_1, 'First Platypus Bank')
        link(store, 'item-2', TOKEN_2, 'Ally Bank')
        gateway.script_sync(TOKEN_1, None, ItemLoginRequiredError('log in again'))
        gateway.script_pages(TOKEN_2, [sync_page()])

        result = run(env, 'sync')

        assert result.exit_code == 1
        assert result.stdout == (
            'First Platypus Bank: needs a new login; run goldman link and choose'
            ' Fix login\nAlly Bank: +0 ~0 -0\n'
        )
        with database(env).unit_of_work() as uow:
            assert uow.items.get(ItemId('item-1')).status is ItemStatus.LOGIN_REQUIRED

    def test_other_errors_are_reported_and_exit_1(self, env, store, gateway):
        link(store, 'item-1', TOKEN_1, 'First Platypus Bank')
        gateway.script_sync(
            TOKEN_1, None, PlaidError('Plaid transactions/sync failed (ITEM_NOT_FOUND)')
        )

        result = run(env, 'sync')

        assert result.exit_code == 1
        assert result.stdout == (
            'First Platypus Bank: failed: Plaid transactions/sync failed'
            ' (ITEM_NOT_FOUND)\n'
        )

    def test_missing_plaid_secret_exits_1(self, env, store, monkeypatch):
        link(store, 'item-1', TOKEN_1, 'First Platypus Bank')

        def unset(config, environ):
            raise SecretError('plaid-secret is not set (env PLAID_SECRET)')

        monkeypatch.setattr(container, 'build_plaid_gateway', unset)

        result = run(env, 'sync')

        assert result.exit_code == 1
        assert 'PLAID_SECRET' in result.stderr

    def test_refresh_is_refused_unless_enabled(self, env, store, gateway):
        link(store, 'item-1', TOKEN_1, 'First Platypus Bank')

        result = run(env, 'sync', '--refresh')

        assert result.exit_code == 1
        assert 'plaid.refresh_enabled' in plain(result.stderr)
        assert gateway.calls == []

    def test_refresh_when_enabled_asks_plaid_first(
        self, env, store, gateway, config_file
    ):
        config_file.write_text('[plaid]\nrefresh_enabled = true\n')
        link(store, 'item-1', TOKEN_1, 'First Platypus Bank')
        gateway.add_item(TOKEN_1, FakeItem('item-1'))
        gateway.script_pages(TOKEN_1, [sync_page()])

        output = ok(env, 'sync', '--refresh')

        assert [name for name, _ in gateway.calls] == [
            'refresh_transactions',
            'sync_transactions',
            'get_accounts',
        ]
        assert output == 'First Platypus Bank: +0 ~0 -0\n'

    def test_failed_refresh_is_reported_and_sync_still_runs(
        self, env, store, gateway, config_file
    ):
        config_file.write_text('[plaid]\nrefresh_enabled = true\n')
        link(store, 'item-1', TOKEN_1, 'First Platypus Bank')
        gateway.failures['refresh_transactions'] = PlaidError(
            'Plaid transactions/refresh failed (PRODUCTS_NOT_SUPPORTED)'
        )
        gateway.script_pages(TOKEN_1, [sync_page()])

        result = run(env, 'sync', '--refresh')

        assert result.exit_code == 1
        assert 'refresh failed' in result.stderr
        assert result.stdout == 'First Platypus Bank: +0 ~0 -0\n'

    def test_replaced_items_are_passed_through(self, env, store, gateway):
        link(store, 'item-old', TOKEN_2, 'Ally Bank')
        gateway.script_pages(
            TOKEN_2,
            [
                sync_page(
                    accounts=(account_info('acct-old'),),
                    added=(plaid_txn('old-1', 'acct-old', on=date(2026, 11, 1)),),
                )
            ],
        )
        ok(env, 'sync')
        store.remove('item-old')
        link(store, 'item-new', TOKEN_1, 'Ally Bank', replaces=('item-old',))
        gateway.script_pages(
            TOKEN_1, [sync_page(added=(plaid_txn('new-1', on=date(2026, 11, 1)),))]
        )

        ok(env, 'sync')

        with database(env).unit_of_work() as uow:
            assert uow.items.get(ItemId('item-old')).status is ItemStatus.REMOVED
            assert uow.transactions.get(TransactionId('old-1')).removed_at == NOW


@pytest.fixture
def notifier(monkeypatch) -> FakeNotifier:
    fake = FakeNotifier()
    monkeypatch.setattr(container, 'build_notifier', lambda config, environ=None: fake)
    return fake


class TestSyncAlerts:
    def test_large_charge_alerts_once(self, env, store, gateway, notifier):
        link(store, 'item-1', TOKEN_1, 'First Platypus Bank')
        gateway.script_pages(
            TOKEN_1, [sync_page(added=(plaid_txn('big', spend='300.00'),))]
        )
        first = ok(env, 'sync')
        gateway.script_pages(TOKEN_1, [sync_page()], start='cursor-1')

        second = ok(env, 'sync')

        assert first == (
            'First Platypus Bank: +1 ~0 -0\nSent 1 alert:\n'
            "  Large charge: $300.00 at Trader Joe's\n"
        )
        assert second == 'First Platypus Bank: +0 ~0 -0\n'
        assert len(notifier.sent) == 1

    def test_posted_version_of_an_alerted_pending_charge_is_quiet(
        self, env, store, gateway, notifier
    ):
        link(store, 'item-1', TOKEN_1, 'First Platypus Bank')
        pending = plaid_txn('p1', spend='300.00', pending=True)
        gateway.script_pages(TOKEN_1, [sync_page(added=(pending,))])
        ok(env, 'sync')
        posted = plaid_txn('t1', spend='310.00', pending_transaction_id='p1')
        gateway.script_pages(
            TOKEN_1,
            [sync_page(added=(posted,), removed=('p1',), next_cursor='cursor-2')],
            start='cursor-1',
        )

        output = ok(env, 'sync')

        assert output == 'First Platypus Bank: +1 ~0 -1\n'
        assert len(notifier.sent) == 1

    def test_budget_threshold_alerts_after_classification(
        self, env, store, gateway, notifier
    ):
        with database(env).unit_of_work() as uow:
            dining = uow.categories.add(Category('dining'))
            uow.budgets.add_version(
                Budget(
                    dining.category_id, PeriodKind.MONTH, Money(5000), date(2026, 1, 1)
                )
            )
            uow.commit()
        ok(env, 'rules', 'init')
        link(store, 'item-1', TOKEN_1, 'First Platypus Bank')
        coffee = plaid_txn(
            'c1', spend='45.00', merchant_name='Blue Bottle', pfc_primary='FOOD_AND_DRINK'
        )
        gateway.script_pages(TOKEN_1, [sync_page(added=(coffee,))])

        output = ok(env, 'sync')

        assert output.endswith('Sent 1 alert:\n  dining at 90% of $50 (2026-11)\n')

    def test_send_failure_exits_1_but_keeps_the_data(self, env, store, gateway, notifier):
        notifier.fail_with = NotifierError('bridge down')
        link(store, 'item-1', TOKEN_1, 'First Platypus Bank')
        gateway.script_pages(
            TOKEN_1, [sync_page(added=(plaid_txn('big', spend='300.00'),))]
        )

        result = run(env, 'sync')

        assert result.exit_code == 1
        assert 'error: 1 alert not sent: bridge down' in result.stderr
        with database(env).unit_of_work() as uow:
            assert uow.transactions.get(TransactionId('big')) is not None

    def test_unconfigured_email_warns_but_exits_0(self, env, store, gateway):
        link(store, 'item-1', TOKEN_1, 'First Platypus Bank')
        gateway.script_pages(
            TOKEN_1, [sync_page(added=(plaid_txn('big', spend='300.00'),))]
        )

        result = run(env, 'sync')

        assert result.exit_code == 0
        assert 'warning: 1 alert not sent' in result.stderr


class TestTransactions:
    @pytest.fixture
    def synced(self, env, store, gateway):
        link(store, 'item-1', TOKEN_1, 'First Platypus Bank')
        accounts = (account_info('acct-1'), account_info('acct-2', name='Plaid Saving'))
        gateway.script_pages(
            TOKEN_1,
            [
                sync_page(
                    accounts=accounts,
                    added=(
                        plaid_txn('t1', spend='12.34', on=date(2026, 11, 20)),
                        plaid_txn(
                            't2',
                            'acct-2',
                            spend='-500.00',
                            on=date(2026, 11, 15),
                            name='ACME PAYROLL',
                            merchant_name=None,
                        ),
                        plaid_txn(
                            't3',
                            spend='4.50',
                            on=date(2026, 11, 21),
                            authorized_date=date(2026, 11, 19),
                            merchant_name='Starbucks',
                            pending=True,
                        ),
                    ),
                )
            ],
        )
        ok(env, 'sync')

    def test_lists_newest_first_with_purchases_negative(self, env, synced):
        output = ok(env, 'transactions')

        assert output.splitlines() == [
            'DATE        ACCOUNT          AMOUNT  DESCRIPTION   CATEGORY  PENDING',
            "2026-11-20  Plaid Checking  -$12.34  Trader Joe's",
            '2026-11-19  Plaid Checking   -$4.50  Starbucks               yes',
            '2026-11-15  Plaid Saving    $500.00  ACME PAYROLL',
        ]

    def test_limit_keeps_the_newest(self, env, synced):
        output = ok(env, 'transactions', '--limit', '1')

        assert len(output.splitlines()) == 2
        assert "Trader Joe's" in output

    def test_since_filters_by_period_date(self, env, synced):
        output = ok(env, 'transactions', '--since', '2026-11-20')

        assert len(output.splitlines()) == 2
        assert "Trader Joe's" in output

    def test_account_filter_matches_name_ignoring_case(self, env, synced):
        output = ok(env, 'transactions', '--account', 'plaid saving')

        assert output.splitlines()[1:] == [
            '2026-11-15  Plaid Saving  $500.00  ACME PAYROLL'
        ]

    def test_account_filter_matches_an_account_id(self, env, synced):
        output = ok(env, 'transactions', '--account', 'acct-2')

        assert 'ACME PAYROLL' in output

    def test_unknown_account_exits_1(self, env, synced):
        result = run(env, 'transactions', '--account', 'Nope')

        assert result.exit_code == 1
        assert "No account named 'Nope'" in result.stderr

    def test_category_is_shown_when_classified(self, env, synced):
        with database(env).unit_of_work() as uow:
            groceries = uow.categories.add(Category('groceries'))
            uow.classifications.add(
                Classification(
                    TransactionId('t1'),
                    groceries.category_id,
                    ClassificationSource.MANUAL,
                    NOW,
                )
            )
            uow.commit()

        output = ok(env, 'transactions', '--limit', '1')

        assert output.splitlines()[1] == (
            "2026-11-20  Plaid Checking  -$12.34  Trader Joe's  groceries"
        )

    def test_bad_date_exits_2(self, env):
        result = run(env, 'transactions', '--since', 'yesterday')

        assert result.exit_code == 2

    def test_nothing_stored_says_so(self, env):
        assert ok(env, 'transactions') == 'No transactions\n'
