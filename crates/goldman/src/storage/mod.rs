//! Storage: the [`Database`] and [`Tx`] interface, its SQLite backend, an in-memory
//! backend for tests, and opening and migrating the SQLite file.
//!
//! Migrations are the numbered SQL files in `migrations/`, embedded in the binary. The
//! database's `PRAGMA user_version` is the number of the last one applied. The pending
//! ones run under one `BEGIN IMMEDIATE` lock, after re-reading the version, so several
//! processes can migrate at once; one that fails is undone and those before it stay. A
//! database newer than the newest migration is refused. [`open`] copies an existing
//! database aside first.

use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, TransactionBehavior};

use crate::error::{Error, Result};

mod memory;
mod query;
mod sqlite;
mod tx;

pub use memory::{MemoryDb, MemoryTx};
pub use query::{QueryRows, query_read_only, snapshot};
pub use sqlite::{SqliteDb, SqliteTx, ts};
pub use tx::{Database, TransactionFilter, Tx};

/// How long a writer waits for another writer before giving up.
pub const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// One schema migration.
#[derive(Clone, Copy, Debug)]
pub struct Migration {
    pub version: u32,
    pub name: &'static str,
    pub sql: &'static str,
}

macro_rules! migrations {
    ($($version:literal $name:literal),* $(,)?) => {
        &[$(Migration {
            version: $version,
            name: $name,
            sql: include_str!(concat!("../../migrations/", $name)),
        }),*]
    };
}

/// Every migration, in order. A test checks this lists every file in `migrations/`.
pub static MIGRATIONS: &[Migration] = migrations![
    1 "001_initial.sql",
    2 "002_views.sql",
    3 "003_classification.sql",
    4 "004_lowercase_unclassified.sql",
    5 "005_balances.sql",
    6 "006_sources.sql",
    7 "007_link_rejections.sql",
    8 "008_transaction_categories.sql",
    9 "009_drop_suggestions.sql",
    10 "010_contributions_and_refunds.sql",
    11 "011_paydays_and_earned_contributions.sql",
    12 "012_rule_conditions.sql",
];

/// Opens `path` (creating it, and its directory with mode 0700, if needed) and
/// migrates it. Returns the connection and `(version_before, version_after)`.
///
/// An existing database with migrations to apply is first copied to
/// `backups/pre-v<newest version>-<file name>` beside it, replacing an earlier such copy.
/// If that fails, nothing is migrated.
pub fn open(path: &Path) -> Result<(Connection, (u32, u32))> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        create_private_dir(dir)
            .map_err(|e| Error::Storage(format!("Cannot open database {}: {e}", path.display())))?;
    }
    let mut conn = connect(path)?;
    let versions = migrate_after(&mut conn, MIGRATIONS, |latest| {
        copy_before_upgrade(path, latest)
    })
    .map_err(|e| Error::Storage(format!("Migrating {}: {e}", path.display())))?;
    Ok((conn, versions))
}

/// Copies the database at `path` before it is upgraded to version `latest`. The name is
/// one [`copies_to_delete`] never lists. The copy is written aside and then renamed, so a
/// failed one never replaces a good one. Call it holding the database's write lock: only
/// one process then writes these files, and no change is missed.
fn copy_before_upgrade(path: &Path, latest: u32) -> Result<()> {
    let name = path.file_name().map_or_else(
        || "goldman.db".to_owned(),
        |n| n.to_string_lossy().into_owned(),
    );
    let folder = path.with_file_name("backups");
    let copy = folder.join(format!("pre-v{latest}-{name}"));
    let partial = folder.join(format!(".pre-v{latest}-{name}.partial"));
    let fail = |e: std::io::Error| {
        Error::Storage(format!(
            "Cannot back up to {} before upgrading: {e}",
            copy.display()
        ))
    };
    // What a process that died left. SQLite would apply a leftover journal to the new file.
    remove_if_present(&partial).map_err(fail)?;
    remove_journals(&partial).map_err(fail)?;
    backup(path, &partial)?;
    remove_journals(&copy)
        .and_then(|()| std::fs::rename(&partial, &copy))
        .map_err(|e| {
            let _ = std::fs::remove_file(&partial);
            fail(e)
        })?;
    tracing::info!(
        "Copied the database to {} before upgrading it",
        copy.display()
    );
    Ok(())
}

