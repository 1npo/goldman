//! Importing Amazon orders: the app reads the export itself, the page shows what is in
//! it, and the server gets only what was chosen.
//!
//! The export read last is held here, in memory, until the server has the choice. A
//! dropped file's path comes from the window's own drop event, never from the page.

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use jiff::civil::Date;
use serde::Serialize;
use serde_json::json;

use super::{Answer, Bridge, UiError, UiResult};
use crate::client::{self, Method};
use crate::domain::orders::{OrderExport, OrderKind};
use crate::services::amazon::read_export_from;

/// The largest zip the app reads.
const LARGEST: u64 = 256 << 20;

/// What the app holds between choosing a file and the server having the choice.
#[derive(Default)]
pub(super) struct Held {
    /// Goes up with each read and discard, so that a read or an import that finishes
    /// late changes nothing.
    turn: u64,
    export: Option<Arc<OrderExport>>,
    /// The files last dropped on the window.
    dropped: Vec<PathBuf>,
}

/// One order line or return, as the page counts and charts it.
#[derive(Serialize)]
struct Row {
    kind: OrderKind,
    date: Date,
    cents: i64,
}

fn invalid(message: impl Into<String>) -> UiError {
    UiError::new("invalid", message)
}

/// Refuses what the app won't read, before reading it.
fn accepted(name: &str, size: u64) -> UiResult<()> {
    if !Path::new(name)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
    {
        return Err(invalid(format!("{name} is not a .zip file.")));
    }
    if size > LARGEST {
        return Err(invalid(format!("{name} is larger than 256 MiB.")));
    }
    Ok(())
}

fn rows(export: &OrderExport) -> Vec<Row> {
    let lines = export.lines.iter().map(|l| Row {
        kind: l.kind(),
        date: l.date(),
        cents: l.total.cents(),
    });
    let returns = export.refunds.iter().map(|r| Row {
        kind: OrderKind::Returns,
        date: r.date,
        cents: r.amount.cents(),
    });
    lines.chain(returns).collect()
}

impl Bridge {
    fn held(&self) -> std::sync::MutexGuard<'_, Held> {
        self.amazon.lock().expect("amazon lock")
    }

    /// Reads the export zip `bytes`, called `name`, holds it, and answers what is in it:
    /// `{"name", "rows": [{"kind", "date", "cents"}], "skipped", "since"}`, `skipped`
    /// counting the rows that can't be imported and `since` the day of the oldest
    /// transaction from anywhere else. Nothing is imported.
    pub fn amazon_read(&self, name: &str, bytes: Vec<u8>) -> UiResult<Answer> {
        let turn = self.amazon_discard();
        self.read_export(turn, name, bytes)
    }

    /// [`Bridge::amazon_read`] for the read that took `turn`, which holds nothing once a
    /// later read or a discard has taken another.
    fn read_export(&self, turn: u64, name: &str, bytes: Vec<u8>) -> UiResult<Answer> {
        accepted(name, bytes.len() as u64)?;
        let export = read_export_from(Cursor::new(bytes), name)?;
        // An import of nothing answers the start date, and a server that can't take
        // orders in this form refuses it here, before anything is chosen.
        let (_, (data, notice)) = self
            .with_client(|client| {
                client.answer_within(
                    Method::Post,
                    "/import/amazon?dry_run=true",
                    Some(&OrderExport::default()),
                    client::QUICK_TIMEOUT,
                )
            })
            .map_err(|e| match e.code.as_deref() {
                Some("invalid") => invalid(
                    "The server can't take Amazon orders from this app. Update goldman on the \
                     server.",
                ),
                _ => e,
            })?;
        let summary = json!({
            "name": name,
            "rows": rows(&export),
            "skipped": export.skipped.values().sum::<usize>(),
            "since": data["since"],
        });
        let mut held = self.held();
        if held.turn == turn {
            held.export = Some(Arc::new(export));
        }
        Ok(Answer {
            data: summary,
            notice,
        })
    }

    /// Keeps the paths of the files dropped on the window, and answers their names.
    pub fn amazon_dropped(&self, paths: &[PathBuf]) -> Vec<String> {
        self.held().dropped = paths.to_vec();
        paths
            .iter()
            .filter_map(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .collect()
    }

    /// [`Bridge::amazon_read`] of the file last dropped on the window, once.
    pub fn amazon_read_dropped(&self) -> UiResult<Answer> {
        // Before the file is read: from slow storage that takes long enough for another
        // file to be chosen, which this one must not then replace.
        let turn = self.amazon_discard();
        let dropped = std::mem::take(&mut self.held().dropped);
        let [path] = &dropped[..] else {
            return Err(invalid("Drop one file."));
        };
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        // Asked of the system itself, so that a file too large is never read.
        let size = std::fs::metadata(path).map_or(0, |m| m.len());
        accepted(&name, size)?;
        let bytes = self
            .fs
            .read(path)
            .map_err(|e| invalid(format!("Cannot read {}: {e}", path.display())))?;
        self.read_export(turn, &name, bytes)
    }

    /// Imports the held export's `kinds` dated `from` to `to`, and answers the server's
    /// report. The export is let go once the server has the choice, and kept for another
    /// try otherwise.
    pub fn amazon_import(&self, kinds: &[OrderKind], from: Date, to: Date) -> UiResult<Answer> {
        let (turn, export) = {
            let held = self.held();
            (held.turn, held.export.clone())
        };
        let export = export.ok_or_else(|| invalid("Choose the file again."))?;
        let chosen = export.select(kinds, from, to);
        if chosen.lines.is_empty() && chosen.refunds.is_empty() {
            return Err(invalid("Nothing is selected."));
        }
        let (_, (data, notice)) = self.with_client(|client| {
            client.answer(Method::Post, "/import/amazon?all=true", Some(&chosen))
        })?;
        if self.held().turn == turn {
            self.amazon_discard();
        }
        Ok(Answer { data, notice })
    }

    /// Lets go of the held export, and answers the new turn.
    pub fn amazon_discard(&self) -> u64 {
        let mut held = self.held();
        held.turn += 1;
        held.export = None;
        held.turn
    }
}
