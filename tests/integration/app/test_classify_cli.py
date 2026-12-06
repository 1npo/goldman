from datetime import UTC, date, datetime
from pathlib import Path

import pytest
from typer.testing import CliRunner

from goldman.adapters.sqlite import open_database
from goldman.adapters.token_store import TokenEntry, TokenStore
from goldman.app import container
from goldman.app.cli import app
from goldman.core.errors import ClassificationError
from goldman.core.models import (
    Classification,
    ClassificationSource,
    TransactionId,
)
from goldman.core.ports import ClassifierResult
from goldman.core.secrets import Secret
from tests import builders
from tests.builders import plaid_txn, sync_page
from tests.fakes.classifier import FakeClassifier
from tests.fakes.clock import FixedClock
from tests.fakes.plaid import FakePlaidGateway, fake_access_token
from tests.fakes.token_backend import fake_token_store
from tests.helpers import CLEARED_ENV, add_category

runner = CliRunner()
NOW = datetime(2026, 11, 22, 12, 0, tzinfo=UTC)


@pytest.fixture(autouse=True)
def clock(monkeypatch) -> FixedClock:
    fixed = FixedClock(NOW)
    monkeypatch.setattr(container, 'build_clock', lambda config: fixed)
    return fixed


@pytest.fixture(autouse=True)
def classifier(monkeypatch) -> FakeClassifier:
    fake = FakeClassifier(default=ClassificationError('no key'))
    monkeypatch.setattr(container, 'build_classifier', lambda config, environ=None: fake)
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
    """The sandbox database the CLI uses, with an account, categories, and three
    unclassified transactions: Trader Joe's, Blue Bottle, Mystery."""
    path = Path(env['GOLDMAN_DATABASE'])
    container.migrate_database(path.with_name(f'{path.stem}-sandbox{path.suffix}'))
    database = open_database(path.with_name(f'{path.stem}-sandbox{path.suffix}'))
    with database.unit_of_work() as uow:
        uow.items.upsert(builders.item())
        uow.accounts.upsert(builders.account())
        for name in ('groceries', 'dining', 'transfers'):
            add_category(uow, name)
        merchants = ["Trader Joe's", 'Blue Bottle', 'Mystery']
        for n, merchant in enumerate(merchants):
            uow.transactions.upsert(
                builders.transaction(
                    f'txn-{n}',
                    merchant_name=merchant,
                    spend='10.00',
                    on=date(2026, 11, 10 + n),
                )
            )
        uow.commit()
    return database


def run(env, *args: str, input: str | None = None):
    return runner.invoke(app, list(args), env=env, input=input)


def ok(env, *args: str, input: str | None = None) -> str:
    result = run(env, *args, input=input)
    assert result.exit_code == 0, result.output
    return result.stdout


def current(db, n: int) -> Classification | None:
    with db.unit_of_work() as uow:
        return uow.classifications.current(TransactionId(f'txn-{n}'))


def category(db, name: str) -> int:
    with db.unit_of_work() as uow:
        return uow.transaction_categories.by_name(name).transaction_category_id


class TestRulesInit:
    def test_creates_rules_for_the_categories_that_exist(self, env, db):
        output = ok(env, 'rules', 'init')

        assert output.splitlines()[0] == 'Created 4 rules from Plaid categories'
        assert 'Skipped transaction categories that do not exist: ' in output

    def test_second_run_says_they_exist(self, env, db):
        ok(env, 'rules', 'init')

        assert ok(env, 'rules', 'init').startswith(
            'Rules from Plaid categories already exist'
        )


