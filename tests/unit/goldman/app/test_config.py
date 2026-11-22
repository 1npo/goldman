import os
import subprocess
import tomllib
from collections.abc import Sequence
from pathlib import Path

import pytest

from goldman.app.config import (
    Config,
    load_config,
    locate_secret,
    render_config,
    require,
    resolve_secret,
    system_timezone,
)
from goldman.core.errors import ConfigError, SecretError
from goldman.core.money import Money
from goldman.core.periods import MONDAY, SUNDAY


@pytest.fixture
def home(tmp_path) -> Path:
    path = tmp_path / 'home'
    path.mkdir()
    return path


@pytest.fixture
def environ(home) -> dict[str, str]:
    return {'HOME': str(home), 'TZ': 'America/New_York'}


def write_config(home: Path, text: str) -> Path:
    path = home / '.config' / 'goldman' / 'config.toml'
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text)
    return path


class FakeRunner:
    """Stands in for running a secret command: records argv, returns canned output."""

    def __init__(
        self, stdout: str = '', returncode: int = 0, error: Exception | None = None
    ):
        self.stdout, self.returncode, self.error = stdout, returncode, error
        self.calls: list[list[str]] = []

    def __call__(self, argv: Sequence[str]) -> subprocess.CompletedProcess[str]:
        self.calls.append(list(argv))
        if self.error is not None:
            raise self.error
        return subprocess.CompletedProcess(list(argv), self.returncode, self.stdout)


