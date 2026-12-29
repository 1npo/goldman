"""Signing keys and fakes for relay tests: the key fetcher, Plaid's key endpoint, the
publisher, and the clock."""

import hashlib
import io
import json
import urllib.error
import urllib.request
from collections.abc import Mapping
from dataclasses import dataclass, field
from typing import Any

import jwt
from cryptography.hazmat.primitives.asymmetric import ec
from jwt.algorithms import ECAlgorithm

from main import KeyFetchError

NOW = 1_800_000_000.0
KID = 'kid-test-1'
BODY = json.dumps(
    {
        'webhook_type': 'TRANSACTIONS',
        'webhook_code': 'SYNC_UPDATES_AVAILABLE',
        'item_id': 'item-test-1',
        'environment': 'sandbox',
        'initial_update_complete': True,
        'historical_update_complete': True,
    },
    indent=2,
).encode()


@dataclass
class SigningKey:
    """An ES256 key pair standing in for one of Plaid's webhook keys."""

    kid: str = KID
    private: ec.EllipticCurvePrivateKey = field(
        default_factory=lambda: ec.generate_private_key(ec.SECP256R1())
    )
    expired_at: int | None = None

    def jwk(self) -> dict[str, Any]:
        """The JWK as `/webhook_verification_key/get` returns it."""
        public = ECAlgorithm.to_jwk(self.private.public_key(), as_dict=True)
        return {
            **public,
            'alg': 'ES256',
            'kid': self.kid,
            'use': 'sig',
            'created_at': 1_700_000_000,
            'expired_at': self.expired_at,
        }

    def sign(
        self,
        body: bytes = BODY,
        *,
        iat: float = NOW,
        claims: Mapping[str, Any] | None = None,
        headers: Mapping[str, Any] | None = None,
    ) -> str:
        payload = (
            dict(claims)
            if claims is not None
            else {'iat': int(iat), 'request_body_sha256': body_hash(body)}
        )
        return jwt.encode(
            payload,
            self.private,
            algorithm='ES256',
            headers={'kid': self.kid, **(headers or {})},
        )


def body_hash(body: bytes) -> str:
    return hashlib.sha256(body).hexdigest()


class FakeKeyFetcher:
    """Serves `keys` by kid, records each request, and can fail."""

    def __init__(self, *keys: SigningKey, error: KeyFetchError | None = None):
        self.keys = {k.kid: k for k in keys}
        self.error = error
        self.requests: list[str] = []

    def __call__(self, kid: str) -> Mapping[str, Any]:
        self.requests.append(kid)
        if self.error is not None:
            raise self.error
        if kid not in self.keys:
            raise KeyFetchError('key fetch failed: HTTP 400', missing=True)
        return self.keys[kid].jwk()


class FakePlaid:
    """`urlopen` standing in for Plaid's key endpoint. `answer` is what it does with
    each request: an exception to raise, or a status and a body to answer with."""

    def __init__(self, answer: Exception | tuple[int, bytes]):
        self.answer = answer
        self.requests = 0

    def __call__(self, request: urllib.request.Request, timeout: float) -> io.BytesIO:
        self.requests += 1
        if isinstance(self.answer, Exception):
            raise self.answer
        status, body = self.answer
        if status != 200:
            raise urllib.error.HTTPError(
                request.full_url, status, 'error', {}, io.BytesIO(body)
            )
        return io.BytesIO(body)


def plaid_error(error_type: str, error_code: str) -> bytes:
    """A body as Plaid sends it with an error status."""
    return json.dumps({'error_type': error_type, 'error_code': error_code}).encode()


class FakePublisher:
    """Records published messages, or raises `error`."""

    def __init__(self, error: Exception | None = None):
        self.error = error
        self.messages: list[tuple[bytes, dict[str, str]]] = []

    def publish(self, data: bytes, attributes: Mapping[str, str]) -> str:
        if self.error is not None:
            raise self.error
        self.messages.append((data, dict(attributes)))
        return f'message-{len(self.messages)}'


class FakeClock:
    def __init__(self, now: float = NOW):
        self.now = now

    def __call__(self) -> float:
        return self.now
