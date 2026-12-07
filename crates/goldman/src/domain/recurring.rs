//! Subscriptions and other repeating charges, from the streams Plaid detects.
//!
//! Pure functions over [`RecurringStream`]; the Plaid call and the output are
//! elsewhere.

use std::fmt;
use std::str::FromStr;

use jiff::civil::Date;

use crate::domain::{Currency, Money};

/// How often a stream repeats, as Plaid names it. A name goldman doesn't know is
/// [`Frequency::Unknown`].
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Frequency {
    Weekly,
    Biweekly,
    SemiMonthly,
    Monthly,
    Annually,
    Unknown,
}

impl Frequency {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Weekly => "WEEKLY",
            Self::Biweekly => "BIWEEKLY",
            Self::SemiMonthly => "SEMI_MONTHLY",
            Self::Monthly => "MONTHLY",
            Self::Annually => "ANNUALLY",
            Self::Unknown => "UNKNOWN",
        }
    }

    /// How many times a year it repeats; None when unknown.
    #[must_use]
    pub const fn per_year(self) -> Option<i64> {
        match self {
            Self::Weekly => Some(52),
            Self::Biweekly => Some(26),
            Self::SemiMonthly => Some(24),
            Self::Monthly => Some(12),
            Self::Annually => Some(1),
            Self::Unknown => None,
        }
    }
}

/// Plaid's opinion of a stream: [`StreamStatus::Tombstoned`] means it stopped.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum StreamStatus {
    Mature,
    EarlyDetection,
    Tombstoned,
    Unknown,
}

impl StreamStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Mature => "MATURE",
            Self::EarlyDetection => "EARLY_DETECTION",
            Self::Tombstoned => "TOMBSTONED",
            Self::Unknown => "UNKNOWN",
        }
    }
}

macro_rules! plaid_name {
    ($ty:ident: $($variant:ident),+) => {
        /// Never fails: a name goldman doesn't know is `Unknown`.
        impl FromStr for $ty {
            type Err = std::convert::Infallible;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                Ok([$(Self::$variant),+]
                    .into_iter()
                    .find(|v| v.as_str() == s)
                    .unwrap_or(Self::Unknown))
            }
        }

        impl fmt::Display for $ty {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}

plaid_name!(Frequency: Weekly, Biweekly, SemiMonthly, Monthly, Annually);
plaid_name!(StreamStatus: Mature, EarlyDetection, Tombstoned);

/// A repeating charge or deposit Plaid found (`/transactions/recurring/get`).
/// Amounts are in goldman's sign: an outflow is negative.
#[derive(Clone, PartialEq, Debug)]
pub struct RecurringStream {
    pub stream_id: String,
    pub account_id: String,
    pub description: String,
    pub merchant_name: Option<String>,
    pub frequency: Frequency,
    pub average_amount: Money,
    pub last_amount: Money,
    pub first_date: Date,
    pub last_date: Date,
    pub predicted_next_date: Option<Date>,
    pub is_active: bool,
    pub status: StreamStatus,
    pub inflow: bool,
}

impl RecurringStream {
    /// The merchant, or the description when there is none.
    #[must_use]
    pub fn name(&self) -> &str {
        self.merchant_name
            .as_deref()
            .filter(|m| !m.is_empty())
            .unwrap_or(&self.description)
    }
}

/// What the stream costs (or pays) per month on average, rounded half to even to the
/// cent. None when the frequency is unknown.
#[must_use]
pub fn monthly_amount(stream: &RecurringStream) -> Option<Money> {
    let per_year = stream.frequency.per_year()?;
    let average = stream.average_amount;
    Some(Money::new(
        div_half_even(average.cents() * per_year, 12),
        average.currency(),
    ))
}

/// `n / d` (with `d > 0`) rounded to the nearest integer, halves to even.
fn div_half_even(n: i64, d: i64) -> i64 {
    let (q, r) = (n.div_euclid(d), n.rem_euclid(d));
    match (2 * r).cmp(&d) {
        std::cmp::Ordering::Less => q,
        std::cmp::Ordering::Greater => q + 1,
        std::cmp::Ordering::Equal => q + q.rem_euclid(2),
    }
}

/// Active and not ended.
#[must_use]
pub fn is_current(stream: &RecurringStream) -> bool {
    stream.is_active && stream.status != StreamStatus::Tombstoned
}

/// The outflows (or, with `inflows`, the inflows), current ones only unless
/// `include_ended`, largest monthly amount first. Unknown frequencies sort last;
/// ties sort by name ignoring case.
#[must_use]
pub fn select(
    streams: &[RecurringStream],
    inflows: bool,
    include_ended: bool,
) -> Vec<&RecurringStream> {
    let mut chosen: Vec<_> = streams
        .iter()
        .filter(|s| s.inflow == inflows && (include_ended || is_current(s)))
        .collect();
    chosen.sort_by_cached_key(|s| {
        let monthly = monthly_amount(s).map(|m| m.cents().abs());
        (
            monthly.is_none(),
            std::cmp::Reverse(monthly.unwrap_or(0)),
            s.name().to_lowercase(),
        )
    });
    chosen
}

/// The sum of [`monthly_amount`] over the streams in `currency`; unknown frequencies
/// and other currencies are left out.
#[must_use]
pub fn monthly_total(streams: &[RecurringStream], currency: Currency) -> Money {
    Money::sum(
        streams
            .iter()
            .filter_map(monthly_amount)
            .filter(|m| m.currency() == currency),
        currency,
    )
}
