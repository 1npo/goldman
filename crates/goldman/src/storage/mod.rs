//! Storage: the [`Database`] and [`Tx`] interface, its SQLite backend, an in-memory
//! backend for tests, and opening and migrating the SQLite file.
//!
//! Migrations are the numbered SQL files in `migrations/`, embedded in the binary. The
//! database's `PRAGMA user_version` is the number of the last one applied. Each runs in
//! its own `BEGIN IMMEDIATE` transaction and re-reads the version under that lock, so
//! several processes can migrate at once. A database newer than the newest migration
//! is refused.

use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, TransactionBehavior};

use crate::error::{Error, Result};

mod memory;
mod sqlite;
mod tx;

pub use memory::{MemoryDb, MemoryTx};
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
];

/// Opens `path` (creating it, and its directory with mode 0700, if needed) and
/// migrates it. Returns the connection and `(version_before, version_after)`.
pub fn open(path: &Path) -> Result<(Connection, (u32, u32))> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        create_private_dir(dir)
            .map_err(|e| Error::Storage(format!("Cannot open database {}: {e}", path.display())))?;
    }
    let mut conn = connect(path)?;
    let versions = migrate(&mut conn, MIGRATIONS)
        .map_err(|e| Error::Storage(format!("Migrating {}: {e}", path.display())))?;
    Ok((conn, versions))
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
    let latest = migrations.last().map_or(0, |m| m.version);
    let before = schema_version(conn)?;
    if before > latest {
        return Err(Error::Storage(format!(
            "The database is at schema version {before}, newer than this goldman supports \
             ({latest}). Upgrade goldman."
        )));
    }
    for m in migrations {
        let fail = |e: rusqlite::Error| Error::Storage(format!("{}: {}", m.name, message(&e)));
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(fail)?;
        if schema_version(&tx)? < m.version {
            tx.execute_batch(m.sql).map_err(fail)?;
            tx.pragma_update(None, "user_version", m.version)
                .map_err(fail)?;
        }
        tx.commit().map_err(fail)?;
    }
    Ok((before, schema_version(conn)?))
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
