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
- Ending this device's token on a server, and the wording of the commands that do it there

### Does not own

- The API itself: [server](server.md#http-api)
- Where the URL, fingerprint, and token are stored: [config](config.md)
- Showing results: [cli](cli.md), [ui](ui.md)

## Interface

### `Client`

Defined in: [`client/mod.rs`](../../../crates/goldman/src/client/mod.rs)

- JSON requests (`get`, `post`, `put`, `delete`, `upload`) carry the token.
- `events` opens the event stream, an iterator of `ServerEvent` (read by [`client/sse.rs`](../../../crates/goldman/src/client/sse.rs)). `only_while` ends the stream at the next line, keep-alives included, once its caller no longer wants it.
- An error answer becomes `Error::Api`, and the CLI prints its message as it prints its own errors.
- Every answer is checked. A server whose `X-Goldman-Api-Version` differs is refused, naming the side to upgrade.
- A different app version, and any `X-Goldman-Warning`, is a note on stderr after the command (`take_notice`; each note once).

### Ending a device token

Defined in: [`client/mod.rs`](../../../crates/goldman/src/client/mod.rs)

- `Client::delete_own_token` sends `DELETE /devices/self`, waiting 30 s; a 401 counts as done.
- `TokenCommands::for_device` words the `goldman server token` commands for the same job on the server. It quotes the name for a shell, and adds `token list` when the name isn't known.
- `Leftover` is a token left on a server.
- `reason` drops the server's address from an error that a message has already named.

### `Remote` and `retire`

Defined in: [`client/remote.rs`](../../../crates/goldman/src/client/remote.rs)

`Remote` is how `goldman connect` and the app's Connect page reach a server they aren't paired with yet: a pinned transport, the certificate's fingerprint, and the servers on the LAN. `NetworkRemote` is the real one. `retire` deletes the token a new connection replaces, on the server that issued it, and returns a `Leftover` when it can't.

### `PinnedTransport` and `probe`

Defined in: [`client/tls.rs`](../../../crates/goldman/src/client/tls.rs)

`PinnedTransport` accepts exactly the pinned SHA-256 certificate fingerprint over TLS 1.3 (names and issuers are not checked) and still checks the handshake signature. `probe` reads a server's fingerprint without trusting it, for `connect` to show.

### Finding servers

Defined in: [`mdns.rs`](../../../crates/goldman/src/mdns.rs)

Browses the LAN with multicast DNS, and also advertises the server.

## Behavior and guarantees

### CLIENT-B001: A server with another certificate gets nothing

It is refused before anything is sent. Test: `another_certificate_is_refused_before_anything_is_sent` in [`integration/client.rs`](../../../crates/goldman/tests/integration/client.rs).

### CLIENT-B002: A different API version is refused

On error answers too. Tests: `a_server_of_a_newer_api_is_refused_and_this_machine_should_upgrade`, `the_api_version_is_checked_on_error_answers_too` in [`unit/client.rs`](../../../crates/goldman/tests/unit/client.rs).

### CLIENT-B003: A different app version is noted once

Test: `another_app_version_is_noted_once`.

### CLIENT-B004: Only a deleted or refused token counts as deleted

`delete_own_token` succeeds on 2xx and 401, and on nothing else: not another status, no answer, or an answer from another API version. Tests: `delete_own_token` in [`unit/client.rs`](../../../crates/goldman/tests/unit/client.rs).

## Data and state

The notices not yet taken. The connection settings live in files ([config](config.md)).

## Failure, security, and observability

A request's `Debug` output leaves the token out. `probe` reads a fingerprint without trusting it; the user confirms it.

## Dependencies

- `error`, `reqwest`, `rustls`
- [config](config.md) (the saved connection), `mdns`
- `protocol`: the header names, the default port, and the `User-Agent` wording

## Testing

### Test seams

`Transport` and `Remote`.

### Required scenarios

`tests/unit/client.rs`; `tests/integration/client.rs` covers the probe, a right and a wrong pin, the event stream, and mDNS (ignored unless asked for, as it needs a network interface other than loopback).
