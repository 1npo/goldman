//! What the Analytics view shows: pure functions over classified transactions.
//!
//! Everything takes [`Entry`] slices (a transaction plus its category's name) and
//! returns plain results, so it is tested with fixed dates and no database. Spend
//! follows the analytics rules: categories that don't count toward spend (transfers,
//! income) are left out, refunds reduce spend, and unclassified transactions count.
//! Income is money in under the `income` category. Aggregates assume one currency
//! (USD).

use std::collections::{BTreeMap, BTreeSet};

use jiff::ToSpan;
use jiff::civil::{Date, Weekday};
use jiff::tz::TimeZone;

use super::categories::budget_categories_by_transaction_category;
use super::model::{
    Account, BalanceSnapshot, BudgetStatus, Transaction, UNCLASSIFIED, is_liability,
};
use super::{Money, Period, PeriodKind};
use crate::error::Result;
use crate::storage::{TransactionFilter, Tx};

pub const INCOME_CATEGORY: &str = "income";

/// How many months the cash-flow panel shows.
pub const TREND_MONTHS: usize = 12;
/// How many months the category trends read (this one, last, and three before).
pub const HISTORY_MONTHS: usize = 6;
pub const TOP_MERCHANTS: usize = 10;
pub const TOP_TRANSACTIONS: usize = 15;
/// A transaction this many times its category's typical size is flagged.
pub const ANOMALY_RATIO: f64 = 2.5;
/// A first-time merchant is flagged from this much, in cents.
pub const FIRST_TIME_MIN: i64 = 10_000;
/// A budget this far ahead of the calendar is flagged as running hot.
pub const PACE_SLACK: f64 = 0.10;
const RECENT_DAYS: i64 = 14;
const AMOUNT_TOLERANCE: f64 = 0.15;
const REGULAR_SHARE: f64 = 0.75;

fn round_cents(value: f64) -> i64 {
    // Python's `round`: halves go to the even neighbour.
    #[allow(clippy::cast_possible_truncation)]
    {
        value.round_ties_even() as i64
    }
}

fn median(values: &[i64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    let mid = sorted.len() / 2;
    #[allow(clippy::cast_precision_loss)]
    if sorted.len() % 2 == 1 {
        sorted[mid] as f64
    } else {
        (sorted[mid - 1] + sorted[mid]) as f64 / 2.0
    }
}

#[allow(clippy::cast_precision_loss)]
fn ratio(numerator: i64, denominator: i64) -> f64 {
    numerator as f64 / denominator as f64
}

fn days_between(from: Date, to: Date) -> i64 {
    i64::from(from.until(to).expect("dates in range").get_days())
}

fn add_months(day: Date, months: i32) -> Date {
    // jiff clamps to the end of a shorter month, as the Python build did.
    day.checked_add(i64::from(months).months())
        .expect("date in range")
}

fn advance(day: Date, days: i64, months: i32) -> Date {
    if months == 0 {
        day.checked_add(days.days()).expect("date in range")
    } else {
        add_months(day, months)
    }
}

fn years_ago(day: Date) -> Date {
    add_months(day, -12)
}

fn lower(text: &str) -> String {
    text.to_lowercase()
}

/// A transaction with its current category's name (`None`: not classified yet).
#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct Entry {
    pub txn: Transaction,
    pub category: Option<String>,
    /// Whether the category counts toward spend (true when unclassified).
    pub counts: bool,
}

impl Entry {
    #[must_use]
    pub fn new(txn: Transaction, category: Option<&str>, counts: bool) -> Self {
        Self {
            txn,
            category: category.map(str::to_owned),
            counts,
        }
    }

    #[must_use]
    pub fn merchant(&self) -> &str {
        self.txn.merchant_or_name()
    }

    #[must_use]
    pub fn day(&self) -> Date {
        self.txn.period_date()
    }

    /// Net spend (refunds negative); zero for categories that don't count.
    #[must_use]
    pub fn spend_cents(&self) -> i64 {
        if self.counts {
            self.txn.spend().cents()
        } else {
            0
        }
    }

    #[must_use]
    pub fn income_cents(&self) -> i64 {
        let is_income = self
            .category
            .as_deref()
            .is_some_and(|c| lower(c) == INCOME_CATEGORY);
        let cents = self.txn.amount.cents();
        if is_income && cents > 0 { cents } else { 0 }
    }

    #[must_use]
    pub fn category_name(&self) -> &str {
        self.category.as_deref().unwrap_or(UNCLASSIFIED)
    }
}

