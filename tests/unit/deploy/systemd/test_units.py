import configparser
from pathlib import Path

import pytest

from goldman.core.reports import REPORT_KINDS

UNITS = Path(__file__).parents[4] / 'deploy' / 'systemd'
HARDENING = {
    'NoNewPrivileges': 'yes',
    'PrivateTmp': 'yes',
    'ProtectSystem': 'strict',
    'ReadWritePaths': '%h/.local/share/goldman',
}
PASS_ENV = '"PASSWORD_STORE_GPG_OPTS=--pinentry-mode=error"'


def load(name: str) -> configparser.ConfigParser:
    parser = configparser.ConfigParser(strict=False, interpolation=None)
    parser.optionxform = str
    parser.read_string((UNITS / name).read_text())
    return parser


class TestServices:
    @pytest.mark.parametrize('name', ['goldman-sync.service', 'goldman-report@.service'])
    def test_runs_once_with_a_locked_store_failing_fast(self, name):
        service = load(name)['Service']

        assert service['Type'] == 'oneshot'
        assert service['Environment'] == PASS_ENV

    @pytest.mark.parametrize('name', ['goldman-sync.service', 'goldman-report@.service'])
    def test_is_hardened(self, name):
        service = load(name)['Service']

        assert {k: service[k] for k in HARDENING} == HARDENING

    def test_sync_fills_plaid_secrets_from_pass_and_runs_sync(self):
        command = load('goldman-sync.service')['Service']['ExecStart']

        assert command.startswith("/bin/sh -c 'set -e;")
        assert 'PLAID_SECRET="$$(pass show plaid/secret)"' in command
        assert command.endswith("exec %h/.local/bin/goldman sync'")

    def test_sync_fills_the_smtp_password_for_alerts(self):
        command = load('goldman-sync.service')['Service']['ExecStart']

        assert 'SMTP_PASSWORD="$$(pass show proton-bridge-smtp)"' in command
        assert 'export PLAID_CLIENT_ID PLAID_SECRET TYPESAFE_API_KEY SMTP_PASSWORD;' in (
            command
        )

    def test_report_fills_the_smtp_password_and_passes_the_instance(self):
        command = load('goldman-report@.service')['Service']['ExecStart']

        assert 'SMTP_PASSWORD="$$(pass show proton-bridge-smtp)"' in command
        assert command.endswith("exec %h/.local/bin/goldman report %i'")

    def test_listen_runs_continuously_and_restarts_with_backoff(self):
        unit = load('goldman-listen.service')
        service = unit['Service']

        assert service['Type'] == 'simple'
        assert service['Environment'] == PASS_ENV
        assert (service['Restart'], service['RestartSec']) == ('on-failure', '30')
        assert service['RestartMaxDelaySec'] == '15min'
        assert unit['Install']['WantedBy'] == 'default.target'

    def test_listen_is_hardened(self):
        service = load('goldman-listen.service')['Service']

        assert {k: service[k] for k in HARDENING} == HARDENING

    def test_listen_fills_every_secret_including_the_gcp_key(self):
        command = load('goldman-listen.service')['Service']['ExecStart']

        assert command.startswith("/bin/sh -c 'set -e;")
        assert 'GCP_HOME_KEY="$$(pass show gcp/home-key.json)"' in command
        assert (
            'export PLAID_CLIENT_ID PLAID_SECRET TYPESAFE_API_KEY SMTP_PASSWORD '
            'GCP_HOME_KEY;'
        ) in command
        assert command.endswith("exec %h/.local/bin/goldman listen'")

    def test_secret_values_are_not_in_any_unit(self):
        text = ''.join(p.read_text() for p in UNITS.iterdir())

        assert 'access-' not in text


class TestTimers:
    def test_sync_runs_every_four_hours_and_catches_up(self):
        timer = load('goldman-sync.timer')

        assert timer['Timer']['OnCalendar'] == '*-*-* 00/4:15:00'
        assert timer['Timer']['Persistent'] == 'true'
        assert timer['Timer']['RandomizedDelaySec'] == '5m'
        assert timer['Install']['WantedBy'] == 'timers.target'

    @pytest.mark.parametrize(
        ('kind', 'calendar'),
        [
            ('daily', '*-*-* 07:00'),
            ('weekly', 'Mon *-*-* 07:05'),
            ('monthly', '*-*-01 07:10'),
            ('quarterly', '*-01,04,07,10-01 07:15'),
            ('annual', '*-01-01 07:20'),
        ],
    )
    def test_report_timer_starts_its_service_instance(self, kind, calendar):
        timer = load(f'goldman-report-{kind}.timer')

        assert timer['Timer']['OnCalendar'] == calendar
        assert timer['Timer']['Persistent'] == 'true'
        assert timer['Timer']['Unit'] == f'goldman-report@{kind}.service'
        assert timer['Install']['WantedBy'] == 'timers.target'

    def test_every_report_kind_has_a_timer(self):
        names = {p.name for p in UNITS.glob('goldman-report-*.timer')}

        assert names == {f'goldman-report-{kind}.timer' for kind in REPORT_KINDS}


class TestRefresh:
    def test_service_refreshes_waits_then_syncs(self):
        exec_start = load('goldman-refresh.service')['Service']['ExecStart']

        assert (
            '%h/.local/bin/goldman sync --refresh; sleep 120; '
            'exec %h/.local/bin/goldman sync'
        ) in exec_start

    def test_service_fills_the_same_secrets_as_sync(self):
        refresh = load('goldman-refresh.service')['Service']['ExecStart']

        for variable in ('PLAID_CLIENT_ID', 'PLAID_SECRET', 'SMTP_PASSWORD'):
            assert f'{variable}="$$(pass show' in refresh

    def test_service_is_hardened_and_fails_fast_when_locked(self):
        service = load('goldman-refresh.service')['Service']

        assert service['Type'] == 'oneshot'
        assert service['Environment'] == PASS_ENV
        assert {k: service[k] for k in HARDENING} == HARDENING

    def test_timer_runs_before_the_daily_report(self):
        timer = load('goldman-refresh.timer')

        assert timer['Timer']['OnCalendar'] == '*-*-* 06:45'
        assert timer['Timer']['Persistent'] == 'true'
        assert timer['Install']['WantedBy'] == 'timers.target'


class TestBackup:
    def test_service_runs_the_backup_without_needing_secrets(self):
        service = load('goldman-backup.service')['Service']

        assert service['Type'] == 'oneshot'
        assert service['ExecStart'] == '%h/.local/bin/goldman db backup'
        assert 'pass show' not in service['ExecStart']

    def test_service_is_hardened(self):
        service = load('goldman-backup.service')['Service']

        assert {k: service[k] for k in HARDENING} == HARDENING

    def test_timer_runs_nightly_and_catches_up(self):
        timer = load('goldman-backup.timer')

        assert timer['Timer']['OnCalendar'] == '*-*-* 03:30'
        assert timer['Timer']['Persistent'] == 'true'
        assert timer['Install']['WantedBy'] == 'timers.target'
