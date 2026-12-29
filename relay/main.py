"""Cloud Run relay: verify a Plaid webhook, then publish it to Pub/Sub.

Plaid signs every webhook with a JWT in the `Plaid-Verification` header. The relay
accepts a request only if that JWT is ES256, signed by a key Plaid serves for the
configured environment, at most five minutes old, and carries the SHA-256 of the
exact request body. Anything else gets a bare 401. When Plaid can't be asked for a
usable key, the relay can't judge the webhook and answers 503, so Plaid sends it
again. The reason is logged, the body and headers never are.

Config comes from the environment: `PLAID_ENV` (`sandbox` or `production`),
`PLAID_CLIENT_ID` and `PLAID_SECRET` (from Secret Manager), and `PUBSUB_TOPIC`
(`projects/<project>/topics/<topic>`).
"""

import functools
import hashlib
import hmac
import http.client
import json
import logging
import os
import time
import urllib.error
import urllib.request
from collections.abc import Callable, Mapping
from dataclasses import dataclass
from typing import Any, Protocol

import functions_framework
import jwt

log = logging.getLogger('goldman.relay')

PLAID_HOSTS = {
    'sandbox': 'https://sandbox.plaid.com',
    'production': 'https://production.plaid.com',
}
ALGORITHM = 'ES256'
UNKNOWN_KEY_CODE = 'INVALID_WEBHOOK_VERIFICATION_KEY_ID'
"""Plaid's `error_code` for a `kid` it has no key for."""
MAX_AGE_S = 5 * 60
"""Reject a webhook whose `iat` is older than this (Plaid's rule)."""
MAX_FUTURE_S = 60
"""Allow this much clock skew for an `iat` in the future."""
KEY_TTL_S = 60 * 60
"""Fetch a cached key again after this long, to see a newly set `expired_at`."""
UNKNOWN_KID_TTL_S = 5 * 60
"""Don't ask Plaid again for a `kid` it didn't know for this long."""
MAX_UNKNOWN_KIDS = 1000
MAX_BODY_BYTES = 64 * 1024
PUBLISH_TIMEOUT_S = 10.0
FETCH_TIMEOUT_S = 5.0
ATTRIBUTES = ('item_id', 'webhook_type', 'webhook_code', 'environment')
"""Body fields copied into Pub/Sub message attributes."""

Clock = Callable[[], float]
"""Seconds since the epoch."""


class VerificationError(Exception):
    """The webhook isn't from Plaid, or is too old. The message is the reason."""


class KeyFetchError(Exception):
    """No usable key could be had from Plaid. `missing` is True only when Plaid
    answered that it has no key with that id."""

    def __init__(self, message: str, *, missing: bool = False):
        super().__init__(message)
        self.missing = missing


KeyFetcher = Callable[[str], Mapping[str, Any]]
"""Returns the JWK Plaid serves for a `kid`, or raises `KeyFetchError`."""


class PlaidKeyFetcher:
    """`/webhook_verification_key/get` for one Plaid environment."""

    def __init__(
        self,
        environment: str,
        client_id: str,
        secret: str,
        *,
        urlopen: Callable[..., Any] = urllib.request.urlopen,
        timeout_s: float = FETCH_TIMEOUT_S,
    ):
        if environment not in PLAID_HOSTS:
            raise ValueError(f'Unknown Plaid environment: {environment!r}')
        self._url = f'{PLAID_HOSTS[environment]}/webhook_verification_key/get'
        self._client_id = client_id
        self._secret = secret
        self._urlopen = urlopen
        self._timeout_s = timeout_s

    def __call__(self, kid: str) -> Mapping[str, Any]:
        body = json.dumps(
            {'client_id': self._client_id, 'secret': self._secret, 'key_id': kid}
        ).encode()
        request = urllib.request.Request(
            self._url,
            data=body,
            headers={'Content-Type': 'application/json'},
            method='POST',
        )
        try:
            with self._urlopen(request, timeout=self._timeout_s) as response:
                payload = json.loads(response.read())
        except urllib.error.HTTPError as e:
            # Any other error (bad credentials, rate limit, 5xx) says nothing about
            # the key.
            code = _error_code(e)
            raise KeyFetchError(
                f'key fetch failed: HTTP {e.code}' + (f' {code}' if code else ''),
                missing=code == UNKNOWN_KEY_CODE,
            ) from None
        except (OSError, ValueError, http.client.HTTPException) as e:
            raise KeyFetchError(f'key fetch failed: {type(e).__name__}') from None
        key = payload.get('key') if isinstance(payload, dict) else None
        if not isinstance(key, dict):
            raise KeyFetchError('key fetch failed: no key in response')
        return key