/// The transactions dated in `[since, until)`, each with its current category's name.
pub fn entries(tx: &impl Tx, since: Date, until: Date) -> Result<Vec<Entry>> {
    let budget_of = budget_categories_by_transaction_category(tx)?;
    let filter = TransactionFilter {
        since: Some(since),
        until: Some(until),
        ..TransactionFilter::default()
    };
    tx.transactions(&filter)?
        .into_iter()
        .map(|txn| {
            let category = tx
                .current_classification(&txn.transaction_id)?
                .and_then(|c| c.transaction_category_id)
                .and_then(|id| budget_of.get(&id));
            Ok(Entry {
                counts: category.is_none_or(|c| c.counts_toward_spend),
                category: category.map(|c| c.name.clone()),
                txn,
            })
        })
        .collect()
}

fn within<'a>(entries: &'a [Entry], period: &'a Period) -> impl Iterator<Item = &'a Entry> {
    entries.iter().filter(|e| period.contains(e.day()))
}

#[must_use]
pub fn spend_total(entries: &[Entry], period: &Period) -> Money {
    Money::usd(within(entries, period).map(Entry::spend_cents).sum())
}

#[must_use]
pub fn income_total(entries: &[Entry], period: &Period) -> Money {
    Money::usd(within(entries, period).map(Entry::income_cents).sum())
}

/// The share of income kept; `None` when there was no income.
#[must_use]
pub fn savings_rate(income: Money, spend: Money) -> Option<f64> {
    (income.cents() > 0).then(|| ratio(income.cents() - spend.cents(), income.cents()))
}

/// `count` month periods, oldest first, the last containing `anchor.start()`.
#[must_use]
pub fn months_ending(anchor: &Period, count: usize) -> Vec<Period> {
    let mut months = vec![Period::containing(
        PeriodKind::Month,
        anchor.start(),
        Weekday::Monday,
    )];
    for _ in 1..count {
        months.insert(0, months[0].previous());
    }
    months
}

// --- budget vs. actual, with pace ---------------------------------------------------

/// How a budget stands against the calendar.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PaceLevel {
    Ok,
    /// Spending faster than the calendar.
    Watch,
    /// More than 10 points faster.
    Ahead,
    /// The cap is reached.
    Over,
}

impl PaceLevel {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Watch => "watch",
            Self::Ahead => "ahead",
            Self::Over => "over",
        }
    }
}

#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct PaceLine {
    pub status: BudgetStatus,
    /// How far through the period `today` is, 0 to 1.
    pub elapsed: f64,
    pub level: PaceLevel,
}

impl PaceLine {
    #[must_use]
    pub fn gap(&self) -> f64 {
        self.status.fraction - self.elapsed
    }
}

#[must_use]
pub fn elapsed_fraction(period: &Period, today: Date) -> f64 {
    if today < period.start() {
        0.0
    } else if today >= period.end() {
        1.0
    } else {
        ratio(
            days_between(period.start(), today) + 1,
            i64::from(period.days()),
        )
    }
}

/// Each budget against the calendar, the furthest ahead of pace first.
#[must_use]
pub fn pace(statuses: &[BudgetStatus], period: &Period, today: Date) -> Vec<PaceLine> {
    let elapsed = elapsed_fraction(period, today);
    let mut lines: Vec<PaceLine> = statuses
        .iter()
        .map(|s| {
            let level = if s.fraction >= 1.0 {
                PaceLevel::Over
            } else if s.fraction - elapsed > PACE_SLACK {
                PaceLevel::Ahead
            } else if s.fraction > elapsed {
                PaceLevel::Watch
            } else {
                PaceLevel::Ok
            };
            PaceLine {
                status: s.clone(),
                elapsed,
                level,
            }
        })
        .collect();
    lines.sort_by(|a, b| {
        b.gap()
            .partial_cmp(&a.gap())
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.status.category.name.cmp(&b.status.category.name))
    });
    lines
}

// --- monthly trend and cash flow ----------------------------------------------------

#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct CashFlow {
    pub month: Period,
    pub income: Money,
    pub spend: Money,
    pub savings_rate: Option<f64>,
}

impl CashFlow {
    #[must_use]
    pub fn net(&self) -> Money {
        self.income - self.spend
    }
}

