---
Status: Implemented
---

# system and logging

## Purpose

The operating system as injected dependencies, so that unit tests can replace it; and logging.

## Responsibilities

### Owns

- Files, locks, randomness, sleeping, HTTP, SMTP, and opening a browser
- Logging to stderr with secrets redacted, and copying lines into a log book

### Does not own

- Time: `Clock` is in [domain](domain.md)
- What is stored or sent through these seams

## Interface

### The seam traits

Defined in: [`system/mod.rs`](../../../crates/goldman/src/system/mod.rs), with `http.rs` and `smtp.rs`

`Fs`, `Locks`, `Random`, `Sleeper`, `HttpTransport`, and `SmtpClient`, each with a real implementation. Constructors elsewhere keep real defaults (`new()`) and have a `with_system` or `with_transport` form that takes fakes. To add a seam, see [Testing](../../DEVELOPER_GUIDE.md#seams).

### Opening a web page

Defined in: [`system/browser.rs`](../../../crates/goldman/src/system/browser.rs)

### Logging

Defined in: [`logging.rs`](../../../crates/goldman/src/logging.rs)

`init` sets the level once per process, and `keep_in` sets the log book. Under systemd (`JOURNAL_STREAM` set) lines carry no timestamp.

## Behavior and guarantees

### SYSTEM-B001: A private file is replaced whole

`Fs::write_private` writes a temporary file and renames it, so a crash leaves the old file or the new one.

### SYSTEM-B002: Private files and folders are the owner's only

On Unix they are mode 0600 and 0700; on Windows they get the default permissions. Test, for the lock file only: `the_lock_file_and_its_directory_are_private` in [`integration/tokens.rs`](../../../crates/goldman/tests/integration/tokens.rs).

### SYSTEM-B003: Log lines are redacted

Every registered secret is replaced before a line is written to stderr or kept in the log book. The redaction is tested in [`unit/secrets.rs`](../../../crates/goldman/tests/unit/secrets.rs) ([CONFIG-B005](config.md#config-b005-registered-secrets-are-redacted)); no test covers the log writer.

## Data and state

The log book is process-wide.

## Failure, security, and observability

See [Behavior and guarantees](#behavior-and-guarantees).

## Dependencies

- `getrandom`, `reqwest`, `lettre`, `tracing`
- `logging` depends on `config`, `secrets`, and [server](server.md) (`runtime::LogBook`), an [improper dependency](../overview.md#improper-dependencies)

## Testing

### Test seams

These traits are the seams; the fakes are in `tests/fakes/`.

### Required scenarios

`tests/integration/` exercises the real implementations (`http.rs`, `tokens.rs`).
