"""Calls the real Plaid sandbox. Opt-in: `uv run pytest -m sandbox`.

Credentials come from goldman's normal secret lookup: `PLAID_CLIENT_ID` and
`PLAID_SECRET`, or their `*_COMMAND` variables or `[secrets]` commands.
"""

import os

import pytest

from goldman.adapters.plaid_gateway import PlaidSdkGateway, build_plaid_api
from goldman.app.config import load_config, locate_secret, resolve_secret

pytestmark = [pytest.mark.sandbox, pytest.mark.enable_socket]


@pytest.fixture
def gateway() -> PlaidSdkGateway:
    config = load_config(None, os.environ)
    names = ('plaid-client-id', 'plaid-secret')
    if any(locate_secret(name, config, os.environ) is None for name in names):
        pytest.skip('Plaid sandbox credentials are not configured')
    client_id, secret = (resolve_secret(name, config, os.environ) for name in names)
    return PlaidSdkGateway(
        build_plaid_api('sandbox', client_id, secret),
        environment='sandbox',
        country_codes=config.plaid.country_codes,
        days_requested=config.plaid.days_requested,
    )


class TestCreateLinkTokenSandbox:
    def test_returns_a_sandbox_link_token(self, gateway):
        result = gateway.create_link_token(user_id='goldman-sandbox-test')

        assert result.startswith('link-sandbox-')
