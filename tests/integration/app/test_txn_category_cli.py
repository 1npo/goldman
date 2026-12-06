from datetime import UTC, date, datetime
from pathlib import Path

import pytest
from typer.testing import CliRunner

from goldman.adapters.sqlite import open_database
from goldman.app import container
from goldman.app.cli import app
from goldman.core.models import TransactionId
from goldman.core.periods import PeriodKind, period_containing
from tests import builders
from tests.fakes.clock import FixedClock
from tests.helpers import CLEARED_ENV

runner = CliRunner()


@pytest.fixture
def env(tmp_path) -> dict[str, str | None]:
    home = tmp_path / 'home'
    home.mkdir()
    return (
        {'HOME': str(home), 'TZ': 'UTC'}
        | dict.fromkeys(CLEARED_ENV)
        | {'GOLDMAN_DATABASE': str(tmp_path / 'g.db')}
    )


@pytest.fixture(autouse=True)
def clock(monkeypatch) -> FixedClock:
    fixed = FixedClock(datetime(2026, 11, 22, 12, 0, tzinfo=UTC))
    monkeypatch.setattr(container, 'build_clock', lambda config: fixed)
    return fixed


def run(env, *args: str):
    return runner.invoke(app, list(args), env=env)


def ok(env, *args: str) -> str:
    result = run(env, *args)
    assert result.exit_code == 0, result.output
    return result.stdout


def txn_category(env, *args: str):
    return run(env, 'txn-category', *args)


def ok_txn_category(env, *args: str) -> str:
    return ok(env, 'txn-category', *args)


@pytest.fixture
def initialized(env):
    """The default budget categories, each with a transaction category of its name."""
    ok(env, 'budget', 'init', '--with-txn-categories')
    return env


class TestBudgetInit:
    def test_creates_no_transaction_categories_by_default(self, env):
        ok(env, 'budget', 'init')

        assert 'No transaction categories' in ok_txn_category(env, 'list')

    def test_flag_creates_a_transaction_category_per_budget_category(self, env):
        ok(env, 'budget', 'init', '--with-txn-categories')

        listing = ok_txn_category(env, 'list')

        pairs = [tuple(x.split()[:2]) for x in listing.splitlines()[1:]]
        assert ('groceries', 'groceries') in pairs
        assert ('utilities', 'utilities') in pairs
        assert len(listing.splitlines()) == 15  # header + 14

    def test_adding_a_budget_category_adds_no_transaction_category_by_default(self, env):
        ok(env, 'budget', 'category', 'add', 'Pets')

        assert 'No transaction categories' in ok_txn_category(env, 'list')

    def test_flag_adds_a_transaction_category_of_the_same_name(self, env):
        ok(env, 'budget', 'category', 'add', 'Pets', '--with-txn-category')

        listing = ok_txn_category(env, 'list')

        assert [x.split()[:2] for x in listing.splitlines()[1:]] == [['Pets', 'Pets']]


class TestList:
    def test_empty(self, env):
        assert 'No transaction categories' in ok_txn_category(env, 'list')

    def test_shows_budget_category_and_description(self, initialized):
        ok_txn_category(
            initialized,
            'add',
            'utility-gas',
            'utilities',
            '--description',
            'Gas bill',
        )

        listing = ok_txn_category(initialized, 'list')

        assert 'utility-gas' in listing
        line = next(x for x in listing.splitlines() if x.startswith('utility-gas'))
        assert line.split() == ['utility-gas', 'utilities', 'Gas', 'bill']


class TestAdd:
    def test_adds_under_a_budget_category(self, initialized):
        out = ok_txn_category(initialized, 'add', 'utility-electric', 'utilities')

        assert out == 'Added transaction category utility-electric under utilities\n'

    def test_unknown_budget_category_exits_1(self, initialized):
        result = txn_category(initialized, 'add', 'x', 'nope')

        assert result.exit_code == 1
        assert 'No budget category named "nope"' in result.stderr

    def test_duplicate_name_exits_1(self, initialized):
        result = txn_category(initialized, 'add', 'GROCERIES', 'dining')

        assert result.exit_code == 1


class TestRename:
    def test_renames(self, initialized):
        ok_txn_category(initialized, 'add', 'gas', 'utilities')

        out = ok_txn_category(initialized, 'rename', 'gas', 'utility-gas')

        assert out == 'Renamed gas to utility-gas\n'
        assert 'utility-gas' in ok_txn_category(initialized, 'list')

    def test_unknown_exits_1(self, initialized):
        result = txn_category(initialized, 'rename', 'nope', 'x')

        assert result.exit_code == 1
        assert 'No transaction category named "nope"' in result.stderr


