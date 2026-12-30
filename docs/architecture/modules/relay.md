---
Status: Implemented
---

# relay

## Purpose

A Cloud Run function that receives Plaid's webhooks and publishes each verified one to the Pub/Sub topic `goldman-plaid`, where the server pulls it.

## Responsibilities

### Owns

- Verifying webhooks and publishing them

### Does not own

- Acting on them: the [server](server.md#webhook-loop)
- Its cloud resources: [GCP infrastructure](../../developer-guide/gcp-infrastructure.md#gcp-infrastructure)

## Interface

### `handle_webhook`

Defined in: [`relay/main.py`](../../../relay/main.py)

The HTTP function. The relay is a separate uv project with no goldman code, so its image stays small. It reads `PLAID_ENV`, `PLAID_CLIENT_ID`, `PLAID_SECRET`, and `PUBSUB_TOPIC` from the environment; one deployment serves one Plaid environment, because the verification keys come from that environment.

## Behavior and guarantees

### RELAY-B001: Only verified webhooks are published

A missing or invalid signature, an unknown or expired key, an old token, or a changed body is a 401. Tests are in [`test_main.py`](../../../relay/tests/unit/test_main.py).

### RELAY-B002: A failed publish is a 500

So Plaid retries.

### RELAY-B003: No usable key is a 503

When Plaid can't be asked, answers with any error but an unknown key id, or serves a key that can't be used, the relay can't judge the webhook, so it answers 503 and Plaid retries. Nothing is remembered about the key.

## How it works

`handle_webhook` accepts only `POST` with a body up to 64 KiB, then `Relay.handle` checks the `Plaid-Verification` JWT (`verify`):

1. The unverified header's `alg` is `ES256` and it has a `kid`. Anything else is rejected before any key fetch.
2. The key for `kid` comes from `KeyCache`:
   - It calls `/webhook_verification_key/get` on first use and again after an hour (to see a newly set `expired_at`).
   - A key whose `expired_at` has passed is rejected.
   - A `kid` Plaid answers `INVALID_WEBHOOK_VERIFICATION_KEY_ID` for is remembered for five minutes, so a repeated forged `kid` doesn't make the relay call Plaid again.
3. All of these must hold:
   - The signature verifies.
   - `iat` is at most five minutes old (and at most a minute in the future).
   - `request_body_sha256` equals the SHA-256 hex of the raw body, compared with `hmac.compare_digest`.

The body is never parsed or re-serialized before the hash check: Plaid hashes its exact bytes, whitespace included.

| Outcome | Status | Logged |
|---|---|---|
| Verified and published | 200 | `relayed TRANSACTIONS/SYNC_UPDATES_AVAILABLE item=... message=...` |
| Missing or invalid JWT, unknown or expired key | 401, empty body | `rejected webhook:` and the reason (`token too old`, `body hash mismatch`) |
| No usable key from Plaid | 503, so Plaid retries | `could not check webhook:` and why (`key fetch failed: HTTP 429 RATE_LIMIT`) |
| Verified, but the body isn't a JSON object | 400 | the reason |
| Publish failed or timed out (10 s) | 500, so Plaid retries | the exception type |
| Not `POST` / body over 64 KiB | 405 / 413 | nothing |

The message data is the raw body. Its attributes are the body's `item_id`, `webhook_type`, `webhook_code`, and `environment`, where present as non-empty strings. Request bodies, headers, and the Plaid secret are never logged.

## Data and state

Verification keys and refused key ids, in memory per instance.

## Failure, security, and observability

Request bodies, headers, and the Plaid secret are never logged.

- **A 503 is only as good as Plaid's retry.** Plaid retries for up to 24 hours. Whether it signs a retry afresh is unverified: if it doesn't, the retry is refused once the signature is 5 minutes old, and the server's 4-hourly sync is the backstop.
- **Forged key ids reach Plaid.** Each new one costs a call, against Plaid's rate limit for the endpoint. While limited, a real webhook gets a 503 unless its key was fetched in the last hour: an older cached key isn't used when the refetch fails. Accepted for now.

## Dependencies

- Plaid and Pub/Sub
- `functions-framework`, `PyJWT[crypto]`, `google-cloud-pubsub`

## Testing

### Test seams

The key fetcher, the publisher, and the clock.

### Required scenarios

The tests sign JWTs with a fresh ES256 key pair from `relay/tests/helpers.py` (`SigningKey`) and use `FakeKeyFetcher`, `FakePublisher`, and `FakeClock`; `PlaidKeyFetcher` gets a fake `urlopen` (`FakePlaid`). One test loads `main.py` through `functions_framework.create_app` to cover the entry point. Run them with the command in [Testing](../../developer-guide/testing.md#relay-tests).
