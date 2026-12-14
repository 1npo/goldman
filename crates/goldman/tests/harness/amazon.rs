//! The Amazon export test data, written to a file for the tests that run the real CLI or
//! read a path. The bytes come from `fakes::amazon`.

#![allow(dead_code)]

use std::path::{Path, PathBuf};

use crate::fakes::amazon::{Row, export_bytes, zip_bytes};

/// A zip in `dir` holding `members`.
pub fn zip(dir: &Path, members: &[(&str, &str)]) -> PathBuf {
    let path = dir.join("Your Orders.zip");
    std::fs::write(&path, zip_bytes(members)).unwrap();
    path
}

/// A zip in `dir` with these orders and refunds.
pub fn export(dir: &Path, orders: &[Row], refunds: &[Row]) -> PathBuf {
    let path = dir.join("Your Orders.zip");
    std::fs::write(&path, export_bytes(orders, refunds)).unwrap();
    path
}
