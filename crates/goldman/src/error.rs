//! The one error type goldman returns on purpose.
//!
//! Messages never contain secret values: they name a secret, an entry, or an id.

use std::fmt::Write as _;

/// Every failure goldman reports to the user. The CLI prints it as `error: <message>`
/// and exits with status 1.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The configuration is missing, malformed, or lacks a required key.
    #[error("{0}")]
    Config(String),
    /// A secret is unset, unreadable, or placed somewhere it must not be.
    #[error("{0}")]
    Secret(String),
    /// Text or a number could not be turned into an exact amount of money.
    #[error("{0}")]
    InvalidAmount(String),
    /// The database refused or failed an operation.
    #[error("{0}")]
    Storage(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// `text` quoted the way Python's `repr` quotes a string, so messages read as they
/// did in the Python build: `'abc'`, or `"it's"` when the text holds a `'`.
#[must_use]
pub fn quote(text: &str) -> String {
    let q = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::with_capacity(text.len() + 2);
    out.push(q);
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == q => {
                out.push('\\');
                out.push(c);
            }
            c if c.is_control() => {
                let _ = write!(out, "\\x{:02x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push(q);
    out
}

#[cfg(test)]
mod tests {
    use super::quote;

    #[test]
    fn quotes_like_python_repr() {
        assert_eq!(quote("abc"), "'abc'");
        assert_eq!(quote("it's"), "\"it's\"");
        assert_eq!(quote("a'b\"c"), "'a\\'b\"c'");
        assert_eq!(quote("a\\b\n"), "'a\\\\b\\n'");
    }
}
