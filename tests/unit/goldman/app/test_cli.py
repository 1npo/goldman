import re
from importlib.metadata import version

from typer.testing import CliRunner

from goldman.app.cli import app

runner = CliRunner()
ANSI = re.compile(r'\x1b\[[0-9;]*m')


def plain(text: str) -> str:
    return ANSI.sub('', text)


class TestMain:
    def test_version_flag_prints_name_and_version(self):
        result = runner.invoke(app, ['--version'])

        assert result.exit_code == 0
        assert result.stdout.strip() == f'goldman {version("goldman")}'

    def test_no_subcommand_on_non_tty_prints_help(self):
        result = runner.invoke(app, [])

        assert result.exit_code == 0
        assert 'Usage: goldman [OPTIONS] COMMAND [ARGS]...' in plain(result.stdout)

    def test_help_flag_lists_registered_commands(self):
        result = runner.invoke(app, ['--help'])

        assert result.exit_code == 0
        assert 'Usage: goldman' in plain(result.stdout)
        assert '--version' in plain(result.stdout)
