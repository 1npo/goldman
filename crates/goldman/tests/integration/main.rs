//! Integration tests: real SQLite files, TLS and SSE, SMTP, file locks, gpg, and the CLI
//! binary. Unit tests live in `tests/unit/` and touch none of these.

mod amazon;
mod api;
mod backends;
mod backup;
mod cli;
mod client;
mod config;
mod email;
mod http;
mod listener;
mod query;
mod server;
mod storage;
mod system;
mod tokens;
mod upgrade;
mod webhook;

#[path = "../support/mod.rs"]
mod support;

#[path = "../fakes/mod.rs"]
mod fakes;

// Real sockets, for the integration tests only (`tests/guard.rs` does not scan this).
#[path = "../harness/mod.rs"]
mod harness;

// The plain unit tests in these files are left out here, so their helpers go unused.
#[allow(dead_code, unused_imports)]
#[path = "../cases/mod.rs"]
mod cases;