class TestAssign:
    def test_moves_to_another_budget_category(self, initialized):
        ok_txn_category(initialized, 'add', 'gas', 'utilities')

        out = ok_txn_category(initialized, 'assign', 'gas', 'housing')

        assert out == 'gas now counts toward housing\n'
        line = next(
            x
            for x in ok_txn_category(initialized, 'list').splitlines()
            if x.startswith('gas')
        )
        assert line.split()[:2] == ['gas', 'housing']

    def test_unknown_budget_category_exits_1(self, initialized):
        result = txn_category(initialized, 'assign', 'groceries', 'nope')

        assert result.exit_code == 1


class TestDescribe:
    def test_sets_and_clears_the_description(self, initialized):
        ok_txn_category(initialized, 'describe', 'groceries', 'Supermarkets')
        assert 'Supermarkets' in ok_txn_category(initialized, 'list')

        ok_txn_category(initialized, 'describe', 'groceries')

        assert 'Supermarkets' not in ok_txn_category(initialized, 'list')


class TestArchive:
    def test_archived_are_hidden_unless_all(self, initialized):
        ok_txn_category(initialized, 'add', 'gas', 'utilities')
        ok_txn_category(initialized, 'archive', 'gas')

        assert 'gas' not in ok_txn_category(initialized, 'list').split()
        assert 'gas' in ok_txn_category(initialized, 'list', '--all')

    def test_refused_while_a_rule_uses_it(self, initialized):
        ok(initialized, 'rules', 'add', 'merchant', 'Shell', 'groceries')

        result = txn_category(initialized, 'archive', 'groceries')

        assert result.exit_code == 1
        assert 'rule 1' in result.stderr

    def test_budget_category_archive_refused_while_it_has_transaction_categories(
        self, initialized
    ):
        ok_txn_category(initialized, 'add', 'utility-gas', 'utilities')

        result = run(initialized, 'budget', 'category', 'archive', 'utilities')

        assert result.exit_code == 1
        assert 'transaction categories' in result.stderr
        assert 'utility-gas' in result.stderr

    def test_budget_category_archive_allowed_once_they_are_archived(self, initialized):
        ok_txn_category(initialized, 'archive', 'travel')

        ok(initialized, 'budget', 'category', 'archive', 'travel')


@pytest.fixture
def txns(initialized):
    """The CLI's sandbox database with one transaction."""
    path = Path(initialized['GOLDMAN_DATABASE'])
    database = open_database(path.with_name(f'{path.stem}-sandbox{path.suffix}'))
    with database.unit_of_work() as uow:
        uow.items.upsert(builders.item())
        uow.accounts.upsert(builders.account())
        uow.transactions.upsert(
            builders.transaction(
                'txn-0',
                merchant_name='Gas & Co',
                spend='60.00',
                on=date(2026, 11, 10),
            )
        )
        uow.commit()
    return database


class TestRulesAndCategorizeUseTransactionCategories:
    def test_rules_add_targets_a_transaction_category(self, initialized):
        ok_txn_category(initialized, 'add', 'utility-gas', 'utilities')

        out = ok(initialized, 'rules', 'add', 'merchant', 'Gas & Co', 'utility-gas')

        assert out == "Added rule 1: merchant exact 'Gas & Co' -> utility-gas\n"
        assert 'utility-gas' in ok(initialized, 'rules', 'list')

    def test_rules_add_to_a_budget_only_name_exits_1(self, initialized):
        result = run(initialized, 'rules', 'add', 'merchant', 'x', 'nope')

        assert result.exit_code == 1
        assert 'No transaction category named "nope"' in result.stderr

    def test_categorize_sets_the_transaction_category_and_counts_in_its_budget(
        self, initialized, txns
    ):
        ok_txn_category(initialized, 'add', 'utility-gas', 'utilities')

        out = ok(initialized, 'categorize', 'txn-0', 'utility-gas')

        assert out == 'txn-0 -> utility-gas\n'
        with txns.unit_of_work() as uow:
            current = uow.classifications.current(TransactionId('txn-0'))
            tcat = uow.transaction_categories.get(current.transaction_category_id)
        assert tcat.name == 'utility-gas'
        spend = {
            s.name: s.spend.cents
            for s in txns.analytics().spend_by_category(
                period_containing(PeriodKind.MONTH, date(2026, 11, 10))
            )
        }
        assert spend == {'utilities': 6000}
