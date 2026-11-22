"""Load `config.toml` and env overrides into frozen dataclasses; resolve secrets.

Settings: environment overrides beat the config file, which beats built-in defaults.
Secrets (API keys and the Plaid client ID) come only from the environment: the
variable itself (`PLAID_SECRET`), or the output of a command (`PLAID_SECRET_COMMAND`,
else `[secrets] plaid_secret_command`), such as `pass show plaid/secret`. Secret
values and IDs are never allowed in config.toml, and goldman never reads them from
files. Access tokens live only in token.json (see `adapters/token_store.py`).
"""

import json
import logging
import os
import re
import shlex
import subprocess
import tomllib
from collections.abc import Callable, Mapping, Sequence
from dataclasses import dataclass, field, replace
from pathlib import Path
from typing import Any, Literal
from zoneinfo import ZoneInfo, ZoneInfoNotFoundError

from goldman.core.errors import ConfigError, InvalidAmountError, SecretError
from goldman.core.money import Money
from goldman.core.periods import MONDAY
from goldman.core.secrets import Secret

log = logging.getLogger(__name__)

APP_NAME = 'goldman'
WEEKDAYS = ('monday', 'tuesday', 'wednesday', 'thursday', 'friday', 'saturday', 'sunday')
PLAID_ENVIRONMENTS = ('sandbox', 'production')


# --- Dataclasses -------------------------------------------------------------------


@dataclass(frozen=True, slots=True)
class PlaidConfig:
    environment: str = 'sandbox'
    country_codes: tuple[str, ...] = ('US',)
    days_requested: int = 730
    webhook_url: str = ''
    redirect_uri: str = ''
    refresh_enabled: bool = False


@dataclass(frozen=True, slots=True)
class LinkConfig:
    port: int = 8765


@dataclass(frozen=True, slots=True)
class ClassificationConfig:
    min_confidence: float = 0.7


@dataclass(frozen=True, slots=True)
class AlertsConfig:
    thresholds: tuple[float, ...] = (0.5, 0.8, 1.0)
    single_charge_over: Money = Money(25000)


@dataclass(frozen=True, slots=True)
class EmailConfig:
    host: str | None = None
    port: int = 1025
    starttls: bool = True
    ca_file: Path | None = None
    username: str | None = None
    sender: str | None = None  # `from` in the file
    to: tuple[str, ...] = ()


@dataclass(frozen=True, slots=True)
class PubSubConfig:
    project: str | None = None
    subscription: str = 'goldman-plaid'
    debounce_seconds: int = 15
    max_wait_seconds: int = 60


@dataclass(frozen=True, slots=True)
class SecretCommandsConfig:
    """Commands that print a secret, from `[secrets]`. Each is split like a shell would
    (`shlex`) but run without one."""

    plaid_client_id_command: str | None = None
    plaid_secret_command: str | None = None
    smtp_password_command: str | None = None
    typesafe_api_key_command: str | None = None
    gcp_home_key_command: str | None = None


@dataclass(frozen=True, slots=True)
class Config:
    config_file: Path
    config_file_found: bool
    timezone: str
    database: Path
    token_file: Path
    week_start: int = MONDAY
    plaid: PlaidConfig = field(default_factory=PlaidConfig)
    link: LinkConfig = field(default_factory=LinkConfig)
    classification: ClassificationConfig = field(default_factory=ClassificationConfig)
    alerts: AlertsConfig = field(default_factory=AlertsConfig)
    email: EmailConfig = field(default_factory=EmailConfig)
    pubsub: PubSubConfig = field(default_factory=PubSubConfig)
    secrets: SecretCommandsConfig = field(default_factory=SecretCommandsConfig)

    @property
    def zone(self) -> ZoneInfo:
        return ZoneInfo(self.timezone)


# --- Paths and time zone -----------------------------------------------------------


def _home(environ: Mapping[str, str]) -> Path:
    return Path(environ['HOME']) if environ.get('HOME') else Path.home()


