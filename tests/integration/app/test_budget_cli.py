import json
from datetime import UTC, datetime

import pytest
from typer.testing import CliRunner

from goldman.app import container
from goldman.app.cli import app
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
    return runner.invoke(app, ['budget', *args], env=env)


def ok(env, *args: str) -> str:
    result = run(env, *args)
    assert result.exit_code == 0, result.output
    return result.stdout


def archive_txn_category(env, name: str) -> None:
    """A budget category with transaction categories can't be archived; clear them."""
    result = runner.invoke(app, ['txn-category', 'archive', name], env=env)
    assert result.exit_code == 0, result.output


class TestBudgetInit:
    def test_creates_fourteen_categories(self, env):
        assert ok(env, 'init') == 'Created 14 categories\n'

    def test_second_run_says_they_exist(self, env):
        ok(env, 'init')

        assert ok(env, 'init') == 'Categories already exist\n'


class TestBudgetCategories:
    def test_lists_categories_by_name(self, env):
        ok(env, 'category', 'add', 'Pets')
        ok(env, 'category', 'add', 'Gifts', '--no-spend')

        assert ok(env, 'categories') == (
            'CATEGORY  COUNTS TOWARD SPEND\nGifts     no\nPets      yes\n'
        )

    def test_archived_are_hidden_unless_all(self, env):
        ok(env, 'category', 'add', 'Pets')
        archive_txn_category(env, 'Pets')
        ok(env, 'category', 'archive', 'Pets')

        assert 'Pets' not in ok(env, 'categories')
        assert ok(env, 'categories', '--all') == (
            'CATEGORY  COUNTS TOWARD SPEND  ARCHIVED\n'
            'Pets      yes                  yes\n'
        )


class TestCategoryAdd:
    def test_duplicate_name_exits_1(self, env):
        ok(env, 'category', 'add', 'Pets')

        result = run(env, 'category', 'add', 'pets')

        assert result.exit_code == 1
        assert result.stderr.startswith('error: ')


class TestCategoryRename:
    def test_renames(self, env):
        ok(env, 'category', 'add', 'Pets')

        assert (
            ok(env, 'category', 'rename', 'Pets', 'Animals')
            == 'Renamed Pets to Animals\n'
        )
        assert 'Animals' in ok(env, 'categories')

    def test_unknown_category_exits_1(self, env):
        result = run(env, 'category', 'rename', 'Nope', 'Other')

        assert result.exit_code == 1
        assert 'No category named "Nope"' in result.stderr


class TestCategoryArchive:
    def test_refused_with_a_budget_unless_forced(self, env):
        ok(env, 'init')
        ok(env, 'set', 'groceries', '600', '--now')
        archive_txn_category(env, 'groceries')

        refused = run(env, 'category', 'archive', 'groceries')
        forced = run(env, 'category', 'archive', 'groceries', '--force')

        assert refused.exit_code == 1
        assert 'has a budget' in refused.stderr
        assert forced.exit_code == 0
        assert ok(env, 'list').strip() == 'No budgets set'


class TestBudgetSet:
    def test_now_starts_with_the_current_month(self, env):
        ok(env, 'init')

        out = ok(env, 'set', 'groceries', '600', '--period', 'month', '--now')

        assert out == 'groceries: $600.00 per month, from 2026-11-01\n'

    def test_default_starts_with_the_next_period(self, env):
        ok(env, 'init')

        out = ok(env, 'set', 'groceries', '600')

        assert out == 'groceries: $600.00 per month, from 2026-12-01\n'

    @pytest.mark.parametrize(
        'args',
        [
            pytest.param(['groceries', 'lots'], id='bad-amount'),
            pytest.param(['groceries', '1.005'], id='too-many-places'),
            pytest.param(['groceries', '5', '--effective', 'tomorrow'], id='bad-date'),
            pytest.param(['groceries', '5', '--thresholds', 'a,b'], id='bad-thresholds'),
            pytest.param(['groceries', '5', '--thresholds', '0,1'], id='zero-threshold'),
            pytest.param(['groceries', '5', '--period', 'fortnight'], id='bad-period'),
            pytest.param(
                ['groceries', '5', '--now', '--effective', '2026-12-01'], id='both'
            ),
        ],
    )
    def test_bad_input_exits_2_and_stores_nothing(self, env, args):
        ok(env, 'init')

        result = run(env, 'set', *args)

        assert result.exit_code == 2
        assert ok(env, 'list').strip() == 'No budgets set'

    def test_zero_cap_exits_1(self, env):
        ok(env, 'init')

        result = run(env, 'set', 'groceries', '0')

        assert result.exit_code == 1
        assert 'positive' in result.stderr

    def test_unknown_category_exits_1(self, env):
        result = run(env, 'set', 'Nope', '5')

        assert result.exit_code == 1
        assert 'No category named "Nope"' in result.stderr


