"""Plaid webhooks as `goldman listen` sees them: parse one, and decide what it asks for.

A webhook names its `webhook_type` and `webhook_code` and, for Item webhooks, an
`item_id`. The relay copies those (and `environment`) into message attributes; the
body is Plaid's JSON. Webhooks carry no transaction data: a `TRANSACTIONS` webhook
only means "sync this Item".
"""

import json
from collections.abc import Mapping
from dataclasses import dataclass
from typing import Any

from goldman.core.errors import InvalidWebhookError
from goldman.core.models import ItemId, ItemStatus

LOGIN_REQUIRED = 'ITEM_LOGIN_REQUIRED'


@dataclass(frozen=True, slots=True)
class Webhook:
    webhook_type: str
    webhook_code: str
    item_id: ItemId | None
    environment: str | None
    error_code: str | None = None
    """`error.error_code` of an `ITEM/ERROR` webhook."""

    @property
    def name(self) -> str:
        return f'{self.webhook_type}/{self.webhook_code}'


def _body(data: bytes) -> dict[str, Any]:
    try:
        decoded = json.loads(data)
    except ValueError:  # includes UnicodeDecodeError
        return {}
    return decoded if isinstance(decoded, dict) else {}


def parse_webhook(attributes: Mapping[str, str], data: bytes) -> Webhook:
    """The webhook in one message: attributes first, the JSON body as a fallback.

    Raises `InvalidWebhookError` without a type and code.
    """
    body = _body(data)

    def text(name: str) -> str | None:
        for value in (attributes.get(name), body.get(name)):
            if isinstance(value, str) and value:
                return value
        return None

    kind, code = text('webhook_type'), text('webhook_code')
    if kind is None or code is None:
        raise InvalidWebhookError('The message has no webhook_type and webhook_code')
    error = body.get('error')
    error_code = error.get('error_code') if isinstance(error, dict) else None
    item_id = text('item_id')
    return Webhook(
        webhook_type=kind,
        webhook_code=code,
        item_id=None if item_id is None else ItemId(item_id),
        environment=text('environment'),
        error_code=error_code if isinstance(error_code, str) and error_code else None,
    )


@dataclass(frozen=True, slots=True)
class SyncItem:
    """Sync the webhook's Item (after the debounce)."""


@dataclass(frozen=True, slots=True)
class SetItemStatus:
    """Record a new status for the webhook's Item."""

    status: ItemStatus
    error_code: str | None


@dataclass(frozen=True, slots=True)
class Ignore:
    """Nothing to do but log `reason` (as a warning when `warn`) and acknowledge."""

    reason: str
    warn: bool = False


Action = SyncItem | SetItemStatus | Ignore

_RELINK = 'run goldman link to link it again'


def _item_action(code: str, error_code: str | None) -> Action:
    match code:
        case 'ERROR' if error_code == LOGIN_REQUIRED:
            return SetItemStatus(ItemStatus.LOGIN_REQUIRED, LOGIN_REQUIRED)
        case 'ERROR':
            return Ignore(f'Plaid reported error {error_code or "(no code)"}', warn=True)
        case 'PENDING_DISCONNECT' | 'PENDING_EXPIRATION':
            return SetItemStatus(ItemStatus.PENDING_DISCONNECT, code)
        case 'LOGIN_REPAIRED':
            return SetItemStatus(ItemStatus.OK, None)
        case 'WEBHOOK_UPDATE_ACKNOWLEDGED':
            return Ignore('Plaid confirmed the webhook URL')
        case 'USER_PERMISSION_REVOKED' | 'USER_ACCOUNT_REVOKED':
            return Ignore(
                f'access was revoked at the bank or Plaid; {_RELINK}', warn=True
            )
        case 'NEW_ACCOUNTS_AVAILABLE':
            return Ignore(
                'the bank has new accounts; add them with goldman link (Fix login)',
                warn=True,
            )
        case _:
            return Ignore('goldman does not handle this Item webhook', warn=True)


def action_for(webhook: Webhook) -> Action:
    """What `goldman listen` does with `webhook`. Every `TRANSACTIONS` webhook means
    new data may be ready, so it syncs; `ITEM` webhooks may change the Item's status."""
    if webhook.webhook_type == 'TRANSACTIONS':
        return SyncItem()
    if webhook.webhook_type == 'ITEM':
        return _item_action(webhook.webhook_code, webhook.error_code)
    return Ignore(f'goldman does not use {webhook.webhook_type} webhooks')