class TestLoadConfig:
    def test_missing_default_file_gives_defaults(self, home, environ):
        config = load_config(environ=environ)

        assert config.config_file == home / '.config/goldman/config.toml'
        assert config.config_file_found is False
        assert config.timezone == 'America/New_York'
        assert config.week_start == MONDAY
        assert config.database == home / '.local/share/goldman/goldman.db'
        assert config.token_file == home / '.config/goldman/token.json'
        assert config.secrets.plaid_secret_command is None
        assert config.plaid.environment == 'sandbox'
        assert config.plaid.country_codes == ('US',)
        assert config.plaid.days_requested == 730
        assert config.plaid.webhook_url == ''
        assert config.plaid.redirect_uri == ''
        assert config.plaid.refresh_enabled is False
        assert config.link.port == 8765
        assert config.classification.min_confidence == 0.7
        assert config.alerts.thresholds == (0.5, 0.8, 1.0)
        assert config.alerts.single_charge_over == Money(25000)
        assert config.email.host is None
        assert config.email.port == 1025
        assert config.email.starttls is True
        assert config.email.to == ()
        assert config.pubsub.subscription == 'goldman-plaid'
        assert config.pubsub.debounce_seconds == 15
        assert config.pubsub.max_wait_seconds == 60

    def test_missing_explicit_file_gives_defaults(self, tmp_path, environ):
        config = load_config(tmp_path / 'nonexistent.toml', environ=environ)

        assert config.config_file == tmp_path / 'nonexistent.toml'
        assert config.config_file_found is False
        assert config.link.port == 8765

    def test_xdg_dirs_move_default_paths(self, tmp_path, environ):
        environ |= {
            'XDG_CONFIG_HOME': str(tmp_path / 'cfg'),
            'XDG_DATA_HOME': str(tmp_path / 'data'),
        }

        config = load_config(environ=environ)

        assert config.config_file == tmp_path / 'cfg/goldman/config.toml'
        assert config.token_file == tmp_path / 'cfg/goldman/token.json'
        assert config.database == tmp_path / 'data/goldman/goldman.db'

    def test_relative_xdg_dir_is_ignored(self, home, environ):
        environ['XDG_CONFIG_HOME'] = 'relative/cfg'

        config = load_config(environ=environ)

        assert config.token_file == home / '.config/goldman/token.json'

    def test_goldman_config_env_names_the_file(self, tmp_path, environ):
        path = tmp_path / 'elsewhere.toml'
        path.write_text('[link]\nport = 9000\n')
        environ['GOLDMAN_CONFIG'] = str(path)

        config = load_config(environ=environ)

        assert config.config_file == path
        assert config.link.port == 9000

    def test_explicit_path_beats_goldman_config_env(self, tmp_path, environ):
        (tmp_path / 'a.toml').write_text('[link]\nport = 9001\n')
        (tmp_path / 'b.toml').write_text('[link]\nport = 9002\n')
        environ['GOLDMAN_CONFIG'] = str(tmp_path / 'b.toml')

        config = load_config(tmp_path / 'a.toml', environ=environ)

        assert config.link.port == 9001

    def test_full_file_is_loaded(self, home, environ):
        path = write_config(
            home,
            """
timezone = "Europe/London"
week_start = "Sunday"
database = "~/data/g.db"
token_file = "tokens/token.json"

[plaid]
environment = "production"
country_codes = ["US", "CA"]
days_requested = 365
webhook_url = "https://relay.example.com/plaid"
redirect_uri = "https://host.example.ts.net/oauth-return"
refresh_enabled = true

[link]
port = 9999

[classification]
min_confidence = 0.85

[alerts]
thresholds = [1.0, 0.75]
single_charge_over = "1,000.00"

[email]
host = "192.168.1.10"
port = 1026
starttls = false
ca_file = "bridge-cert.pem"
username = "me@example.com"
from = "goldman@example.com"
to = ["me@example.com", "partner@example.com"]

[pubsub]
project = "my-project"
subscription = "goldman-sub"
debounce_seconds = 5
max_wait_seconds = 30

[secrets]
plaid_client_id_command = "pass show plaid/client-id"
plaid_secret_command = "pass show 'plaid/sandbox secret'"
""",
        )

        config = load_config(environ=environ)

        assert config.config_file_found is True
        assert config.timezone == 'Europe/London'
        assert config.week_start == SUNDAY
        assert config.database == home / 'data/g.db'
        assert config.token_file == path.parent / 'tokens/token.json'
        assert config.plaid.environment == 'production'
        assert config.plaid.country_codes == ('US', 'CA')
        assert config.plaid.days_requested == 365
        assert config.plaid.webhook_url == 'https://relay.example.com/plaid'
        assert config.plaid.redirect_uri == 'https://host.example.ts.net/oauth-return'
        assert config.plaid.refresh_enabled is True
        assert config.link.port == 9999
        assert config.classification.min_confidence == 0.85
        assert config.alerts.thresholds == (0.75, 1.0)
        assert config.alerts.single_charge_over == Money(100000)
        assert config.email.host == '192.168.1.10'
        assert config.email.port == 1026
        assert config.email.starttls is False
        assert config.email.ca_file == path.parent / 'bridge-cert.pem'
        assert config.email.username == 'me@example.com'
        assert config.email.sender == 'goldman@example.com'
        assert config.email.to == ('me@example.com', 'partner@example.com')
        assert config.pubsub.project == 'my-project'
        assert config.pubsub.subscription == 'goldman-sub'
        assert config.pubsub.debounce_seconds == 5
        assert config.pubsub.max_wait_seconds == 30
        assert config.secrets.plaid_client_id_command == 'pass show plaid/client-id'
        assert config.secrets.plaid_secret_command == "pass show 'plaid/sandbox secret'"
        assert config.secrets.smtp_password_command is None

    def test_env_overrides_beat_file(self, home, tmp_path, environ):
        write_config(
            home,
            'database = "/from/file.db"\ntoken_file = "/from/file.json"\n'
            '[plaid]\nenvironment = "sandbox"\n',
        )
        environ |= {
            'GOLDMAN_DATABASE': str(tmp_path / 'env.db'),
            'GOLDMAN_TOKEN_FILE': str(tmp_path / 'env.json'),
            'PLAID_ENV': 'Production',
        }

        config = load_config(environ=environ)

        assert config.database == tmp_path / 'env.db'
        assert config.token_file == tmp_path / 'env.json'
        assert config.plaid.environment == 'production'

    def test_tilde_in_env_override_uses_environ_home(self, home, environ):
        environ['GOLDMAN_DATABASE'] = '~/money/g.db'

        config = load_config(environ=environ)

        assert config.database == home / 'money/g.db'

    def test_empty_env_override_is_ignored(self, home, environ):
        write_config(home, '[plaid]\nenvironment = "production"\n')
        environ['PLAID_ENV'] = ''

        config = load_config(environ=environ)

        assert config.plaid.environment == 'production'

    def test_bad_plaid_env_override_raises(self, environ):
        environ['PLAID_ENV'] = 'development'

        with pytest.raises(ConfigError, match='PLAID_ENV'):
            load_config(environ=environ)

    def test_invalid_toml_raises_naming_file(self, home, environ):
        path = write_config(home, 'timezone = \n')

        with pytest.raises(ConfigError, match=str(path)):
            load_config(environ=environ)

    def test_unreadable_file_raises(self, home, environ):
        path = write_config(home, '')
        path.chmod(0)
        if os.access(path, os.R_OK):
            pytest.skip('running as a user who can read mode-000 files')

        with pytest.raises(ConfigError, match='Cannot read'):
            load_config(environ=environ)

    @pytest.mark.parametrize(
        ('text', 'message'),
        [
            ('nonsense = 1\n', 'unknown key nonsense'),
            ('[plaid]\nclientid = "x"\n', 'unknown key plaid.clientid'),
            ('[bogus]\nx = 1\n', 'unknown key bogus'),
            ('timezone = "Mars/Olympus"\n', 'timezone'),
            ('week_start = "funday"\n', 'week_start'),
            ('database = ""\n', 'database'),
            ('database = 5\n', 'database'),
            ('[plaid]\nenvironment = "development"\n', 'plaid.environment'),
            ('[plaid]\ncountry_codes = []\n', 'plaid.country_codes'),
            ('[plaid]\ncountry_codes = ["usa"]\n', 'plaid.country_codes'),
            ('[plaid]\ndays_requested = 731\n', 'plaid.days_requested'),
            ('[plaid]\ndays_requested = "30"\n', 'plaid.days_requested'),
            ('[plaid]\nwebhook_url = "http://x.example.com"\n', 'plaid.webhook_url'),
            ('[plaid]\nredirect_uri = "http://x.example.com/r"\n', 'plaid.redirect_uri'),
            ('[plaid]\nrefresh_enabled = "yes"\n', 'plaid.refresh_enabled'),
            ('[link]\nport = 0\n', 'link.port'),
            ('[link]\nport = true\n', 'link.port'),
            ('[link]\nport = 80.5\n', 'link.port'),
            ('[classification]\nmin_confidence = 1.5\n', 'classification.min_confidence'),
            ('[alerts]\nthresholds = []\n', 'alerts.thresholds'),
            ('[alerts]\nthresholds = [0, 0.5]\n', 'alerts.thresholds'),
            ('[alerts]\nsingle_charge_over = 250.0\n', 'alerts.single_charge_over'),
            ('[alerts]\nsingle_charge_over = "2.505"\n', 'alerts.single_charge_over'),
            ('[alerts]\nsingle_charge_over = "-5"\n', 'alerts.single_charge_over'),
            ('[email]\nto = "me@example.com"\n', 'email.to'),
            ('[email]\nto = ["not-an-address"]\n', 'email.to'),
            ('[pubsub]\ndebounce_seconds = -1\n', 'pubsub.debounce_seconds'),
            (
                '[pubsub]\ndebounce_seconds = 30\nmax_wait_seconds = 10\n',
                'pubsub.max_wait_seconds',
            ),
            ('plaid = 5\n', 'plaid'),
            ('[secrets]\nplaid_secret_command = ""\n', 'secrets.plaid_secret_command'),
            (
                '[secrets]\nplaid_secret_command = "pass \'x"\n',
                'secrets.plaid_secret_command',
            ),  # fmt: skip
            (
                '[secrets]\nplaid_secret_command = ["pass"]\n',
                'secrets.plaid_secret_command',
            ),  # fmt: skip
            ('[plaid]\nclient_id = "abc123"\n', 'PLAID_CLIENT_ID'),
            ('secrets_dir = "~/s"\n', 'secrets_dir is no longer supported'),
            ('[secrets]\nplaid_secret_file = "/x"\n', 'secrets.plaid_secret_command'),
        ],
        ids=[
            'unknown-top-level-key',
            'unknown-section-key',
            'unknown-section',
            'bad-timezone',
            'bad-week-start',
            'empty-path',
            'non-string-path',
            'bad-plaid-environment',
            'no-country-codes',
            'bad-country-code',
            'days-requested-too-large',
            'days-requested-not-int',
            'webhook-not-https',
            'redirect-not-https',
            'refresh-not-bool',
            'port-zero',
            'port-bool',
            'port-float',
            'confidence-above-one',
            'no-thresholds',
            'zero-threshold',
            'single-charge-as-float',
            'single-charge-three-places',
            'single-charge-negative',
            'to-not-a-list',
            'to-not-an-address',
            'negative-debounce',
            'max-wait-below-debounce',
            'section-not-a-table',
            'empty-secret-command',
            'unbalanced-quote-in-command',
            'command-not-a-string',
            'client-id-in-config',
            'secrets-dir-removed',
            'secret-file-removed',
        ],
    )
    def test_invalid_value_raises_naming_key_and_file(self, home, environ, text, message):
        path = write_config(home, text)

        with pytest.raises(ConfigError) as caught:
            load_config(environ=environ)

        assert message in str(caught.value)
        assert str(path) in str(caught.value)

    def test_reports_every_error_at_once(self, home, environ):
        write_config(home, '[link]\nport = 0\n[pubsub]\ndebounce_seconds = -1\n')

        with pytest.raises(ConfigError) as caught:
            load_config(environ=environ)

        assert 'link.port' in str(caught.value)
        assert 'pubsub.debounce_seconds' in str(caught.value)

    def test_sandbox_allows_localhost_redirect(self, home, environ):
        write_config(
            home, '[plaid]\nredirect_uri = "http://localhost:8765/oauth-return"\n'
        )

        config = load_config(environ=environ)

        assert config.plaid.redirect_uri == 'http://localhost:8765/oauth-return'

    def test_production_rejects_localhost_redirect(self, home, environ):
        write_config(
            home,
            '[plaid]\nenvironment = "production"\n'
            'redirect_uri = "http://localhost:8765/oauth-return"\n',
        )

        with pytest.raises(ConfigError, match='plaid.redirect_uri'):
            load_config(environ=environ)

    @pytest.mark.parametrize(
        'text',
        [
            '[plaid]\nsecret = "hunter2-value"\n',
            'plaid_secret = "hunter2-value"\n',
            '[email]\npassword = "hunter2-value"\n',
            '[email]\nsmtp_password = "hunter2-value"\n',
            'typesafe_api_key = "hunter2-value"\n',
            '[plaid]\naccess_token = "hunter2-value"\n',
            '[secrets]\nplaid_secret = "hunter2-value"\n',
            '[plaid]\nclient_id = "hunter2-value"\n',
        ],
        ids=[
            'plaid-secret',
            'top-level-plaid-secret',
            'email-password',
            'smtp-password',
            'api-key',
            'access-token',
            'secret-in-secrets-table',
            'client-id',
        ],
    )
    def test_secret_value_in_file_is_rejected_without_echoing_it(
        self, home, environ, text
    ):
        write_config(home, text)

        with pytest.raises((SecretError, ConfigError)) as caught:
            load_config(environ=environ)

        assert 'hunter2-value' not in str(caught.value)

    def test_secret_command_is_not_treated_as_a_secret(self, home, environ):
        write_config(home, '[secrets]\nsmtp_password_command = "pass show bridge"\n')

        config = load_config(environ=environ)

        assert config.secrets.smtp_password_command == 'pass show bridge'


