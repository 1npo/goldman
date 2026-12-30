import http.client
import io
import json
import logging
import sys
import urllib.error
from pathlib import Path

import flask
import functions_framework
import jwt
import pytest

from main import (
    KEY_TTL_S,
    MAX_BODY_BYTES,
    UNKNOWN_KID_TTL_S,
    KeyCache,
    KeyFetchError,
    PlaidKeyFetcher,
    Relay,
    VerificationError,
    attributes_of,
    build_relay,
    respond,
    verify,
)
from tests.helpers import (
    BODY,
    KID,
    NOW,
    FakeClock,
    FakeKeyFetcher,
    FakePlaid,
    FakePublisher,
    SigningKey,
    body_hash,
    plaid_error,
)

SECRET = 'plaid-secret-00000000-test'


def cache_for(*keys: SigningKey, clock: FakeClock | None = None) -> KeyCache:
    return KeyCache(FakeKeyFetcher(*keys), clock or FakeClock())


def relay_asking(plaid: FakePlaid, publisher: FakePublisher) -> Relay:
    """A relay that fetches its keys from `plaid` through the real fetcher."""
    fetcher = PlaidKeyFetcher('sandbox', 'client-test', SECRET, urlopen=plaid)
    return Relay(KeyCache(fetcher, FakeClock()), publisher, FakeClock())


UNKNOWN_KEY = (
    400,
    plaid_error('INVALID_INPUT', 'INVALID_WEBHOOK_VERIFICATION_KEY_ID'),
)
NO_KEY = {
    'bad-credentials': (400, plaid_error('INVALID_INPUT', 'INVALID_API_KEYS')),
    'rate-limited': (429, plaid_error('RATE_LIMIT_EXCEEDED', 'RATE_LIMIT')),
    'server-error': (500, plaid_error('API_ERROR', 'INTERNAL_SERVER_ERROR')),
    'error-not-json': (404, b'<html>not found</html>'),
    'timeout': TimeoutError(),
    'truncated': http.client.IncompleteRead(b'{"key"'),
    'not-json': (200, b'not json'),
    'empty-key': (200, b'{"key": {}}'),
    'another-key': (200, b'{"key": {"kid": "kid-other", "alg": "ES256"}}'),
    'broken-key': (200, json.dumps({'key': {'kid': KID, 'alg': 'ES256'}}).encode()),
}