def _error_code(error: urllib.error.HTTPError) -> str | None:
    """The `error_code` in Plaid's error body, or None if none can be read."""
    try:
        payload = json.loads(error.read())
    except (OSError, ValueError, http.client.HTTPException):
        return None
    code = payload.get('error_code') if isinstance(payload, dict) else None
    return code if isinstance(code, str) else None


@dataclass(slots=True)
class _CachedKey:
    key: jwt.PyJWK
    expired_at: float | None
    fetched_at: float


class KeyCache:
    """Plaid's verification keys by `kid`, fetched on first use."""

    def __init__(self, fetch: KeyFetcher, clock: Clock = time.time):
        self._fetch = fetch
        self._clock = clock
        self._keys: dict[str, _CachedKey] = {}
        self._unknown: dict[str, float] = {}

    def get(self, kid: str) -> jwt.PyJWK:
        """The key for `kid`. Raises `VerificationError` for an unknown or expired
        key, `KeyFetchError` when no usable key can be had."""
        now = self._clock()
        cached = self._keys.get(kid)
        if cached is None or now - cached.fetched_at >= KEY_TTL_S:
            cached = self._load(kid, now)
        if cached.expired_at is not None and cached.expired_at <= now:
            raise VerificationError('key expired')
        return cached.key

    def _load(self, kid: str, now: float) -> _CachedKey:
        refused_at = self._unknown.get(kid)
        if refused_at is not None and now - refused_at < UNKNOWN_KID_TTL_S:
            raise VerificationError('unknown key id')
        try:
            jwk = self._fetch(kid)
        except KeyFetchError as e:
            if not e.missing:
                raise
            if len(self._unknown) >= MAX_UNKNOWN_KIDS:
                self._unknown.clear()
            self._unknown[kid] = now
            raise VerificationError('unknown key id') from None
        # A wrong or broken key is Plaid's answer gone bad, not a bad webhook.
        if jwk.get('kid') != kid or jwk.get('alg') != ALGORITHM:
            raise KeyFetchError('key from Plaid does not match the token')
        try:
            key = jwt.PyJWK(dict(jwk), algorithm=ALGORITHM)
            expired_at = jwk.get('expired_at')
            expired_at = float(expired_at) if expired_at is not None else None
        except (jwt.PyJWTError, KeyError, TypeError, ValueError):
            raise KeyFetchError('key from Plaid is not a valid JWK') from None
        cached = _CachedKey(key=key, expired_at=expired_at, fetched_at=now)
        self._keys[kid] = cached
        return cached


def verify(token: str, body: bytes, keys: KeyCache, now: float) -> None:
    """Check a `Plaid-Verification` JWT against the raw request `body`.

    Raises `VerificationError` with the reason, or `KeyFetchError`.
    """
    try:
        header = jwt.get_unverified_header(token)
    except jwt.PyJWTError:
        raise VerificationError('malformed token') from None
    if header.get('alg') != ALGORITHM:
        raise VerificationError('wrong algorithm')
    kid = header.get('kid')
    if not isinstance(kid, str) or not kid:
        raise VerificationError('no key id')
    key = keys.get(kid)
    try:
        claims = jwt.decode(
            token,
            key=key.key,
            algorithms=[ALGORITHM],
            options={'verify_iat': False, 'require': ['iat', 'request_body_sha256']},
        )
    except jwt.PyJWTError as e:
        raise VerificationError(f'invalid token ({type(e).__name__})') from None
    iat = claims['iat']
    if not isinstance(iat, int | float) or isinstance(iat, bool):
        raise VerificationError('invalid iat')
    if now - iat > MAX_AGE_S:
        raise VerificationError('token too old')
    if iat - now > MAX_FUTURE_S:
        raise VerificationError('token issued in the future')
    claimed = claims['request_body_sha256']
    actual = hashlib.sha256(body).hexdigest()
    if not isinstance(claimed, str) or not hmac.compare_digest(
        claimed.lower().encode(), actual.encode()
    ):
        raise VerificationError('body hash mismatch')