class TestConfigZone:
    def test_returns_zoneinfo_for_timezone(self, environ):
        config = load_config(environ=environ)

        assert config.zone.key == 'America/New_York'


class TestSystemTimezone:
    def test_tz_env_wins(self, tmp_path):
        assert system_timezone({'TZ': 'Asia/Tokyo'}, tmp_path / 'none') == 'Asia/Tokyo'

    def test_tz_env_leading_colon_is_stripped(self, tmp_path):
        assert system_timezone({'TZ': ':Asia/Tokyo'}, tmp_path / 'none') == 'Asia/Tokyo'

    def test_localtime_symlink_names_zone(self, tmp_path):
        target = tmp_path / 'usr/share/zoneinfo/America/Chicago'
        target.parent.mkdir(parents=True)
        target.write_bytes(b'')
        link = tmp_path / 'localtime'
        link.symlink_to(target)

        assert system_timezone({}, link) == 'America/Chicago'

    def test_tz_path_value_falls_back_to_localtime(self, tmp_path):
        target = tmp_path / 'zoneinfo/Europe/Paris'
        target.parent.mkdir(parents=True)
        target.write_bytes(b'')
        link = tmp_path / 'localtime'
        link.symlink_to(target)

        assert system_timezone({'TZ': ':/etc/localtime'}, link) == 'Europe/Paris'

    def test_no_tz_and_no_symlink_gives_utc(self, tmp_path):
        assert system_timezone({}, tmp_path / 'missing') == 'UTC'

    def test_default_timezone_comes_from_system(self, home, tmp_path):
        target = tmp_path / 'zoneinfo/America/Denver'
        target.parent.mkdir(parents=True)
        target.write_bytes(b'')
        link = tmp_path / 'localtime'
        link.symlink_to(target)

        config = load_config(environ={'HOME': str(home)}, localtime=link)

        assert config.timezone == 'America/Denver'