class TestRulesAddAndList:
    def test_added_rule_is_listed(self, env, db):
        ok(env, 'rules', 'add', 'merchant', "trader joe's", 'groceries')

        assert ok(env, 'rules', 'list') == (
            'ID  PRIORITY  FIELD     MATCH  PATTERN       SPEND  CATEGORY   ON\n'
            " 1       100  merchant  exact  trader joe's         groceries  yes\n"
        )

    def test_spend_bounds_are_shown(self, env, db):
        ok(
            env,
            'rules',
            'add',
            'name',
            'AMZN',
            'groceries',
            '--kind',
            'contains',
            '--min',
            '5',
            '--max',
            '20',
        )

        assert '$5.00..$20.00' in ok(env, 'rules', 'list')

    def test_unknown_category_exits_1(self, env, db):
        result = run(env, 'rules', 'add', 'merchant', 'x', 'Nope')

        assert result.exit_code == 1
        assert 'No transaction category named "Nope"' in result.stderr

    def test_bad_regex_exits_1_and_stores_nothing(self, env, db):
        result = run(env, 'rules', 'add', 'merchant', '(', 'groceries', '--kind', 'regex')

        assert result.exit_code == 1
        assert 'regular expression' in result.stderr
        assert ok(env, 'rules', 'list') == 'No rules\n'

    def test_bad_amount_exits_2(self, env, db):
        result = run(env, 'rules', 'add', 'merchant', 'x', 'groceries', '--min', 'abc')

        assert result.exit_code == 2

    def test_bad_field_exits_2(self, env, db):
        assert run(env, 'rules', 'add', 'colour', 'x', 'groceries').exit_code == 2


class TestRulesDisableEnable:
    def test_disabled_rule_is_hidden_until_all(self, env, db):
        ok(env, 'rules', 'add', 'merchant', 'x', 'groceries')

        assert ok(env, 'rules', 'disable', '1') == 'Rule 1 disabled\n'

        assert ok(env, 'rules', 'list') == 'No rules\n'
        assert ' no' in ok(env, 'rules', 'list', '--all')
        assert ok(env, 'rules', 'enable', '1') == 'Rule 1 enabled\n'
        assert 'yes' in ok(env, 'rules', 'list')

    def test_unknown_rule_exits_1(self, env, db):
        result = run(env, 'rules', 'disable', '99')

        assert result.exit_code == 1
        assert 'No rule 99' in result.stderr


class TestRulesTest:
    def test_names_the_matching_rule(self, env, db):
        ok(env, 'rules', 'add', 'merchant', 'blue', 'dining', '--kind', 'contains')

        assert ok(env, 'rules', 'test', 'Blue Bottle Coffee') == (
            "Rule 1 matches: merchant contains 'blue' -> dining\n"
        )

    def test_says_when_nothing_matches(self, env, db):
        assert ok(env, 'rules', 'test', 'Zzz') == "No rule matches 'Zzz'\n"


class TestCategorize:
    def test_sets_a_manual_category(self, env, db):
        assert ok(env, 'categorize', 'txn-0', 'groceries') == 'txn-0 -> groceries\n'

        assert current(db, 0).source is ClassificationSource.MANUAL

    def test_rule_option_adds_a_merchant_rule(self, env, db):
        output = ok(env, 'categorize', 'txn-0', 'groceries', '--rule')

        assert 'Added rule 1: merchant "Trader Joe\'s" -> groceries' in output
        assert "Trader Joe's" in ok(env, 'rules', 'list')

    def test_unknown_transaction_exits_1(self, env, db):
        result = run(env, 'categorize', 'nope', 'groceries')

        assert result.exit_code == 1
        assert 'No transaction nope' in result.stderr

    def test_archived_category_is_refused(self, env, db):
        ok(env, 'txn-category', 'archive', 'transfers')

        result = run(env, 'categorize', 'txn-0', 'transfers')

        assert result.exit_code == 1


