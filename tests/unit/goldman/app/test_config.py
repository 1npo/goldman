import os
import tomllib
from pathlib import Path

import pytest

from goldman.app.config import (
    Config,
    load_config,
    render_config,
    require,
    resolve_secret,
    secret_is_set,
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


class TestLoadConfig:
    def test_missing_default_file_gives_defaults(self, home, environ):
        config = load_config(environ=environ)

        assert config.config_file == home / '.config/goldman/config.toml'
        assert config.config_file_found is False
        assert config.timezone == 'America/New_York'
        assert config.week_start == MONDAY
        assert config.database == home / '.local/share/goldman/goldman.db'
        assert config.token_entry == 'goldman/token.json'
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
        assert config.database == tmp_path / 'data/goldman/goldman.db'

    def test_relative_xdg_dir_is_ignored(self, home, environ):
        environ['XDG_CONFIG_HOME'] = 'relative/cfg'

        config = load_config(environ=environ)

        assert config.token_entry == 'goldman/token.json'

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
token_entry = "money/tokens.json"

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

[alerts.category_limits]
dining = "50.00"
"Eating Out" = "75"

[email]
host = "192.168.1.10"
port = 1026
starttls = false
ca_file = "bridge-cert.pem"
username = "me@example.com"
from = "goldman@example.com"
to = ["me@example.com", "partner@example.com"]

[pubsub]
subscription = "goldman-sub"
debounce_seconds = 5
max_wait_seconds = 30
""",
        )

        config = load_config(environ=environ)

        assert config.config_file_found is True
        assert config.timezone == 'Europe/London'
        assert config.week_start == SUNDAY
        assert config.database == home / 'data/g.db'
        assert config.token_entry == 'money/tokens.json'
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
        assert config.alerts.category_limits == {
            'dining': Money(5000),
            'eating out': Money(7500),
        }
        assert config.email.host == '192.168.1.10'
        assert config.email.port == 1026
        assert config.email.starttls is False
        assert config.email.ca_file == path.parent / 'bridge-cert.pem'
        assert config.email.username == 'me@example.com'
        assert config.email.sender == 'goldman@example.com'
        assert config.email.to == ('me@example.com', 'partner@example.com')
        assert config.pubsub.subscription == 'goldman-sub'
        assert config.pubsub.debounce_seconds == 5
        assert config.pubsub.max_wait_seconds == 30

    def test_env_overrides_beat_file(self, home, tmp_path, environ):
        write_config(
            home,
            'database = "/from/file.db"\ntoken_entry = "from/file.json"\n'
            '[plaid]\nenvironment = "sandbox"\n',
        )
        environ |= {
            'GOLDMAN_DATABASE': str(tmp_path / 'env.db'),
            'GOLDMAN_TOKEN_ENTRY': 'from/env.json',
            'PLAID_ENV': 'Production',
        }

        config = load_config(environ=environ)

        assert config.database == tmp_path / 'env.db'
        assert config.token_entry == 'from/env.json'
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

    def test_bad_token_entry_override_raises(self, environ):
        environ['GOLDMAN_TOKEN_ENTRY'] = 'a/../b'

        with pytest.raises(ConfigError, match='GOLDMAN_TOKEN_ENTRY'):
            load_config(environ=environ)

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
            ('[alerts.category_limits]\nDining = 50\n', 'alerts.category_limits'),
            ('[alerts.category_limits]\nDining = "0"\n', 'alerts.category_limits'),
            ('[alerts]\ncategory_limits = "x"\n', 'alerts.category_limits'),
            ('[email]\nto = "me@example.com"\n', 'email.to'),
            ('[email]\nto = ["not-an-address"]\n', 'email.to'),
            ('[pubsub]\ndebounce_seconds = -1\n', 'pubsub.debounce_seconds'),
            (
                '[pubsub]\ndebounce_seconds = 30\nmax_wait_seconds = 10\n',
                'pubsub.max_wait_seconds',
            ),
            ('plaid = 5\n', 'plaid'),
            ('token_entry = "../token.json"\n', 'token_entry'),
            ('token_entry = ""\n', 'token_entry'),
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
            'category-limit-as-number',
            'category-limit-zero',
            'category-limits-not-a-table',
            'to-not-a-list',
            'to-not-an-address',
            'negative-debounce',
            'max-wait-below-debounce',
            'section-not-a-table',
            'token-entry-escapes-store',
            'token-entry-empty',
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

    def test_secret_command_key_is_rejected(self, home, environ):
        write_config(home, '[secrets]\nplaid_secret_command = "pass show plaid"\n')

        with pytest.raises(SecretError) as caught:
            load_config(environ=environ)

        assert 'secrets.plaid_secret_command' in str(caught.value)
        assert 'PLAID_SECRET' in str(caught.value)


class TestConfigZone:
    def test_returns_zoneinfo_for_timezone(self, environ):
        config = load_config(environ=environ)

        assert config.zone.key == 'America/New_York'


class TestConfigDatabaseFor:
    def test_default_sandbox_database_sits_beside_production(self, home, environ):
        config = load_config(environ=environ)

        assert config.database_for('production') == (
            home / '.local/share/goldman/goldman.db'
        )
        assert config.database_for('sandbox') == (
            home / '.local/share/goldman/goldman-sandbox.db'
        )

    def test_sandbox_path_follows_an_overridden_database(self, home, environ):
        environ['GOLDMAN_DATABASE'] = '~/money/g.db'

        config = load_config(environ=environ)

        assert config.database_for('sandbox') == home / 'money/g-sandbox.db'

    def test_name_without_suffix_still_gets_a_sibling(self, home, environ):
        environ['GOLDMAN_DATABASE'] = '~/money/ledger'

        config = load_config(environ=environ)

        assert config.database_for('sandbox') == home / 'money/ledger-sandbox'

    def test_unknown_environment_raises(self, environ):
        config = load_config(environ=environ)

        with pytest.raises(ValueError):
            config.database_for('development')


class TestConfigActiveDatabase:
    @pytest.mark.parametrize(
        ('plaid_env', 'name'),
        [('sandbox', 'goldman-sandbox.db'), ('production', 'goldman.db')],
        ids=['sandbox', 'production'],
    )
    def test_follows_the_plaid_environment(self, home, environ, plaid_env, name):
        environ['PLAID_ENV'] = plaid_env

        config = load_config(environ=environ)

        assert config.active_database == home / '.local/share/goldman' / name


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
            require(config, 'email.host', 'email.username')

        assert 'email.host' in str(caught.value)
        assert 'email.username' in str(caught.value)

    def test_unknown_key_raises_key_error(self, environ):
        config = load_config(environ=environ)

        with pytest.raises(KeyError):
            require(config, 'plaid.nope')


class TestSecretIsSet:
    def test_env_value_counts_as_set(self, environ):
        environ['PLAID_SECRET'] = 'from-env-value'

        assert secret_is_set('plaid-secret', environ) is True

    def test_missing_env_var_is_unset(self, environ):
        assert secret_is_set('plaid-secret', environ) is False

    def test_whitespace_env_value_counts_as_unset(self, environ):
        environ['PLAID_SECRET'] = '  '

        assert secret_is_set('plaid-secret', environ) is False

    def test_command_env_var_is_ignored(self, environ):
        environ['PLAID_SECRET_COMMAND'] = 'pass show plaid'

        assert secret_is_set('plaid-secret', environ) is False

    def test_unknown_name_raises_key_error(self, environ):
        with pytest.raises(KeyError):
            secret_is_set('nope', environ)


class TestResolveSecret:
    def test_env_value_is_returned_stripped(self, environ):
        environ['SMTP_PASSWORD'] = ' smtp-env-value\n'

        result = resolve_secret('smtp-password', environ)

        assert result.reveal() == 'smtp-env-value'

    def test_multiline_value_is_kept(self, environ):
        key = '{\n  "type": "service_account"\n}'
        environ['GCP_HOME_KEY'] = key

        result = resolve_secret('gcp-home-key', environ)

        assert result.reveal() == key

    def test_unset_raises_naming_the_env_var(self, environ):
        with pytest.raises(SecretError) as caught:
            resolve_secret('plaid-secret', environ)

        message = str(caught.value)
        assert 'plaid-secret is not set' in message
        assert 'PLAID_SECRET' in message
        assert 'command' not in message


class TestRenderConfigDatabases:
    def test_names_the_sandbox_database_in_a_comment(self, home, environ):
        config = load_config(environ=environ)

        text = render_config(config, environ)

        sandbox = home / '.local/share/goldman/goldman-sandbox.db'
        assert f'# sandbox database (derived): {sandbox}' in text.splitlines()


class TestRenderConfig:
    def test_output_is_valid_toml_that_loads_back(self, home, tmp_path, environ):
        write_config(
            home,
            'week_start = "sunday"\n'
            '[alerts]\nsingle_charge_over = "99.50"\n'
            '[alerts.category_limits]\n"Eating Out" = "40.00"\n'
            '[email]\nfrom = "g@example.com"\n',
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

    def test_no_secrets_table_is_rendered(self, environ):
        config = load_config(environ=environ)

        text = render_config(config, environ)

        assert '[secrets]' not in text

    def test_unset_secret_shows_unset(self, environ):
        config = load_config(environ=environ)

        text = render_config(config, environ)

        assert '# gcp-home-key: unset (env GCP_HOME_KEY)' in text
        assert '# plaid-client-id: unset (env PLAID_CLIENT_ID)' in text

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
        config.token_entry,
        config.plaid,
        config.link,
        config.classification,
        config.alerts,
        config.email,
        config.pubsub,
    )
