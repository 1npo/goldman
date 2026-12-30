//! Unit tests: no disk, no network, no subprocesses. Every system boundary is a fake
//! (see `tests/guard.rs`, which enforces this). The tree mirrors `src/`.

mod backends;

#[path = "../support/mod.rs"]
mod support;

#[path = "../fakes/mod.rs"]
mod fakes;

// Run here on the in-memory backend; `integration` runs the same cases on SQLite.
#[path = "../cases/mod.rs"]
mod cases;

mod cli;
mod client;
mod config;
mod doctor;
mod domain;
mod logging;
mod secrets;
mod server;
mod services;
mod storage;
#[cfg(feature = "ui")]
mod ui;
