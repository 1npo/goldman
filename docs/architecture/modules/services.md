---
Status: Implemented
---

# services

## Purpose

The outside world, each part behind a trait that tests fake or a server they stand in for.

## Responsibilities

### Owns

- Plaid, the `pass` token store, the Jev classifier, email rendering and sending, reading the Amazon export, and Pub/Sub

### Does not own

- When to call them: [server](server.md), [sync](sync.md)
- What their answers mean for stored records: [domain](domain.md)
- Sockets and files as such: [system](system.md)

## Interface

### `Plaid` and `PlaidClient`

Defined in: [`services/plaid.rs`](../../../crates/goldman/src/services/plaid.rs)

Amounts come out in goldman's sign (this is the only flip); every failure is a `PlaidError` that names the call and holds no secret.

### `TokenStore`

Defined in: [`services/tokens.rs`](../../../crates/goldman/src/services/tokens.rs)

One JSON document in the `pass` entry `goldman/token.json`, changed under a file lock. An entry's `resumes` is absent for a link made before it was recorded, which is not the same as empty ([sync](sync.md#taking-over-accounts)).

### `JevClient`

Defined in: [`services/jev.rs`](../../../crates/goldman/src/services/jev.rs)

A `Classifier`; it paces and retries requests ([Decision model](#decision-model)).

### Email

Defined in: [`services/email.rs`](../../../crates/goldman/src/services/email.rs)

Rendering reports and alerts, and `SmtpNotifier`, a `Notifier`: STARTTLS unless turned off ([Email](#email)).

### `read_export_from`

Defined in: [`services/amazon.rs`](../../../crates/goldman/src/services/amazon.rs)

Reads an Amazon export and never extracts the zip ([Amazon export](#amazon-export)).

### `MessageSource` and `PubSubClient`

Defined in: [`services/pubsub.rs`](../../../crates/goldman/src/services/pubsub.rs)

Unary calls only, so the caller decides when to acknowledge.

Services are blocking, like the `Classifier` and `Notifier` traits; the server calls them on blocking threads. `PubSubClient` holds a one-thread tokio runtime of its own, because `google-cloud-auth` is async.

## Behavior and guarantees

### SERVICES-B001: A Plaid error never holds the access token

Test: `the_message_never_contains_the_access_token` in [`unit/services/plaid.rs`](../../../crates/goldman/tests/unit/services/plaid.rs).

### SERVICES-B002: A failed token-store read stops the write

So a document that couldn't be read is not overwritten. Test: `a_failed_read_stops_the_write` in `unit/services/tokens.rs`.

### SERVICES-B003: A rejected classifier key is not retried

Test: `a_rejected_key_is_blamed_without_echoing_it_and_not_retried` in `unit/services/jev.rs`.

### SERVICES-B004: An empty or timed-out pull is no messages

Test: `an_empty_or_timed_out_pull_is_no_messages` in `unit/services/pubsub.rs`.

## How it works

### Decision model

TypeSafe limits requests and tokens per second for each organization, and returns 429 (or 529 when overloaded) ([models](https://docs.typesafe.ai/models.md), [errors](https://docs.typesafe.ai/api/errors.md)). `JevClient` paces itself and adapts when refused:

- **Spacing:** it starts requests at least 15 ms apart (`REQUEST_SPACING`: 4,000 a minute, under 5,000,000 tokens while a request averages under 1,250).
- **After a throttled request:** all requests pause for `retry-after-ms`/`retry-after` or a jittered exponential backoff (at most 10 s). Then requests are spaced out (250 ms, doubling to 4 s, shrinking with each success).
- **Retries:** throttled requests are retried 6 times within 2 minutes, other transient failures twice within 30 s.

### Email

**Rendering** ([`services/email.rs`](../../../crates/goldman/src/services/email.rs)):

- `render_report(&report)` fills `templates/email/report.html.j2` (extends `base.html.j2`, inline CSS) and `report.txt.j2`, embedded in the binary.
- It uses minijinja: strict undefined values, and HTML escaping for `.html.j2` as the Python build escaped.
- It returns a `Notification` whose `key` is a `SentLogKey` of kind `report-<name>` and the period's start.

**Sending:** `SmtpNotifier` (built by `Backend::notifier` with `SMTP_PASSWORD`) sends `text/plain` plus `text/html` through the `SmtpClient` seam (lettre), with:

- STARTTLS unless `email.starttls` is off;
- trust in only `email.ca_file`, when it is set;
- a login;
- a 30 second timeout.

A failure becomes `NotifierError`, with secrets redacted. A config missing `host`, `username`, `from`, or `to` can't build one ("Email is not configured: ..."), and the server then treats mail as not configured.

### Amazon export

The client that has the zip (the CLI or the app) reads it with `services::amazon::read_export_from` ([`services/amazon.rs`](../../../crates/goldman/src/services/amazon.rs)):

1. Opens the zip in memory and never extracts it.
2. Finds each CSV by name (also inside a folder).
3. Strips the byte-order mark from the headers.
4. Refuses a file that lacks a needed column (`Error::ExportFormat`).
5. Returns an `OrderExport` with the kept lines and refunds, numbered and with each refund's product ([domain](domain.md#amazon-import)), rows read, and skip counts by reason.

`Digital Content Orders.csv` is optional (older exports lack it). `digital_lines` writes one `OrderLine` per `Digital Order Item ID`:

- **Amount:** `Transaction Amount` summed over its rows (Amazon writes a price row and a tax row).
- **Date:** `Order Date`.
- **Card:** none.
- **Marker:** `raw["Digital"] = "yes"`.
- **Skipped:** free items and items whose `Order Status` isn't `Success` (ignoring case), which are counted.
- **Reconciling:** digital lines go through `ClaimSource::Amazon` unchanged. No card makes the claim `unique_only`, so it links only to a single candidate.

## Data and state

The token document, in the `pass` store: the new ciphertext is written beside the entry and renamed into place.

## Failure, security, and observability

Secrets arrive as `Secret` and are redacted from error text. The Pub/Sub project id comes from the key or from Application Default Credentials, not from `config.toml`.

## Dependencies

- [domain](domain.md), [config](config.md), [system](system.md), `secrets`, `error`
- `error` depends back on services' error types (see [improper dependencies](../overview.md#improper-dependencies))

## Testing

### Test seams

`HttpTransport`, `SmtpClient`, `Gpg`, `Fs`, `Locks`, and the traits above.

### Required scenarios

`tests/unit/services/`, over recorded Plaid pages in `tests/fixtures/plaid/`; real files and loopback servers in `tests/integration/` (`email.rs`, `tokens.rs`, `amazon.rs`); the real sandbox in `tests/sandbox.rs`. Nothing re-records the fixtures. `FakeNotifier` is in `tests/support/`.
