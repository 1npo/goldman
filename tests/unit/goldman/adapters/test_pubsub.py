import json
from types import SimpleNamespace
from typing import Any

import pytest
from google.api_core import exceptions
from google.auth.exceptions import DefaultCredentialsError

from goldman.adapters.pubsub import (
    PubSubMessageSource,
    resolve_credentials,
    subscription_path,
)
from goldman.core.errors import ConfigError, MessageSourceError, SecretError
from goldman.core.ports import InboundMessage
from goldman.core.secrets import Secret

PATH = 'projects/goldman-test/subscriptions/goldman-plaid'
KEY_INFO = {
    'type': 'service_account',
    'project_id': 'goldman-test',
    'private_key': '-----BEGIN PRIVATE KEY-----\nnot-a-real-key\n-----END...',
    'client_email': 'goldman-home@goldman-test.iam.gserviceaccount.com',
}


def received(ack_id: str, data: bytes, attributes: dict[str, str], attempt: int = 0):
    return SimpleNamespace(
        ack_id=ack_id,
        message=SimpleNamespace(data=data, attributes=attributes, message_id='m-1'),
        delivery_attempt=attempt,
    )


class FakeSubscriber:
    def __init__(self) -> None:
        self.calls: list[tuple[str, dict[str, Any], dict[str, Any]]] = []
        self.pull_response: Any = SimpleNamespace(received_messages=[])
        self.errors: dict[str, Exception] = {}

    def _call(self, name: str, request: dict[str, Any], **kwargs: Any) -> None:
        self.calls.append((name, request, kwargs))
        if name in self.errors:
            raise self.errors[name]

    def pull(self, *, request, **kwargs):
        self._call('pull', request, **kwargs)
        return self.pull_response

    def acknowledge(self, *, request, **kwargs):
        self._call('acknowledge', request, **kwargs)

    def modify_ack_deadline(self, *, request, **kwargs):
        self._call('modify_ack_deadline', request, **kwargs)


@pytest.fixture
def client() -> FakeSubscriber:
    return FakeSubscriber()


@pytest.fixture
def source(client) -> PubSubMessageSource:
    return PubSubMessageSource(client, PATH)


class TestSubscriptionPath:
    def test_joins_project_and_subscription(self):
        assert subscription_path('goldman-test', 'goldman-plaid') == PATH


class TestPull:
    def test_converts_received_messages(self, source, client):
        client.pull_response = SimpleNamespace(
            received_messages=[received('a-1', b'{"x": 1}', {'item_id': 'i'}, 2)]
        )

        messages = source.pull(50, 10.0)

        assert messages == [
            InboundMessage('a-1', b'{"x": 1}', {'item_id': 'i'}, 'm-1', 2)
        ]

    def test_zero_delivery_attempt_means_unknown(self, source, client):
        client.pull_response = SimpleNamespace(received_messages=[received('a', b'', {})])

        [message] = source.pull(50, 10.0)

        assert message.delivery_attempt is None

    def test_sends_subscription_limit_and_timeout_without_retry(self, source, client):
        source.pull(50, 7.5)

        [(name, request, kwargs)] = client.calls
        assert name == 'pull'
        assert request == {'subscription': PATH, 'max_messages': 50}
        assert kwargs == {'timeout': 7.5, 'retry': None}

    def test_deadline_exceeded_is_an_empty_batch(self, source, client):
        client.errors['pull'] = exceptions.DeadlineExceeded('nothing')

        assert source.pull(50, 10.0) == []

    @pytest.mark.parametrize(
        ('error', 'transient'),
        [
            (exceptions.ServiceUnavailable('down'), True),
            (exceptions.InternalServerError('oops'), True),
            (exceptions.PermissionDenied('no'), False),
            (exceptions.NotFound('gone'), False),
        ],
        ids=['unavailable', 'internal', 'permission-denied', 'not-found'],
    )
    def test_api_errors_raise_message_source_error(
        self, source, client, error, transient
    ):
        client.errors['pull'] = error

        with pytest.raises(MessageSourceError) as caught:
            source.pull(50, 10.0)

        assert caught.value.transient is transient
        assert PATH in str(caught.value)

    def test_permission_denied_names_the_role_to_check(self, source, client):
        client.errors['pull'] = exceptions.PermissionDenied('no')

        with pytest.raises(MessageSourceError, match='roles/pubsub.subscriber'):
            source.pull(50, 10.0)


class TestAck:
    def test_acknowledges_the_ids(self, source, client):
        source.ack(['a', 'b'])

        [(name, request, _)] = client.calls
        assert (name, request) == (
            'acknowledge',
            {'subscription': PATH, 'ack_ids': ['a', 'b']},
        )

    def test_no_ids_makes_no_call(self, source, client):
        source.ack([])

        assert client.calls == []

    def test_failure_raises_message_source_error(self, source, client):
        client.errors['acknowledge'] = exceptions.ServiceUnavailable('down')

        with pytest.raises(MessageSourceError):
            source.ack(['a'])

    def test_retry_exhaustion_is_transient(self, source, client):
        client.errors['acknowledge'] = exceptions.RetryError('gave up', None)

        with pytest.raises(MessageSourceError) as caught:
            source.ack(['a'])

        assert caught.value.transient is True