def _xdg(environ: Mapping[str, str], var: str, fallback: str) -> Path:
    """`$XDG_*_HOME` if set and absolute (per the XDG spec), else `~/<fallback>`."""
    value = environ.get(var, '')
    if value and Path(value).is_absolute():
        return Path(value)
    return _home(environ) / fallback


def _expand(text: str, environ: Mapping[str, str]) -> Path:
    """`Path(text)` with a leading `~` taken from `environ['HOME']`."""
    if text == '~' or text.startswith('~/'):
        return _home(environ) / text[2:]
    return Path(text).expanduser()


def config_dir(environ: Mapping[str, str]) -> Path:
    return _xdg(environ, 'XDG_CONFIG_HOME', '.config') / APP_NAME


def data_dir(environ: Mapping[str, str]) -> Path:
    return _xdg(environ, 'XDG_DATA_HOME', '.local/share') / APP_NAME


def system_timezone(
    environ: Mapping[str, str], localtime: Path = Path('/etc/localtime')
) -> str:
    """The system's IANA zone name: `$TZ`, else the `/etc/localtime` symlink, else UTC."""
    tz = environ.get('TZ', '').removeprefix(':')
    if tz and not tz.startswith('/'):
        return tz
    try:
        target = str(localtime.resolve(strict=True))
    except OSError:
        return 'UTC'
    _, found, name = target.partition('zoneinfo/')
    return name if found and name else 'UTC'


# --- Secrets -----------------------------------------------------------------------


@dataclass(frozen=True, slots=True)
class SecretSpec:
    name: str
    env: str
    config_key: str  # key in the [secrets] table
    multiline: bool = False  # keep all output, not just the first line

    @property
    def command_env(self) -> str:
        return f'{self.env}_COMMAND'


SECRETS: dict[str, SecretSpec] = {
    spec.name: spec
    for spec in (
        SecretSpec('plaid-client-id', 'PLAID_CLIENT_ID', 'plaid_client_id_command'),
        SecretSpec('plaid-secret', 'PLAID_SECRET', 'plaid_secret_command'),
        SecretSpec('smtp-password', 'SMTP_PASSWORD', 'smtp_password_command'),
        SecretSpec('typesafe-api-key', 'TYPESAFE_API_KEY', 'typesafe_api_key_command'),
        SecretSpec('gcp-home-key', 'GCP_HOME_KEY', 'gcp_home_key_command', True),
    )
}

SECRET_COMMAND_TIMEOUT = 120
"""Seconds to wait for a secret command; long enough to type a passphrase."""

SecretSource = Literal['env', 'command']
Runner = Callable[[Sequence[str]], 'subprocess.CompletedProcess[str]']


@dataclass(frozen=True, slots=True)
class SecretLocation:
    """Where a secret comes from. Never holds the value."""

    name: str
    source: SecretSource
    location: str  # the env var, or the config key, that supplied it
    command: str | None = None


_SECRET_KEY = re.compile(
    r'(secret|password|passwd|api_?key|token|private_key|credential)', re.IGNORECASE
)
_SECRET_SAFE_SUFFIXES = ('_file', '_dir', '_path', '_command')


def run_command(argv: Sequence[str]) -> 'subprocess.CompletedProcess[str]':
    """Run `argv` with no shell. stdin and stderr stay on the terminal (for pinentry)."""
    return subprocess.run(
        list(argv),
        stdout=subprocess.PIPE,
        text=True,
        timeout=SECRET_COMMAND_TIMEOUT,
        check=False,
    )


def locate_secret(
    name: str, config: Config, environ: Mapping[str, str]
) -> SecretLocation | None:
    """Where secret `name` would come from, without running anything. None if unset.

    Order: the env var, then the `<ENV>_COMMAND` env var, then `[secrets] <key>`.
    """
    spec = SECRETS[name]
    if environ.get(spec.env, '').strip():
        return SecretLocation(name, 'env', spec.env)
    command = environ.get(spec.command_env, '').strip()
    if command:
        return SecretLocation(name, 'command', spec.command_env, command)
    configured: str | None = getattr(config.secrets, spec.config_key)
    if configured:
        return SecretLocation(name, 'command', f'secrets.{spec.config_key}', configured)
    return None


