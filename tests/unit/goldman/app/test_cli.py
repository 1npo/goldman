from importlib.metadata import version
from types import SimpleNamespace

import pytest
from typer.testing import CliRunner

from goldman.app.cli import app
from tests.helpers import CLEARED_ENV, plain

runner = CliRunner()


@pytest.fixture
def env(tmp_path) -> dict[str, str | None]:
    """An environment that points goldman's defaults into `tmp_path`."""
    home = tmp_path / 'home'
    home.mkdir()
    return {'HOME': str(home), 'TZ': 'America/New_York'} | dict.fromkeys(CLEARED_ENV)


class TestMain:
    def test_version_flag_prints_name_and_version(self):
        result = runner.invoke(app, ['--version'])

        assert result.exit_code == 0
        assert result.stdout.strip() == f'goldman {version("goldman")}'

    def test_no_subcommand_on_non_tty_prints_help(self):
        result = runner.invoke(app, [])

        assert result.exit_code == 0
        assert 'Usage: goldman [OPTIONS] COMMAND [ARGS]...' in plain(result.stdout)

    def test_no_subcommand_on_a_tty_opens_the_tui(self, monkeypatch, env):
        opened = []
        monkeypatch.setattr(
            'goldman.app.tui.launch.launch', lambda config, environ: opened.append(config)
        )
        tty = SimpleNamespace(isatty=lambda: True)
        monkeypatch.setattr('goldman.app.cli.sys', SimpleNamespace(stdin=tty, stdout=tty))

        result = runner.invoke(app, [], env=env)

        assert result.exit_code == 0
        assert len(opened) == 1

    def test_tui_command_opens_the_tui_even_off_a_tty(self, monkeypatch, env):
        opened = []
        monkeypatch.setattr(
            'goldman.app.tui.launch.launch', lambda config, environ: opened.append(config)
        )

        result = runner.invoke(app, ['tui'], env=env)

        assert result.exit_code == 0
        assert len(opened) == 1

    def test_help_flag_lists_registered_commands(self):
        result = runner.invoke(app, ['--help'])

        output = plain(result.stdout)
        assert result.exit_code == 0
        assert 'Usage: goldman' in output
        assert '--version' in output
        assert '--config' in output
        assert '--log-level' in output
        assert 'config' in output

    def test_unknown_log_level_is_a_usage_error(self, env):
        result = runner.invoke(app, ['--log-level', 'LOUD', 'config', 'show'], env=env)

        assert result.exit_code == 2


class TestConfigShow:
    def test_missing_config_file_prints_defaults(self, tmp_path, env):
        missing = tmp_path / 'nonexistent.toml'

        result = runner.invoke(app, ['--config', str(missing), 'config', 'show'], env=env)

        assert result.exit_code == 0
        assert f'# Config file: {missing} (not found; defaults)' in result.stdout
        assert 'port = 8765' in result.stdout
        assert 'environment = "sandbox"' in result.stdout

    def test_secret_from_env_is_starred_and_never_printed(self, env):
        env['PLAID_SECRET'] = 'hunter2'

        result = runner.invoke(app, ['config', 'show'], env=env)

        assert result.exit_code == 0
        assert '# plaid-secret: *** (env PLAID_SECRET)' in result.stdout
        assert '# smtp-password: unset' in result.stdout
        assert 'hunter2' not in result.stdout + result.stderr

    def test_config_option_selects_file(self, tmp_path, env):
        path = tmp_path / 'c.toml'
        path.write_text('[link]\nport = 9100\n')

        result = runner.invoke(app, ['--config', str(path), 'config', 'show'], env=env)

        assert result.exit_code == 0
        assert f'# Config file: {path} (found)' in result.stdout
        assert 'port = 9100' in result.stdout

    def test_goldman_config_env_selects_file(self, tmp_path, env):
        path = tmp_path / 'c.toml'
        path.write_text('[link]\nport = 9200\n')
        env['GOLDMAN_CONFIG'] = str(path)

        result = runner.invoke(app, ['config', 'show'], env=env)

        assert result.exit_code == 0
        assert 'port = 9200' in result.stdout

    def test_invalid_config_exits_1_with_error(self, tmp_path, env):
        path = tmp_path / 'c.toml'
        path.write_text('[link]\nport = 0\n')

        result = runner.invoke(app, ['--config', str(path), 'config', 'show'], env=env)

        assert result.exit_code == 1
        assert result.stdout == ''
        assert 'error: Invalid configuration' in result.stderr
        assert 'link.port' in result.stderr

    def test_secret_in_config_file_exits_1_without_echoing_it(self, tmp_path, env):
        path = tmp_path / 'c.toml'
        path.write_text('[plaid]\nsecret = "do-not-print-me"\n')

        result = runner.invoke(app, ['--config', str(path), 'config', 'show'], env=env)

        assert result.exit_code == 1
        assert 'plaid.secret looks like a secret' in result.stderr
        assert 'do-not-print-me' not in result.stdout + result.stderr