/// Deletes the files SQLite may keep beside the database `path`.
fn remove_journals(path: &Path) -> std::io::Result<()> {
    ["-journal", "-wal", "-shm"].iter().try_for_each(|suffix| {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        remove_if_present(Path::new(&name))
    })
}

fn remove_if_present(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Copies the database at `source` to the new file `dest` with SQLite's online
/// backup, which is safe while other processes write. The copy is mode 0600, and its
/// directory is created with mode 0700. An existing `dest` is refused; a failed copy
/// leaves no file behind.
pub fn backup(source: &Path, dest: &Path) -> Result<()> {
    let fail = |e: &dyn std::fmt::Display| {
        Error::Storage(format!("Cannot back up {}: {e}", source.display()))
    };
    if let Some(dir) = dest.parent().filter(|d| !d.as_os_str().is_empty()) {
        create_private_dir(dir).map_err(|e| fail(&e))?;
    }
    if dest.exists() {
        return Err(Error::Storage(format!(
            "Backup {} already exists",
            dest.display()
        )));
    }
    let copy = || -> std::result::Result<(), Box<dyn std::error::Error>> {
        let from = Connection::open_with_flags(source, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        create_private_file(dest)?;
        let mut to = Connection::open(dest)?;
        rusqlite::backup::Backup::new(&from, &mut to)?.run_to_completion(
            256,
            Duration::from_millis(10),
            None,
        )?;
        Ok(())
    };
    copy().map_err(|e| {
        let _ = std::fs::remove_file(dest);
        fail(&e)
    })
}

/// Backs `source` up into `folder` as `<name>-<stamp>.<ext>` (`stamp` is
/// `YYYYMMDD-HHMMSS`), then deletes all but the newest `keep` such copies there.
/// Other files are never touched. Returns the new copy and the deleted ones.
pub fn backup_into(
    source: &Path,
    folder: &Path,
    stamp: &str,
    keep: usize,
) -> Result<(PathBuf, Vec<PathBuf>)> {
    let stem = source
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("goldman");
    let extension = source
        .extension()
        .and_then(|e| e.to_str())
        .map_or_else(String::new, |e| format!(".{e}"));
    let copy = folder.join(format!("{stem}-{stamp}{extension}"));
    backup(source, &copy)?;
    let read = |e: std::io::Error| Error::Storage(format!("Cannot read {}: {e}", folder.display()));
    let names: Vec<String> = std::fs::read_dir(folder)
        .map_err(read)?
        .filter_map(|e| e.ok().and_then(|e| e.file_name().into_string().ok()))
        .collect();
    let deleted: Vec<PathBuf> = copies_to_delete(&names, stem, &extension, keep)
        .into_iter()
        .map(|name| folder.join(name))
        .collect();
    for old in &deleted {
        std::fs::remove_file(old)
            .map_err(|e| Error::Storage(format!("Cannot delete {}: {e}", old.display())))?;
    }
    Ok((copy, deleted))
}

/// Which of the `names` in a backup folder to delete so the newest `keep` copies of
/// `<stem>-YYYYMMDD-HHMMSS<extension>` remain, oldest first. Other names are never listed.
#[must_use]
pub fn copies_to_delete(names: &[String], stem: &str, extension: &str, keep: usize) -> Vec<String> {
    let prefix = format!("{stem}-");
    let is_copy = |name: &str| {
        name.strip_prefix(&prefix)
            .and_then(|rest| rest.strip_suffix(extension))
            .is_some_and(|s| {
                s.len() == 15
                    && s.bytes().enumerate().all(|(i, b)| {
                        if i == 8 {
                            b == b'-'
                        } else {
                            b.is_ascii_digit()
                        }
                    })
            })
    };
    let mut copies: Vec<String> = names.iter().filter(|n| is_copy(n)).cloned().collect();
    copies.sort();
    let doomed = copies.len().saturating_sub(keep);
    copies.truncate(doomed);
    copies
}

#[cfg(unix)]
fn create_private_file(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .map(drop)
}

#[cfg(not(unix))]
fn create_private_file(path: &Path) -> std::io::Result<()> {
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map(drop)
}

/// A connection with WAL, a 5 s busy timeout, foreign keys on, and
/// `synchronous = NORMAL`.
pub fn connect(path: &Path) -> Result<Connection> {
    let fail = |e: rusqlite::Error| {
        Error::Storage(format!(
            "Cannot open database {}: {}",
            path.display(),
            message(&e)
        ))
    };
    let conn = Connection::open(path).map_err(fail)?;
    conn.busy_timeout(BUSY_TIMEOUT).map_err(fail)?;
    conn.query_row("PRAGMA journal_mode = WAL", [], |_| Ok(()))
        .map_err(fail)?;
    conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA synchronous = NORMAL;")
        .map_err(fail)?;
    Ok(conn)
}

/// Applies every migration newer than the database. Returns
/// `(version_before, version_after)`.
pub fn migrate(conn: &mut Connection, migrations: &[Migration]) -> Result<(u32, u32)> {
    migrate_after(conn, migrations, |_| Ok(()))
}

/// [`migrate`], calling `prepare` with the newest version before changing a database that
/// holds anything, under the write lock. If it fails, nothing is changed.
fn migrate_after(
    conn: &mut Connection,
    migrations: &[Migration],
    prepare: impl FnOnce(u32) -> Result<()>,
) -> Result<(u32, u32)> {
    let latest = migrations.last().map_or(0, |m| m.version);
    let check = |version: u32| {
        if version > latest {
            return Err(Error::Storage(format!(
                "The database is at schema version {version}, newer than this goldman supports \
                 ({latest}). Upgrade goldman."
            )));
        }
        Ok(version)
    };
    let before = check(schema_version(conn)?)?;
    let lock_failed = |e: rusqlite::Error| Error::Storage(message(&e));
    // One lock for all of it: between two migrations, another process opening the database
    // would find it half upgraded and replace the copy `prepare` made with that.
    let mut tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(lock_failed)?;
    // Another process may have upgraded it while this one waited.
    let locked = check(schema_version(&tx)?)?;
    let pending: Vec<_> = migrations.iter().filter(|m| m.version > locked).collect();
    if locked > 0 && !pending.is_empty() {
        prepare(latest)?;
    }
    let mut failed = None;
    for m in pending {
        if let Err(e) = apply(&mut tx, m) {
            failed = Some(Error::Storage(format!("{}: {}", m.name, message(&e))));
            break;
        }
    }
    let kept = tx.commit().map_err(lock_failed);
    if let Some(error) = failed {
        return Err(error);
    }
    kept?;
    Ok((before, schema_version(conn)?))
}

/// Applies one migration, or none of it.
fn apply(tx: &mut rusqlite::Transaction<'_>, m: &Migration) -> rusqlite::Result<()> {
    let step = tx.savepoint()?;
    step.execute_batch(m.sql)?;
    step.pragma_update(None, "user_version", m.version)?;
    step.commit()
}

fn schema_version(conn: &Connection) -> Result<u32> {
    conn.query_row("PRAGMA user_version", [], |r| r.get(0))
        .map_err(|e| Error::Storage(message(&e)))
}

/// SQLite's message, with "busy" made plain.
fn message(e: &rusqlite::Error) -> String {
    match e.sqlite_error_code() {
        Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked) => {
            "the database is busy; try again".to_owned()
        }
        _ => e.to_string(),
    }
}

#[cfg(unix)]
fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
}

#[cfg(not(unix))]
fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)
}
