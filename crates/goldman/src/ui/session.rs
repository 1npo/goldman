//! How long the app has been connected, as the user sees it: across the short breaks (the
//! server restarting for an upgrade, a dropped connection) that open a new event stream.

use std::time::Duration;

use jiff::{SignedDuration, Timestamp};

/// A break this long ends the session: the machine slept, or the server was down.
const LONGEST_BREAK: SignedDuration = SignedDuration::from_mins(5);

#[derive(Default)]
pub struct Session {
    since: Option<Timestamp>,
    lost: Option<Timestamp>,
}

impl Session {
    /// How long the session has gone on at `now`, for a stream about to open: zero for the
    /// first one, and after a long break.
    pub fn resume(&mut self, now: Timestamp) -> Duration {
        if self
            .lost
            .is_some_and(|at| now.duration_since(at) > LONGEST_BREAK)
        {
            *self = Self::default();
        }
        self.since
            .and_then(|since| now.duration_since(since).try_into().ok())
            .unwrap_or_default()
    }

    /// The stream opened.
    pub fn live(&mut self, now: Timestamp) {
        self.since.get_or_insert(now);
        self.lost = None;
    }

    /// The stream ended, or could not be opened.
    pub fn lost(&mut self, now: Timestamp) {
        self.lost.get_or_insert(now);
    }
}