def _run_secret_command(
    spec: SecretSpec, location: SecretLocation, run: Runner
) -> Secret:
    command = location.command or ''
    what = f'{spec.name} command `{command}` ({location.location})'
    try:
        argv = shlex.split(command)
    except ValueError as e:
        raise SecretError(f'{what} cannot be parsed: {e}') from None
    if not argv:
        raise SecretError(f'{what} is empty')
    try:
        result = run(argv)
    except FileNotFoundError:
        raise SecretError(f'{what} failed: {argv[0]} not found') from None
    except subprocess.TimeoutExpired:
        raise SecretError(
            f'{what} timed out after {SECRET_COMMAND_TIMEOUT} seconds'
        ) from None
    except OSError as e:
        raise SecretError(f'{what} failed: cannot run {argv[0]}: {e.strerror}') from None
    if result.returncode != 0:
        raise SecretError(f'{what} exited with status {result.returncode}')
    output = result.stdout or ''
    if spec.multiline:
        value = output.strip()
    else:
        lines = output.strip().splitlines()
        value = lines[0].strip() if lines else ''
    if not value:
        raise SecretError(f'{what} printed nothing')
    return Secret(value)


def resolve_secret(
    name: str,
    config: Config,
    environ: Mapping[str, str],
    *,
    run: Runner = run_command,
) -> Secret:
    """The value of secret `name`, from its env var or by running its command.

    Raises `SecretError`, saying how to set it, when it is unset or the command fails.
    """
    spec = SECRETS[name]
    location = locate_secret(name, config, environ)
    if location is None:
        raise SecretError(
            f'{name} is not set. Set {spec.env}, or set {spec.command_env} or '
            f'secrets.{spec.config_key} in {config.config_file} to a command that '
            'prints it (for example "pass show ...").'
        )
    if location.source == 'env':
        return Secret(environ[spec.env].strip())
    return _run_secret_command(spec, location, run)


# --- Parsing -----------------------------------------------------------------------


class _Table:
    """One TOML table being read: typed getters that collect errors, then unknown keys."""

    def __init__(
        self,
        data: Mapping[str, Any],
        prefix: str,
        where: str,
        base: Path,
        errors: list[str],
    ):
        self.data, self.prefix, self.where, self.base = data, prefix, where, base
        self.errors = errors
        self.used: set[str] = set()
        self.removed: dict[str, str] = {}  # key -> what to do instead

    def key(self, name: str) -> str:
        return f'{self.prefix}{name}'

    def error(self, name: str, message: str) -> None:
        self.errors.append(f'{self.where}: {self.key(name)} {message}')

    def get(self, name: str, default: Any, convert: Callable[[Any], Any]) -> Any:
        self.used.add(name)
        if name not in self.data:
            return default
        try:
            return convert(self.data[name])
        except _Invalid as e:
            self.error(name, str(e))
            return default

    def finish(self) -> None:
        for name in self.data:
            if name in self.removed:
                self.errors.append(f'{self.where}: {self.key(name)} {self.removed[name]}')
            elif name not in self.used:
                self.errors.append(f'{self.where}: unknown key {self.key(name)}')


class _Invalid(Exception):
    pass


def _str(value: Any) -> str:
    if not isinstance(value, str) or not value:
        raise _Invalid('must be a non-empty string')
    return value


def _command(value: Any) -> str:
    command = _str(value)
    try:
        argv = shlex.split(command)
    except ValueError as e:
        raise _Invalid(f'cannot be split into a command: {e}') from None
    if not argv:
        raise _Invalid('must name a command')
    return command


def _str_or_empty(value: Any) -> str:
    if not isinstance(value, str):
        raise _Invalid('must be a string')
    return value


