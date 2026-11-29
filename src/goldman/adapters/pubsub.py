"""Pub/Sub synchronous pull behind `MessageSource`.

`goldman listen` pulls, acks, and extends explicitly (unary RPCs), never through the
streaming client's background lease threads, so the listen loop alone decides when
a message is acknowledged.

Credentials come from `GCP_HOME_KEY` (the `goldman-home` service-account key JSON),
else from Application Default Credentials. The project is the key's `project_id`
(or ADC's project); config.toml holds no project id.
"""

import json
from collections.abc import Callable, Sequence
from typing import Any

from google.api_core import exceptions

from goldman.core.errors import ConfigError, MessageSourceError, SecretError
from goldman.core.ports import InboundMessage
from goldman.core.secrets import Secret

SCOPES = ('https://www.googleapis.com/auth/pubsub',)
CALL_TIMEOUT_SECONDS = 30.0
"""Timeout of ack and extend calls (the client retries them within it)."""

_TRANSIENT = (
    exceptions.ServiceUnavailable,
    exceptions.InternalServerError,
    exceptions.Aborted,
    exceptions.Unknown,
    exceptions.ResourceExhausted,
    exceptions.DeadlineExceeded,
    exceptions.RetryError,
)


def subscription_path(project: str, subscription: str) -> str:
    return f'projects/{project}/subscriptions/{subscription}'


def _error(verb: str, path: str, e: Exception) -> MessageSourceError:
    detail = getattr(e, 'message', None) or str(e)
    text = f'Pub/Sub {verb} on {path} failed: {type(e).__name__}: {detail}'
    if isinstance(e, exceptions.PermissionDenied):
        text += (
            '. Check that the credentials are goldman-home and that it has '
            'roles/pubsub.subscriber on the subscription'
        )
    return MessageSourceError(text, transient=isinstance(e, _TRANSIENT))


class PubSubMessageSource:
    """A `MessageSource` over a `pubsub_v1.SubscriberClient` (or anything with its
    `pull`, `acknowledge`, and `modify_ack_deadline`)."""

    def __init__(self, client: Any, path: str):
        self._client = client
        self.path = path

    def describe(self) -> str:
        return self.path

    def check(self) -> None:
        """Raise `MessageSourceError` unless the subscription exists and may be pulled."""
        check_subscription(self._client, self.path)

    def pull(self, max_messages: int, timeout_s: float) -> list[InboundMessage]:
        try:
            response = self._client.pull(
                request={'subscription': self.path, 'max_messages': max_messages},
                timeout=timeout_s,
                retry=None,
            )
        except exceptions.DeadlineExceeded:
            return []
        except exceptions.GoogleAPIError as e:
            raise _error('pull', self.path, e) from None
        return [
            InboundMessage(
                ack_id=r.ack_id,
                data=bytes(r.message.data),
                attributes=dict(r.message.attributes),
                message_id=r.message.message_id or None,
                delivery_attempt=r.delivery_attempt or None,
            )
            for r in response.received_messages
        ]

    def ack(self, ack_ids: Sequence[str]) -> None:
        if not ack_ids:
            return
        try:
            self._client.acknowledge(
                request={'subscription': self.path, 'ack_ids': list(ack_ids)},
                timeout=CALL_TIMEOUT_SECONDS,
            )
        except exceptions.GoogleAPIError as e:
            raise _error('acknowledge', self.path, e) from None

    def extend(self, ack_ids: Sequence[str], seconds: int) -> None:
        if not ack_ids:
            return
        try:
            self._client.modify_ack_deadline(
                request={
                    'subscription': self.path,
                    'ack_ids': list(ack_ids),
                    'ack_deadline_seconds': seconds,
                },
                timeout=CALL_TIMEOUT_SECONDS,
            )
        except exceptions.GoogleAPIError as e:
            raise _error('modify_ack_deadline', self.path, e) from None


def _from_info(info: dict[str, Any]) -> Any:
    from google.oauth2 import service_account

    return service_account.Credentials.from_service_account_info(
        info, scopes=list(SCOPES)
    )


def _default(scopes: Sequence[str]) -> tuple[Any, str | None]:
    import google.auth

    return google.auth.default(scopes=list(scopes))


def resolve_credentials(
    key: Secret | None,
    *,
    from_info: Callable[[dict[str, Any]], Any] = _from_info,
    default: Callable[[Sequence[str]], tuple[Any, str | None]] = _default,
) -> tuple[Any, str]:
    """`(credentials, project)` from the service-account key JSON in `key`, else from
    Application Default Credentials. Error messages never include the key."""
    if key is not None:
        try:
            info = json.loads(key.reveal())
        except ValueError:
            raise SecretError(
                'GCP_HOME_KEY is not JSON; it must hold a service-account key file'
            ) from None
        if not isinstance(info, dict):
            raise SecretError('GCP_HOME_KEY must hold a service-account key object')
        project = info.get('project_id')
        if not isinstance(project, str) or not project:
            raise SecretError('The key in GCP_HOME_KEY has no project_id')
        if isinstance(info.get('private_key'), str):
            Secret(info['private_key'])  # registers it for log redaction
        try:
            credentials = from_info(info)
        except (ValueError, KeyError) as e:
            raise SecretError(
                f'GCP_HOME_KEY is not a usable service-account key ({type(e).__name__})'
            ) from None
        return credentials, project

    from google.auth.exceptions import DefaultCredentialsError

    try:
        credentials, project = default(SCOPES)
    except DefaultCredentialsError:
        raise ConfigError(
            'No Google Cloud credentials. Set GCP_HOME_KEY to the goldman-home '
            'service-account key, or set up Application Default Credentials.'
        ) from None
    if not project:
        raise ConfigError(
            'Application Default Credentials name no project. Set GCP_HOME_KEY to '
            'the goldman-home key (it names its project), or set '
            'GOOGLE_CLOUD_PROJECT.'
        )
    return credentials, project


def build_message_source(subscription: str, key: Secret | None) -> PubSubMessageSource:
    """A source pulling `subscription` in the credentials' project."""
    from google.cloud import pubsub_v1

    credentials, project = resolve_credentials(key)
    client = pubsub_v1.SubscriberClient(credentials=credentials)
    return PubSubMessageSource(client, subscription_path(project, subscription))


CONSUME = 'pubsub.subscriptions.consume'


def check_subscription(client: Any, path: str) -> None:
    """Raise `MessageSourceError` unless the subscription exists and the credentials
    may pull from it. Reads only; nothing is pulled or acknowledged.

    Uses `test_iam_permissions` alone: it needs no permission of its own and raises
    `NotFound` for a missing subscription. `get_subscription` would need
    `pubsub.subscriptions.get`, which `goldman-home` (subscriber only) lacks."""
    try:
        granted = client.test_iam_permissions(
            request={'resource': path, 'permissions': [CONSUME]}, timeout=15
        )
    except exceptions.GoogleAPIError as e:
        raise _error('check', path, e) from None
    if CONSUME not in granted.permissions:
        raise MessageSourceError(
            f'The credentials may not pull {path} (missing {CONSUME}). Grant '
            'roles/pubsub.subscriber on the subscription to goldman-home',
            transient=False,
        )