class Publisher(Protocol):
    def publish(self, data: bytes, attributes: Mapping[str, str]) -> str:
        """Publish and wait; returns the message id. Raises on failure."""
        ...


class PubSubPublisher:
    """`Publisher` on a Pub/Sub topic."""

    def __init__(self, topic: str, timeout_s: float = PUBLISH_TIMEOUT_S):
        from google.cloud import pubsub_v1

        self._client = pubsub_v1.PublisherClient()
        self._topic = topic
        self._timeout_s = timeout_s

    def publish(self, data: bytes, attributes: Mapping[str, str]) -> str:
        future = self._client.publish(self._topic, data, **attributes)
        return str(future.result(timeout=self._timeout_s))


def attributes_of(payload: Mapping[str, Any]) -> dict[str, str]:
    """The `ATTRIBUTES` fields of a webhook body that are non-empty strings."""
    return {
        name: value
        for name in ATTRIBUTES
        if isinstance(value := payload.get(name), str) and value
    }


class Relay:
    """Verifies a webhook and publishes it. Returns the HTTP status."""

    def __init__(self, keys: KeyCache, publisher: Publisher, clock: Clock = time.time):
        self._keys = keys
        self._publisher = publisher
        self._clock = clock

    def handle(self, token: str | None, body: bytes) -> int:
        if not token:
            log.warning('rejected webhook: no Plaid-Verification header')
            return 401
        try:
            verify(token, body, self._keys, self._clock())
        except VerificationError as e:
            log.warning('rejected webhook: %s', e)
            return 401
        except KeyFetchError as e:
            log.error('could not check webhook: %s; Plaid will retry', e)
            return 503
        try:
            payload = json.loads(body)
        except ValueError:
            log.warning('rejected webhook: body is not JSON')
            return 400
        if not isinstance(payload, dict):
            log.warning('rejected webhook: body is not a JSON object')
            return 400
        attributes = attributes_of(payload)
        try:
            message_id = self._publisher.publish(body, attributes)
        except Exception as e:
            log.error('publish failed (%s); Plaid will retry', type(e).__name__)
            return 500
        log.info(
            'relayed %s/%s item=%s message=%s',
            attributes.get('webhook_type', '?'),
            attributes.get('webhook_code', '?'),
            attributes.get('item_id', '?'),
            message_id,
        )
        return 200


def required_env(environ: Mapping[str, str], name: str) -> str:
    value = environ.get(name, '').strip()
    if not value:
        raise RuntimeError(f'{name} is not set')
    return value


def build_relay(environ: Mapping[str, str]) -> Relay:
    """A `Relay` configured from environment variables."""
    fetcher = PlaidKeyFetcher(
        required_env(environ, 'PLAID_ENV'),
        required_env(environ, 'PLAID_CLIENT_ID'),
        required_env(environ, 'PLAID_SECRET'),
    )
    publisher = PubSubPublisher(required_env(environ, 'PUBSUB_TOPIC'))
    return Relay(KeyCache(fetcher), publisher)


@functools.cache
def _relay() -> Relay:
    logging.basicConfig(level=logging.INFO, format='%(levelname)s %(message)s')
    return build_relay(os.environ)


def respond(request: Any, relay: Relay) -> tuple[str, int]:
    """Handle a Flask request with `relay`; the response body is always empty."""
    if request.method != 'POST':
        return '', 405
    if request.content_length is not None and request.content_length > MAX_BODY_BYTES:
        return '', 413
    body = request.get_data(cache=False)
    if len(body) > MAX_BODY_BYTES:
        return '', 413
    return '', relay.handle(request.headers.get('Plaid-Verification'), body)


@functions_framework.http
def handle_webhook(request: Any) -> tuple[str, int]:
    """Cloud Run entry point."""
    return respond(request, _relay())