def _int(low: int, high: int | None = None) -> Callable[[Any], int]:
    def convert(value: Any) -> int:
        if not isinstance(value, int) or isinstance(value, bool):
            raise _Invalid('must be an integer')
        if value < low or (high is not None and value > high):
            bounds = (
                f'between {low} and {high}' if high is not None else f'at least {low}'
            )
            raise _Invalid(f'must be {bounds} (got {value})')
        return value

    return convert


def _bool(value: Any) -> bool:
    if not isinstance(value, bool):
        raise _Invalid('must be true or false')
    return value


def _fraction(value: Any) -> float:
    if (
        not isinstance(value, int | float)
        or isinstance(value, bool)
        or not 0 <= value <= 1
    ):
        raise _Invalid('must be a number from 0 to 1')
    return float(value)


def _path(base: Path, environ: Mapping[str, str]) -> Callable[[Any], Path]:
    def convert(value: Any) -> Path:
        path = _expand(_str(value), environ)
        return path if path.is_absolute() else base / path

    return convert


def _str_list(item: Callable[[str], bool], what: str) -> Callable[[Any], tuple[str, ...]]:
    def convert(value: Any) -> tuple[str, ...]:
        if not isinstance(value, list) or not all(isinstance(v, str) for v in value):
            raise _Invalid('must be a list of strings')
        bad = [v for v in value if not item(v)]
        if bad:
            raise _Invalid(f'has values that are not {what}: {", ".join(bad)}')
        return tuple(value)

    return convert


def _nonempty(convert: Callable[[Any], tuple]) -> Callable[[Any], tuple]:
    def wrapped(value: Any) -> tuple:
        result = convert(value)
        if not result:
            raise _Invalid('must not be empty')
        return result

    return wrapped


def _thresholds(value: Any) -> tuple[float, ...]:
    if not isinstance(value, list) or not value:
        raise _Invalid('must be a non-empty list of numbers')
    numbers = []
    for v in value:
        if not isinstance(v, int | float) or isinstance(v, bool) or v <= 0:
            raise _Invalid('must hold only numbers greater than 0, such as 0.8 for 80%')
        numbers.append(float(v))
    return tuple(sorted(set(numbers)))


def _positive_money(value: Any) -> Money:
    if not isinstance(value, str):
        raise _Invalid('must be a string such as "250.00" (not a TOML number)')
    try:
        money = Money.parse(value)
    except InvalidAmountError:
        raise _Invalid(f'is not an amount of money: {value!r}') from None
    if money.cents <= 0:
        raise _Invalid('must be greater than 0')
    return money


def _week_start(value: Any) -> int:
    if not isinstance(value, str) or value.lower() not in WEEKDAYS:
        raise _Invalid(f'must be one of {", ".join(WEEKDAYS)}')
    return WEEKDAYS.index(value.lower())


def _timezone(value: Any) -> str:
    name = _str(value)
    try:
        ZoneInfo(name)
    except (ZoneInfoNotFoundError, ValueError):
        raise _Invalid(f'is not a known IANA time zone: {name!r}') from None
    return name


def _choice(options: tuple[str, ...]) -> Callable[[Any], str]:
    def convert(value: Any) -> str:
        if not isinstance(value, str) or value.lower() not in options:
            raise _Invalid(f'must be one of {", ".join(options)}')
        return value.lower()

    return convert


def _https_url(value: Any) -> str:
    url = _str_or_empty(value)
    if url and not url.startswith('https://'):
        raise _Invalid('must start with https://')
    return url


def _is_local_http(url: str) -> bool:
    return re.match(r'^http://(localhost|127\.0\.0\.1)(:\d+)?(/|$)', url) is not None


def _redirect_uri(value: Any) -> str:
    url = _str_or_empty(value)
    if url and not (url.startswith('https://') or _is_local_http(url)):
        raise _Invalid('must start with https:// (http://localhost only in sandbox)')
    return url


