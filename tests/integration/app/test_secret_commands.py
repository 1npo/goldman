import pytest

from goldman.app.config import load_config, resolve_secret
from goldman.core.errors import SecretError


@pytest.fixture
def environ(tmp_path) -> dict[str, str]:
    return {'HOME': str(tmp_path), 'TZ': 'UTC'}


class TestResolveSecretWithRealCommand:
    def test_first_line_of_command_output_is_the_secret(self, environ):
        config = load_config(environ=environ)
        environ['PLAID_SECRET_COMMAND'] = "printf 'value-from-command\\nlogin: me\\n'"

        result = resolve_secret('plaid-secret', config, environ)

        assert result.reveal() == 'value-from-command'

    def test_arguments_are_not_interpreted_by_a_shell(self, environ, tmp_path):
        config = load_config(environ=environ)
        marker = tmp_path / 'marker'
        environ['PLAID_SECRET_COMMAND'] = f'echo safe-value; touch {marker}'

        result = resolve_secret('plaid-secret', config, environ)

        assert result.reveal() == f'safe-value; touch {marker}'
        assert not marker.exists()

    def test_failing_command_raises(self, environ):
        config = load_config(environ=environ)
        environ['PLAID_SECRET_COMMAND'] = 'false'

        with pytest.raises(SecretError, match='exited with status 1'):
            resolve_secret('plaid-secret', config, environ)

    def test_missing_program_raises(self, environ):
        config = load_config(environ=environ)
        environ['PLAID_SECRET_COMMAND'] = 'goldman-no-such-program-xyz show'

        with pytest.raises(SecretError, match='not found'):
            resolve_secret('plaid-secret', config, environ)
