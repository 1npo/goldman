//! Reading a Server-Sent Events stream: frames of `event:` and `data:` lines ended by
//! a blank line. Comments (the server's keep-alives) and frames without a name are
//! skipped.

use std::io::{BufRead, BufReader, Read};

use crate::error::{Error, Result};

/// One event: its name (`hello`, `budget_changed`, …) and its data, as sent.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ServerEvent {
    pub name: String,
    pub data: String,
}

/// The events of one stream, in order. Blocks until the next one arrives; ends when
/// the server closes the stream.
pub struct EventStream {
    reader: BufReader<Box<dyn Read + Send>>,
    wanted: Box<dyn Fn() -> bool + Send>,
}

impl EventStream {
    #[must_use]
    pub fn new(body: Box<dyn Read + Send>) -> Self {
        Self {
            reader: BufReader::new(body),
            wanted: Box::new(|| true),
        }
    }

    /// Ends the stream at the next line the server sends once `wanted` says no. The
    /// server's keep-alives are lines, so a stream nobody wants any more is dropped, and
    /// its connection closed, within one keep-alive even when nothing happens.
    #[must_use]
    pub fn only_while(mut self, wanted: impl Fn() -> bool + Send + 'static) -> Self {
        self.wanted = Box::new(wanted);
        self
    }
}

impl Iterator for EventStream {
    type Item = Result<ServerEvent>;

    fn next(&mut self) -> Option<Self::Item> {
        let (mut name, mut data) = (String::new(), Vec::<String>::new());
        let mut line = String::new();
        loop {
            line.clear();
            match self.reader.read_line(&mut line) {
                Ok(0) => return None,
                Ok(_) if !(self.wanted)() => return None,
                Ok(_) => {}
                Err(e) => {
                    return Some(Err(Error::Client(format!(
                        "The server's event stream broke: {e}"
                    ))));
                }
            }
            let line = line.trim_end_matches(['\r', '\n']);
            if line.is_empty() {
                if !name.is_empty() {
                    return Some(Ok(ServerEvent {
                        name,
                        data: data.join("\n"),
                    }));
                }
                data.clear();
                continue;
            }
            let (field, value) = line.split_once(':').unwrap_or((line, ""));
            let value = value.strip_prefix(' ').unwrap_or(value);
            match field {
                "event" => value.clone_into(&mut name),
                "data" => data.push(value.to_owned()),
                _ => {}
            }
        }
    }
}
