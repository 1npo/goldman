---
Status: Implemented
---

# system and logging

## Purpose

The operating system as injected dependencies, so that unit tests can replace it; and logging.

## Responsibilities

### Owns

- Files, locks, randomness, sleeping, HTTP, SMTP, opening a browser, running gpg, and the machine's name
- Logging to stderr with secrets redacted, and the log book: keeping lines, reading them back, and following them

### Does not own

- Time: `Clock` is in [domain](domain.md)
- What is stored or sent through these seams

## Interface

### The seam traits

Defined in: [`system/mod.rs`](../../../crates/goldman/src/system/mod.rs), with `http.rs` and `smtp.rs`

`Fs`, `Locks`, `Random`, `Sleeper`, `HttpTransport`, and `SmtpClient`, each with a real implementation. Constructors elsewhere keep real defaults (`new()`) and have a `with_system` or `with_transport` form that takes fakes. To add a seam, see [Testing](../../DEVELOPER_GUIDE.md#seams).

### Opening a web page

Defined in: [`system/browser.rs`](../../../crates/goldman/src/system/browser.rs)

### `Gpg` and `SystemGpg`

Defined in: [`system/gpg.rs`](../../../crates/goldman/src/system/gpg.rs)

Runs `gpg` without a shell, with a timeout.

### Logging

Defined in: [`logging.rs`](../../../crates/goldman/src/logging.rs)

`init` sets the level once per process, and `keep_in` sets the log book. The log book itself (`LogBook`, with `FileLog` and `RecentLog` as its stores) is in [`logging/book.rs`](../../../crates/goldman/src/logging/book.rs). Under systemd (`JOURNAL_STREAM` set) lines carry no timestamp.

## Behavior and guarantees

### SYSTEM-B001: A private file is replaced whole

`Fs::write_private` writes a temporary file and renames it, so a crash leaves the old file or the new one. Test: `a_private_file_is_replaced_whole` in [`integration/system.rs`](../../../crates/goldman/tests/integration/system.rs).

### SYSTEM-B002: Private files and folders are the owner's only

On Unix they are mode 0600 and 0700; on Windows they get the default permissions. Tests (Unix): `a_private_file_and_folder_are_the_owners_only` in [`integration/system.rs`](../../../crates/goldman/tests/integration/system.rs), `the_lock_file_and_its_directory_are_private` in [`integration/tokens.rs`](../../../crates/goldman/tests/integration/tokens.rs).

### SYSTEM-B003: Log lines are redacted

Every registered secret is replaced before a line is written to stderr or kept in the log book. The redaction is tested in [`unit/secrets.rs`](../../../crates/goldman/tests/unit/secrets.rs) ([CONFIG-B005](config.md#config-b005-registered-secrets-are-redacted)); `a_registered_secret_reaches_neither_stderr_nor_the_log_book` in [`integration/system.rs`](../../../crates/goldman/tests/integration/system.rs) covers the log writer.

## Data and state

The log book is process-wide.

## Failure, security, and observability

See [Behavior and guarantees](#behavior-and-guarantees).

## Dependencies

- `getrandom`, `reqwest`, `lettre`, `tracing`
- `logging` depends on `config` and `secrets`

## Testing

### Test seams

These traits are the seams; the fakes are in `tests/fakes/`.

### Required scenarios

`tests/integration/` exercises the real implementations (`system.rs`, `http.rs`, `tokens.rs`); `tests/unit/logging.rs` covers the log book.
