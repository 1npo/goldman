//! Logging to stderr through `tracing`, with every registered secret replaced by `***`.

use std::io::{self, Write};

use tracing::Level;
use tracing_subscriber::filter::Targets;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::prelude::*;

use crate::config::Env;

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
            .with(filter)
            .try_init()
    } else {
        tracing_subscriber::registry()
            .with(layer)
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