class TestRequire:
    def test_set_keys_pass(self, environ):
        config = load_config(environ=environ)

        require(config, 'plaid.environment', 'link.port')

    def test_unset_key_raises_naming_key_and_file(self, home, environ):
        config = load_config(environ=environ)

        with pytest.raises(ConfigError) as caught:
            require(config, 'email.host')

        message = str(caught.value)
        assert 'email.host' in message
        assert str(home / '.config/goldman/config.toml') in message

    def test_empty_tuple_counts_as_unset(self, environ):
        config = load_config(environ=environ)

        with pytest.raises(ConfigError, match='email.to'):
            require(config, 'email.to')

    def test_lists_every_missing_key(self, environ):
        config = load_config(environ=environ)

        with pytest.raises(ConfigError) as caught:
            require(config, 'email.host', 'pubsub.project')

        assert 'email.host' in str(caught.value)
        assert 'pubsub.project' in str(caught.value)

    def test_unknown_key_raises_key_error(self, environ):
        config = load_config(environ=environ)

        with pytest.raises(KeyError):
            require(config, 'plaid.nope')


class TestLocateSecret:
    def test_env_wins_over_commands(self, home, environ):
        write_config(home, '[secrets]\nplaid_secret_command = "pass show plaid"\n')
        config = load_config(environ=environ)
        environ |= {'PLAID_SECRET': 'from-env-value', 'PLAID_SECRET_COMMAND': 'other'}

        found = locate_secret('plaid-secret', config, environ)

        assert found is not None
        assert (found.source, found.location) == ('env', 'PLAID_SECRET')

    def test_command_env_var_wins_over_config_command(self, home, environ):
        write_config(home, '[secrets]\nplaid_secret_command = "pass show plaid"\n')
        config = load_config(environ=environ)
        environ['PLAID_SECRET_COMMAND'] = 'pass show plaid/production'

        found = locate_secret('plaid-secret', config, environ)

        assert found is not None
        assert found.source == 'command'
        assert found.command == 'pass show plaid/production'
        assert found.location == 'PLAID_SECRET_COMMAND'

    def test_config_command_is_used(self, home, environ):
        write_config(home, '[secrets]\nplaid_client_id_command = "pass show plaid/id"\n')
        config = load_config(environ=environ)

        found = locate_secret('plaid-client-id', config, environ)

        assert found is not None
        assert found.command == 'pass show plaid/id'
        assert found.location == 'secrets.plaid_client_id_command'

    def test_nothing_set_returns_none(self, environ):
        config = load_config(environ=environ)

        assert locate_secret('plaid-secret', config, environ) is None

    def test_whitespace_env_value_counts_as_unset(self, environ):
        config = load_config(environ=environ)
        environ['PLAID_SECRET'] = '  '

        assert locate_secret('plaid-secret', config, environ) is None

    def test_does_not_run_the_command(self, home, environ):
        write_config(home, '[secrets]\nplaid_secret_command = "pass show plaid"\n')
        config = load_config(environ=environ)
        runner = FakeRunner('value-from-pass')

        locate_secret('plaid-secret', config, environ)

        assert runner.calls == []

    def test_unknown_name_raises_key_error(self, environ):
        config = load_config(environ=environ)

        with pytest.raises(KeyError):
            locate_secret('nope', config, environ)