#[must_use]
pub fn cashflow(entries: &[Entry], months: &[Period]) -> Vec<CashFlow> {
    let mut income: BTreeMap<String, i64> = BTreeMap::new();
    let mut spend: BTreeMap<String, i64> = BTreeMap::new();
    for e in entries {
        let key = Period::containing(PeriodKind::Month, e.day(), Weekday::Monday).label();
        *income.entry(key.clone()).or_default() += e.income_cents();
        *spend.entry(key).or_default() += e.spend_cents();
    }
    months
        .iter()
        .map(|m| {
            let label = m.label();
            let income = Money::usd(income.get(&label).copied().unwrap_or(0));
            let spend = Money::usd(spend.get(&label).copied().unwrap_or(0));
            CashFlow {
                month: *m,
                income,
                spend,
                savings_rate: savings_rate(income, spend),
            }
        })
        .collect()
}

#[must_use]
pub fn running_net(flows: &[CashFlow]) -> Vec<Money> {
    let mut total = 0;
    flows
        .iter()
        .map(|f| {
            total += f.net().cents();
            Money::usd(total)
        })
        .collect()
}

// --- category trends ----------------------------------------------------------------

#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct CategoryTrend {
    pub name: String,
    pub this: Money,
    pub last: Money,
    /// The mean of the three months before `this`.
    pub average: Money,
    /// Monthly spend in cents, oldest first, ending with `this`.
    pub history: Vec<i64>,
}

impl CategoryTrend {
    /// Change of `this` against `average`; `None` when the average is zero (new).
    #[must_use]
    pub fn delta(&self) -> Option<f64> {
        (self.average.cents() > 0).then(|| {
            ratio(
                self.this.cents() - self.average.cents(),
                self.average.cents(),
            )
        })
    }
}

/// Per category: the month of `anchor.start()` against last month and the 3-month
/// average before it, biggest change (in percent) first, new categories on top.
#[must_use]
pub fn category_trends(entries: &[Entry], anchor: &Period) -> Vec<CategoryTrend> {
    let months = months_ending(anchor, HISTORY_MONTHS);
    let index: BTreeMap<String, usize> = months
        .iter()
        .enumerate()
        .map(|(n, m)| (m.label(), n))
        .collect();
    let mut spend: BTreeMap<&str, Vec<i64>> = BTreeMap::new();
    for e in entries {
        let label = Period::containing(PeriodKind::Month, e.day(), Weekday::Monday).label();
        if let Some(&n) = index.get(&label)
            && e.spend_cents() != 0
        {
            spend
                .entry(e.category_name())
                .or_insert_with(|| vec![0; months.len()])[n] += e.spend_cents();
        }
    }
    let mut trends: Vec<CategoryTrend> = spend
        .into_iter()
        .filter(|(_, history)| history.iter().any(|&c| c != 0))
        .map(|(name, history)| {
            let n = history.len();
            let before = &history[n - 4..n - 1];
            let mean = ratio(before.iter().sum(), 3);
            CategoryTrend {
                name: name.to_owned(),
                this: Money::usd(history[n - 1]),
                last: Money::usd(history[n - 2]),
                average: Money::usd(round_cents(mean)),
                history,
            }
        })
        .collect();
    trends.sort_by(|a, b| match (a.delta(), b.delta()) {
        (None, None) => b
            .this
            .cents()
            .cmp(&a.this.cents())
            .then_with(|| a.name.cmp(&b.name)),
        (None, Some(_)) => std::cmp::Ordering::Less,
        (Some(_), None) => std::cmp::Ordering::Greater,
        (Some(x), Some(y)) => y
            .abs()
            .partial_cmp(&x.abs())
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.name.cmp(&b.name)),
    });
    trends
}

// --- fixed / variable / discretionary -----------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Bucket {
    Fixed,
    Variable,
    Discretionary,
}

impl Bucket {
    pub const ALL: [Self; 3] = [Self::Fixed, Self::Variable, Self::Discretionary];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Fixed => "fixed",
            Self::Variable => "variable",
            Self::Discretionary => "discretionary",
        }
    }

    /// Which bucket a category falls in; any category not listed is variable.
    #[must_use]
    pub fn of_category(name: &str) -> Self {
        match lower(name).as_str() {
            "housing" | "utilities" | "subscriptions" | "health" => Self::Fixed,
            "dining" | "entertainment" | "shopping" | "travel" => Self::Discretionary,
            _ => Self::Variable,
        }
    }
}

#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct SplitLine {
    pub bucket: Bucket,
    pub spend: Money,
    pub fraction: f64,
}

