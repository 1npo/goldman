"""Build adapters from `Config`. The only place that knows which adapter backs a port."""

import os
from collections.abc import Mapping
from pathlib import Path
from typing import TYPE_CHECKING

from goldman.adapters.sqlite import SqliteDatabase, open_and_migrate
from goldman.adapters.token_store import PassBackend, TokenStore, default_lock_path
from goldman.app.config import Config, resolve_secret, secret_is_set
from goldman.core.clock import SystemClock

if TYPE_CHECKING:
    from goldman.adapters.email import SmtpNotifier
    from goldman.adapters.jev import JevClassifier
    from goldman.adapters.plaid_gateway import PlaidSdkGateway
    from goldman.adapters.pubsub import PubSubMessageSource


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


def build_classifier(
    config: Config, environ: Mapping[str, str] = os.environ
) -> 'JevClassifier | None':
    """Jev, or None when `TYPESAFE_API_KEY` is unset (rules still run, the rest queue)."""
    if not secret_is_set('typesafe-api-key', environ):
        return None
    from goldman.adapters.jev import JevClassifier  # slow

    return JevClassifier(resolve_secret('typesafe-api-key', environ))


def build_notifier(
    config: Config, environ: Mapping[str, str] = os.environ
) -> 'SmtpNotifier':
    """The email notifier. Raises `SecretError` when `SMTP_PASSWORD` is unset and
    `NotifierError` when `[email]` isn't filled in."""
    password = resolve_secret('smtp-password', environ)
    from goldman.adapters.email import SmtpNotifier

    return SmtpNotifier(config.email, password)


def build_message_source(
    config: Config, environ: Mapping[str, str] = os.environ
) -> 'PubSubMessageSource':
    """The Pub/Sub subscription `goldman listen` pulls. Credentials and project come
    from `GCP_HOME_KEY`, else Application Default Credentials; raises `SecretError`
    or `ConfigError` when neither works."""
    from goldman.adapters.pubsub import build_message_source  # slow

    key = (
        resolve_secret('gcp-home-key', environ)
        if secret_is_set('gcp-home-key', environ)
        else None
    )
    return build_message_source(config.pubsub.subscription, key)


def build_clock(config: Config) -> SystemClock:
    return SystemClock(config.zone)


def database_paths(config: Config) -> list[tuple[str, Path]]:
    """Every environment's database, production first."""
    return [(env, config.database_for(env)) for env in ('production', 'sandbox')]


def build_database(config: Config) -> SqliteDatabase:
    """The configured environment's database. Creates and migrates the production
    and sandbox databases both, so each always has the other beside it."""
    for _, path in database_paths(config):
        migrate_database(path)
    return SqliteDatabase(config.active_database)


def migrate_database(path: Path) -> tuple[int, int]:
    """Create and migrate the database at `path`; returns `(before, after)` versions."""
    _, versions = open_and_migrate(path)
    return versions
