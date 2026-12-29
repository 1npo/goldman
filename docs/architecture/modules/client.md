---
Status: Implemented
---

# client

## Purpose

The API client that the CLI and the desktop app use to reach the server.

## Responsibilities

### Owns

- JSON requests with the device token, and the event stream
- Checking the server's versions on every answer
- Pinning the server's certificate

### Does not own

- The API itself: [server](server.md#http-api)
- Where the URL, fingerprint, and token are stored: [config](config.md)
- Showing results: [cli](cli.md), [ui](ui.md)

## Interface

Defined in [`client/mod.rs`](../../../crates/goldman/src/client/mod.rs), `tls.rs` (`PinnedTransport`, `probe`), and `sse.rs` (`EventStream`). Finding servers on the LAN is [`mdns.rs`](../../../crates/goldman/src/mdns.rs), which also advertises the server.

- `client::Client` sends JSON (`get`, `post`, `put`, `delete`, `upload`) with the token, and opens the event stream (`events`, an iterator of `ServerEvent`). An error answer becomes `Error::Api { status, code, message }`, and the CLI prints the message as it prints its own errors.
- Every answer is checked: a server whose `X-Goldman-Api-Version` differs is refused, naming the side to upgrade; a different app version, and any `X-Goldman-Warning`, is a note on stderr after the command (`take_notice`; each note once).
- `client::PinnedTransport` is blocking reqwest over rustls, TLS 1.3 only, with a certificate verifier that accepts exactly the pinned SHA-256 fingerprint (names and issuers are not checked) and still checks the handshake signature. `client::probe(url)` reads the fingerprint without trusting it, for `connect` to show.

## Behavior and guarantees

### CLIENT-B001: A server with another certificate gets nothing

It is refused before anything is sent. Test: `another_certificate_is_refused_before_anything_is_sent` in [`integration/client.rs`](../../../crates/goldman/tests/integration/client.rs).

### CLIENT-B002: A different API version is refused

On error answers too. Tests: `a_server_of_a_newer_api_is_refused_and_this_machine_should_upgrade`, `the_api_version_is_checked_on_error_answers_too` in [`unit/client.rs`](../../../crates/goldman/tests/unit/client.rs).

### CLIENT-B003: A different app version is noted once

Test: `another_app_version_is_noted_once`.

## Data and state

The notices not yet taken. The connection settings live in files ([config](config.md)).

## Failure, security, and observability

A request's `Debug` output leaves the token out. `probe` reads a fingerprint without trusting it; the user confirms it.

## Dependencies

- `error`, `reqwest`, `rustls`
- [server](server.md): the header names, the default port, and the `User-Agent` wording (an [improper dependency](../overview.md#improper-dependencies))

## Testing

### Test seams

`Transport`.

### Required scenarios

`tests/unit/client.rs`; `tests/integration/client.rs` covers the probe, a right and a wrong pin, the event stream, and mDNS (skipped when the machine has no network interface but loopback).