class TestBudgetEnd:
    def test_ends_with_the_current_period(self, env):
        ok(env, 'init')
        ok(env, 'set', 'groceries', '600', '--now')

        assert ok(env, 'end', 'groceries') == 'groceries: budget ends 2026-12-01\n'

    def test_category_without_budget_exits_1(self, env):
        ok(env, 'init')

        result = run(env, 'end', 'groceries')

        assert result.exit_code == 1
        assert 'has no budget' in result.stderr

    def test_bad_date_exits_2(self, env):
        result = run(env, 'end', 'groceries', '--effective', '12/01')

        assert result.exit_code == 2


class TestBudgetList:
    def test_shows_the_version_in_effect_today(self, env):
        ok(env, 'init')
        ok(env, 'set', 'groceries', '600', '--now')
        ok(env, 'set', 'groceries', '650', '--effective', '2026-12-01')

        assert ok(env, 'list') == (
            'CATEGORY       CAP  PERIOD  EFFECTIVE\n'
            'groceries  $600.00  month   2026-11-01\n'
        )

    def test_json(self, env):
        ok(env, 'init')
        ok(env, 'set', 'groceries', '600', '--now', '--thresholds', '0.5,1')

        data = json.loads(ok(env, 'list', '--json'))

        assert data == [
            {
                'category': 'groceries',
                'period': 'month',
                'cap_cents': 60000,
                'effective_from': '2026-11-01',
                'thresholds': [0.5, 1.0],
            }
        ]


class TestBudgetHistory:
    def test_lists_versions_oldest_first(self, env):
        ok(env, 'init')
        ok(env, 'set', 'groceries', '600', '--now')
        ok(
            env,
            'set',
            'groceries',
            '650',
            '--period',
            'month',
            '--effective',
            '2026-12-01',
        )
        ok(env, 'end', 'groceries', '--effective', '2027-01-01')

        assert ok(env, 'history', 'groceries') == (
            'EFFECTIVE       CAP  PERIOD\n'
            '2026-11-01  $600.00  month\n'
            '2026-12-01  $650.00  month\n'
            '2027-01-01    ended  month\n'
        )

    def test_json(self, env):
        ok(env, 'init')
        ok(env, 'set', 'groceries', '600', '--now')

        data = json.loads(ok(env, 'history', 'groceries', '--json'))

        assert [d['effective_from'] for d in data] == ['2026-11-01']

    def test_unknown_category_exits_1(self, env):
        assert run(env, 'history', 'Nope').exit_code == 1


class TestBudgetStatus:
    def test_zero_spend(self, env):
        ok(env, 'init')
        ok(env, 'set', 'groceries', '600', '--now')

        assert ok(env, 'status') == (
            'CATEGORY       CAP  SPENT  REMAINING  USED\n'
            'groceries  $600.00  $0.00    $600.00    0%\n'
        )

    def test_new_version_applies_from_its_period(self, env):
        ok(env, 'init')
        ok(env, 'set', 'groceries', '600', '--now')
        ok(env, 'set', 'groceries', '650', '--effective', '2026-12-01')

        out = ok(env, 'status', '--date', '2026-12-10')

        assert '$650.00' in out

    def test_no_budgets_says_so(self, env):
        assert ok(env, 'status') == 'No monthly budgets in effect for that period\n'

    def test_json(self, env):
        ok(env, 'init')
        ok(env, 'set', 'groceries', '600', '--now')

        data = json.loads(ok(env, 'status', '--json'))

        assert data == [
            {
                'category': 'groceries',
                'cap_cents': 60000,
                'spent_cents': 0,
                'remaining_cents': 60000,
                'fraction': 0.0,
            }
        ]

    def test_bad_date_exits_2(self, env):
        assert run(env, 'status', '--date', 'soon').exit_code == 2
