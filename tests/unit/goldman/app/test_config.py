import os
import tomllib
from pathlib import Path

import pytest

from goldman.app.config import (
    Config,
    find_secret,
    load_config,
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


def write_secret(path: Path, value: str, mode: int = 0o600) -> Path:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(value)
    path.chmod(mode)
    return path


class TestLoadConfig:
    def test_missing_default_file_gives_defaults(self, home, environ):
        config = load_config(environ=environ)

        assert config.config_file == home / '.config/goldman/config.toml'
        assert config.config_file_found is False
        assert config.timezone == 'America/New_York'
        assert config.week_start == MONDAY
        assert config.database == home / '.local/share/goldman/goldman.db'
        assert config.token_file == home / '.config/goldman/token.json'
        assert config.secrets_dir == home / '.config/goldman/secrets'
        assert config.plaid.client_id is None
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
secrets_dir = "/run/goldman-secrets"

[plaid]
client_id = "abc123"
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
plaid_secret_file = "/etc/goldman/plaid"
""",
        )

        config = load_config(environ=environ)

        assert config.config_file_found is True
        assert config.timezone == 'Europe/London'
        assert config.week_start == SUNDAY
        assert config.database == home / 'data/g.db'
        assert config.token_file == path.parent / 'tokens/token.json'
        assert config.secrets_dir == Path('/run/goldman-secrets')
        assert config.plaid.client_id == 'abc123'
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
        assert config.secrets.plaid_secret_file == Path('/etc/goldman/plaid')
        assert config.secrets.smtp_password_file is None

    def test_env_overrides_beat_file(self, home, tmp_path, environ):
        write_config(
            home,
            'database = "/from/file.db"\ntoken_file = "/from/file.json"\n'
            '[plaid]\nclient_id = "file-id"\nenvironment = "sandbox"\n',
        )
        environ |= {
            'GOLDMAN_DATABASE': str(tmp_path / 'env.db'),
            'GOLDMAN_TOKEN_FILE': str(tmp_path / 'env.json'),
            'PLAID_ENV': 'Production',
            'PLAID_CLIENT_ID': 'env-id',
        }

        config = load_config(environ=environ)

        assert config.database == tmp_path / 'env.db'
        assert config.token_file == tmp_path / 'env.json'
        assert config.plaid.environment == 'production'
        assert config.plaid.client_id == 'env-id'

    def test_tilde_in_env_override_uses_environ_home(self, home, environ):
        environ['GOLDMAN_DATABASE'] = '~/money/g.db'

        config = load_config(environ=environ)

        assert config.database == home / 'money/g.db'

    def test_empty_env_override_is_ignored(self, home, environ):
        write_config(home, '[plaid]\nclient_id = "file-id"\n')
        environ['PLAID_CLIENT_ID'] = ''

        config = load_config(environ=environ)

        assert config.plaid.client_id == 'file-id'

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
            ('[secrets]\nplaid_secret_file = ""\n', 'secrets.plaid_secret_file'),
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
            'empty-secret-file',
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
        ],
        ids=[
            'plaid-secret',
            'top-level-plaid-secret',
            'email-password',
            'smtp-password',
            'api-key',
            'access-token',
            'secret-in-secrets-table',
        ],
    )
    def test_secret_value_in_file_is_rejected_without_echoing_it(
        self, home, environ, text
    ):
        write_config(home, text)

        with pytest.raises(SecretError) as caught:
            load_config(environ=environ)

        assert 'hunter2-value' not in str(caught.value)
        assert 'never go in config.toml' in str(caught.value)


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
        config = load_config(environ=environ | {'PLAID_CLIENT_ID': 'abc'})

        require(config, 'plaid.client_id', 'link.port')

    def test_unset_key_raises_naming_key_file_and_env(self, home, environ):
        config = load_config(environ=environ)

        with pytest.raises(ConfigError) as caught:
            require(config, 'plaid.client_id')

        message = str(caught.value)
        assert 'plaid.client_id' in message
        assert str(home / '.config/goldman/config.toml') in message
        assert 'PLAID_CLIENT_ID' in message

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


class TestFindSecret:
    def test_env_wins_over_file_and_credential(self, home, tmp_path, environ):
        config = load_config(environ=environ)
        write_secret(config.secrets_dir / 'plaid-secret', 'from-file-value')
        write_secret(tmp_path / 'creds/plaid-secret', 'from-cred-value')
        environ['PLAID_SECRET'] = 'from-env-value'

        found = find_secret('plaid-secret', config, environ, tmp_path / 'creds')

        assert found is not None
        assert found.secret.reveal() == 'from-env-value'
        assert found.source == 'env'
        assert found.location == 'PLAID_SECRET'

    def test_configured_file_wins_over_default_file(self, home, tmp_path, environ):
        write_secret(tmp_path / 'custom/plaid', 'configured-value\n')
        write_config(
            home, f'[secrets]\nplaid_secret_file = "{tmp_path / "custom/plaid"}"\n'
        )
        config = load_config(environ=environ)
        write_secret(config.secrets_dir / 'plaid-secret', 'default-file-value')

        found = find_secret('plaid-secret', config, environ, None)

        assert found is not None
        assert found.secret.reveal() == 'configured-value'
        assert found.source == 'file'
        assert found.location == str(tmp_path / 'custom/plaid')

    def test_default_file_in_secrets_dir_is_used(self, environ):
        config = load_config(environ=environ)
        write_secret(config.secrets_dir / 'smtp-password', '  bridge-pass-value \n')

        found = find_secret('smtp-password', config, environ, None)

        assert found is not None
        assert found.secret.reveal() == 'bridge-pass-value'
        assert found.source == 'file'

    def test_credential_used_when_no_env_or_file(self, tmp_path, environ):
        config = load_config(environ=environ)
        write_secret(tmp_path / 'creds/typesafe-api-key', 'cred-value-123')

        found = find_secret('typesafe-api-key', config, environ, tmp_path / 'creds')

        assert found is not None
        assert found.secret.reveal() == 'cred-value-123'
        assert found.source == 'credential'

    def test_credentials_directory_comes_from_environ(self, tmp_path, environ):
        config = load_config(environ=environ)
        write_secret(tmp_path / 'creds/gcp-home-key.json', '{"type": "service_account"}')
        environ['CREDENTIALS_DIRECTORY'] = str(tmp_path / 'creds')

        found = find_secret('gcp-home-key', config, environ)

        assert found is not None
        assert found.source == 'credential'

    def test_nothing_set_returns_none(self, tmp_path, environ):
        config = load_config(environ=environ)

        assert find_secret('plaid-secret', config, environ, tmp_path / 'creds') is None

    def test_missing_configured_file_raises(self, home, tmp_path, environ):
        write_config(home, f'[secrets]\nplaid_secret_file = "{tmp_path / "gone"}"\n')
        config = load_config(environ=environ)

        with pytest.raises(SecretError, match='plaid_secret_file'):
            find_secret('plaid-secret', config, environ, None)

    def test_empty_file_raises(self, environ):
        config = load_config(environ=environ)
        write_secret(config.secrets_dir / 'plaid-secret', '\n')

        with pytest.raises(SecretError, match='empty'):
            find_secret('plaid-secret', config, environ, None)

    def test_readable_by_others_logs_warning(self, environ, caplog):
        config = load_config(environ=environ)
        write_secret(config.secrets_dir / 'plaid-secret', 'world-readable-value', 0o644)

        found = find_secret('plaid-secret', config, environ, None)

        assert found is not None
        assert 'readable by other users' in caplog.text
        assert 'world-readable-value' not in caplog.text

    def test_unknown_name_raises_key_error(self, environ):
        config = load_config(environ=environ)

        with pytest.raises(KeyError):
            find_secret('nope', config, environ, None)


class TestResolveSecret:
    def test_returns_secret(self, environ):
        config = load_config(environ=environ)
        environ['SMTP_PASSWORD'] = 'smtp-env-value'

        assert (
            resolve_secret('smtp-password', config, environ).reveal() == 'smtp-env-value'
        )

    def test_unset_raises_explaining_each_source(self, environ):
        config = load_config(environ=environ)

        with pytest.raises(SecretError) as caught:
            resolve_secret('plaid-secret', config, environ, None)

        message = str(caught.value)
        assert 'PLAID_SECRET' in message
        assert 'plaid_secret_file' in message
        assert str(config.secrets_dir / 'plaid-secret') in message


class TestRenderConfig:
    def test_output_is_valid_toml_that_loads_back(self, home, tmp_path, environ):
        write_config(
            home,
            'week_start = "sunday"\n[plaid]\nclient_id = "abc"\n'
            '[alerts]\nsingle_charge_over = "99.50"\n[email]\nfrom = "g@example.com"\n',
        )
        config = load_config(environ=environ)

        text = render_config(config, environ, None)
        out = tmp_path / 'out.toml'
        out.write_text(text)
        reloaded = load_config(out, environ=environ)

        assert isinstance(tomllib.loads(text), dict)
        assert _comparable(reloaded) == _comparable(config)

    def test_secret_from_env_shows_stars_and_source(self, environ):
        config = load_config(environ=environ)
        environ['PLAID_SECRET'] = 'hunter2-render'

        text = render_config(config, environ, None)

        assert 'hunter2-render' not in text
        assert '# plaid-secret: *** (env PLAID_SECRET)' in text

    def test_secret_from_file_and_credential_show_source(self, tmp_path, environ):
        config = load_config(environ=environ)
        path = write_secret(config.secrets_dir / 'smtp-password', 'smtp-render-value')
        write_secret(tmp_path / 'creds/typesafe-api-key', 'ts-render-value')

        text = render_config(config, environ, tmp_path / 'creds')

        assert 'render-value' not in text
        assert f'# smtp-password: *** (file {path})' in text
        assert (
            f'# typesafe-api-key: *** (credential {tmp_path / "creds/typesafe-api-key"})'
            in text
        )

    def test_unset_secret_shows_unset(self, environ):
        config = load_config(environ=environ)

        text = render_config(config, environ, None)

        assert '# gcp-home-key: unset' in text

    def test_broken_secret_shows_error_without_crashing(self, home, tmp_path, environ):
        write_config(home, f'[secrets]\nplaid_secret_file = "{tmp_path / "gone"}"\n')
        config = load_config(environ=environ)

        text = render_config(config, environ, None)

        assert '# plaid-secret: error:' in text

    def test_unset_values_are_comments(self, environ):
        config = load_config(environ=environ)

        text = render_config(config, environ, None)

        assert '# client_id is unset' in text

    def test_header_says_whether_file_was_found(self, home, environ):
        config = load_config(environ=environ)

        text = render_config(config, environ, None)

        assert text.startswith(
            f'# Config file: {home / ".config/goldman/config.toml"} (not found; defaults)'
        )


def _comparable(config: Config) -> object:
    return (
        config.timezone,
        config.week_start,
        config.database,
        config.token_file,
        config.secrets_dir,
        config.plaid,
        config.link,
        config.classification,
        config.alerts,
        config.email,
        config.pubsub,
        config.secrets,
    )