class TestReview:
    def test_empty_queue(self, env, db):
        with db.unit_of_work() as uow:
            for n in range(3):
                uow.classifications.add(
                    Classification(
                        TransactionId(f'txn-{n}'), 1, ClassificationSource.RULE, NOW
                    )
                )
            uow.commit()

        assert ok(env, 'review') == 'Nothing to review\n'

    def test_list_mode_prints_the_queue_oldest_first_with_suggestions(self, env, db):
        dining = category(db, 'dining')
        with db.unit_of_work() as uow:
            uow.classifications.add(
                Classification(
                    TransactionId('txn-1'),
                    None,
                    ClassificationSource.JEV,
                    NOW,
                    0.4,
                    suggested_transaction_category_id=dining,
                )
            )
            uow.commit()

        lines = ok(env, 'review', '--list').splitlines()

        assert [line.split()[0] for line in lines[1:]] == [
            '2026-11-10',
            '2026-11-11',
            '2026-11-12',
        ]
        assert 'dining' in lines[2]

    def test_without_a_terminal_it_lists(self, env, db):
        assert ok(env, 'review').startswith('DATE')

    def test_enter_accepts_the_suggestion(self, env, db):
        dining = category(db, 'dining')
        with db.unit_of_work() as uow:
            uow.classifications.add(
                Classification(
                    TransactionId('txn-1'),
                    None,
                    ClassificationSource.JEV,
                    NOW,
                    0.4,
                    suggested_transaction_category_id=dining,
                )
            )
            uow.commit()

        output = ok(env, 'review', '--interactive', input='s\n\nq\n')

        assert current(db, 1).transaction_category_id == dining
        assert current(db, 1).source is ClassificationSource.MANUAL
        assert 'Enter = dining' in output
        assert 'Reviewed: 1 categorized, 1 skipped' in output

    def test_pick_then_decline_the_rule(self, env, db):
        output = ok(env, 'review', '--interactive', input='1\nn\nq\n')

        assert current(db, 0).transaction_category_id == category(db, 'dining')
        assert 'Create a rule? merchant = "Trader Joe\'s" -> dining' in output
        assert ok(env, 'rules', 'list') == 'No rules\n'

    def test_pick_and_accept_the_rule_classifies_the_rest_of_that_merchant(self, env, db):
        with db.unit_of_work() as uow:
            uow.transactions.upsert(
                builders.transaction(
                    'txn-9', merchant_name="Trader Joe's", on=date(2026, 11, 20)
                )
            )
            uow.commit()

        output = ok(env, 'review', '--interactive', input='2\ny\nq\n')

        with db.unit_of_work() as uow:
            nine = uow.classifications.current(TransactionId('txn-9'))
        assert nine.source is ClassificationSource.RULE
        assert 'it categorized 1 more' in output

    def test_edit_changes_the_pattern_and_match(self, env, db):
        ok(env, 'review', '--interactive', input='2\ne\nTRADER\ncontains\nq\n')

        assert 'contains' in ok(env, 'rules', 'list')
        assert 'TRADER' in ok(env, 'rules', 'list')

    def test_invalid_answer_is_asked_again(self, env, db):
        output = ok(env, 'review', '--interactive', input='99\nx\nq\n')

        assert output.count('Enter a number from 1 to 3') == 2

    def test_input_running_out_quits_cleanly(self, env, db):
        result = run(env, 'review', '--interactive', input='')

        assert result.exit_code == 0
        assert 'Reviewed: 0 categorized, 0 skipped' in result.stdout


