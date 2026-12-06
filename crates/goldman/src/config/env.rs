//! A snapshot of the environment, so code reads variables from a value that tests
//! build by hand instead of from the process.

use std::collections::BTreeMap;
use std::fmt;

/// Environment variables by name. On Windows, where names are case-insensitive, names
/// are stored in upper case.
#[derive(Clone, Default)]
pub struct Env(BTreeMap<String, String>);

impl Env {
    /// The process environment. Variables whose name or value is not UTF-8 are left out.
    #[must_use]
    pub fn from_process() -> Self {
        Self::from_pairs(
            std::env::vars_os()
                .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?))),
        )
    }

    pub fn from_pairs<K: Into<String>, V: Into<String>>(
        pairs: impl IntoIterator<Item = (K, V)>,
    ) -> Self {
        Self(
            pairs
                .into_iter()
                .map(|(k, v)| (normalize(k.into()), v.into()))
                .collect(),
        )
    }

    /// The value of `name`, or `None` when it is unset or empty.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&str> {
        self.0
            .get(&normalize(name.to_owned()))
            .map(String::as_str)
            .filter(|v| !v.is_empty())
    }

    /// Sets `name` to `value`, for tests and for callers that build an environment.
    pub fn set(&mut self, name: &str, value: impl Into<String>) {
        self.0.insert(normalize(name.to_owned()), value.into());
    }

    pub fn remove(&mut self, name: &str) {
        self.0.remove(&normalize(name.to_owned()));
    }
}

fn normalize(name: String) -> String {
    if cfg!(windows) {
        name.to_uppercase()
    } else {
        name
    }
}

/// Lists names only: values can be secrets.
impl fmt::Debug for Env {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Env")
            .field(&self.0.keys().collect::<Vec<_>>())
            .finish()
    }
}
