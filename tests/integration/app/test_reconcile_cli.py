"""`goldman reconcile`, `reconcile link`/`unlink`, and the reconcile at the end of an
import, against a real SQLite file and a synthetic export."""

from datetime import date
from pathlib import Path

import pytest
from typer.testing import CliRunner

from goldman.adapters.sqlite import open_database
from goldman.app.cli import app
from goldman.core.models import TransactionId
from goldman.core.repositories import TransactionFilter
from tests import builders
from tests.builders import amazon_order_row
from tests.helpers import CLEARED_ENV, plain

runner = CliRunner()
LINE = 'amazon:111-0000001-0000001:B000TEST01:1'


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


@pytest.fixture
def world(env, tmp_path):
    """A card with a $10.00 charge, and a matching Amazon export (not yet imported)."""
    with sandbox_db(env).unit_of_work() as uow:
        uow.items.upsert(builders.item('item-1'))
        uow.accounts.upsert(builders.account('card-1', mask='1111', type='credit'))
        uow.transactions.upsert(
            builders.transaction(
                'c1',
                'card-1',
                spend='10.00',
                on=date(2026, 11, 10),
                merchant_name='Amazon',
            )
        )
        uow.commit()
    return builders.amazon_export_zip(tmp_path, [amazon_order_row()])


def visible(env):
    with sandbox_db(env).unit_of_work() as uow:
        return {t.transaction_id for t in uow.transactions.list(TransactionFilter())}


class TestImportReconciles:
    def test_import_links_the_charge_and_says_so(self, env, world):
        result = runner.invoke(app, ['import', 'amazon', str(world)], env=env)

        assert result.exit_code == 0, result.output
        assert 'Reconciled: 1 purchase linked ($10.00)' in plain(result.stdout)
        assert visible(env) == {LINE}

    def test_dry_run_does_not_link(self, env, world):
        result = runner.invoke(
            app, ['import', 'amazon', str(world), '--dry-run'], env=env
        )

        assert 'Reconciled' not in result.stdout
        assert visible(env) == {'c1'}


class TestReconcile:
    def test_links_what_an_earlier_import_could_not(self, env, world):
        runner.invoke(app, ['import', 'amazon', str(world), '--dry-run'], env=env)
        with sandbox_db(env).unit_of_work() as uow:
            uow.transactions.mark_removed('c1', builders.T0)
            uow.commit()
        runner.invoke(app, ['import', 'amazon', str(world)], env=env)
        with sandbox_db(env).unit_of_work() as uow:
            uow.transactions.upsert(
                builders.transaction(
                    'c2',
                    'card-1',
                    spend='10.00',
                    on=date(2026, 11, 10),
                    merchant_name='Amazon',
                )
            )
            uow.commit()

        result = runner.invoke(app, ['reconcile'], env=env)

        assert 'Reconciled: 1 purchase linked ($10.00)' in plain(result.stdout)
        assert visible(env) == {LINE}

    def test_dry_run_writes_nothing(self, env, world):
        runner.invoke(app, ['import', 'amazon', str(world), '--all'], env=env)
        with sandbox_db(env).unit_of_work() as uow:
            uow.links.remove(TransactionId(LINE))
            uow.commit()

        result = runner.invoke(app, ['reconcile', '--dry-run'], env=env)

        assert '1 purchase linked' in result.stdout
        assert 'Dry run: nothing was written.' in result.stdout
        assert visible(env) == {'c1', LINE}

    def test_unlinked_auto_link_is_not_made_again(self, env, world):
        runner.invoke(app, ['import', 'amazon', str(world), '--all'], env=env)
        runner.invoke(app, ['reconcile', 'unlink', LINE], env=env)

        result = runner.invoke(app, ['reconcile'], env=env)

        assert 'Reconciled: 0 purchases linked' in plain(result.stdout)
        assert visible(env) == {'c1', LINE}

    def test_manual_link_clears_the_rejection(self, env, world):
        runner.invoke(app, ['import', 'amazon', str(world), '--all'], env=env)
        runner.invoke(app, ['reconcile', 'unlink', LINE], env=env)

        runner.invoke(app, ['reconcile', 'link', LINE, 'c1'], env=env)

        with sandbox_db(env).unit_of_work() as uow:
            rejected = uow.links.rejected_for([TransactionId(LINE)])
        assert rejected == set()
        assert visible(env) == {LINE}

    def test_verbose_lists_unmatched_rows(self, env, world):
        runner.invoke(app, ['import', 'amazon', str(world), '--all'], env=env)
        runner.invoke(app, ['reconcile', 'unlink', LINE], env=env)
        with sandbox_db(env).unit_of_work() as uow:
            uow.transactions.mark_removed('c1', builders.T0)
            uow.transactions.upsert(
                builders.transaction(
                    'other',
                    'card-1',
                    spend='12.34',
                    on=date(2026, 11, 10),
                    merchant_name='Amazon',
                )
            )
            uow.commit()

        result = runner.invoke(app, ['reconcile', '--verbose'], env=env)

        assert '0 purchases linked' in result.stdout
        assert 'no charge  2026-11-11  -$10.00' in result.stdout
        assert 'no order   2026-11-10  -$12.34  other' in result.stdout

    def test_bad_since_is_a_usage_error(self, env, world):
        result = runner.invoke(app, ['reconcile', '--since', 'soon'], env=env)

        assert result.exit_code == 2


class TestLinkAndUnlink:
    def test_unlink_makes_the_charge_count_again(self, env, world):
        runner.invoke(app, ['import', 'amazon', str(world)], env=env)

        result = runner.invoke(app, ['reconcile', 'unlink', LINE], env=env)

        assert result.exit_code == 0, result.output
        assert visible(env) == {'c1', LINE}

    def test_unlink_without_a_link_fails(self, env, world):
        result = runner.invoke(app, ['reconcile', 'unlink', 'nope'], env=env)

        assert result.exit_code == 1
        assert 'has no link' in result.output

    def test_link_by_hand_hides_the_charge(self, env, world):
        runner.invoke(app, ['import', 'amazon', str(world), '--all'], env=env)
        runner.invoke(app, ['reconcile', 'unlink', LINE], env=env)

        result = runner.invoke(app, ['reconcile', 'link', LINE, 'c1'], env=env)

        assert result.exit_code == 0, result.output
        assert visible(env) == {LINE}

    def test_link_to_a_missing_transaction_fails(self, env, world):
        result = runner.invoke(app, ['reconcile', 'link', 'a', 'b'], env=env)

        assert result.exit_code == 1
        assert 'No transaction a' in result.output

    def test_link_to_itself_fails(self, env, world):
        result = runner.invoke(app, ['reconcile', 'link', 'c1', 'c1'], env=env)

        assert result.exit_code == 1
        assert 'itself' in result.output