class TestVerify:
    """RELAY-B001."""

    def test_valid_token_passes(self):
        key = SigningKey()

        verify(key.sign(), BODY, cache_for(key), NOW)

    def test_token_at_five_minutes_old_passes(self):
        key = SigningKey()

        verify(key.sign(iat=NOW - 300), BODY, cache_for(key), NOW)

    def test_uppercase_body_hash_passes(self):
        key = SigningKey()
        token = key.sign(
            claims={'iat': int(NOW), 'request_body_sha256': body_hash(BODY).upper()}
        )

        verify(token, BODY, cache_for(key), NOW)

    @pytest.mark.parametrize(
        ('make_token', 'reason'),
        [
            (lambda k: k.sign(iat=NOW - 301), 'token too old'),
            (lambda k: k.sign(iat=NOW + 61), 'token issued in the future'),
            (lambda k: k.sign(b'{"other": 1}'), 'body hash mismatch'),
            (
                lambda k: k.sign(claims={'request_body_sha256': body_hash(BODY)}),
                'invalid token (MissingRequiredClaimError)',
            ),
            (
                lambda k: k.sign(claims={'iat': int(NOW)}),
                'invalid token (MissingRequiredClaimError)',
            ),
            (
                lambda k: k.sign(claims={'iat': 'now', 'request_body_sha256': 'x'}),
                'invalid iat',
            ),
            (
                lambda k: k.sign(claims={'iat': int(NOW), 'request_body_sha256': 7}),
                'body hash mismatch',
            ),
            (lambda k: 'not-a-jwt', 'malformed token'),
        ],
        ids=[
            'stale',
            'future',
            'other-body',
            'no-iat',
            'no-body-hash',
            'non-numeric-iat',
            'non-string-hash',
            'malformed',
        ],
    )
    def test_bad_token_raises_with_reason(self, make_token, reason):
        key = SigningKey()

        with pytest.raises(VerificationError) as caught:
            verify(make_token(key), BODY, cache_for(key), NOW)

        assert str(caught.value) == reason

    def test_whitespace_change_in_body_raises(self):
        key = SigningKey()
        token = key.sign(BODY)
        reformatted = json.dumps(json.loads(BODY)).encode()

        with pytest.raises(VerificationError, match='body hash mismatch'):
            verify(token, reformatted, cache_for(key), NOW)

    def test_signature_from_another_key_raises(self):
        served = SigningKey()
        attacker = SigningKey()

        with pytest.raises(VerificationError, match='InvalidSignatureError'):
            verify(attacker.sign(), BODY, cache_for(served), NOW)

    def test_tampered_payload_raises(self):
        key = SigningKey()
        header, _, signature = key.sign().split('.')
        forged = jwt.utils.base64url_encode(
            json.dumps({'iat': int(NOW), 'request_body_sha256': body_hash(b'x')}).encode()
        ).decode()

        with pytest.raises(VerificationError, match='invalid token'):
            verify(f'{header}.{forged}.{signature}', b'x', cache_for(key), NOW)

    @pytest.mark.parametrize(
        'token',
        [
            jwt.encode(
                {'iat': 1}, 'shared-secret-' * 4, algorithm='HS256', headers={'kid': KID}
            ),
            jwt.encode({'iat': 1}, None, algorithm='none', headers={'kid': KID}),
        ],
        ids=['hs256', 'none'],
    )
    def test_wrong_algorithm_raises_without_fetching(self, token):
        fetcher = FakeKeyFetcher(SigningKey())

        with pytest.raises(VerificationError, match='wrong algorithm'):
            verify(token, BODY, KeyCache(fetcher, FakeClock()), NOW)

        assert fetcher.requests == []

    @pytest.mark.parametrize('kid', [None, ''], ids=['absent', 'empty'])
    def test_missing_kid_raises(self, kid):
        key = SigningKey()
        claims = {'iat': int(NOW), 'request_body_sha256': body_hash(BODY)}
        headers = {} if kid is None else {'kid': kid}
        token = jwt.encode(claims, key.private, algorithm='ES256', headers=headers)

        with pytest.raises(VerificationError, match='no key id'):
            verify(token, BODY, cache_for(key), NOW)

    def test_unknown_kid_raises(self):
        token = SigningKey(kid='kid-unknown').sign()

        with pytest.raises(VerificationError, match='unknown key id'):
            verify(token, BODY, cache_for(SigningKey()), NOW)


