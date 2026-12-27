//! When the user is paid, and which month a paycheck belongs to.
//!
//! Some banks deposit a paycheck a day or two before the payday. The payday is what the
//! month's plan goes by, so [`count_on_paydays`] gives each paycheck its payday's date:
//! one deposited on Wednesday 30 December for Friday 1 January is January's income.
//! Paychecks are the income that arrives as often as [`Paydays`] says and next to its
//! days; anything else keeps the day it arrived.

use std::collections::{BTreeMap, HashSet};

use jiff::ToSpan;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use super::insights::Entry;
use super::plan::{Cadence, cadence};
use crate::error::{Error, Result};
use crate::storage::Tx;

/// The setting's key.
const KEY: &str = "paydays";
/// How long before its payday a paycheck may arrive.
pub const EARLY_DAYS: i32 = 4;
/// How long after its payday a paycheck may arrive.
pub const LATE_DAYS: i32 = 2;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PayEvery {
    Week,
    TwoWeeks,
    Month,
}

/// How often the user is paid, and one payday to count from.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Paydays {
    pub every: PayEvery,
    pub day: Date,
}

impl Default for Paydays {
    /// Every other Friday.
    fn default() -> Self {
        Self {
            every: PayEvery::TwoWeeks,
            day: Date::constant(2027, 1, 1),
        }
    }
}

impl Paydays {
    /// The stored setting, or the default.
    pub fn load(tx: &impl Tx) -> Result<Self> {
        Ok(tx
            .setting(KEY)?
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default())
    }

    pub fn save(self, tx: &mut impl Tx) -> Result<()> {
        if !(2000..=2100).contains(&self.day.year()) {
            return Err(Error::Invalid(
                "A payday must be between 2000 and 2100".to_owned(),
            ));
        }
        let text = serde_json::to_string(&self).expect("plain data");
        tx.set_setting(KEY, &text)
    }

    /// The first payday on `from` or after it.
    #[must_use]
    pub fn on_or_after(self, from: Date) -> Date {
        let step = match self.every {
            PayEvery::Week => 7,
            PayEvery::TwoWeeks => 14,
            PayEvery::Month => {
                let payday = |month: Date| {
                    let last = month.last_of_month().day();
                    month + i32::from(self.day.day().min(last) - 1).days()
                };
                let this = payday(from.first_of_month());
                return if this >= from {
                    this
                } else {
                    payday(from.first_of_month() + 1.month())
                };
            }
        };
        from + (self.day - from).get_days().rem_euclid(step).days()
    }

    /// The next `count` paydays after `today`.
    #[must_use]
    pub fn next(self, today: Date, count: usize) -> Vec<Date> {
        std::iter::successors(Some(self.on_or_after(today + 1.day())), |d| {
            Some(self.on_or_after(*d + 1.day()))
        })
        .take(count)
        .collect()
    }

    /// The payday a paycheck that arrived on `day` is for, if one is close enough.
    fn of_deposit(self, day: Date) -> Option<Date> {
        let payday = self.on_or_after(day - LATE_DAYS.days());
        (payday <= day + EARLY_DAYS.days()).then_some(payday)
    }

    fn matches(self, cadence: Cadence) -> bool {
        cadence
            == match self.every {
                PayEvery::Week => Cadence::Days(7),
                PayEvery::TwoWeeks => Cadence::Days(14),
                PayEvery::Month => Cadence::Monthly,
            }
    }
}

/// Where income comes from: an account and a merchant.
pub(super) type Stream = (String, String);

pub(super) fn stream(e: &Entry) -> Stream {
    (e.txn.account_id.clone(), e.merchant().to_lowercase())
}

/// Dates each paycheck in `history` on its payday, and returns the streams that are
/// paychecks: income every week or two, or on the paydays.
pub fn count_on_paydays(history: &mut [Entry], paydays: Paydays) -> HashSet<Stream> {
    let mut arrivals: BTreeMap<Stream, Vec<Date>> = BTreeMap::new();
    for e in history.iter().filter(|e| e.income_cents() > 0) {
        arrivals.entry(stream(e)).or_default().push(e.day());
    }
    let mut paychecks = HashSet::new();
    let mut on_paydays = HashSet::new();
    for (stream, mut dates) in arrivals {
        dates.sort_unstable();
        dates.dedup();
        let Some(cadence) = cadence(&dates) else {
            continue;
        };
        let close = dates
            .iter()
            .filter(|d| paydays.of_deposit(**d).is_some())
            .count();
        let on_payday = paydays.matches(cadence) && close * 3 >= dates.len() * 2;
        if on_payday {
            on_paydays.insert(stream.clone());
        }
        if on_payday || cadence != Cadence::Monthly {
            paychecks.insert(stream);
        }
    }
    for e in history.iter_mut().filter(|e| e.income_cents() > 0) {
        if on_paydays.contains(&stream(e))
            && let Some(payday) = paydays.of_deposit(e.day())
        {
            e.txn.authorized_date = Some(payday);
        }
    }
    paychecks
}
