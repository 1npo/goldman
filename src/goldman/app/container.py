"""Build adapters from `Config`. The only place that knows which adapter backs a port."""

import os
from collections.abc import Mapping
from typing import TYPE_CHECKING

from goldman.adapters.token_store import PassBackend, TokenStore, default_lock_path
from goldman.app.config import Config, resolve_secret
from goldman.core.clock import SystemClock

if TYPE_CHECKING:
    from goldman.adapters.plaid_gateway import PlaidSdkGateway


def build_token_store(
    config: Config, environ: Mapping[str, str] = os.environ
) -> TokenStore:
    return TokenStore(
        config.token_entry, PassBackend(environ), lock_path=default_lock_path(environ)
    )


def build_plaid_gateway(
    config: Config, environ: Mapping[str, str] = os.environ
) -> 'PlaidSdkGateway':
    """A gateway for the configured environment. Raises `SecretError` when the Plaid
    client ID or secret is unset."""
    client_id = resolve_secret('plaid-client-id', environ)
    secret = resolve_secret('plaid-secret', environ)
    from goldman.adapters.plaid_gateway import PlaidSdkGateway, build_plaid_api  # slow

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
