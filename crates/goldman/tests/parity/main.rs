//! Differential tests: each compares the Rust implementation with the Python one it
//! replaces, so they need `GOLDMAN_DIFF_PY` (the Python `goldman` executable) and read
//! and write disk. They are not unit tests and not in the integration target; they are
//! removed with the Python code at the end of the rewrite.

mod amazon_parity;
mod diff;
mod email_parity;
mod parity;
mod sync_parity;

#[allow(dead_code)]
#[path = "../support/dump.rs"]
mod dump;

#[path = "../support/mod.rs"]
mod support;

#[path = "../fakes/amazon.rs"]
mod amazon;