#[must_use]
pub fn spend_split(entries: &[Entry], period: &Period) -> Vec<SplitLine> {
    let mut totals = [0_i64; 3];
    for e in within(entries, period).filter(|e| e.spend_cents() != 0) {
        let bucket = Bucket::of_category(e.category_name());
        let slot = Bucket::ALL
            .iter()
            .position(|b| *b == bucket)
            .expect("listed");
        totals[slot] += e.spend_cents();
    }
    let whole: i64 = totals.iter().sum();
    Bucket::ALL
        .iter()
        .zip(totals)
        .map(|(&bucket, cents)| SplitLine {
            bucket,
            spend: Money::usd(cents),
            fraction: if whole > 0 { ratio(cents, whole) } else { 0.0 },
        })
        .collect()
}

// --- recurring charges --------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Cadence {
    Weekly,
    Biweekly,
    Monthly,
    Quarterly,
    Annual,
}

impl Cadence {
    /// In the order they are tried.
    const ALL: [Self; 5] = [
        Self::Weekly,
        Self::Biweekly,
        Self::Monthly,
        Self::Quarterly,
        Self::Annual,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Weekly => "weekly",
            Self::Biweekly => "biweekly",
            Self::Monthly => "monthly",
            Self::Quarterly => "quarterly",
            Self::Annual => "annual",
        }
    }

    /// Nominal days between charges.
    const fn days(self) -> i64 {
        match self {
            Self::Weekly => 7,
            Self::Biweekly => 14,
            Self::Monthly => 30,
            Self::Quarterly => 91,
            Self::Annual => 365,
        }
    }

    /// How far a gap may be from the nominal one and still count.
    const fn tolerance(self) -> i64 {
        match self {
            Self::Weekly => 1,
            Self::Biweekly => 2,
            Self::Monthly => 4,
            Self::Quarterly => 7,
            Self::Annual => 15,
        }
    }

    #[must_use]
    pub const fn per_year(self) -> i64 {
        match self {
            Self::Weekly => 52,
            Self::Biweekly => 26,
            Self::Monthly => 12,
            Self::Quarterly => 4,
            Self::Annual => 1,
        }
    }

    /// Months to step by (0: step by `days`).
    const fn months(self) -> i32 {
        match self {
            Self::Weekly | Self::Biweekly => 0,
            Self::Monthly => 1,
            Self::Quarterly => 3,
            Self::Annual => 12,
        }
    }
}

#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct Recurring {
    pub merchant: String,
    pub category: Option<String>,
    pub cadence: Cadence,
    /// The latest charge.
    pub amount: Money,
    pub previous: Money,
    pub last: Date,
    pub next: Date,
}

impl Recurring {
    #[must_use]
    pub fn annual(&self) -> Money {
        Money::usd(self.amount.cents() * self.cadence.per_year())
    }

    /// How much the latest charge is above the one before it, if it is.
    #[must_use]
    pub fn increase(&self) -> Option<Money> {
        (self.amount > self.previous).then(|| self.amount - self.previous)
    }

    #[must_use]
    pub fn advance(&self, day: Date) -> Date {
        advance(day, self.cadence.days(), self.cadence.months())
    }
}

fn regular(values: &[i64], nominal: i64, tolerance: i64) -> bool {
    let near = values
        .iter()
        .filter(|v| (**v - nominal).abs() <= tolerance)
        .count();
    #[allow(clippy::cast_precision_loss)]
    let needed = (REGULAR_SHARE * values.len() as f64).max(1.0);
    #[allow(clippy::cast_precision_loss)]
    {
        near as f64 >= needed
    }
}

