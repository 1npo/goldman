"""`goldman import amazon` against a real SQLite file and a synthetic export."""

from datetime import date
from pathlib import Path

import pytest
from typer.testing import CliRunner

from goldman.adapters.sqlite import open_database
from goldman.app.cli import app
from goldman.core.repositories import TransactionFilter
from tests import builders
from tests.builders import amazon_order_row, amazon_refund_row
from tests.helpers import CLEARED_ENV, plain

runner = CliRunner()


@pytest.fixture
def env(tmp_path) -> dict[str, str | None]:
    config = tmp_path / 'config.toml'
    config.write_text('')
    return (
        {'HOME': str(tmp_path), 'TZ': 'UTC'}
        | dict.fromkeys(CLEARED_ENV)
        | {'GOLDMAN_CONFIG': str(config), 'GOLDMAN_DATABASE': str(tmp_path / 'g.db')}
    )


def sandbox_db(env):
    return open_database(Path(env['GOLDMAN_DATABASE']).with_name('g-sandbox.db'))


def amazon_count(env):
    with sandbox_db(env).unit_of_work() as uow:
        return len(uow.transactions.list(TransactionFilter(account_id='amazon-orders')))


@pytest.fixture
def export(tmp_path):
    return builders.amazon_export_zip(
        tmp_path,
        [
            amazon_order_row(),
            amazon_order_row(
                **{'Order ID': '111-0000002-0000002', 'Order Status': 'Cancelled'}
            ),
            amazon_order_row(
                **{
                    'Order ID': '111-0000003-0000003',
                    'Order Date': '2020-01-05T08:00:00Z',
                    'Ship Date': '2020-01-06T08:00:00Z',
                }
            ),
        ],
        [amazon_refund_row()],
    )


def seed_plaid_history(env, on=date(2026, 1, 1)):
    with sandbox_db(env).unit_of_work() as uow:
        uow.items.upsert(builders.item('item-1'))
        uow.accounts.upsert(builders.account('acct-1'))
        uow.transactions.upsert(builders.transaction('plaid-1', on=on))
        uow.commit()


class TestImportAmazon:
    def test_imports_lines_and_refunds_and_reports_counts(self, env, export):
        seed_plaid_history(env)

        result = runner.invoke(app, ['import', 'amazon', str(export)], env=env)

        assert result.exit_code == 0, result.output
        assert plain(result.stdout).splitlines()[:3] == [
            'Read 4 rows (importing orders from 2026-01-01 on)',
            'Order lines: 1 added, 0 updated, 0 unchanged',
            'Refunds: 1 added, 0 updated, 0 unchanged',
        ]
        assert 'Skipped 2: 1 before the start date, 1 cancelled order' in result.stdout
        assert '2 transactions waiting for classification' in result.stdout
        assert amazon_count(env) == 2

    def test_second_run_changes_nothing(self, env, export):
        seed_plaid_history(env)
        runner.invoke(app, ['import', 'amazon', str(export)], env=env)

        result = runner.invoke(app, ['import', 'amazon', str(export)], env=env)

        assert 'Order lines: 0 added, 0 updated, 1 unchanged' in result.stdout
        assert 'Refunds: 0 added, 0 updated, 1 unchanged' in result.stdout
        assert amazon_count(env) == 2

    def test_dry_run_reports_but_writes_nothing(self, env, export):
        seed_plaid_history(env)

        result = runner.invoke(
            app, ['import', 'amazon', str(export), '--dry-run'], env=env
        )

        assert result.exit_code == 0, result.output
        assert 'Order lines: 1 added' in result.stdout
        assert 'Dry run: nothing was written.' in result.stdout
        assert amazon_count(env) == 0

    def test_all_imports_orders_older_than_the_other_data(self, env, export):
        seed_plaid_history(env)

        result = runner.invoke(app, ['import', 'amazon', str(export), '--all'], env=env)

        assert 'Order lines: 2 added' in result.stdout
        assert amazon_count(env) == 3

    def test_since_overrides_the_default_start(self, env, export):
        seed_plaid_history(env)

        result = runner.invoke(
            app, ['import', 'amazon', str(export), '--since', '2026-11-12'], env=env
        )

        assert 'Order lines: 0 added' in result.stdout
        assert 'Refunds: 1 added' in result.stdout

    def test_without_other_data_everything_is_imported(self, env, export):
        result = runner.invoke(app, ['import', 'amazon', str(export)], env=env)

        assert 'Order lines: 2 added' in result.stdout

    def test_since_and_all_together_are_refused(self, env, export):
        result = runner.invoke(
            app,
            ['import', 'amazon', str(export), '--all', '--since', '2026-01-01'],
            env=env,
        )

        assert result.exit_code == 1
        assert 'not both' in result.output

    def test_bad_since_is_a_usage_error(self, env, export):
        result = runner.invoke(
            app, ['import', 'amazon', str(export), '--since', 'soon'], env=env
        )

        assert result.exit_code == 2

    def test_missing_file_is_a_clear_error(self, env, tmp_path):
        result = runner.invoke(
            app, ['import', 'amazon', str(tmp_path / 'no.zip')], env=env
        )

        assert result.exit_code == 1
        assert 'error: No such file' in result.output
        assert 'Traceback' not in result.output

    def test_zip_without_the_expected_files_is_a_clear_error(self, env, tmp_path):
        path = builders.amazon_export_zip(tmp_path, include_refunds=False)

        result = runner.invoke(app, ['import', 'amazon', str(path)], env=env)

        assert result.exit_code == 1
        assert 'Refund Details.csv' in result.output

    def test_amazon_account_is_listed_by_goldman_accounts(self, env, export):
        runner.invoke(app, ['import', 'amazon', str(export), '--all'], env=env)

        result = runner.invoke(app, ['accounts'], env=env)

        assert 'amazon-orders' in result.stdout

    def test_logs_each_step_and_each_classified_transaction(self, env, export):
        seed_plaid_history(env)

        result = runner.invoke(app, ['import', 'amazon', str(export)], env=env)

        assert result.exit_code == 0, result.output
        lines = [ln for ln in result.stderr.splitlines() if 'INFO goldman' in ln]
        steps = [
            'Reading ',
            'Comparing 2 order lines and 1 refund with the database',
            'Linking order lines to the card charges',
            'Classifying 1 new or changed order line',
            'Classifying 1 new or changed refund',
        ]
        found = [next(i for i, ln in enumerate(lines) if s in ln) for s in steps]
        assert found == sorted(found)
        # one line per classified transaction, after the step that announced it
        assert len(lines) == len(steps) + 2

    def test_log_level_warning_silences_the_lines(self, env, export):
        seed_plaid_history(env)

        result = runner.invoke(
            app, ['--log-level', 'WARNING', 'import', 'amazon', str(export)], env=env
        )

        assert result.exit_code == 0, result.output
        assert 'INFO goldman' not in result.stderr

    def test_report_stays_on_stdout(self, env, export):
        seed_plaid_history(env)

        result = runner.invoke(app, ['import', 'amazon', str(export)], env=env)

        assert 'INFO goldman' not in result.stdout
        assert result.stdout.startswith('Read 4 rows')