def _reject_secrets(data: Mapping[str, Any], prefix: str, where: str) -> None:
    for key, value in data.items():
        if isinstance(value, dict):
            _reject_secrets(value, f'{prefix}{key}.', where)
        elif _SECRET_KEY.search(key) and not key.endswith(_SECRET_SAFE_SUFFIXES):
            env_vars = ', '.join(spec.env for spec in SECRETS.values())
            raise SecretError(
                f'{where}: {prefix}{key} looks like a secret. Secret values never go in '
                f'config.toml; set an environment variable ({env_vars}) or a command '
                'under [secrets] instead.'
            )


def _read_file(path: Path) -> dict[str, Any] | None:
    try:
        raw = path.read_bytes()
    except FileNotFoundError:
        return None
    except OSError as e:
        raise ConfigError(f'Cannot read config file {path}: {e.strerror}') from None
    try:
        return tomllib.loads(raw.decode())
    except (tomllib.TOMLDecodeError, UnicodeDecodeError) as e:
        raise ConfigError(f'{path}: invalid TOML: {e}') from None


def _section(
    data: Mapping[str, Any], name: str, where: str, base: Path, errors: list[str]
) -> _Table:
    value = data.get(name, {})
    if not isinstance(value, dict):
        errors.append(f'{where}: {name} must be a table ([{name}])')
        value = {}
    return _Table(value, f'{name}.', where, base, errors)


