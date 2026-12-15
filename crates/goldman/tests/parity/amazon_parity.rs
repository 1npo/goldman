//! Importing the fixture export leaves the database as the Python importer leaves it:
//! `scripts/amazon-snapshot.py` writes `fixtures/amazon/expected.json`.

use crate::amazon;
use goldman::domain::FixedClock;
use goldman::domain::orders::apply_export;
use goldman::services::amazon::read_export;
use goldman::storage::{Database, SqliteDb, Tx};
use jiff::civil::date;
use jiff::tz::TimeZone;
use serde_json::{Value, json};

#[test]
fn an_import_leaves_the_database_as_the_python_import_does() {
    let expected: Value =
        serde_json::from_str(include_str!("../fixtures/amazon/expected.json")).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let archive = dir.path().join("Your Orders.zip");
    std::fs::write(
        &archive,
        amazon::zip_bytes(&[
            (
                amazon::ORDERS,
                include_str!("../fixtures/amazon/orders.csv"),
            ),
            (
                amazon::REFUNDS,
                include_str!("../fixtures/amazon/refunds.csv"),
            ),
            (
                amazon::DIGITAL,
                include_str!("../fixtures/amazon/digital.csv"),
            ),
        ]),
    )
    .unwrap();
    let export = read_export(&archive).unwrap();
    assert_eq!(json!(export.rows_read), expected["rows_read"]);
    assert_eq!(json!(export.skipped), expected["skipped"]);

    let path = dir.path().join("goldman.db");
    let db = SqliteDb::open(&path).unwrap();
    let clock = FixedClock::new("2026-11-21T12:00:00Z".parse().unwrap(), TimeZone::UTC);
    let mut tx = db.begin().unwrap();
    let since = Some(date(2026, 1, 1));
    let applied = apply_export(&mut tx, &export.lines, &export.refunds, &clock, since).unwrap();
    tx.commit().unwrap();

    assert_eq!(json!(applied.before_start), expected["before_start"]);
    assert_eq!(json!(applied.changed_ids), expected["changed_ids"]);
    let tables = crate::dump::dump(&path);
    let expected_tables = expected["tables"].as_object().unwrap();
    assert_eq!(tables.len(), expected_tables.len());
    for (name, rows) in tables {
        assert_eq!(json!(rows), expected_tables[&name], "table {name}");
    }
}
