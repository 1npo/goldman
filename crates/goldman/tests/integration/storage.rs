//! Opening the database and migrating its schema, including databases the Python
//! build created at every schema version.

use std::path::{Path, PathBuf};
use std::time::Duration;

use goldman::Error;
use goldman::storage::{self, MIGRATIONS, Migration};
use rusqlite::Connection;
use rusqlite::types::ValueRef;

const LATEST: u32 = 12;

/// The last version the Python build had, which the fixtures go up to.
const PYTHON: u32 = 9;

/// The migrations the Python build had.
fn python_migrations() -> &'static [Migration] {
    &MIGRATIONS[..PYTHON as usize]
}

fn fixture(version: u32) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(format!("tests/fixtures/python-db/v{version:02}.sql"));
    std::fs::read_to_string(path).unwrap()
}

/// Loads a Python fixture dump. A dump inserts rows table by table, so foreign keys
/// must be off while it loads (rusqlite's SQLite turns them on by default).
fn load_dump(conn: &Connection, version: u32) {
    conn.execute_batch("PRAGMA foreign_keys = OFF").unwrap();
    conn.execute_batch(&fixture(version)).unwrap();
}

/// A database file built from a Python fixture dump.
fn python_db(dir: &Path, version: u32) -> PathBuf {
    let path = dir.join(format!("v{version}.db"));
    load_dump(&Connection::open(&path).unwrap(), version);
    path
}

fn user_version(conn: &Connection) -> u32 {
    conn.query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap()
}

/// Every schema object, as text, in a stable order.
fn schema(conn: &Connection) -> Vec<String> {
    let mut stmt = conn
        .prepare("SELECT type, name, sql FROM sqlite_schema ORDER BY type, name")
        .unwrap();
    stmt.query_map([], |r| {
        let sql: Option<String> = r.get(2)?;
        Ok(format!(
            "{} {}: {}",
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            sql.unwrap_or_default()
        ))
    })
    .unwrap()
    .map(Result::unwrap)
    .collect()
}

/// Every row of every table, as text, in a stable order.
fn rows(conn: &Connection) -> Vec<String> {
    let mut stmt = conn
        .prepare("SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name")
        .unwrap();
    let tables: Vec<String> = stmt
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let mut out = Vec::new();
    for table in tables {
        let mut stmt = conn
            .prepare(&format!("SELECT * FROM \"{table}\" ORDER BY 1"))
            .unwrap();
        let columns = stmt.column_count();
        let lines = stmt
            .query_map([], |r| {
                let values: Vec<String> = (0..columns)
                    .map(|i| match r.get_ref(i).unwrap() {
                        ValueRef::Text(t) => format!("{:?}", String::from_utf8_lossy(t)),
                        other => format!("{other:?}"),
                    })
                    .collect();
                Ok(format!("{table}: {}", values.join(" | ")))
            })
            .unwrap();
        out.extend(lines.map(Result::unwrap));
    }
    out
}

/// Lines only in `got` (`+`) or only in `expected` (`-`).
fn difference(got: &[String], expected: &[String]) -> Vec<String> {
    let only_got = got
        .iter()
        .filter(|l| !expected.contains(l))
        .map(|l| format!("+ {l}"));
    let only_expected = expected
        .iter()
        .filter(|l| !got.contains(l))
        .map(|l| format!("- {l}"));
    only_got.chain(only_expected).collect()
}

fn contents(conn: &Connection) -> (Vec<String>, Vec<String>) {
    (schema(conn), rows(conn))
}

#[test]
fn migrations_are_numbered_from_one_without_gaps_and_ship_every_file() {
    let versions: Vec<u32> = MIGRATIONS.iter().map(|m| m.version).collect();
    assert_eq!(versions, (1..=LATEST).collect::<Vec<_>>());
    assert_eq!(MIGRATIONS[0].name, "001_initial.sql");
    assert!(MIGRATIONS[0].sql.contains("CREATE TABLE transactions"));

    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    let mut files: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    files.sort();
    let names: Vec<&str> = MIGRATIONS.iter().map(|m| m.name).collect();
    assert_eq!(
        files, names,
        "every file in migrations/ must be listed in MIGRATIONS"
    );
}

#[test]
fn a_new_file_is_created_and_fully_migrated() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sub/dir/goldman.db");

    let (conn, versions) = storage::open(&path).unwrap();

    assert_eq!(versions, (0, LATEST));
    assert_eq!(user_version(&conn), LATEST);
    assert!(rows(&conn).is_empty());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(path.parent().unwrap())
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o700);
    }
}

#[test]
fn opening_again_is_a_no_op() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("goldman.db");
    drop(storage::open(&path).unwrap());

    let (_, versions) = storage::open(&path).unwrap();

    assert_eq!(versions, (LATEST, LATEST));
}