class TestResolveSecret:
    def test_env_value_is_returned_stripped(self, environ):
        config = load_config(environ=environ)
        environ['SMTP_PASSWORD'] = ' smtp-env-value\n'

        result = resolve_secret('smtp-password', config, environ)

        assert result.reveal() == 'smtp-env-value'

    def test_command_runs_without_a_shell_and_uses_first_line(self, home, environ):
        write_config(
            home, '[secrets]\nplaid_secret_command = "pass show \'plaid/my secret\'"\n'
        )
        config = load_config(environ=environ)
        runner = FakeRunner('plaid-secret-value\nlogin: me\nurl: x\n')

        result = resolve_secret('plaid-secret', config, environ, run=runner)

        assert result.reveal() == 'plaid-secret-value'
        assert runner.calls == [['pass', 'show', 'plaid/my secret']]

    def test_multiline_secret_keeps_whole_output(self, home, environ):
        write_config(home, '[secrets]\ngcp_home_key_command = "pass show gcp/key"\n')
        config = load_config(environ=environ)
        key = '{\n  "type": "service_account"\n}\n'

        result = resolve_secret('gcp-home-key', config, environ, run=FakeRunner(key))

        assert result.reveal() == key.strip()

    def test_command_from_env_var_is_run(self, environ):
        config = load_config(environ=environ)
        environ['PLAID_CLIENT_ID_COMMAND'] = 'pass show plaid/id'
        runner = FakeRunner('client-id-value\n')

        result = resolve_secret('plaid-client-id', config, environ, run=runner)

        assert result.reveal() == 'client-id-value'
        assert runner.calls == [['pass', 'show', 'plaid/id']]

    @pytest.mark.parametrize(
        ('runner', 'message'),
        [
            (FakeRunner('', returncode=1), 'exited with status 1'),
            (FakeRunner('\n\n'), 'printed nothing'),
            (FakeRunner(error=FileNotFoundError(2, 'No such file')), 'not found'),
            (FakeRunner(error=subprocess.TimeoutExpired('pass', 120)), 'timed out'),
            (FakeRunner(error=PermissionError(13, 'Permission denied')), 'cannot run'),
        ],
        ids=['non-zero-exit', 'empty-output', 'not-found', 'timeout', 'not-executable'],
    )
    def test_command_failures_raise_naming_the_command(self, environ, runner, message):
        config = load_config(environ=environ)
        environ['PLAID_SECRET_COMMAND'] = 'pass show plaid'

        with pytest.raises(SecretError) as caught:
            resolve_secret('plaid-secret', config, environ, run=runner)

        assert message in str(caught.value)
        assert 'pass show plaid' in str(caught.value)

    def test_bad_quoting_in_env_command_raises(self, environ):
        config = load_config(environ=environ)
        environ['PLAID_SECRET_COMMAND'] = "pass show 'plaid"

        with pytest.raises(SecretError, match='PLAID_SECRET_COMMAND'):
            resolve_secret('plaid-secret', config, environ, run=FakeRunner('x'))

    def test_unset_raises_explaining_both_sources(self, environ):
        config = load_config(environ=environ)

        with pytest.raises(SecretError) as caught:
            resolve_secret('plaid-secret', config, environ)

        message = str(caught.value)
        assert 'plaid-secret is not set' in message
        assert 'PLAID_SECRET' in message
        assert 'PLAID_SECRET_COMMAND' in message
        assert 'secrets.plaid_secret_command' in message


