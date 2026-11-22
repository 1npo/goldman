"""Build adapters from `Config`. The only place that knows which adapter backs a port."""

import os
from collections.abc import Mapping
from pathlib import Path
from typing import TYPE_CHECKING

from goldman.adapters.token_store import TokenStore
from goldman.app.config import Config, resolve_secret
from goldman.core.clock import SystemClock

if TYPE_CHECKING:
    from goldman.adapters.plaid_gateway import PlaidSdkGateway


def credentials_dir(environ: Mapping[str, str]) -> Path | None:
    value = environ.get('CREDENTIALS_DIRECTORY')
    return Path(value) if value else None


def build_token_store(
    config: Config, environ: Mapping[str, str] = os.environ
) -> TokenStore:
    return TokenStore(config.token_file, credentials_dir=credentials_dir(environ))


def build_plaid_gateway(
    config: Config, environ: Mapping[str, str] = os.environ
) -> 'PlaidSdkGateway':
    """A gateway for the configured environment. Raises `SecretError` when the Plaid
    client ID or secret is unset or its command fails."""
    from goldman.adapters.plaid_gateway import PlaidSdkGateway, build_plaid_api  # slow

    client_id = resolve_secret('plaid-client-id', config, environ)
    secret = resolve_secret('plaid-secret', config, environ)
    plaid = config.plaid
    return PlaidSdkGateway(
        build_plaid_api(plaid.environment, client_id, secret),
        environment=plaid.environment,
        country_codes=plaid.country_codes,
        days_requested=plaid.days_requested,
        webhook_url=plaid.webhook_url,
        redirect_uri=plaid.redirect_uri,
    )


def build_clock(config: Config) -> SystemClock:
    return SystemClock(config.zone)