class TestExtend:
    def test_modifies_the_deadline(self, source, client):
        source.extend(['a'], 60)

        [(name, request, _)] = client.calls
        assert name == 'modify_ack_deadline'
        assert request == {
            'subscription': PATH,
            'ack_ids': ['a'],
            'ack_deadline_seconds': 60,
        }

    def test_no_ids_makes_no_call(self, source, client):
        source.extend([], 60)

        assert client.calls == []


class TestDescribe:
    def test_is_the_subscription_path(self, source):
        assert source.describe() == PATH


class FakeCredentialSource:
    def __init__(self, project: str | None = 'adc-project', error: bool = False):
        self.project = project
        self.error = error
        self.from_info_calls: list[dict[str, Any]] = []

    def from_info(self, info: dict[str, Any]) -> str:
        self.from_info_calls.append(info)
        if 'private_key' not in info:
            raise ValueError('bad key: ' + json.dumps(info))
        return 'key-credentials'

    def default(self, scopes):
        if self.error:
            raise DefaultCredentialsError('none found')
        return 'adc-credentials', self.project


class TestResolveCredentials:
    def test_key_gives_its_credentials_and_project(self):
        fake = FakeCredentialSource()

        result = resolve_credentials(
            Secret(json.dumps(KEY_INFO)), from_info=fake.from_info, default=fake.default
        )

        assert result == ('key-credentials', 'goldman-test')
        assert fake.from_info_calls == [KEY_INFO]

    def test_no_key_uses_application_default_credentials(self):
        fake = FakeCredentialSource()

        result = resolve_credentials(None, from_info=fake.from_info, default=fake.default)

        assert result == ('adc-credentials', 'adc-project')

    def test_key_that_is_not_json_raises_without_its_value(self):
        fake = FakeCredentialSource()

        with pytest.raises(SecretError) as caught:
            resolve_credentials(
                Secret('not json at all'), from_info=fake.from_info, default=fake.default
            )

        assert 'GCP_HOME_KEY' in str(caught.value)
        assert 'not json at all' not in str(caught.value)

    def test_key_without_project_id_raises(self):
        fake = FakeCredentialSource()
        info = {k: v for k, v in KEY_INFO.items() if k != 'project_id'}

        with pytest.raises(SecretError, match='project_id'):
            resolve_credentials(
                Secret(json.dumps(info)), from_info=fake.from_info, default=fake.default
            )

    def test_key_the_library_rejects_raises_without_its_value(self):
        fake = FakeCredentialSource()
        info = {k: v for k, v in KEY_INFO.items() if k != 'private_key'}

        with pytest.raises(SecretError) as caught:
            resolve_credentials(
                Secret(json.dumps(info)), from_info=fake.from_info, default=fake.default
            )

        assert 'goldman-home@' not in str(caught.value)

    def test_no_default_credentials_raises_config_error(self):
        fake = FakeCredentialSource(error=True)

        with pytest.raises(ConfigError, match='GCP_HOME_KEY'):
            resolve_credentials(None, from_info=fake.from_info, default=fake.default)

    def test_default_credentials_without_a_project_raise_config_error(self):
        fake = FakeCredentialSource(project=None)

        with pytest.raises(ConfigError, match='project'):
            resolve_credentials(None, from_info=fake.from_info, default=fake.default)


class _Checkable(FakeSubscriber):
    def __init__(self, permissions=('pubsub.subscriptions.consume',)):
        super().__init__()
        self.permissions = list(permissions)

    def test_iam_permissions(self, *, request, **kwargs):
        self._call('test_iam_permissions', request, **kwargs)
        return SimpleNamespace(permissions=self.permissions)


class TestCheck:
    def test_passes_when_the_subscription_can_be_consumed(self):
        client = _Checkable()

        PubSubMessageSource(client, PATH).check()

        assert [c[0] for c in client.calls] == ['test_iam_permissions']

    def test_never_needs_get_subscription(self):
        client = _Checkable()

        PubSubMessageSource(client, PATH).check()

        assert not hasattr(client, 'get_subscription')

    def test_never_pulls(self):
        client = _Checkable()

        PubSubMessageSource(client, PATH).check()

        assert 'pull' not in [c[0] for c in client.calls]

    def test_missing_permission_raises(self):
        client = _Checkable(permissions=())

        with pytest.raises(MessageSourceError, match='pubsub.subscriptions.consume'):
            PubSubMessageSource(client, PATH).check()

    def test_unknown_subscription_raises_permanent_error(self):
        client = _Checkable()
        client.errors['test_iam_permissions'] = exceptions.NotFound(
            'no such subscription'
        )

        with pytest.raises(MessageSourceError) as info:
            PubSubMessageSource(client, PATH).check()

        assert info.value.transient is False