/// Merchants charging on a steady cadence at a steady amount, biggest annual cost
/// first. Needs three charges (two for an annual one) and a charge recent enough that
/// the subscription looks alive.
#[must_use]
pub fn detect_recurring(entries: &[Entry], today: Date) -> Vec<Recurring> {
    let mut by_merchant: BTreeMap<String, Vec<&Entry>> = BTreeMap::new();
    for e in entries.iter().filter(|e| e.spend_cents() > 0) {
        by_merchant.entry(lower(e.merchant())).or_default().push(e);
    }
    let mut found = Vec::new();
    for group in by_merchant.values() {
        let mut per_day: BTreeMap<Date, i64> = BTreeMap::new();
        for e in group {
            *per_day.entry(e.day()).or_default() += e.spend_cents();
        }
        let days: Vec<Date> = per_day.keys().copied().collect();
        if days.len() < 2 {
            continue;
        }
        let gaps: Vec<i64> = days.windows(2).map(|w| days_between(w[0], w[1])).collect();
        let typical = median(&gaps);
        let amounts: Vec<i64> = days.iter().map(|d| per_day[d]).collect();
        let middle = median(&amounts);
        #[allow(clippy::cast_precision_loss)]
        let steady = amounts
            .iter()
            .filter(|&&a| (a as f64 - middle).abs() <= AMOUNT_TOLERANCE * middle)
            .count();
        #[allow(clippy::cast_precision_loss)]
        let needed = (REGULAR_SHARE * amounts.len() as f64).max(2.0);
        #[allow(clippy::cast_precision_loss)]
        if (steady as f64) < needed {
            continue;
        }
        for cadence in Cadence::ALL {
            #[allow(clippy::cast_precision_loss)]
            let off = (typical - cadence.days() as f64).abs() > cadence.tolerance() as f64;
            if off || !regular(&gaps, cadence.days(), cadence.tolerance()) {
                continue;
            }
            let wanted = if cadence == Cadence::Annual { 2 } else { 3 };
            if days.len() < wanted {
                break;
            }
            #[allow(clippy::cast_precision_loss)]
            let stopped =
                days_between(days[days.len() - 1], today) as f64 > cadence.days() as f64 * 1.5;
            if stopped {
                break;
            }
            // The first of the latest day's entries, as Python's `max` picks.
            let latest = group
                .iter()
                .copied()
                .reduce(|a, b| if b.day() > a.day() { b } else { a })
                .expect("group is not empty");
            let last = days[days.len() - 1];
            found.push(Recurring {
                merchant: latest.merchant().to_owned(),
                category: latest.category.clone(),
                cadence,
                amount: Money::usd(amounts[amounts.len() - 1]),
                previous: Money::usd(amounts[amounts.len() - 2]),
                last,
                next: advance(last, cadence.days(), cadence.months()),
            });
            break;
        }
    }
    found.sort_by(|a, b| {
        b.annual()
            .cents()
            .cmp(&a.annual().cents())
            .then_with(|| lower(&a.merchant).cmp(&lower(&b.merchant)))
    });
    found
}

// --- anomalies ----------------------------------------------------------------------

#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct Anomaly {
    pub entry: Entry,
    pub spend: Money,
    /// The median size of the category's earlier transactions.
    pub typical: Option<Money>,
    pub ratio: Option<f64>,
    pub first_time: bool,
}

impl Anomaly {
    #[must_use]
    pub fn flagged(&self) -> bool {
        self.first_time || self.ratio.unwrap_or(0.0) >= ANOMALY_RATIO
    }

    /// Why it is flagged, such as `3.5x typical, first-time merchant`.
    #[must_use]
    pub fn flag(&self) -> String {
        let mut parts = Vec::new();
        if let Some(r) = self.ratio
            && r >= ANOMALY_RATIO
        {
            parts.push(format!("{r:.1}x typical"));
        }
        if self.first_time {
            parts.push("first-time merchant".to_owned());
        }
        parts.join(", ")
    }
}

/// The period's largest purchases, plus any smaller one that is out of character,
/// biggest first. A purchase is out of character at 2.5x its category's median
/// earlier purchase (three needed), or at $100 from a merchant not seen before.
#[must_use]
pub fn anomalies(entries: &[Entry], period: &Period) -> Vec<Anomaly> {
    let earlier: Vec<&Entry> = entries
        .iter()
        .filter(|e| e.day() < period.start() && e.spend_cents() > 0)
        .collect();
    let mut sizes: BTreeMap<&str, Vec<i64>> = BTreeMap::new();
    for e in &earlier {
        sizes
            .entry(e.category_name())
            .or_default()
            .push(e.spend_cents());
    }
    let seen: BTreeSet<String> = entries
        .iter()
        .filter(|e| e.day() < period.start())
        .map(|e| lower(e.merchant()))
        .collect();
    let mut rows: Vec<Anomaly> = within(entries, period)
        .filter(|e| e.spend_cents() > 0)
        .map(|e| {
            let history = sizes.get(e.category_name()).map_or(&[][..], Vec::as_slice);
            let typical = (history.len() >= 3).then(|| Money::usd(round_cents(median(history))));
            let ratio = typical
                .filter(|t| t.cents() > 0)
                .map(|t| ratio(e.spend_cents(), t.cents()));
            let first_time = !earlier.is_empty()
                && !seen.contains(&lower(e.merchant()))
                && e.spend_cents() >= FIRST_TIME_MIN;
            Anomaly {
                entry: e.clone(),
                spend: e.txn.spend(),
                typical,
                ratio,
                first_time,
            }
        })
        .collect();
    rows.sort_by(|a, b| {
        b.spend
            .cents()
            .cmp(&a.spend.cents())
            .then_with(|| a.entry.day().cmp(&b.entry.day()))
            .then_with(|| a.entry.merchant().cmp(b.entry.merchant()))
    });
    rows.into_iter()
        .enumerate()
        .filter(|(i, a)| *i < TOP_TRANSACTIONS || a.flagged())
        .map(|(_, a)| a)
        .take(TOP_TRANSACTIONS * 2)
        .collect()
}

