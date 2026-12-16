//! Reading the "Your Orders" zip from a path on disk. Reading the contents is tested in
//! `tests/unit/services/amazon.rs` with the zip in memory.

use goldman::Error;
use goldman::services::amazon::read_export;

use crate::fakes::amazon::{Row, order};
use crate::harness::amazon;

fn refused(path: &std::path::Path) -> String {
    match read_export(path) {
        Err(Error::ExportFormat(message)) => message,
        other => panic!("expected a format error, got {other:?}"),
    }
}

#[test]
fn reads_a_zip_file() {
    let dir = tempfile::tempdir().unwrap();
    let orders: [Row; 1] = [order(&[])];
    let path = amazon::export(dir.path(), &orders, &[]);

    let export = read_export(&path).unwrap();

    assert_eq!(export.lines.len(), 1);
}

#[test]
fn refuses_a_file_that_is_missing_or_not_a_zip() {
    let dir = tempfile::tempdir().unwrap();
    let text = dir.path().join("not.zip");
    std::fs::write(&text, "plain text").unwrap();

    assert!(refused(&text).contains("is not a readable zip file"));
    assert!(refused(&dir.path().join("nope.zip")).starts_with("No such file: "));
}
