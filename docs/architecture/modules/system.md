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

Traits `Fs`, `Locks`, `Random`, `Sleeper`, `HttpTransport`, and `SmtpClient`, with real implementations, in [`system/`](../../../crates/goldman/src/system/mod.rs) (`http.rs`, `smtp.rs`, `browser.rs`). `Fs::write_private` replaces a file through a temporary file and a rename, and `Fs::remove` deletes one. Logging is [`logging.rs`](../../../crates/goldman/src/logging.rs): `init` sets the level once per process, and `keep_in` sets the log book. Under systemd (`JOURNAL_STREAM` set) lines carry no timestamp.

Constructors elsewhere keep real defaults (`new()`) and have a `with_system` or `with_transport` form that takes fakes. To add a seam, see [Testing](../../DEVELOPER_GUIDE.md#seams).

## Data and state

The log book is process-wide.

## Failure, security, and observability

Private files and folders are readable by the owner only on Unix; on Windows they get the default permissions. Each log line is redacted before it is written or kept.

## Dependencies

- `getrandom`, `reqwest`, `lettre`, `tracing`
- `logging` depends on `config`, `secrets`, and [server](server.md) (`runtime::LogBook`), an [improper dependency](../overview.md#improper-dependencies)

## Testing

### Test seams

These traits are the seams; the fakes are in `tests/fakes/`.

### Required scenarios

`tests/integration/` exercises the real implementations (`http.rs`, `tokens.rs`).