class TestReclassify:
    def test_applies_new_rules_to_queued_transactions(self, env, db, classifier):
        with db.unit_of_work() as uow:
            uow.classifications.add(
                Classification(
                    TransactionId('txn-0'), None, ClassificationSource.JEV, NOW
                )
            )
            uow.commit()
        ok(env, 'rules', 'add', 'merchant', "Trader Joe's", 'groceries')

        output = ok(env, 'reclassify')

        assert current(db, 0).source is ClassificationSource.RULE
        assert output == 'Classified 3: 1 rule, 0 jev, 2 queued for review\n'

    def test_logs_one_line_per_transaction(self, env, db):
        ok(env, 'rules', 'add', 'merchant', "Trader Joe's", 'groceries')

        result = run(env, 'reclassify')

        lines = [ln for ln in result.stderr.splitlines() if 'INFO goldman' in ln]
        assert len(lines) == 3
        assert sum("Trader Joe's" in ln and '-> groceries' in ln for ln in lines) == 1

    def test_log_level_warning_silences_the_lines(self, env, db):
        ok(env, 'rules', 'add', 'merchant', "Trader Joe's", 'groceries')

        result = run(env, '--log-level', 'WARNING', 'reclassify')

        assert 'INFO goldman' not in result.stderr

    def test_manual_classifications_stay(self, env, db):
        ok(env, 'categorize', 'txn-0', 'dining')
        ok(env, 'rules', 'add', 'merchant', "Trader Joe's", 'groceries')

        ok(env, 'reclassify')

        assert current(db, 0).transaction_category_id == category(db, 'dining')

    def test_source_option_limits_what_is_redone(self, env, db):
        ok(env, 'rules', 'add', 'merchant', "Trader Joe's", 'groceries')
        ok(env, 'reclassify')
        ok(env, 'rules', 'add', 'merchant', "Trader Joe's", 'dining', '--priority', '1')

        ok(env, 'reclassify', '--source', 'jev')

        assert current(db, 0).transaction_category_id == category(db, 'groceries')

    def test_since_limits_the_transactions(self, env, db):
        ok(env, 'rules', 'add', 'merchant', "Trader Joe's", 'groceries')

        ok(env, 'reclassify', '--since', '2026-11-11')

        assert current(db, 0) is None

    def test_bad_date_exits_2(self, env, db):
        assert run(env, 'reclassify', '--since', 'soon').exit_code == 2


class TestSyncClassifies:
    @pytest.fixture
    def linked(self, env, tmp_path, monkeypatch):
        store: TokenStore = fake_token_store(tmp_path)
        monkeypatch.setattr(container, 'build_token_store', lambda config, environ: store)
        gateway = FakePlaidGateway()
        monkeypatch.setattr(
            container, 'build_plaid_gateway', lambda config, environ: gateway
        )
        token = fake_access_token(1)
        store.upsert(
            TokenEntry(
                item_id='item-1',
                access_token=Secret(token),
                environment='sandbox',
                institution_id='ins_109508',
                institution_name='First Platypus Bank',
            )
        )
        return gateway, token

    def test_summary_counts_each_stage(self, env, db, classifier, linked):
        gateway, token = linked
        ok(env, 'rules', 'add', 'merchant', "Trader Joe's", 'groceries')
        dining = category(db, 'dining')
        classifier.script['Blue Bottle'] = ClassifierResult(dining, 0.95, 'jev-test')
        gateway.script_pages(
            token,
            [
                sync_page(
                    added=(
                        plaid_txn('a', merchant_name="Trader Joe's"),
                        plaid_txn('b', merchant_name='Blue Bottle'),
                        plaid_txn('c', merchant_name='Mystery'),
                    )
                )
            ],
        )

        output = ok(env, 'sync')

        assert (
            output.splitlines()[-1] == 'Classified 3: 1 rule, 1 jev, 1 queued for review'
        )

    def test_without_a_classifier_rules_still_run_and_the_rest_wait(
        self, env, db, linked, monkeypatch
    ):
        gateway, token = linked
        monkeypatch.setattr(
            container, 'build_classifier', lambda config, environ=None: None
        )
        ok(env, 'rules', 'add', 'merchant', "Trader Joe's", 'groceries')
        gateway.script_pages(
            token,
            [
                sync_page(
                    added=(
                        plaid_txn('a', merchant_name="Trader Joe's"),
                        plaid_txn('b', merchant_name='Mystery'),
                    )
                )
            ],
        )

        output = ok(env, 'sync')

        assert output.splitlines()[-1] == (
            'Classified 1: 1 rule, 0 jev, 0 queued for review, '
            '1 left for lack of a classifier'
        )
