//! Calendar periods: half-open date ranges `[start, end)` of a given kind.

use std::fmt;
use std::str::FromStr;

use jiff::ToSpan;
use jiff::civil::{Date, Weekday};

/// The length of a [`Period`].
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum PeriodKind {
    Day,
    Week,
    Month,
    Quarter,
    Year,
}

impl PeriodKind {
    pub const ALL: [Self; 5] = [
        Self::Day,
        Self::Week,
        Self::Month,
        Self::Quarter,
        Self::Year,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Week => "week",
            Self::Month => "month",
            Self::Quarter => "quarter",
            Self::Year => "year",
        }
    }
}

impl fmt::Display for PeriodKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Refused: text that names no [`PeriodKind`].
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("Unknown period kind: {0}")]
pub struct UnknownPeriodKind(String);

impl serde::Serialize for PeriodKind {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> serde::Deserialize<'de> for PeriodKind {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let text = <std::borrow::Cow<str>>::deserialize(d)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

impl FromStr for PeriodKind {
    type Err = UnknownPeriodKind;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|k| k.as_str() == s)
            .ok_or_else(|| UnknownPeriodKind(s.to_owned()))
    }
}

/// `start` is the first day in the period; `end` is the first day after it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Period {
    kind: PeriodKind,
    start: Date,
    end: Date,
}

/// Refused: a period whose end is not after its start.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("Period end {end} must be after start {start}")]
pub struct EmptyPeriod {
    start: Date,
    end: Date,
}

impl Period {
    pub fn new(kind: PeriodKind, start: Date, end: Date) -> Result<Self, EmptyPeriod> {
        if end <= start {
            return Err(EmptyPeriod { start, end });
        }
        Ok(Self { kind, start, end })
    }

    /// The period of `kind` that contains `day`. `week_start` only affects weeks.
    #[must_use]
    pub fn containing(kind: PeriodKind, day: Date, week_start: Weekday) -> Self {
        let (start, end) = match kind {
            PeriodKind::Day => (day, day.tomorrow().expect("date in range")),
            PeriodKind::Week => {
                let back = (day.weekday().to_monday_zero_offset()
                    - week_start.to_monday_zero_offset())
                .rem_euclid(7);
                let start = day - i64::from(back).days();
                (start, start + 7.days())
            }
            PeriodKind::Month => {
                let start = day.first_of_month();
                (start, start + 1.month())
            }
            PeriodKind::Quarter => {
                let first_month = (day.month() - 1) / 3 * 3 + 1;
                let start = Date::new(day.year(), first_month, 1).expect("valid date");
                (start, start + 3.months())
            }
            PeriodKind::Year => {
                let start = day.first_of_year();
                (start, start + 1.year())
            }
        };
        Self { kind, start, end }
    }

    #[must_use]
    pub const fn kind(&self) -> PeriodKind {
        self.kind
    }

    #[must_use]
    pub const fn start(&self) -> Date {
        self.start
    }

    #[must_use]
    pub const fn end(&self) -> Date {
        self.end
    }

    #[must_use]
    pub fn contains(&self, day: Date) -> bool {
        self.start <= day && day < self.end
    }

    #[must_use]
    pub fn days(&self) -> i32 {
        self.start
            .until(self.end)
            .expect("dates in range")
            .get_days()
    }

    /// The period of the same kind (and week start) just before this one.
    #[must_use]
    pub fn previous(&self) -> Self {
        let day = self.start.yesterday().expect("date in range");
        Self::containing(self.kind, day, self.start.weekday())
    }

    /// The period of the same kind (and week start) just after this one.
    #[must_use]
    pub fn next(&self) -> Self {
        Self::containing(self.kind, self.end, self.start.weekday())
    }

    /// `2026-11-21`, `2026-W47`, `2026-11`, `2026-Q4`, or `2026`.
    ///
    /// A week takes the ISO week of its Thursday. For Monday-start weeks that is the
    /// ISO week itself; for other week starts it still gives every week its own label.
    #[must_use]
    pub fn label(&self) -> String {
        let s = self.start;
        match self.kind {
            PeriodKind::Day => s.to_string(),
            PeriodKind::Week => {
                let ahead = (Weekday::Thursday.to_monday_zero_offset()
                    - s.weekday().to_monday_zero_offset())
                .rem_euclid(7);
                let thursday = s + i64::from(ahead).days();
                let iso = thursday.iso_week_date();
                format!("{:04}-W{:02}", iso.year(), iso.week())
            }
            PeriodKind::Month => format!("{:04}-{:02}", s.year(), s.month()),
            PeriodKind::Quarter => format!("{:04}-Q{}", s.year(), (s.month() - 1) / 3 + 1),
            PeriodKind::Year => format!("{:04}", s.year()),
        }
    }
}

/// `{"kind": "month", "start": "2026-11-01", "end": "2026-12-01"}` (`end` is exclusive).
impl serde::Serialize for Period {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct as _;
        let mut out = s.serialize_struct("Period", 3)?;
        out.serialize_field("kind", self.kind.as_str())?;
        out.serialize_field("start", &self.start)?;
        out.serialize_field("end", &self.end)?;
        out.end()
    }
}

impl<'de> serde::Deserialize<'de> for Period {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        struct Wire {
            kind: PeriodKind,
            start: Date,
            end: Date,
        }
        let wire = Wire::deserialize(d)?;
        Self::new(wire.kind, wire.start, wire.end).map_err(serde::de::Error::custom)
    }
}