class TestKeyCacheGet:
    def test_first_use_fetches_once_then_caches(self):
        fetcher = FakeKeyFetcher(SigningKey())
        cache = KeyCache(fetcher, FakeClock())

        cache.get(KID)
        cache.get(KID)

        assert fetcher.requests == [KID]

    def test_unknown_kid_fetches_once(self):
        fetcher = FakeKeyFetcher(SigningKey())
        cache = KeyCache(fetcher, FakeClock())
        cache.get(KID)

        with pytest.raises(VerificationError):
            cache.get('kid-new')

        assert fetcher.requests == [KID, 'kid-new']

    def test_refused_kid_is_not_fetched_again_soon(self):
        fetcher = FakeKeyFetcher()
        clock = FakeClock()
        cache = KeyCache(fetcher, clock)
        with pytest.raises(VerificationError):
            cache.get('kid-bad')
        clock.now += UNKNOWN_KID_TTL_S - 1

        with pytest.raises(VerificationError, match='unknown key id'):
            cache.get('kid-bad')

        assert fetcher.requests == ['kid-bad']

    def test_refused_kid_is_fetched_again_later(self):
        key = SigningKey(kid='kid-late')
        fetcher = FakeKeyFetcher()
        clock = FakeClock()
        cache = KeyCache(fetcher, clock)
        with pytest.raises(VerificationError):
            cache.get('kid-late')
        fetcher.keys['kid-late'] = key
        clock.now += UNKNOWN_KID_TTL_S

        cache.get('kid-late')

        assert fetcher.requests == ['kid-late', 'kid-late']

    def test_cached_key_is_fetched_again_after_ttl(self):
        fetcher = FakeKeyFetcher(SigningKey())
        clock = FakeClock()
        cache = KeyCache(fetcher, clock)
        cache.get(KID)
        clock.now += KEY_TTL_S

        cache.get(KID)

        assert fetcher.requests == [KID, KID]

    def test_key_expired_in_the_past_raises(self):
        """RELAY-B001."""
        cache = cache_for(SigningKey(expired_at=int(NOW) - 1))

        with pytest.raises(VerificationError, match='key expired'):
            cache.get(KID)

    def test_key_expiring_in_the_future_is_used(self):
        cache = cache_for(SigningKey(expired_at=int(NOW) + 60))

        key = cache.get(KID)

        assert key.algorithm_name == 'ES256'

    def test_fetch_failure_raises_and_is_not_cached(self):
        fetcher = FakeKeyFetcher(SigningKey(), error=KeyFetchError('down'))
        cache = KeyCache(fetcher, FakeClock())
        with pytest.raises(KeyFetchError):
            cache.get(KID)
        fetcher.error = None

        cache.get(KID)

        assert fetcher.requests == [KID, KID]

    @pytest.mark.parametrize(
        'change',
        [{'kid': 'kid-other'}, {'alg': 'RS256'}, {'x': 'not-base64!'}],
        ids=['other-kid', 'other-alg', 'bad-point'],
    )
    def test_mismatched_or_invalid_jwk_raises(self, change):
        key = SigningKey()
        fetcher = FakeKeyFetcher()
        fetcher.keys[KID] = key
        original = key.jwk

        def tampered():
            return {**original(), **change}

        key.jwk = tampered
        cache = KeyCache(fetcher, FakeClock())

        with pytest.raises(KeyFetchError) as caught:
            cache.get(KID)

        assert caught.value.missing is False

    def test_unreadable_expiry_raises_fetch_error(self):
        key = SigningKey()
        key.expired_at = 'soon'

        with pytest.raises(KeyFetchError):
            cache_for(key).get(KID)


class FakeResponse(io.BytesIO):
    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()