def load_config(
    path: Path | None = None,
    environ: Mapping[str, str] = os.environ,
    *,
    localtime: Path = Path('/etc/localtime'),
) -> Config:
    """Build the effective `Config`. A missing file is fine: everything has a default.

    `path` beats `$GOLDMAN_CONFIG`, which beats `<config dir>/config.toml`.
    Relative paths in the file are relative to the file's directory.
    """
    if path is None and environ.get('GOLDMAN_CONFIG'):
        path = Path(environ['GOLDMAN_CONFIG'])
    config_file = (
        _expand(str(path), environ) if path else config_dir(environ) / 'config.toml'
    )
    data = _read_file(config_file)
    found = data is not None
    data = data or {}
    where = str(config_file)
    base = config_file.parent
    errors: list[str] = []

    _reject_secrets(data, '', where)

    top = _Table(data, '', where, base, errors)
    sections = ('plaid', 'link', 'classification', 'alerts', 'email', 'pubsub', 'secrets')
    top.used.update(sections)
    timezone = top.get('timezone', None, _timezone) or system_timezone(environ, localtime)
    week_start = top.get('week_start', MONDAY, _week_start)
    database = top.get('database', data_dir(environ) / 'goldman.db', _path(base, environ))
    token_file = top.get(
        'token_file', config_dir(environ) / 'token.json', _path(base, environ)
    )
    top.removed['secrets_dir'] = (
        'is no longer supported: secrets come from environment variables or commands '
        'under [secrets]'
    )
    top.finish()

    t = _section(data, 'plaid', where, base, errors)
    t.removed['client_id'] = (
        'is not read from config.toml: set PLAID_CLIENT_ID, or set '
        'secrets.plaid_client_id_command to a command that prints it'
    )
    plaid = PlaidConfig(
        environment=t.get('environment', 'sandbox', _choice(PLAID_ENVIRONMENTS)),
        country_codes=t.get(
            'country_codes',
            ('US',),
            _nonempty(
                _str_list(lambda c: re.fullmatch('[A-Z]{2}', c) is not None, 'ISO codes')
            ),
        ),
        days_requested=t.get('days_requested', 730, _int(1, 730)),
        webhook_url=t.get('webhook_url', '', _https_url),
        redirect_uri=t.get('redirect_uri', '', _redirect_uri),
        refresh_enabled=t.get('refresh_enabled', False, _bool),
    )
    t.finish()

    t = _section(data, 'link', where, base, errors)
    link = LinkConfig(port=t.get('port', 8765, _int(1, 65535)))
    t.finish()

    t = _section(data, 'classification', where, base, errors)
    classification = ClassificationConfig(
        min_confidence=t.get('min_confidence', 0.7, _fraction)
    )
    t.finish()

    t = _section(data, 'alerts', where, base, errors)
    alerts = AlertsConfig(
        thresholds=t.get('thresholds', (0.5, 0.8, 1.0), _thresholds),
        single_charge_over=t.get('single_charge_over', Money(25000), _positive_money),
    )
    t.finish()

    t = _section(data, 'email', where, base, errors)
    email = EmailConfig(
        host=t.get('host', None, _str),
        port=t.get('port', 1025, _int(1, 65535)),
        starttls=t.get('starttls', True, _bool),
        ca_file=t.get('ca_file', None, _path(base, environ)),
        username=t.get('username', None, _str),
        sender=t.get('from', None, _str),
        to=t.get('to', (), _str_list(lambda a: '@' in a, 'email addresses')),
    )
    t.finish()

    t = _section(data, 'pubsub', where, base, errors)
    pubsub = PubSubConfig(
        project=t.get('project', None, _str),
        subscription=t.get('subscription', 'goldman-plaid', _str),
        debounce_seconds=t.get('debounce_seconds', 15, _int(0)),
        max_wait_seconds=t.get('max_wait_seconds', 60, _int(0)),
    )
    if pubsub.max_wait_seconds < pubsub.debounce_seconds:
        t.error('max_wait_seconds', 'must be at least pubsub.debounce_seconds')
    t.finish()

    t = _section(data, 'secrets', where, base, errors)
    for spec in SECRETS.values():
        t.removed[spec.config_key.removesuffix('_command') + '_file'] = (
            f'is no longer supported: secrets are never read from files. Set {spec.env}'
            f', or secrets.{spec.config_key} to a command that prints it'
        )
    secret_commands = SecretCommandsConfig(
        **{
            spec.config_key: t.get(spec.config_key, None, _command)
            for spec in SECRETS.values()
        }
    )
    t.finish()

    cwd = Path.cwd()
    if environ.get('GOLDMAN_DATABASE'):
        database = cwd / _expand(environ['GOLDMAN_DATABASE'], environ)
    if environ.get('GOLDMAN_TOKEN_FILE'):
        token_file = cwd / _expand(environ['GOLDMAN_TOKEN_FILE'], environ)
    overrides: dict[str, Any] = {}
    if environ.get('PLAID_ENV'):
        env_value = environ['PLAID_ENV'].lower()
        if env_value in PLAID_ENVIRONMENTS:
            overrides['environment'] = env_value
        else:
            errors.append(f'PLAID_ENV must be one of {", ".join(PLAID_ENVIRONMENTS)}')
    if overrides:
        plaid = replace(plaid, **overrides)

    environment = plaid.environment
    if environment != 'sandbox' and _is_local_http(plaid.redirect_uri):
        errors.append(
            f'{where}: plaid.redirect_uri must be https:// in {environment} '
            '(http://localhost is sandbox-only)'
        )

    if errors:
        raise ConfigError('Invalid configuration:\n  ' + '\n  '.join(errors))
    return Config(
        config_file=config_file,
        config_file_found=found,
        timezone=timezone,
        week_start=week_start,
        database=database,
        token_file=token_file,
        plaid=plaid,
        link=link,
        classification=classification,
        alerts=alerts,
        email=email,
        pubsub=pubsub,
        secrets=secret_commands,
    )


# --- Requiring keys ----------------------------------------------------------------

_ENV_FOR_KEY = {
    'database': 'GOLDMAN_DATABASE',
    'token_file': 'GOLDMAN_TOKEN_FILE',
    'plaid.environment': 'PLAID_ENV',
}


def _lookup(config: Config, key: str) -> Any:
    value: Any = config
    for part in key.split('.'):
        attr = 'sender' if part == 'from' else part
        if not hasattr(value, attr):
            raise KeyError(key)
        value = getattr(value, attr)
    return value


