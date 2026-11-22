"""Calls the real Plaid sandbox. Opt-in: `uv run pytest -m sandbox`.

Credentials come from goldman's normal config and secret lookup (for example
`PLAID_CLIENT_ID` and `PLAID_SECRET`, or config.toml and the secrets directory).
"""

import os

import pytest

from goldman.adapters.plaid_gateway import PlaidSdkGateway, build_plaid_api
from goldman.app.config import find_secret, load_config

pytestmark = [pytest.mark.sandbox, pytest.mark.enable_socket]


@pytest.fixture
def gateway() -> PlaidSdkGateway:
    config = load_config(None, os.environ)
    secret = find_secret('plaid-secret', config, os.environ)
    if not config.plaid.client_id or secret is None:
        pytest.skip('Plaid sandbox credentials are not configured')
    return PlaidSdkGateway(
        build_plaid_api('sandbox', config.plaid.client_id, secret.secret),
        environment='sandbox',
        country_codes=config.plaid.country_codes,
        days_requested=config.plaid.days_requested,
    )


class TestCreateLinkTokenSandbox:
    def test_returns_a_sandbox_link_token(self, gateway):
        result = gateway.create_link_token(user_id='goldman-sandbox-test')

        assert result.startswith('link-sandbox-')