// --- calendar patterns --------------------------------------------------------------

/// Spend in cents for Monday to Sunday.
#[must_use]
pub fn weekday_spend(entries: &[Entry], period: &Period) -> [i64; 7] {
    let mut totals = [0; 7];
    for e in within(entries, period) {
        let slot = usize::try_from(e.day().weekday().to_monday_zero_offset()).expect("0 to 6");
        totals[slot] += e.spend_cents();
    }
    totals
}

/// Spend in cents for day 1 to day 31 of the month.
#[must_use]
pub fn month_day_spend(entries: &[Entry], period: &Period) -> [i64; 31] {
    let mut totals = [0; 31];
    for e in within(entries, period) {
        let slot = usize::try_from(e.day().day() - 1).expect("1 to 31");
        totals[slot] += e.spend_cents();
    }
    totals
}

// --- merchants ----------------------------------------------------------------------

#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct MerchantStat {
    pub merchant: String,
    pub spend: Money,
    pub count: u64,
    /// Spend at the merchant in the period before.
    pub previous: Money,
}

impl MerchantStat {
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn average(&self) -> Money {
        if self.count == 0 {
            Money::usd(0)
        } else {
            Money::usd(round_cents(self.spend.cents() as f64 / self.count as f64))
        }
    }

    #[must_use]
    pub fn change(&self) -> Option<f64> {
        (self.previous.cents() > 0).then(|| {
            ratio(
                self.spend.cents() - self.previous.cents(),
                self.previous.cents(),
            )
        })
    }
}

#[must_use]
pub fn merchant_stats(entries: &[Entry], period: &Period, limit: usize) -> Vec<MerchantStat> {
    let before = period.previous();
    let mut spend: BTreeMap<String, i64> = BTreeMap::new();
    let mut count: BTreeMap<String, u64> = BTreeMap::new();
    let mut names: BTreeMap<String, String> = BTreeMap::new();
    let mut prior: BTreeMap<String, i64> = BTreeMap::new();
    for e in entries.iter().filter(|e| e.spend_cents() > 0) {
        let key = lower(e.merchant());
        if period.contains(e.day()) {
            *spend.entry(key.clone()).or_default() += e.spend_cents();
            *count.entry(key.clone()).or_default() += 1;
            names.insert(key, e.merchant().to_owned());
        } else if before.contains(e.day()) {
            *prior.entry(key).or_default() += e.spend_cents();
        }
    }
    let mut ranked: Vec<&String> = spend.keys().collect();
    ranked.sort_by(|a, b| {
        spend[*b]
            .cmp(&spend[*a])
            .then_with(|| names[*a].cmp(&names[*b]))
    });
    ranked
        .into_iter()
        .take(limit)
        .map(|k| MerchantStat {
            merchant: names[k].clone(),
            spend: Money::usd(spend[k]),
            count: count[k],
            previous: Money::usd(prior.get(k).copied().unwrap_or(0)),
        })
        .collect()
}

// --- projection ---------------------------------------------------------------------

#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct Projection {
    pub spent: Money,
    /// Recurring charges still expected before the period ends.
    pub upcoming: Money,
    /// Recent non-recurring spend per day.
    pub daily_rate: Money,
    pub days_left: i64,
    pub budget: Option<Money>,
}

impl Projection {
    #[must_use]
    pub fn total(&self) -> Money {
        Money::usd(
            self.spent.cents() + self.upcoming.cents() + self.daily_rate.cents() * self.days_left,
        )
    }
}

