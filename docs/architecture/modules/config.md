---
Status: Implemented
---

# config and secrets

## Purpose

Turns the environment and `config.toml` into settings, finds goldman's files, and resolves secrets.

## Responsibilities

### Owns

- `Env`, `Paths`, loading, validating, rendering, and editing `config.toml`
- The client's connection files
- Secret names, the `Secret` wrapper, redaction, and resolution

### Does not own

- Reading the token store: [services](services.md)
- The `[schedule]` table's meaning: [server](server.md#scheduler)

## Interface

Precedence is in [Inputs](../../DEVELOPER_GUIDE.md#inputs). Keys, defaults, and secrets are in the [user guide](../../USER_GUIDE.md).

### Loading and editing `config.toml`

Defined in: [`config/`](../../../crates/goldman/src/config/mod.rs) (`env.rs`, `paths.rs`, `load.rs`, `render.rs`, `edit.rs`)

Loading reports every error at once. Editing changes one key and keeps the rest of the file.

### The client's connection files

Defined in: [`config/client.rs`](../../../crates/goldman/src/config/client.rs)

### Secrets

Defined in: [`secrets.rs`](../../../crates/goldman/src/secrets.rs)

### Rules for callers

- `[secrets]` may only name pass entries (`plaid-secret = "pass:plaid/secret"`). Any other value there, or any secret-looking key elsewhere, is refused without echoing the value. Only the first line of a pass entry counts, except for `gcp-home-key`, a multi-line JSON key.
- `config::client` holds the connection:
  - `save_connection` writes `[client]` and `client-token`.
  - `saved` reads all of it.
  - `remove_token` deletes the token and `client-about.json`.
  - `save_identity`/`load_identity` keep `client-about.json` (mode 0600): the device's name and the server's version as the server last gave them. It is tied to the token by its SHA-256, so they are never read for another. The file is only for wording; losing it loses nothing.
- `[server]` and `[schedule]` are used by `goldman server`, `[client]` by every other command (see [cli](cli.md#connecting)). `plaid.redirect_uri` still loads, with a warning, because OAuth redirects are not supported.

## Behavior and guarantees

### CONFIG-B001: Environment overrides beat the file

Test: `environment_overrides_beat_the_file` in [`unit/config/load.rs`](../../../crates/goldman/tests/unit/config/load.rs).

### CONFIG-B002: Every config error is reported at once

Test: `every_error_is_reported_at_once`.

### CONFIG-B003: A secret in the file is refused without echoing it

Test: `secret_values_in_the_file_are_refused_without_echoing_them`.

### CONFIG-B004: Editing keeps the rest of the file

Comments and other tables stay. Test: `saving_the_hours_leaves_the_theme_the_comments_and_other_keys_alone` in [`unit/config/client.rs`](../../../crates/goldman/tests/unit/config/client.rs).

### CONFIG-B005: Registered secrets are redacted

Values under 6 characters are not. Tests: `redact_replaces_every_secret_that_was_created`, `short_values_are_not_redacted` in [`unit/secrets.rs`](../../../crates/goldman/tests/unit/secrets.rs).

## Data and state

The list of secret values to redact is process-wide.

## Failure, security, and observability

`Env`'s `Debug` output lists names only, and `Secret`'s prints `Secret(***)`. A missing config file is not an error.

## Dependencies

- [system](system.md) (`Fs`), `error`
- [domain](domain.md) (`Money`)
- `secrets` depends on [system](system.md) (`gpg`), and `config` and `secrets` depend on each other

## Testing

### Test seams

`Env`, `Fs`, `PassStore`.

### Required scenarios

`tests/unit/config/`, `tests/unit/secrets.rs`, and `tests/integration/config.rs`.
