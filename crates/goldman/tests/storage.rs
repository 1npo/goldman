//! Opening the database and migrating its schema, including databases the Python
//! build created at every schema version.

use std::path::{Path, PathBuf};
use std::time::Duration;

use goldman::Error;
use goldman::storage::{self, MIGRATIONS, Migration};
use rusqlite::Connection;
use rusqlite::types::ValueRef;

const LATEST: u32 = 9;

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
fn migrations_match_the_python_build_while_it_exists() {
    let python =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../src/goldman/adapters/sqlite/migrations");
    if !python.exists() {
        return;
    }
    for m in MIGRATIONS {
        // The Python copies sit outside `crates/`, so Windows checks them out with CRLF.
        let theirs = std::fs::read_to_string(python.join(m.name))
            .unwrap()
            .replace("\r\n", "\n");
        assert_eq!(m.sql, theirs, "{} differs from the Python copy", m.name);
    }
}

#[test]
fn a_new_file_is_created_and_fully_migrated() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sub/dir/goldman.db");

    let (conn, versions) = storage::open(&path).unwrap();

    assert_eq!(versions, (0, LATEST));
    assert_eq!(user_version(&conn), LATEST);
    let python = Connection::open_in_memory().unwrap();
    load_dump(&python, LATEST);
    assert_eq!(schema(&conn), schema(&python));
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

#[test]
fn every_python_version_migrates_to_what_python_migrates_it_to() {
    let dir = tempfile::tempdir().unwrap();
    let python = Connection::open_in_memory().unwrap();
    load_dump(&python, LATEST);
    let expected = contents(&python);

    for version in 1..=LATEST {
        let path = python_db(dir.path(), version);

        let (conn, versions) = storage::open(&path).unwrap();

        assert_eq!(versions, (version, LATEST));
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

#[test]
fn a_failing_migration_rolls_back_and_keeps_the_version() {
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
    assert_eq!(user_version(&conn), 1);
    let b_exists: bool = conn
        .query_row(
            "SELECT count(*) FROM sqlite_schema WHERE name = 'b'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(!b_exists);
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