/// The period's end-of-period spend, or `None` when `today` is not in the period.
#[must_use]
pub fn project(
    entries: &[Entry],
    period: &Period,
    today: Date,
    recurring: &[Recurring],
    budget: Option<Money>,
) -> Option<Projection> {
    if !period.contains(today) {
        return None;
    }
    let spent = spend_total(entries, period);
    let days_left = days_between(today, period.end()) - 1;
    let mut upcoming = 0;
    for r in recurring {
        let mut due = r.next;
        while due < period.end() {
            if due > today {
                upcoming += r.amount.cents();
            }
            due = r.advance(due);
        }
    }
    let names: BTreeSet<String> = recurring.iter().map(|r| lower(&r.merchant)).collect();
    let window_start = period.start().max(
        today
            .checked_sub((RECENT_DAYS - 1).days())
            .expect("date in range"),
    );
    let window_days = days_between(window_start, today) + 1;
    let recent: i64 = entries
        .iter()
        .filter(|e| window_start <= e.day() && e.day() <= today)
        .filter(|e| !names.contains(&lower(e.merchant())))
        .map(Entry::spend_cents)
        .sum();
    Some(Projection {
        spent,
        upcoming: Money::usd(upcoming),
        daily_rate: Money::usd(round_cents(ratio(recent, window_days))),
        days_left,
        budget,
    })
}

// --- year over year -----------------------------------------------------------------

#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct YearOverYear {
    pub label: String,
    pub current: Money,
    pub previous: Money,
    pub ytd_current: Money,
    pub ytd_previous: Money,
}

impl YearOverYear {
    #[must_use]
    pub fn change(now: Money, then: Money) -> Option<f64> {
        (then.cents() > 0).then(|| ratio(now.cents() - then.cents(), then.cents()))
    }
}

/// The period and the year to date against a year earlier; `None` until the data
/// reaches back that far.
#[must_use]
pub fn year_over_year(entries: &[Entry], period: &Period, today: Date) -> Option<YearOverYear> {
    let oldest = entries.iter().map(Entry::day).min()?;
    let ago = if period.kind() == PeriodKind::Week {
        Period::new(
            period.kind(),
            period
                .start()
                .checked_sub(364.days())
                .expect("date in range"),
            period.end().checked_sub(364.days()).expect("date in range"),
        )
    } else {
        Period::new(
            period.kind(),
            years_ago(period.start()),
            years_ago(period.end()),
        )
    }
    .expect("a period shifted by a year is not empty");
    if oldest >= ago.end() {
        return None;
    }
    let as_of = today.min(period.end().yesterday().expect("date in range"));
    let year_start = as_of.first_of_year();
    let day_after = |d: Date| d.tomorrow().expect("date in range");
    let this_ytd = Period::new(PeriodKind::Year, year_start, day_after(as_of))
        .expect("the year to date is not empty");
    let last_ytd = Period::new(
        PeriodKind::Year,
        years_ago(year_start),
        day_after(years_ago(as_of)),
    )
    .expect("the year to date is not empty");
    Some(YearOverYear {
        label: ago.label(),
        current: spend_total(entries, period),
        previous: spend_total(entries, &ago),
        ytd_current: spend_total(entries, &this_ytd),
        ytd_previous: spend_total(entries, &last_ytd),
    })
}

// --- net worth ----------------------------------------------------------------------

/// What the account adds to net worth: its balance for an asset (the available
/// balance if the bank reports no current one), minus what is owed for a credit or
/// loan account. `None` when the bank reported nothing usable, or not in USD.
#[must_use]
pub fn worth(account_type: &str, snapshot: &BalanceSnapshot) -> Option<Money> {
    if snapshot.currency() != super::Currency::USD {
        return None;
    }
    if is_liability(account_type) {
        snapshot.current.map(|c| -c)
    } else {
        snapshot.current.or(snapshot.available)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize)]
pub struct NetWorth {
    pub assets: Money,
    /// What is owed, as a positive amount.
    pub liabilities: Money,
}

impl NetWorth {
    #[must_use]
    pub fn net(&self) -> Money {
        self.assets - self.liabilities
    }
}

/// Assets minus liabilities over `(account type, newest snapshot)` pairs.
pub fn net_worth<'a>(
    balances: impl IntoIterator<Item = (&'a str, &'a BalanceSnapshot)>,
) -> NetWorth {
    let (mut assets, mut liabilities) = (0, 0);
    for (account_type, snapshot) in balances {
        let Some(value) = worth(account_type, snapshot) else {
            continue;
        };
        if is_liability(account_type) {
            liabilities -= value.cents();
        } else {
            assets += value.cents();
        }
    }
    NetWorth {
        assets: Money::usd(assets),
        liabilities: Money::usd(liabilities),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize)]