class TestPlaidKeyFetcher:
    def test_posts_kid_and_credentials_to_environment_host(self):
        sent = []

        def urlopen(request, timeout):
            sent.append((request, timeout))
            return FakeResponse(json.dumps({'key': {'kid': KID}}).encode())

        fetch = PlaidKeyFetcher('sandbox', 'client-test', SECRET, urlopen=urlopen)

        key = fetch(KID)

        request, timeout = sent[0]
        assert key == {'kid': KID}
        assert (
            request.full_url == 'https://sandbox.plaid.com/webhook_verification_key/get'
        )
        assert request.get_method() == 'POST'
        assert json.loads(request.data) == {
            'client_id': 'client-test',
            'secret': SECRET,
            'key_id': KID,
        }
        assert timeout == 5.0

    @pytest.mark.parametrize(
        ('status', 'error_code', 'missing'),
        [
            (400, 'INVALID_WEBHOOK_VERIFICATION_KEY_ID', True),
            (400, 'INVALID_API_KEYS', False),
            (429, 'RATE_LIMIT', False),
            (503, 'INTERNAL_SERVER_ERROR', False),
        ],
    )
    def test_http_error_is_missing_only_for_an_unknown_key_id(
        self, status, error_code, missing
    ):
        plaid = FakePlaid((status, plaid_error('X', error_code)))
        fetch = PlaidKeyFetcher('production', 'c', SECRET, urlopen=plaid)

        with pytest.raises(KeyFetchError) as caught:
            fetch(KID)

        assert caught.value.missing is missing
        assert str(caught.value) == f'key fetch failed: HTTP {status} {error_code}'

    def test_error_without_a_body_raises_fetch_error(self):
        def urlopen(request, timeout):
            raise urllib.error.HTTPError(request.full_url, 400, 'x', {}, None)

        fetch = PlaidKeyFetcher('sandbox', 'c', SECRET, urlopen=urlopen)

        with pytest.raises(KeyFetchError) as caught:
            fetch(KID)

        assert caught.value.missing is False

    @pytest.mark.parametrize(
        'error', [urllib.error.URLError('down'), TimeoutError()], ids=['url', 'timeout']
    )
    def test_network_error_raises_fetch_error(self, error):
        def urlopen(request, timeout):
            raise error

        fetch = PlaidKeyFetcher('sandbox', 'c', SECRET, urlopen=urlopen)

        with pytest.raises(KeyFetchError) as caught:
            fetch(KID)

        assert caught.value.missing is False

    @pytest.mark.parametrize(
        'body',
        [b'not json', b'[]', b'{"request_id": "r"}'],
        ids=['text', 'list', 'no-key'],
    )
    def test_unusable_response_raises_fetch_error(self, body):
        fetch = PlaidKeyFetcher(
            'sandbox', 'c', SECRET, urlopen=lambda request, timeout: FakeResponse(body)
        )

        with pytest.raises(KeyFetchError):
            fetch(KID)

    def test_unknown_environment_raises_value_error(self):
        with pytest.raises(ValueError):
            PlaidKeyFetcher('development', 'c', SECRET)


class TestAttributesOf:
    def test_copies_known_string_fields(self):
        payload = json.loads(BODY)

        attributes = attributes_of(payload)

        assert attributes == {
            'item_id': 'item-test-1',
            'webhook_type': 'TRANSACTIONS',
            'webhook_code': 'SYNC_UPDATES_AVAILABLE',
            'environment': 'sandbox',
        }

    def test_skips_missing_empty_and_non_string_fields(self):
        payload = {'webhook_type': 'ITEM', 'webhook_code': '', 'item_id': 3}

        attributes = attributes_of(payload)

        assert attributes == {'webhook_type': 'ITEM'}


class TestRelayHandle:
    def test_valid_webhook_is_published_raw_with_attributes(self):
        """RELAY-B001."""
        key = SigningKey()
        publisher = FakePublisher()
        relay = Relay(cache_for(key), publisher, FakeClock())

        status = relay.handle(key.sign(), BODY)

        assert status == 200
        assert publisher.messages == [(BODY, attributes_of(json.loads(BODY)))]

    def test_missing_header_returns_401(self):
        """RELAY-B001."""
        publisher = FakePublisher()
        relay = Relay(cache_for(SigningKey()), publisher, FakeClock())

        status = relay.handle(None, BODY)

        assert status == 401
        assert publisher.messages == []

    def test_invalid_token_returns_401_and_logs_reason_only(self, caplog):
        """RELAY-B001."""
        key = SigningKey()
        publisher = FakePublisher()
        relay = Relay(cache_for(key), publisher, FakeClock(NOW + 600))

        with caplog.at_level(logging.INFO):
            status = relay.handle(key.sign(), BODY)

        assert status == 401
        assert publisher.messages == []
        assert 'token too old' in caplog.text
        assert 'item-test-1' not in caplog.text

    def test_unknown_key_id_returns_401_and_is_remembered(self, caplog):
        """RELAY-B001."""
        plaid = FakePlaid(UNKNOWN_KEY)
        publisher = FakePublisher()
        relay = relay_asking(plaid, publisher)
        token = SigningKey().sign()

        statuses = [relay.handle(token, BODY), relay.handle(token, BODY)]

        assert statuses == [401, 401]
        assert plaid.requests == 1
        assert publisher.messages == []
        assert 'rejected webhook: unknown key id' in caplog.text

    @pytest.mark.parametrize('answer', NO_KEY.values(), ids=NO_KEY.keys())
    def test_no_usable_key_returns_503_and_asks_again(self, answer, caplog):
        """RELAY-B003."""
        plaid = FakePlaid(answer)
        publisher = FakePublisher()
        relay = relay_asking(plaid, publisher)
        token = SigningKey().sign()

        statuses = [relay.handle(token, BODY), relay.handle(token, BODY)]

        assert statuses == [503, 503]
        assert plaid.requests == 2
        assert publisher.messages == []
        assert 'could not check webhook' in caplog.text
        assert SECRET not in caplog.text

    @pytest.mark.parametrize('body', [b'not json', b'[1, 2]'], ids=['text', 'list'])
    def test_signed_non_object_body_returns_400(self, body):
        key = SigningKey()
        relay = Relay(cache_for(key), FakePublisher(), FakeClock())

        status = relay.handle(key.sign(body), body)

        assert status == 400

    def test_publish_failure_returns_500(self, caplog):
        """RELAY-B002."""
        key = SigningKey()
        relay = Relay(cache_for(key), FakePublisher(TimeoutError()), FakeClock())

        status = relay.handle(key.sign(), BODY)

        assert status == 500
        assert 'TimeoutError' in caplog.text


