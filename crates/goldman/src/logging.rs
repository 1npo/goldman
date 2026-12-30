//! Logging to stderr through `tracing`, with every registered secret replaced by `***`.
//! `goldman server` also keeps each line in its log book ([`keep_in`]), which clients
//! read through the API.

mod book;

use std::fmt::Write as _;
use std::io::{self, Write};
use std::sync::{Arc, PoisonError, RwLock};

use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::filter::Targets;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::{Context, Layer};
use tracing_subscriber::prelude::*;

use crate::config::Env;
pub use book::{FileLog, LogBook, LogEntry, LogStore, LogTail, NewEntries, RecentLog, severity};

/// Sends log events at `level` and above to stderr. Under systemd (`JOURNAL_STREAM`
/// set) lines carry no timestamp, because the journal adds its own. Calling it twice
/// is harmless: the second call changes nothing.
pub fn init(level: Level, env: &Env) {
    let filter = Targets::new().with_default(level);
    let layer = tracing_subscriber::fmt::layer()
        .with_ansi(false)
        .with_writer(RedactingStderr);
    let result = if env.get("JOURNAL_STREAM").is_some() {
        tracing_subscriber::registry()
            .with(layer.without_time())
            .with(Capture)
            .with(filter)
            .try_init()
    } else {
        tracing_subscriber::registry()
            .with(layer)
            .with(Capture)
            .with(filter)
            .try_init()
    };
    // Already initialised (tests call this more than once): keep the first.
    drop(result);
}

/// Makes writers that redact secrets before writing to stderr.
struct RedactingStderr;

impl<'a> MakeWriter<'a> for RedactingStderr {
    type Writer = Redacting;

    fn make_writer(&'a self) -> Self::Writer {
        Redacting
    }
}

/// The formatter writes each event with one `write` call, so redacting per call sees
/// the whole line.
struct Redacting;

impl Write for Redacting {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let text = crate::secrets::redact(&String::from_utf8_lossy(buf));
        io::stderr().lock().write_all(text.as_bytes())?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        io::stderr().flush()
    }
}

/// The log book that log lines are copied to, once the server has set one.
static BOOK: RwLock<Option<Arc<LogBook>>> = RwLock::new(None);

/// Copies every log line from now on into `book` as well as to stderr.
pub fn keep_in(book: Arc<LogBook>) {
    *BOOK.write().unwrap_or_else(PoisonError::into_inner) = Some(book);
}

/// The layer that copies events into [`BOOK`], redacted like stderr.
struct Capture;

impl<S: Subscriber> Layer<S> for Capture {
    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        let Some(book) = BOOK.read().unwrap_or_else(PoisonError::into_inner).clone() else {
            return;
        };
        let mut text = Text::default();
        event.record(&mut text);
        let level = match *event.metadata().level() {
            Level::ERROR => "ERROR",
            Level::WARN => "WARNING",
            Level::INFO => "INFO",
            Level::DEBUG | Level::TRACE => "DEBUG",
        };
        book.record(&LogEntry {
            time: jiff::Timestamp::now(),
            level: level.to_owned(),
            message: crate::secrets::redact(&text.0),
        });
    }
}

/// An event's message, then its other fields as `name=value`.
#[derive(Default)]
struct Text(String);

impl Visit for Text {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            let message = format!("{value:?}");
            self.0.insert_str(0, &message);
        } else {
            let _ = write!(self.0, " {}={value:?}", field.name());
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.0.insert_str(0, value);
        } else {
            let _ = write!(self.0, " {}={value}", field.name());
        }
    }
}
