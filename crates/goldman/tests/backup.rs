//! Online backup of the database.

use std::path::Path;

use goldman::Error;
use goldman::storage::{self, MIGRATIONS};
use rusqlite::Connection;

fn database(dir: &Path) -> std::path::PathBuf {
    let path = dir.join("goldman.db");
    let (conn, _) = storage::open(&path).unwrap();
    conn.execute(
        "INSERT INTO categories (name, counts_toward_spend) VALUES ('groceries', 1)",
        [],
    )
    .unwrap();
    path
}

#[test]
fn the_copy_is_a_complete_database() {
    let dir = tempfile::tempdir().unwrap();
    let source = database(dir.path());
    let dest = dir.path().join("out").join("copy.db");

    storage::backup(&source, &dest).unwrap();

    let copy = Connection::open(&dest).unwrap();
    let version: u32 = copy
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version as usize, MIGRATIONS.len());
    let check: String = copy
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(check, "ok");
    let name: String = copy
        .query_row("SELECT name FROM categories", [], |r| r.get(0))
        .unwrap();
    assert_eq!(name, "groceries");
}

#[cfg(unix)]
#[test]
fn the_copy_and_its_new_directory_are_private() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let source = database(dir.path());
    let dest = dir.path().join("out").join("copy.db");

    storage::backup(&source, &dest).unwrap();

    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&dest), 0o600);
    assert_eq!(mode(dest.parent().unwrap()), 0o700);
}

#[test]
fn an_existing_file_is_never_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let source = database(dir.path());
    let dest = dir.path().join("copy.db");
    std::fs::write(&dest, "precious").unwrap();

    let err = storage::backup(&source, &dest).unwrap_err();

    assert!(matches!(err, Error::Storage(_)));
    assert!(err.to_string().contains("already exists"), "{err}");
    assert_eq!(std::fs::read_to_string(&dest).unwrap(), "precious");
}

#[test]
fn a_missing_source_fails_and_leaves_no_file_behind() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("copy.db");

    let err = storage::backup(&dir.path().join("nope.db"), &dest).unwrap_err();

    assert!(err.to_string().contains("Cannot back up"), "{err}");
    assert!(!dest.exists());
}

#[test]
fn the_source_is_not_changed() {
    let dir = tempfile::tempdir().unwrap();
    let source = database(dir.path());
    let before = std::fs::read(&source).unwrap();

    storage::backup(&source, &dir.path().join("copy.db")).unwrap();

    assert_eq!(std::fs::read(&source).unwrap(), before);
}

// --- Rotation ------------------------------------------------------------------------

#[test]
fn a_rotating_backup_is_named_for_the_database_and_the_time() {
    let dir = tempfile::tempdir().unwrap();
    let source = database(dir.path());
    let folder = dir.path().join("backups");

    let (copy, deleted) = storage::backup_into(&source, &folder, "20261211-033000", 14).unwrap();

    assert_eq!(copy, folder.join("goldman-20261211-033000.db"));
    assert!(copy.exists());
    assert!(deleted.is_empty());
}

#[test]
fn only_the_newest_copies_are_kept_and_other_files_are_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let source = database(dir.path());
    let folder = dir.path().join("backups");
    std::fs::create_dir_all(&folder).unwrap();
    for stamp in ["20261201-000000", "20261203-000000", "20261202-000000"] {
        std::fs::write(folder.join(format!("goldman-{stamp}.db")), "x").unwrap();
    }
    for other in ["notes.txt", "goldman-latest.db", "other-20261201-000000.db"] {
        std::fs::write(folder.join(other), "x").unwrap();
    }

    let (_, deleted) = storage::backup_into(&source, &folder, "20261204-000000", 2).unwrap();

    let mut left: Vec<_> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    left.sort();
    assert_eq!(
        left,
        [
            "goldman-20261203-000000.db",
            "goldman-20261204-000000.db",
            "goldman-latest.db",
            "notes.txt",
            "other-20261201-000000.db",
        ]
    );
    let mut names: Vec<_> = deleted
        .iter()
        .map(|p| p.file_name().unwrap().to_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(
        names,
        ["goldman-20261201-000000.db", "goldman-20261202-000000.db"]
    );
}