def require(config: Config, *keys: str) -> None:
    """Raise `ConfigError` listing each dotted key in `keys` that is unset."""
    missing = [key for key in keys if _lookup(config, key) in (None, '', ())]
    if not missing:
        return
    lines = []
    for key in missing:
        env = _ENV_FOR_KEY.get(key)
        how = f' or set {env}' if env else ''
        lines.append(f'{key} is not set. Add it to {config.config_file}{how}.')
    raise ConfigError('\n'.join(lines))


# --- Rendering ---------------------------------------------------------------------


def _toml_value(value: Any) -> str:
    match value:
        case bool():
            return 'true' if value else 'false'
        case int() | float():
            return repr(value)
        case Money():
            return json.dumps(str(value.to_decimal()))
        case Path():
            return json.dumps(str(value), ensure_ascii=False)
        case str():
            return json.dumps(value, ensure_ascii=False)
        case tuple() | list():
            return '[' + ', '.join(_toml_value(v) for v in value) + ']'
    raise TypeError(f'Cannot render {type(value).__name__} as TOML')


def _toml_lines(pairs: list[tuple[str, Any]]) -> list[str]:
    lines = []
    for key, value in pairs:
        if value is None:
            lines.append(f'# {key} is unset')
        else:
            lines.append(f'{key} = {_toml_value(value)}')
    return lines


def _secret_status(spec: SecretSpec, config: Config, environ: Mapping[str, str]) -> str:
    found = locate_secret(spec.name, config, environ)
    if found is None:
        return f'# {spec.name}: unset'
    if found.source == 'env':
        return f'# {spec.name}: *** (env {found.location})'
    where = (
        f'env {found.location}' if found.location == spec.command_env else found.location
    )
    return f'# {spec.name}: from command ({where}); not run by config show'


def render_config(config: Config, environ: Mapping[str, str]) -> str:
    """The effective config as TOML that loads back to the same settings.

    Unset values and secret status are comments; secret values never appear, and
    secret commands are listed but not run.
    """
    state = 'found' if config.config_file_found else 'not found; defaults'
    lines = [f'# Config file: {config.config_file} ({state})', '']
    lines += _toml_lines(
        [
            ('timezone', config.timezone),
            ('week_start', WEEKDAYS[config.week_start]),
            ('database', config.database),
            ('token_file', config.token_file),
        ]
    )
    sections: list[tuple[str, list[tuple[str, Any]]]] = [
        (
            'plaid',
            [
                ('environment', config.plaid.environment),
                ('country_codes', config.plaid.country_codes),
                ('days_requested', config.plaid.days_requested),
                ('webhook_url', config.plaid.webhook_url),
                ('redirect_uri', config.plaid.redirect_uri),
                ('refresh_enabled', config.plaid.refresh_enabled),
            ],
        ),
        ('link', [('port', config.link.port)]),
        ('classification', [('min_confidence', config.classification.min_confidence)]),
        (
            'alerts',
            [
                ('thresholds', config.alerts.thresholds),
                ('single_charge_over', config.alerts.single_charge_over),
            ],
        ),
        (
            'email',
            [
                ('host', config.email.host),
                ('port', config.email.port),
                ('starttls', config.email.starttls),
                ('ca_file', config.email.ca_file),
                ('username', config.email.username),
                ('from', config.email.sender),
                ('to', config.email.to),
            ],
        ),
        (
            'pubsub',
            [
                ('project', config.pubsub.project),
                ('subscription', config.pubsub.subscription),
                ('debounce_seconds', config.pubsub.debounce_seconds),
                ('max_wait_seconds', config.pubsub.max_wait_seconds),
            ],
        ),
    ]
    for name, pairs in sections:
        lines += ['', f'[{name}]', *_toml_lines(pairs)]

    lines += ['', '[secrets]']
    for spec in SECRETS.values():
        configured = getattr(config.secrets, spec.config_key)
        if configured is not None:
            lines.append(f'{spec.config_key} = {_toml_value(configured)}')
    for spec in SECRETS.values():
        lines.append(_secret_status(spec, config, environ))
    return '\n'.join(lines) + '\n'
