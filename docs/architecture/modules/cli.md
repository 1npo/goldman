---
Status: Implemented
---

# cli

## Purpose

The command line: every `goldman` command, and the entry point for the server and the app.

## Responsibilities

### Owns

- Commands, arguments, output, and exit codes
- The Link page server (`cli/link.rs`)
- Building the server's parts for `goldman server` (`cli/serve.rs`)

### Does not own

- The server's data: every command but `server` asks over [client](client.md)

## Interface

### Commands

The code is in `crates/goldman/src/cli/`:

| File | Holds |
|---|---|
| [`cli/args.rs`](../../../crates/goldman/src/cli/args.rs) | The commands and their options |
| [`cli/dispatch.rs`](../../../crates/goldman/src/cli/dispatch.rs) | Sends each command to the code for its group |
| `read.rs`, `write.rs`, `review.rs`, `link.rs`, `admin.rs`, `connect.rs`, `server_info.rs` | The code for the groups |
| `serve.rs` | `goldman server` |
| `output.rs` | The tables |
| `host.rs` | The real machine's `Host` |

The user guide documents each command; see the [user guide](../../USER_GUIDE.md). A failure prints `error: <message>` to stderr and exits 1; a usage error exits 2.

### `run_with`

Defined in: [`cli/mod.rs`](../../../crates/goldman/src/cli/mod.rs)

`cli::run_with` takes a `System` (the `Fs`, a `Remote`, a `Host`, the fallback time zone) and a `Console` (stdin, stdout, stderr), both defined in [`cli/context.rs`](../../../crates/goldman/src/cli/context.rs).

### Connecting

Every command but `server` and `ui` is a client of the API, even on the server's own machine. `ui` opens the app, which connects by itself.

- The CLI reads `[client] url` and `fingerprint` from `config.toml` and the device token from `client-token` beside it (mode 0600). `goldman connect` writes all three.
- Without them a command fails with "This machine is not connected to a goldman server. Run goldman connect."
- `db shell` on the server's own machine opens the database directly, with no connection.
- `config show` also works without one. Until `[client] url` is set, it prints the local file as the Python build did. Once it is set, it prints the server's configuration (`GET /config`) followed by the client's.

`connect [URL]` takes `https://HOST:PORT`, `HOST:PORT`, or `HOST` (port 24443). It works in this order:

1. Without a URL it browses mDNS for 3 seconds and offers what it finds, by address.
2. It shows the fingerprint and asks for confirmation and a token.
3. It checks the token with `GET /about`.
4. It saves.
5. `client::retire` (which the desktop app uses too) deletes the token this machine had before on the server that issued it, unless it is the same one. A failure is printed to stderr with the command that revokes it, and the command still succeeds.

How it reads and saves:

- **The token:** on a terminal it is read through `Host::read_secret`, which `OsHost` implements with crossterm raw mode (`*` per character, Tab to show or hide). From a pipe it is read as a line.
- **`[client]`:** it is edited line by line (`config::client::set_server`), so comments and other tables stay. A `[client]` written with dotted keys or as an inline table is left for the user to change.

### Commands with behavior of their own

#### `doctor`

Prints the server's checks (`GET /doctor`), then the client's:

| Client check | Reports |
|---|---|
| `connection` | The URL answers, with the server's versions |
| `device token` | Accepted, and as which device |
| `versions` | A warning when the app versions differ |

Without a connection only the client's checks run. It exits 1 when any check fails.

#### `db shell`

- **On the server's own machine** (the configured database file is on this machine): opens `sqlite3` on the database, after migrating both environments' databases, as the Python build did.
- **Elsewhere:** a read-only SQL prompt over `POST /db/query`. Statements end with `;`, and `.tables`, `.schema [TABLE]`, `.help`, and `.quit` are understood. From a pipe, a refused statement makes the exit status 1.

#### `review`

Walks the queue on a terminal, as the Python build did, and lists it otherwise or with `--list`.

- Each pick is a `PUT /transactions/{id}/category` with the rule chosen, run over the rest of the queue.
- A rule the server refuses (422) is reported and the pick is sent again without it.
- The alerts the picks sent are printed after the summary.

#### `rules`

`rules add`, `edit`, and `list` write a condition as `FIELD KIND VALUE` ([`cli/conditions.rs`](../../../crates/goldman/src/cli/conditions.rs) parses and prints it).

- `--and` and `--or` apply in the order typed, across both options (`More`, which reads their positions, because clap's derive loses them).
- `rules edit`'s one-condition flags (`--field`, `--pattern`, `--kind`, `--min`, `--max` and their `--no-` forms) start from the stored rule. They are refused when that rule isn't one text condition with or without an amount range.

#### `link`

`link` serves the Link page (`cli/link.rs`) on `127.0.0.1:[link] port`.

- **No secret:** the page holds none. It passes each call on to the server as this device (`/link/token`, `/link/exchange`, `/link/duplicates`, `/link/update-done`, `/link/status`, `DELETE /link/items/{id}`).
- **Who it answers:** only requests whose `Host` is `127.0.0.1:PORT` or `localhost:PORT`, and only to the session key printed in the URL (or the cookie the first visit sets). API calls must send the key in `X-Goldman-Key`.
- **Template:** `crates/goldman/templates/link/link.html`. It loads Plaid's script from Plaid's CDN.
- OAuth redirects are not supported.

`link list`, `import`, `remove`, and `reset-login` call the `/link/...` endpoints.

## Behavior and guarantees

### CLI-B001: A command without a connection says how to connect

It exits 1 with `This machine is not connected to a goldman server. Run goldman connect.` Defined in [`cli/context.rs`](../../../crates/goldman/src/cli/context.rs).

### CLI-B002: Connecting elsewhere leaves no token behind unsaid

The old token is deleted only once the new one is accepted and saved; it is deleted through the new address when the certificate is the same (the server moved), and when it can't be deleted, the command says which server, why, and how to revoke it. Tests: `the_old_token` in [`unit/cli/connect.rs`](../../../crates/goldman/tests/unit/cli/connect.rs).

## Data and state

`goldman connect` writes `[client]` in `config.toml`, and `client-token` and `client-about.json` beside it.

## Failure, security, and observability

The device token is read without echo on a terminal. The Link page answers only its own `Host` names and session key.

## Dependencies

- [client](client.md), [config](config.md), [domain](domain.md), [system](system.md), `doctor`, `mdns`, `logging`, `error`
- [server](server.md), to run it and manage device tokens; also for response types and constants
- [storage](storage.md) and [services](services.md) (`tokens`, `amazon`), to run the server, open `db shell`, read a token file for `link import`, and read an export for `import amazon`
- [ui](ui.md), to open the app

## Testing

### Test seams

`System` and `Console`.

### Required scenarios

`tests/unit/cli/` runs it with the following, so a command's arguments, output, exit code, and API calls are tested without a socket:

- `MemFs`;
- `FakeHost`, which records the shells, pages, and browsers asked for, and keeps the Link page's router so tests can call it;
- `RouterRemote`, whose transport hands each request to the real router over `MemoryDb`.

`goldman ui` and bare `goldman` are in `tests/unit/cli/ui.rs`.
