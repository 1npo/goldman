import sqlite3
from contextlib import closing
from pathlib import Path

import pytest

from goldman.app.config import load_config
from goldman.app.doctor import (
    Check,
    Status,
    check_config,
    check_database,
    check_items,
    check_secrets,
    check_service,
    check_tokens,
    exit_code,
    render,
)
from goldman.core.errors import NotifierError, TokenStoreError
from goldman.core.models import ItemSource, ItemStatus
from tests import builders


def by_name(checks: list[Check]) -> dict[str, Check]:
    return {c.name: c for c in checks}


class TestCheckConfig:
    def test_found_file_is_ok(self, tmp_path):
        path = tmp_path / 'config.toml'
        path.write_text('timezone = "UTC"\n')

        check = check_config(load_config(path, {'HOME': str(tmp_path)}))

        assert check.status is Status.OK
        assert str(path) in check.detail

    def test_missing_file_warns_and_names_it(self, tmp_path):
        path = tmp_path / 'config.toml'

        check = check_config(load_config(path, {'HOME': str(tmp_path)}))

        assert check.status is Status.WARN
        assert str(path) in check.detail


class TestCheckSecrets:
    def test_set_secret_is_ok_and_never_shows_its_value(self):
        checks = by_name(check_secrets({'PLAID_SECRET': 'hunter2-doctor'}))

        assert checks['plaid-secret'].status is Status.OK
        assert all('hunter2-doctor' not in c.detail for c in checks.values())

    def test_unset_plaid_secrets_fail_naming_the_variable(self):
        checks = by_name(check_secrets({}))

        assert checks['plaid-client-id'].status is Status.FAIL
        assert 'PLAID_CLIENT_ID' in checks['plaid-client-id'].detail
        assert checks['plaid-secret'].status is Status.FAIL

    def test_unset_optional_secrets_only_warn(self):
        checks = by_name(check_secrets({}))

        for name in ('smtp-password', 'typesafe-api-key', 'gcp-home-key'):
            assert checks[name].status is Status.WARN

    def test_blank_value_counts_as_unset(self):
        checks = by_name(check_secrets({'SMTP_PASSWORD': '  '}))

        assert checks['smtp-password'].status is Status.WARN


class TestCheckTokens:
    def test_items_found_is_ok(self):
        check = check_tokens(lambda: [object()], 'pass entry x', 'production')

        assert check == Check(
            'token store', Status.OK, '1 production Item(s) in pass entry x'
        )

    def test_no_items_warns(self):
        check = check_tokens(lambda: [], 'pass entry x', 'sandbox')

        assert check.status is Status.WARN
        assert 'goldman link' in check.detail

    def test_unreadable_store_fails_with_its_message(self):
        def load():
            raise TokenStoreError('No pinentry: the password store is locked')

        check = check_tokens(load, 'pass entry x', 'production')

        assert check.status is Status.FAIL
        assert 'locked' in check.detail


def make_db(path: Path, *, version: int, mode: str) -> None:
    with closing(sqlite3.connect(path)) as conn:
        conn.execute(f'PRAGMA journal_mode = {mode}')
        conn.execute(f'PRAGMA user_version = {version}')


class TestCheckDatabase:
    def test_current_wal_database_is_ok(self, tmp_path):
        path = tmp_path / 'g.db'
        make_db(path, version=3, mode='wal')

        check = check_database(path, 3)

        assert check.status is Status.OK
        assert 'schema 3, WAL' in check.detail

    def test_missing_file_fails_and_suggests_migrate(self, tmp_path):
        check = check_database(tmp_path / 'g.db', 3)

        assert check.status is Status.FAIL
        assert 'goldman db migrate' in check.detail

    def test_old_schema_fails(self, tmp_path):
        path = tmp_path / 'g.db'
        make_db(path, version=2, mode='wal')

        check = check_database(path, 3)

        assert check.status is Status.FAIL
        assert 'version 2, expected 3' in check.detail

    def test_non_wal_journal_fails(self, tmp_path):
        path = tmp_path / 'g.db'
        make_db(path, version=3, mode='delete')

        check = check_database(path, 3)

        assert check.status is Status.FAIL
        assert 'not WAL' in check.detail

    def test_not_a_database_fails(self, tmp_path):
        path = tmp_path / 'g.db'
        path.write_text('this is not sqlite' * 100)

        check = check_database(path, 3)

        assert check.status is Status.FAIL

    def test_does_not_modify_the_file(self, tmp_path):
        path = tmp_path / 'g.db'
        make_db(path, version=3, mode='wal')
        before = path.read_bytes()

        check_database(path, 3)

        assert path.read_bytes() == before


class TestCheckItems:
    def test_all_ok(self):
        check = check_items([builders.item('a'), builders.item('b')])

        assert check.status is Status.OK
        assert '2 Item(s)' in check.detail

    def test_no_items_warns(self):
        assert check_items([]).status is Status.WARN

    def test_amazon_item_does_not_count_as_a_linked_item(self):
        amazon = builders.item('amazon', source=ItemSource.AMAZON)

        assert check_items([amazon]).status is Status.WARN

    def test_removed_items_do_not_count(self):
        removed = builders.item('a', status=ItemStatus.REMOVED)

        assert check_items([removed]).status is Status.WARN

    def test_item_needing_login_warns_and_names_it(self):
        bad = builders.item(
            'b', institution_name='Second Bank', status=ItemStatus.LOGIN_REQUIRED
        )

        check = check_items([builders.item('a'), bad])

        assert check.status is Status.WARN
        assert 'Second Bank (login_required)' in check.detail


class TestCheckService:
    def test_no_test_is_skipped(self):
        check = check_service('smtp', None, 'not set up')

        assert check == Check('smtp', Status.SKIP, 'not set up')

    def test_passing_test_is_ok_with_its_detail(self):
        check = check_service('smtp', lambda: 'logged in', 'x')

        assert check == Check('smtp', Status.OK, 'logged in')

    def test_goldman_error_is_a_failure(self):
        def test():
            raise NotifierError('Could not reach bridge.lan')

        check = check_service('smtp', test, 'x')

        assert check == Check('smtp', Status.FAIL, 'Could not reach bridge.lan')


class TestExitCode:
    def test_any_failure_is_1(self):
        checks = [Check('a', Status.OK, ''), Check('b', Status.FAIL, '')]

        assert exit_code(checks) == 1

    def test_warnings_and_skips_are_0(self):
        checks = [Check('a', Status.WARN, ''), Check('b', Status.SKIP, '')]

        assert exit_code(checks) == 0


class TestRender:
    def test_pads_the_status(self):
        assert render(Check('smtp', Status.OK, 'fine')) == 'OK    smtp: fine'

    @pytest.mark.parametrize('status', list(Status))
    def test_every_status_renders(self, status):
        assert render(Check('x', status, 'y')).startswith(status.value.upper())
