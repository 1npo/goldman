//! Integration tests: real SQLite files, and later TLS and SSE, SMTP, file locks, gpg,
//! and the CLI binary. Unit tests live in `tests/unit/` and touch none of these.

mod backends;

#[path = "../support/mod.rs"]
mod support;

#[path = "../fakes/mod.rs"]
mod fakes;

// The plain unit tests in these files are left out here, so their helpers go unused.
#[allow(dead_code, unused_imports)]
#[path = "../cases/mod.rs"]
mod cases;