pub struct NetWorthPoint {
    pub day: Date,
    pub worth: NetWorth,
}

/// Net worth at the end of each day that has a snapshot (UTC days): every account
/// counts at its newest snapshot so far, so a day on which only one account was read
/// still includes the others. Accounts not in `accounts` are left out.
#[must_use]
pub fn net_worth_series(accounts: &[Account], history: &[BalanceSnapshot]) -> Vec<NetWorthPoint> {
    let types: BTreeMap<&str, &str> = accounts
        .iter()
        .map(|a| (a.account_id.as_str(), a.kind.as_str()))
        .collect();
    let mut by_day: BTreeMap<Date, Vec<&BalanceSnapshot>> = BTreeMap::new();
    for snap in history
        .iter()
        .filter(|s| types.contains_key(s.account_id.as_str()))
    {
        let day = snap.taken_at.to_zoned_datetime(TimeZone::UTC).date();
        by_day.entry(day).or_default().push(snap);
    }
    let mut newest: BTreeMap<&str, &BalanceSnapshot> = BTreeMap::new();
    by_day
        .into_iter()
        .map(|(day, mut snaps)| {
            snaps.sort_by_key(|s| s.taken_at);
            for snap in snaps {
                newest.insert(snap.account_id.as_str(), snap);
            }
            NetWorthPoint {
                day,
                worth: net_worth(newest.iter().map(|(id, s)| (types[id], *s))),
            }
        })
        .collect()
}

// --- everything ---------------------------------------------------------------------

#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct Insights {
    pub period: Period,
    pub today: Date,
    pub spent: Money,
    pub income: Money,
    pub savings_rate: Option<f64>,
    /// Caps minus spend across budgeted categories; `None` without budgets.
    pub budget_remaining: Option<Money>,
    pub pace: Vec<PaceLine>,
    pub projection: Option<Projection>,
    pub months: Vec<CashFlow>,
    pub cumulative: Vec<Money>,
    pub trends: Vec<CategoryTrend>,
    pub split: Vec<SplitLine>,
    pub year_over_year: Option<YearOverYear>,
    pub recurring: Vec<Recurring>,
    pub anomalies: Vec<Anomaly>,
    pub weekday: [i64; 7],
    pub month_day: [i64; 31],
    pub merchants: Vec<MerchantStat>,
    pub trend_anchor: Period,
}

/// The month the trend panels end on: the month of the period's last day, but no
/// later than the current month.
#[must_use]
pub fn trend_anchor(period: &Period, today: Date) -> Period {
    let last = today.min(period.end().yesterday().expect("date in range"));
    Period::containing(PeriodKind::Month, last.max(period.start()), Weekday::Monday)
}

/// The first day the insights read: two years of months before the period.
#[must_use]
pub fn history_start(period: &Period, today: Date) -> Date {
    #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
    let back = -(12 + TREND_MONTHS as i32);
    add_months(trend_anchor(period, today).start(), back)
}

#[must_use]
pub fn build_insights(
    entries: &[Entry],
    statuses: &[BudgetStatus],
    period: &Period,
    today: Date,
) -> Insights {
    let spent = spend_total(entries, period);
    let income = income_total(entries, period);
    let anchor = trend_anchor(period, today);
    let months = months_ending(&anchor, TREND_MONTHS);
    let flows = cashflow(entries, &months);
    let recurring = detect_recurring(entries, today);
    let caps = (!statuses.is_empty()).then(|| {
        Money::sum(
            statuses.iter().filter_map(|s| s.budget.cap),
            super::Currency::USD,
        )
    });
    let remaining =
        caps.map(|c| c - Money::sum(statuses.iter().map(|s| s.spent), super::Currency::USD));
    Insights {
        period: *period,
        today,
        spent,
        income,
        savings_rate: savings_rate(income, spent),
        budget_remaining: remaining,
        pace: pace(statuses, period, today),
        projection: project(entries, period, today, &recurring, caps),
        cumulative: running_net(&flows),
        months: flows,
        trends: category_trends(entries, &anchor),
        split: spend_split(entries, period),
        year_over_year: year_over_year(entries, period, today),
        recurring,
        anomalies: anomalies(entries, period),
        weekday: weekday_spend(entries, period),
        month_day: month_day_spend(entries, period),
        merchants: merchant_stats(entries, period, TOP_MERCHANTS),
        trend_anchor: anchor,
    }
}
