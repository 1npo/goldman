//! Time as an injected dependency, so code never reads the system clock directly.

use std::sync::Mutex;

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp, ZonedDateTime};

/// The current time, seen from the configured time zone.
pub trait Clock: Send + Sync {
    fn now(&self) -> ZonedDateTime;

    /// The current date in the configured zone (not UTC).
    fn today(&self) -> Date {
        self.now().date()
    }
}

/// The real clock.
#[derive(Clone, Debug)]
pub struct SystemClock {
    zone: TimeZone,
}

impl SystemClock {
    #[must_use]
    pub fn new(zone: TimeZone) -> Self {
        Self { zone }
    }
}

impl Clock for SystemClock {
    fn now(&self) -> ZonedDateTime {
        Timestamp::now().to_zoned_datetime(self.zone.clone())
    }
}

/// A clock that stays where it is put, for tests.
#[derive(Debug)]
pub struct FixedClock {
    at: Mutex<Timestamp>,
    zone: TimeZone,
}

impl FixedClock {
    #[must_use]
    pub fn new(at: Timestamp, zone: TimeZone) -> Self {
        Self {
            at: Mutex::new(at),
            zone,
        }
    }

    pub fn advance(&self, by: SignedDuration) {
        let mut at = self.at.lock().expect("clock lock");
        *at = at.checked_add(by).expect("time in range");
    }
}

impl Clock for FixedClock {
    fn now(&self) -> ZonedDateTime {
        self.at
            .lock()
            .expect("clock lock")
            .to_zoned_datetime(self.zone.clone())
    }
}
