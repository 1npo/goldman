//! Golden tests: each compares what goldman computes from a fixture with the output the
//! Python build gave for it, recorded before the cutover in `tests/fixtures/`. They read
//! and write disk, so they are not unit tests.

mod amazon_import;
mod domain;
mod email;
mod sync;

#[allow(dead_code)]
#[path = "../support/dump.rs"]
mod dump;

#[path = "../support/mod.rs"]
mod support;

#[path = "../fakes/amazon.rs"]
mod amazon;