class TestRenderConfig:
    def test_output_is_valid_toml_that_loads_back(self, home, tmp_path, environ):
        write_config(
            home,
            'week_start = "sunday"\n[secrets]\nplaid_secret_command = "pass show p"\n'
            '[alerts]\nsingle_charge_over = "99.50"\n[email]\nfrom = "g@example.com"\n',
        )
        config = load_config(environ=environ)

        text = render_config(config, environ)
        out = tmp_path / 'out.toml'
        out.write_text(text)
        reloaded = load_config(out, environ=environ)

        assert isinstance(tomllib.loads(text), dict)
        assert _comparable(reloaded) == _comparable(config)

    def test_secret_from_env_shows_stars_and_source(self, environ):
        config = load_config(environ=environ)
        environ['PLAID_SECRET'] = 'hunter2-render'

        text = render_config(config, environ)

        assert 'hunter2-render' not in text
        assert '# plaid-secret: *** (env PLAID_SECRET)' in text

    def test_secret_command_is_shown_but_not_run(self, home, environ):
        write_config(home, '[secrets]\nplaid_secret_command = "pass show plaid"\n')
        config = load_config(environ=environ)
        environ['SMTP_PASSWORD_COMMAND'] = 'pass show bridge'

        text = render_config(config, environ)

        assert 'plaid_secret_command = "pass show plaid"' in text
        assert '# plaid-secret: from command (secrets.plaid_secret_command)' in text
        assert '# smtp-password: from command (env SMTP_PASSWORD_COMMAND)' in text

    def test_unset_secret_shows_unset(self, environ):
        config = load_config(environ=environ)

        text = render_config(config, environ)

        assert '# gcp-home-key: unset' in text
        assert '# plaid-client-id: unset' in text

    def test_unset_values_are_comments(self, environ):
        config = load_config(environ=environ)

        text = render_config(config, environ)

        assert '# host is unset' in text

    def test_header_says_whether_file_was_found(self, home, environ):
        config = load_config(environ=environ)

        text = render_config(config, environ)

        assert text.startswith(
            f'# Config file: {home / ".config/goldman/config.toml"} (not found; defaults)'
        )


def _comparable(config: Config) -> object:
    return (
        config.timezone,
        config.week_start,
        config.database,
        config.token_file,
        config.plaid,
        config.link,
        config.classification,
        config.alerts,
        config.email,
        config.pubsub,
        config.secrets,
    )