class TestRespond:
    app = flask.Flask('relay-test')

    def respond_to(self, relay, method='POST', data=BODY, headers=None):
        with self.app.test_request_context(
            '/', method=method, data=data, headers=headers or {}
        ):
            return respond(flask.request, relay)

    def test_post_with_valid_token_returns_200(self):
        key = SigningKey()
        relay = Relay(cache_for(key), FakePublisher(), FakeClock())

        response = self.respond_to(relay, headers={'Plaid-Verification': key.sign()})

        assert response == ('', 200)

    def test_post_without_token_returns_401(self):
        relay = Relay(cache_for(SigningKey()), FakePublisher(), FakeClock())

        response = self.respond_to(relay, data=b'{}')

        assert response == ('', 401)

    def test_get_returns_405(self):
        relay = Relay(cache_for(SigningKey()), FakePublisher(), FakeClock())

        response = self.respond_to(relay, method='GET', data=None)

        assert response == ('', 405)

    def test_oversized_body_returns_413(self):
        key = SigningKey()
        body = b' ' * (MAX_BODY_BYTES + 1)
        relay = Relay(cache_for(key), FakePublisher(), FakeClock())

        response = self.respond_to(
            relay, data=body, headers={'Plaid-Verification': key.sign(body)}
        )

        assert response == ('', 413)


class TestHandleWebhook:
    def test_functions_framework_serves_entry_point(self, monkeypatch):
        source = Path(__file__).parents[2] / 'main.py'
        key = SigningKey()
        publisher = FakePublisher()
        relay = Relay(cache_for(key), publisher, FakeClock())
        monkeypatch.setitem(sys.modules, 'main', sys.modules['main'])
        app = functions_framework.create_app(target='handle_webhook', source=str(source))
        monkeypatch.setattr(sys.modules['main'], '_relay', lambda: relay)
        client = app.test_client()

        unsigned = client.post('/', data=b'{}')
        signed = client.post('/', data=BODY, headers={'Plaid-Verification': key.sign()})

        assert (unsigned.status_code, unsigned.data) == (401, b'')
        assert (signed.status_code, signed.data) == (200, b'')
        assert len(publisher.messages) == 1


class TestBuildRelay:
    @pytest.mark.parametrize(
        'missing', ['PLAID_ENV', 'PLAID_CLIENT_ID', 'PLAID_SECRET', 'PUBSUB_TOPIC']
    )
    def test_missing_variable_raises_naming_it(self, missing):
        environ = {
            'PLAID_ENV': 'sandbox',
            'PLAID_CLIENT_ID': 'c',
            'PLAID_SECRET': SECRET,
            'PUBSUB_TOPIC': 'projects/p/topics/t',
        }
        del environ[missing]

        with pytest.raises(RuntimeError, match=missing):
            build_relay(environ)
