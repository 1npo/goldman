//! Tests that run against a storage backend. Each target (`unit`, `integration`) includes
//! this folder and defines `backend_cases!` and `unit_only!` in its own `backends.rs`:
//! in `unit`, the cases run on `MemoryDb` and the plain tests run; in `integration`, the
//! same cases run on a SQLite file and the plain tests are left out.
//!
//! Write a case against the `Database` trait only (no `MemoryDb` or `SqliteDb` by name),
//! so the folder stays free of real I/O: `tests/guard.rs` checks it.

mod alerts;
mod budgets;
mod classify;
mod conformance;
mod notify;
mod orders;
mod plan;
mod reconcile;
mod reports;
mod sync;
