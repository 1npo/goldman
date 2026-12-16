//! Reading the database file directly: one read-only SQL statement, for `db shell` run
//! from a client, and a consistent copy of the whole file, for `db backup --download`.

use std::fmt::Write as _;
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use rusqlite::limits::Limit;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{BUSY_TIMEOUT, backup};
use crate::error::{Error, Result};

/// What a query answered.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct QueryRows {
    pub columns: Vec<String>,
    /// Each row's values: `null`, a number, a string, or a blob as `X'hex'` text.
    pub rows: Vec<Vec<Value>>,
    /// More rows were found than were sent.
    pub truncated: bool,
}

/// Runs `sql`, one statement that changes nothing, on `path` opened read-only, and
/// answers its first `limit` rows. A statement still running after `timeout` is
/// interrupted. Mistakes in the SQL are [`Error::Invalid`] with SQLite's message.
pub fn query_read_only(
    path: &Path,
    sql: &str,
    limit: usize,
    timeout: Duration,
) -> Result<QueryRows> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| Error::Storage(format!("Cannot open {}: {e}", path.display())))?;
    let setup = || -> rusqlite::Result<()> {
        conn.busy_timeout(BUSY_TIMEOUT)?;
        // ATTACH counts as read-only, and would let a client read other files.
        conn.set_limit(Limit::SQLITE_LIMIT_ATTACHED, 0)?;
        conn.pragma_update(None, "query_only", true)
    };
    setup().map_err(|e| Error::Storage(format!("Cannot open {}: {e}", path.display())))?;
    let invalid = |e: rusqlite::Error| Error::Invalid(sql_message(&e));
    let mut statement = conn.prepare(sql).map_err(invalid)?;
    if !statement.readonly() {
        return Err(Error::Invalid(
            "Only queries that change nothing run from a client; on the server machine, \
             goldman db shell opens sqlite3"
                .to_owned(),
        ));
    }
    let columns: Vec<String> = statement.column_names().map(str::to_owned).collect();
    let (stop, stopped) = mpsc::channel::<()>();
    let interrupt = conn.get_interrupt_handle();
    let watchdog = std::thread::spawn(move || {
        if stopped.recv_timeout(timeout) == Err(mpsc::RecvTimeoutError::Timeout) {
            interrupt.interrupt();
        }
    });
    let mut read = || -> rusqlite::Result<QueryRows> {
        let mut found = statement.query([])?;
        let mut out = QueryRows {
            columns: columns.clone(),
            ..QueryRows::default()
        };
        while let Some(row) = found.next()? {
            if out.rows.len() == limit {
                out.truncated = true;
                break;
            }
            out.rows.push(
                (0..columns.len())
                    .map(|i| row.get_ref(i).map(json_value))
                    .collect::<rusqlite::Result<_>>()?,
            );
        }
        Ok(out)
    };
    let result = read();
    let _ = stop.send(());
    let _ = watchdog.join();
    result.map_err(|e| match e {
        rusqlite::Error::SqliteFailure(f, _)
            if f.code == rusqlite::ErrorCode::OperationInterrupted =>
        {
            Error::Invalid(format!(
                "The query ran longer than {timeout:?} and was stopped"
            ))
        }
        e => invalid(e),
    })
}

/// SQLite's own words for a mistake, without rusqlite's wrapping.
fn sql_message(e: &rusqlite::Error) -> String {
    match e {
        rusqlite::Error::SqliteFailure(_, Some(message)) => message.clone(),
        rusqlite::Error::SqlInputError { msg, .. } => msg.clone(),
        rusqlite::Error::MultipleStatement => "Give one statement at a time".to_owned(),
        rusqlite::Error::Empty => "There is no statement to run".to_owned(),
        e => e.to_string(),
    }
}

fn json_value(value: ValueRef<'_>) -> Value {
    match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(n) => Value::from(n),
        ValueRef::Real(f) => Value::from(f),
        ValueRef::Text(t) => Value::from(String::from_utf8_lossy(t).into_owned()),
        ValueRef::Blob(b) => {
            let hex = b.iter().fold(String::new(), |mut out, byte| {
                let _ = write!(out, "{byte:02X}");
                out
            });
            Value::from(format!("X'{hex}'"))
        }
    }
}

/// A consistent copy of the database at `path`, made with SQLite's online backup into
/// `scratch` (which must not exist; it is removed again) and read back.
pub fn snapshot(path: &Path, scratch: &Path) -> Result<Vec<u8>> {
    backup(path, scratch)?;
    let bytes = std::fs::read(scratch);
    let _ = std::fs::remove_file(scratch);
    bytes.map_err(|e| Error::Storage(format!("Cannot read {}: {e}", scratch.display())))
}