/// STORAGE-B005.
#[test]
fn every_python_version_migrates_to_what_python_migrates_it_to() {
    let dir = tempfile::tempdir().unwrap();
    let python = Connection::open_in_memory().unwrap();
    load_dump(&python, PYTHON);
    let expected = contents(&python);
    let mut new = Connection::open_in_memory().unwrap();
    storage::migrate(&mut new, python_migrations()).unwrap();
    assert_eq!(schema(&new), expected.0);

    for version in 1..=PYTHON {
        let path = python_db(dir.path(), version);
        let mut conn = storage::connect(&path).unwrap();

        let versions = storage::migrate(&mut conn, python_migrations()).unwrap();

        assert_eq!(versions, (version, PYTHON));
        let got = contents(&conn);
        let (schema_diff, rows_diff) = (
            difference(&got.0, &expected.0),
            difference(&got.1, &expected.1),
        );
        assert!(
            schema_diff.is_empty() && rows_diff.is_empty(),
            "migrating from version {version}: schema {schema_diff:#?}\nrows {rows_diff:#?}"
        );
    }
}

/// STORAGE-B005.
#[test]
fn a_python_database_gains_contributions_and_refund_links_and_keeps_its_spending() {
    let dir = tempfile::tempdir().unwrap();
    let path = python_db(dir.path(), PYTHON);
    let views = [
        "v_spend_by_category_month",
        "v_spend_by_transaction_category_month",
    ];
    let read = |conn: &Connection| -> Vec<Vec<String>> {
        views
            .iter()
            .map(|view| {
                let sql = format!("SELECT * FROM {view} ORDER BY 1, 2");
                let mut stmt = conn.prepare(&sql).unwrap();
                let columns = stmt.column_count();
                stmt.query_map([], |r| {
                    let values: Vec<String> = (0..columns)
                        .map(|i| format!("{:?}", r.get_ref(i).unwrap()))
                        .collect();
                    Ok(values.join("|"))
                })
                .unwrap()
                .map(Result::unwrap)
                .collect()
            })
            .collect()
    };
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(
        "INSERT INTO categories (name, counts_toward_spend) VALUES ('Contributions', 1)",
    )
    .unwrap();
    let before = read(&conn);
    assert!(before.iter().all(|rows| !rows.is_empty()));
    drop(conn);

    let (conn, versions) = storage::open(&path).unwrap();

    assert_eq!(versions, (PYTHON, LATEST));
    assert_eq!(read(&conn), before);
    let marked: String = conn
        .query_row(
            "SELECT group_concat(name) FROM categories WHERE is_contribution = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(marked, "Contributions");
    conn.query_row("SELECT count(*) FROM v_budget_status", [], |_| Ok(()))
        .unwrap();
}

/// STORAGE-B004.
#[test]
fn a_database_newer_than_the_code_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("goldman.db");
    Connection::open(&path)
        .unwrap()
        .execute_batch("PRAGMA user_version = 99")
        .unwrap();

    let err = storage::open(&path).unwrap_err();

    assert!(matches!(err, Error::Storage(_)));
    assert_eq!(
        err.to_string(),
        format!(
            "Migrating {}: The database is at schema version 99, newer than this goldman \
             supports ({LATEST}). Upgrade goldman.",
            path.display()
        )
    );
}

#[test]
fn only_newer_migrations_are_applied() {
    let mut conn = Connection::open_in_memory().unwrap();
    let first = [Migration {
        version: 1,
        name: "001_a.sql",
        sql: "CREATE TABLE a (x INTEGER);",
    }];
    let both = [
        first[0],
        Migration {
            version: 2,
            name: "002_b.sql",
            sql: "CREATE TABLE b (x INTEGER);",
        },
    ];

    assert_eq!(storage::migrate(&mut conn, &first).unwrap(), (0, 1));
    assert_eq!(storage::migrate(&mut conn, &both).unwrap(), (1, 2));
    assert_eq!(user_version(&conn), 2);
}

