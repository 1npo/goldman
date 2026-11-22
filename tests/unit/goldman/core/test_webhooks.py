import json

import pytest

from goldman.core.errors import InvalidWebhookError
from goldman.core.models import ItemId, ItemStatus
from goldman.core.webhooks import (
    Ignore,
    SetItemStatus,
    SyncItem,
    Webhook,
    action_for,
    parse_webhook,
)


def body(**fields: object) -> bytes:
    return json.dumps(fields).encode()


class TestParseWebhook:
    def test_attributes_and_body_give_every_field(self):
        attributes = {
            'webhook_type': 'TRANSACTIONS',
            'webhook_code': 'SYNC_UPDATES_AVAILABLE',
            'item_id': 'item-1',
            'environment': 'sandbox',
        }

        webhook = parse_webhook(attributes, b'{}')

        assert webhook == Webhook(
            'TRANSACTIONS', 'SYNC_UPDATES_AVAILABLE', ItemId('item-1'), 'sandbox'
        )

    def test_body_fills_missing_attributes(self):
        data = body(
            webhook_type='ITEM',
            webhook_code='ERROR',
            item_id='item-2',
            environment='production',
            error={'error_code': 'ITEM_LOGIN_REQUIRED', 'error_message': 'x'},
        )

        webhook = parse_webhook({}, data)

        assert webhook == Webhook(
            'ITEM', 'ERROR', ItemId('item-2'), 'production', 'ITEM_LOGIN_REQUIRED'
        )

    def test_attributes_win_over_body(self):
        data = body(webhook_type='ITEM', webhook_code='ERROR', item_id='other')

        webhook = parse_webhook({'item_id': 'item-1'}, data)

        assert webhook.item_id == 'item-1'

    def test_missing_item_id_gives_none(self):
        webhook = parse_webhook(
            {'webhook_type': 'ITEM', 'webhook_code': 'WEBHOOK_UPDATE_ACKNOWLEDGED'}, b''
        )

        assert webhook.item_id is None
        assert webhook.environment is None

    @pytest.mark.parametrize(
        'data',
        [b'not json', b'[1, 2]', '{"webhook_type": "é"'.encode('latin-1')],
        ids=['not-json', 'not-an-object', 'bad-utf8'],
    )
    def test_unreadable_body_falls_back_to_attributes(self, data):
        attributes = {'webhook_type': 'TRANSACTIONS', 'webhook_code': 'DEFAULT_UPDATE'}

        webhook = parse_webhook(attributes, data)

        assert webhook.name == 'TRANSACTIONS/DEFAULT_UPDATE'

    @pytest.mark.parametrize(
        'data',
        [b'{}', body(webhook_type='ITEM'), body(webhook_type='ITEM', webhook_code=3)],
        ids=['empty', 'no-code', 'code-not-a-string'],
    )
    def test_no_type_or_code_raises(self, data):
        with pytest.raises(InvalidWebhookError):
            parse_webhook({}, data)

    def test_error_that_is_not_an_object_is_ignored(self):
        data = body(webhook_type='ITEM', webhook_code='ERROR', error='oops')

        webhook = parse_webhook({}, data)

        assert webhook.error_code is None


def webhook(kind: str, code: str, error_code: str | None = None) -> Webhook:
    return Webhook(kind, code, ItemId('item-1'), 'sandbox', error_code)


class TestActionFor:
    @pytest.mark.parametrize(
        'code',
        [
            'SYNC_UPDATES_AVAILABLE',
            'DEFAULT_UPDATE',
            'INITIAL_UPDATE',
            'HISTORICAL_UPDATE',
            'TRANSACTIONS_REMOVED',
        ],
    )
    def test_transactions_webhooks_sync(self, code):
        assert action_for(webhook('TRANSACTIONS', code)) == SyncItem()

    @pytest.mark.parametrize(
        ('code', 'error_code', 'expected'),
        [
            (
                'ERROR',
                'ITEM_LOGIN_REQUIRED',
                SetItemStatus(ItemStatus.LOGIN_REQUIRED, 'ITEM_LOGIN_REQUIRED'),
            ),
            (
                'PENDING_DISCONNECT',
                None,
                SetItemStatus(ItemStatus.PENDING_DISCONNECT, 'PENDING_DISCONNECT'),
            ),
            (
                'PENDING_EXPIRATION',
                None,
                SetItemStatus(ItemStatus.PENDING_DISCONNECT, 'PENDING_EXPIRATION'),
            ),
            ('LOGIN_REPAIRED', None, SetItemStatus(ItemStatus.OK, None)),
        ],
        ids=['login-required', 'pending-disconnect', 'pending-expiration', 'repaired'],
    )
    def test_item_status_webhooks_set_status(self, code, error_code, expected):
        assert action_for(webhook('ITEM', code, error_code)) == expected

    def test_webhook_update_acknowledged_is_ignored_quietly(self):
        action = action_for(webhook('ITEM', 'WEBHOOK_UPDATE_ACKNOWLEDGED'))

        assert action == Ignore('Plaid confirmed the webhook URL', warn=False)

    @pytest.mark.parametrize(
        ('code', 'error_code'),
        [
            ('ERROR', 'INSTITUTION_DOWN'),
            ('ERROR', None),
            ('USER_PERMISSION_REVOKED', None),
            ('NEW_ACCOUNTS_AVAILABLE', None),
        ],
        ids=['other-error', 'error-without-code', 'revoked', 'new-accounts'],
    )
    def test_other_item_webhooks_are_ignored_with_a_warning(self, code, error_code):
        action = action_for(webhook('ITEM', code, error_code))

        assert isinstance(action, Ignore)
        assert action.warn is True

    def test_unknown_type_is_ignored(self):
        action = action_for(webhook('HOLDINGS', 'DEFAULT_UPDATE'))

        assert action == Ignore('goldman does not use HOLDINGS webhooks', warn=False)
