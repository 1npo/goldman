//! Unit tests: no disk, no network, no subprocesses. Every system boundary is a fake
//! (see `tests/guard.rs`, which enforces this). The tree mirrors `src/`.

// Shared builders and fakes; the SQLite half of `both_backends!` leaves with the
// integration split (see docs/plans/003-rust-rewrite-plan.md).
#[path = "../support/mod.rs"]
mod support;

#[path = "../fakes/mod.rs"]
mod fakes;

mod config;
mod doctor;
mod domain;
mod secrets;
mod server;