/// STORAGE-B003.
#[test]
fn a_failing_migration_undoes_those_before_it_too() {
    let mut conn = Connection::open_in_memory().unwrap();
    let migrations = [
        Migration {
            version: 1,
            name: "001_a.sql",
            sql: "CREATE TABLE a (x INTEGER);",
        },
        Migration {
            version: 2,
            name: "002_b.sql",
            sql: "CREATE TABLE b (x INTEGER); INSERT INTO nowhere VALUES (1);",
        },
    ];

    let err = storage::migrate(&mut conn, &migrations).unwrap_err();

    assert!(err.to_string().contains("002_b.sql"), "{err}");
    assert_eq!(user_version(&conn), 0);
    let tables: u32 = conn
        .query_row(
            "SELECT count(*) FROM sqlite_schema WHERE type = 'table'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(tables, 0);
}

#[test]
fn connections_use_wal_and_the_python_pragmas() {
    let dir = tempfile::tempdir().unwrap();
    let conn = storage::connect(&dir.path().join("g.db")).unwrap();

    let journal: String = conn
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .unwrap();
    let pragma = |name: &str| -> i64 {
        conn.query_row(&format!("PRAGMA {name}"), [], |r| r.get(0))
            .unwrap()
    };

    assert_eq!(journal, "wal");
    assert_eq!(pragma("busy_timeout"), 5000);
    assert_eq!(pragma("foreign_keys"), 1);
    assert_eq!(pragma("synchronous"), 1);
}

/// STORAGE-B002.
#[test]
fn a_writer_waits_for_another_writer_instead_of_failing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("goldman.db");
    drop(storage::open(&path).unwrap());
    let blocker = storage::connect(&path).unwrap();
    blocker.execute_batch("BEGIN IMMEDIATE").unwrap();
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        blocker.execute_batch("COMMIT").unwrap();
    });

    // Migrating takes the write lock for every step, so it must wait for the blocker.
    let (_, versions) = storage::open(&path).unwrap();

    release.join().unwrap();
    assert_eq!(versions, (LATEST, LATEST));
}

#[test]
fn an_unopenable_path_is_refused_naming_it() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a-file");
    std::fs::write(&file, b"").unwrap();
    let path = file.join("goldman.db");

    let err = storage::open(&path).unwrap_err();

    assert!(matches!(err, Error::Storage(_)));
    assert!(
        err.to_string().contains(&path.display().to_string()),
        "{err}"
    );
}

/// Every kind of row the Python build wrote reads back through the storage
/// interface, and what Rust writes is stored in the same text formats.
///
/// STORAGE-B005.
#[test]
fn rows_written_by_python_read_back_and_rust_writes_the_same_formats() {
    use goldman::domain::{Money, PeriodKind, SentStatus};
    use goldman::storage::{Database, SqliteDb, TransactionFilter, Tx};

    let dir = tempfile::tempdir().unwrap();
    let path = python_db(dir.path(), PYTHON);
    let db = SqliteDb::open(&path).unwrap();
    let mut tx = db.begin().unwrap();
    assert_eq!(tx.items().unwrap().len(), 2);
    assert_eq!(tx.accounts(None, true).unwrap().len(), 2);
    let txns = tx
        .transactions(&TransactionFilter {
            include_removed: true,
            include_superseded: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(txns.len(), 3);
    let coffee = tx.transaction("txn-1").unwrap().unwrap();
    assert_eq!(
        (coffee.amount, coffee.period_date().to_string()),
        (Money::usd(-1234), "2026-11-19".to_owned())
    );
    assert_eq!(coffee.first_seen_at.to_string(), "2026-11-21T15:00:00Z");
    let budgets = tx.budget_history(1).unwrap();
    assert_eq!(budgets[0].thresholds, Some(vec![0.5, 1.0]));
    assert_eq!(budgets[0].period_kind, PeriodKind::Month);
    assert_eq!(tx.budget_history(2).unwrap()[0].cap, None);
    assert_eq!(tx.categories(true).unwrap().len(), 3);
    assert_eq!(tx.transaction_categories(true).unwrap().len(), 3);
    assert_eq!(tx.rules(true).unwrap().len(), 1);
    for t in &txns {
        tx.classification_history(&t.transaction_id).unwrap();
    }
    let log = tx.sent_log(None).unwrap();
    assert_eq!(
        (log[0].key.threshold, log[0].key.category_id, log[0].status),
        (Some(0.5), Some(1), SentStatus::Sent)
    );
    assert!(
        tx.sync_cursor("item-1").unwrap().is_some() || tx.sync_cursor("item-2").unwrap().is_some()
    );

    let mut budget = budgets[0].clone();
    budget.thresholds = Some(vec![0.8, 1.0]);
    let added = tx.insert_budget(&budget).unwrap();
    tx.commit().unwrap();
    let conn = Connection::open(&path).unwrap();
    let (thresholds, currency): (String, String) = conn
        .query_row(
            "SELECT thresholds_json, currency FROM budgets WHERE budget_id = ?",
            [added.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        (thresholds.as_str(), currency.as_str()),
        ("[0.8, 1.0]", "USD")
    );
}

/// SQLite's memory statistics take one process-wide lock on every allocation and free,
/// so connections used side by side queue on it. `.cargo/config.toml` builds it without.
#[test]
fn sqlite_is_built_without_memory_statistics() {
    let conn = Connection::open_in_memory().unwrap();
    let off: bool = conn
        .query_row(
            "SELECT sqlite_compileoption_used('DEFAULT_MEMSTATUS=0')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(off, "LIBSQLITE3_FLAGS in .cargo/config.toml didn't apply");
}
