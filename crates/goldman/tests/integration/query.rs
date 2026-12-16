//! Reading the database file for a client: one read-only statement (`db shell` from a
//! client) and a copy of the whole file (`db backup --download`).

use std::path::{Path, PathBuf};
use std::time::Duration;

use goldman::Error;
use goldman::storage::{self, QueryRows};
use rusqlite::Connection;
use serde_json::json;

fn database(dir: &Path) -> PathBuf {
    let path = dir.join("goldman.db");
    let (conn, _) = storage::open(&path).unwrap();
    conn.execute_batch(
        "INSERT INTO categories (name, counts_toward_spend) VALUES ('groceries', 1);
         INSERT INTO categories (name, counts_toward_spend) VALUES ('dining', 0);",
    )
    .unwrap();
    path
}

fn query(path: &Path, sql: &str) -> goldman::Result<QueryRows> {
    storage::query_read_only(path, sql, 10, Duration::from_secs(5))
}

fn refused(path: &Path, sql: &str) -> String {
    match query(path, sql) {
        Err(Error::Invalid(message)) => message,
        other => panic!("{sql}: {other:?}"),
    }
}

#[test]
fn a_select_answers_its_columns_and_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = database(dir.path());

    let rows = query(
        &path,
        "SELECT name, counts_toward_spend AS spend, NULL AS blank, 1.5 AS half, x'00ff' AS raw \
         FROM categories ORDER BY name;",
    )
    .unwrap();

    assert_eq!(rows.columns, ["name", "spend", "blank", "half", "raw"]);
    assert_eq!(
        rows.rows,
        [
            vec![
                json!("dining"),
                json!(0),
                json!(null),
                json!(1.5),
                json!("X'00FF'")
            ],
            vec![
                json!("groceries"),
                json!(1),
                json!(null),
                json!(1.5),
                json!("X'00FF'")
            ],
        ]
    );
    assert!(!rows.truncated);
}

#[test]
fn rows_past_the_limit_are_left_out_and_flagged() {
    let dir = tempfile::tempdir().unwrap();
    let path = database(dir.path());

    let rows = storage::query_read_only(
        &path,
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n) SELECT i FROM n",
        3,
        Duration::from_secs(5),
    )
    .unwrap();

    assert_eq!(rows.rows, [[json!(1)], [json!(2)], [json!(3)]]);
    assert!(rows.truncated);
}

#[test]
fn a_change_is_refused_and_nothing_changes() {
    let dir = tempfile::tempdir().unwrap();
    let path = database(dir.path());

    for sql in [
        "DELETE FROM categories",
        "UPDATE categories SET name = 'x'",
        "CREATE TABLE t (a)",
        "CREATE TEMP TABLE t (a)",
        "VACUUM INTO 'copy.db'",
    ] {
        assert!(
            refused(&path, sql).starts_with("Only queries that change nothing run from a client"),
            "{sql}"
        );
    }
    let count: i64 = Connection::open(&path)
        .unwrap()
        .query_row("SELECT count(*) FROM categories", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 2);
}

#[test]
fn another_file_cannot_be_attached() {
    let dir = tempfile::tempdir().unwrap();
    let path = database(dir.path());
    let other = dir.path().join("other.db");
    Connection::open(&other)
        .unwrap()
        .execute_batch("CREATE TABLE secret (a); INSERT INTO secret VALUES ('hidden');")
        .unwrap();

    let message = refused(&path, &format!("ATTACH '{}' AS other", other.display()));

    assert!(message.contains("too many attached databases"), "{message}");
}

#[test]
fn mistakes_are_sqlites_words() {
    let dir = tempfile::tempdir().unwrap();
    let path = database(dir.path());

    assert_eq!(refused(&path, "SELEC 1"), "near \"SELEC\": syntax error");
    assert_eq!(
        refused(&path, "SELECT 1; SELECT 2"),
        "Give one statement at a time"
    );
    assert_eq!(
        refused(&path, "  -- nothing"),
        "There is no statement to run"
    );
    assert!(refused(&path, "SELECT * FROM nope").contains("no such table: nope"));
}

#[test]
fn a_query_that_runs_too_long_is_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let path = database(dir.path());

    let message = match storage::query_read_only(
        &path,
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n) \
         SELECT count(*) FROM n",
        10,
        Duration::from_millis(200),
    ) {
        Err(Error::Invalid(message)) => message,
        other => panic!("{other:?}"),
    };

    assert_eq!(message, "The query ran longer than 200ms and was stopped");
}

#[test]
fn a_snapshot_is_the_whole_database_and_leaves_no_file_behind() {
    let dir = tempfile::tempdir().unwrap();
    let path = database(dir.path());
    let scratch = dir.path().join(".scratch");

    let bytes = storage::snapshot(&path, &scratch).unwrap();

    assert!(!scratch.exists());
    let copy = dir.path().join("copy.db");
    std::fs::write(&copy, &bytes).unwrap();
    let count: i64 = Connection::open(&copy)
        .unwrap()
        .query_row("SELECT count(*) FROM categories", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 2);
}
