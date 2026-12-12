//! The data behind a periodic report: totals, categories, budgets, merchants, and
//! what needs the user.
//!
//! This module decides what a report says; rendering it (email, terminal) is
//! elsewhere.

use std::collections::{BTreeMap, HashMap};

use jiff::ToSpan;
use jiff::civil::{Date, Weekday};

use crate::domain::categories::budget_categories_by_transaction_category;
use crate::domain::classify::review_queue;
use crate::domain::{ItemStatus, Money, Period, PeriodKind, Transaction, UNCLASSIFIED};
use crate::error::Result;
use crate::storage::{TransactionFilter, Tx};

/// Report names, as typed on the command line, and the period each one covers.
pub const REPORT_KINDS: [(&str, PeriodKind); 5] = [
    ("daily", PeriodKind::Day),
    ("weekly", PeriodKind::Week),
    ("monthly", PeriodKind::Month),
    ("quarterly", PeriodKind::Quarter),
    ("annual", PeriodKind::Year),
];

/// Doesn't count toward spend, but its deposits are what the report calls money in.
pub const INCOME_CATEGORY: &str = "income";
pub const TOP_MERCHANTS: usize = 5;
pub const LARGEST_TRANSACTIONS: usize = 5;

#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct BudgetLine {
    pub cap: Money,
    pub spent: Money,
    pub remaining: Money,
    pub fraction: f64,
}

#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct CategoryLine {
    pub name: String,
    pub spend: Money,
    pub count: u64,
    pub budget: Option<BudgetLine>,
}

#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct MerchantLine {
    pub name: String,
    pub spend: Money,
    pub count: u64,
}

#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct TransactionLine {
    pub date: Date,
    pub name: String,
    pub account: String,
    pub category: String,
    pub spend: Money,
}

#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct ReportData {
    /// The report's kind, as in [`REPORT_KINDS`].
    pub name: &'static str,
    pub period: Period,
    /// Deposits and refunds, gross; transfers and card payments are left out.
    pub money_in: Money,
    /// Purchases as a positive number, gross; transfers and card payments left out.
    pub money_out: Money,
    /// Net spend: the sum of the category lines with spend, so refunds reduce it.
    pub spend: Money,
    pub previous_spend: Money,
    /// Categories with spend, largest first, then budgeted ones without spend.
    pub categories: Vec<CategoryLine>,
    pub merchants: Vec<MerchantLine>,
    pub largest: Vec<TransactionLine>,
    /// What the budget lines cover: the report's period, or for a daily or weekly
    /// report the month the period ends in (month to date). None without budgets.
    pub budget_period: Option<Period>,
    pub review_count: usize,
    /// Items that need the user, as `Bank: login_required`.
    pub attention: Vec<String>,
}

impl ReportData {
    #[must_use]
    pub fn spend_change(&self) -> Money {
        self.spend - self.previous_spend
    }

    #[must_use]
    pub fn title(&self) -> String {
        format!("Goldman {} report: {}", self.name, self.period.label())
    }
}

/// The period of `kind` that ended just before `today`: yesterday, last full week,
/// last month, last quarter, or last year.
#[must_use]
pub fn due_report(kind: PeriodKind, today: Date, week_start: Weekday) -> Period {
    Period::containing(kind, today, week_start).previous()
}

fn kind_name(kind: PeriodKind) -> &'static str {
    REPORT_KINDS
        .iter()
        .find(|(_, k)| *k == kind)
        .map(|(name, _)| *name)
        .expect("every period kind has a report")
}

fn month_of(day: Date) -> Period {
    Period::containing(PeriodKind::Month, day, Weekday::Monday)
}

/// The calendar months a budget roll-up for `period` covers.
fn months_of(period: &Period) -> Vec<Period> {
    if matches!(period.kind(), PeriodKind::Day | PeriodKind::Week) {
        return vec![month_of(period.end() - 1.day())];
    }
    let mut months = Vec::new();
    let mut day = period.start();
    while day < period.end() {
        let month = month_of(day);
        months.push(month);
        day = month.end();
    }
    months
}

/// Monthly budgets rolled up over the report's months: caps and spend add up.
fn budget_lines(
    tx: &impl Tx,
    period: &Period,
) -> Result<(Option<Period>, BTreeMap<i64, BudgetLine>)> {
    let months = months_of(period);
    let mut totals: BTreeMap<i64, (Money, Money)> = BTreeMap::new();
    for month in &months {
        for status in tx.budget_status(month)? {
            let cap = status.budget.cap.expect("a budget in effect has a cap");
            let (c, s) = totals
                .entry(status.category.id)
                .or_insert((Money::zero(cap.currency()), Money::zero(cap.currency())));
            *c = *c + cap;
            *s = *s + status.spent;
        }
    }
    if totals.is_empty() {
        return Ok((None, BTreeMap::new()));
    }
    #[allow(clippy::cast_precision_loss)]
    let lines = totals
        .into_iter()
        .map(|(id, (cap, spent))| {
            let fraction = if cap.cents() == 0 {
                0.0
            } else {
                spent.cents() as f64 / cap.cents() as f64
            };
            let line = BudgetLine {
                cap,
                spent,
                remaining: cap - spent,
                fraction,
            };
            (id, line)
        })
        .collect();
    let budget_period = if months.len() == 1 {
        months[0]
    } else {
        *period
    };
    Ok((Some(budget_period), lines))
}

/// Adds up cents as US dollars, the one currency the analytics report in.
fn dollars(cents: impl IntoIterator<Item = i64>) -> Money {
    Money::usd(cents.into_iter().sum())
}

/// Everything a report of `period` shows.
pub fn build_report(tx: &impl Tx, period: Period) -> Result<ReportData> {
    let category_spend = tx.spend_by_category(&period)?;
    let previous = tx.spend_by_category(&period.previous())?;
    let (budget_period, mut budgets) = budget_lines(tx, &period)?;

    let mut categories: Vec<CategoryLine> = category_spend
        .iter()
        .map(|c| CategoryLine {
            name: c.name.clone(),
            spend: c.spend,
            count: c.count,
            budget: c.category_id.and_then(|id| budgets.remove(&id)),
        })
        .collect();
    // A budgeted category with no spend still shows, so "$0 of $400" is visible. The
    // categories list is by name, so these come in name order.
    for category in tx.categories(false)? {
        if let Some(line) = budgets.remove(&category.id) {
            categories.push(CategoryLine {
                name: category.name,
                spend: Money::usd(0),
                count: 0,
                budget: Some(line),
            });
        }
    }

    let budget_of = budget_categories_by_transaction_category(tx)?;
    let accounts: HashMap<_, _> = tx
        .accounts(None, true)?
        .into_iter()
        .map(|a| (a.account_id, a.name))
        .collect();
    let transactions = tx.transactions(&TransactionFilter {
        since: Some(period.start()),
        until: Some(period.end()),
        ..TransactionFilter::default()
    })?;
    let mut counted: Vec<(&Transaction, &str)> = Vec::new();
    let mut money_in = Vec::new();
    for t in &transactions {
        let budget = tx
            .current_classification(&t.transaction_id)?
            .and_then(|c| c.transaction_category_id)
            .and_then(|id| budget_of.get(&id));
        let counts = budget.is_none_or(|b| b.counts_toward_spend);
        if counts {
            counted.push((t, budget.map_or(UNCLASSIFIED, |b| b.name.as_str())));
        }
        let is_income = budget.is_some_and(|b| b.name.to_lowercase() == INCOME_CATEGORY);
        if t.amount.cents() > 0 && (counts || is_income) {
            money_in.push(t.amount.cents());
        }
    }
    let review_count = review_queue(tx)?.len();
    let attention = tx
        .items()?
        .into_iter()
        .filter(|i| !matches!(i.status, ItemStatus::Ok | ItemStatus::Removed))
        .map(|i| {
            let name = i.institution_name.unwrap_or(i.item_id);
            format!("{name}: {}", i.status)
        })
        .collect();

    let outflows: Vec<_> = counted
        .iter()
        .filter(|(t, _)| t.spend().cents() > 0)
        .copied()
        .collect();
    Ok(ReportData {
        name: kind_name(period.kind()),
        period,
        money_in: dollars(money_in),
        money_out: dollars(outflows.iter().map(|(t, _)| t.spend().cents())),
        spend: dollars(category_spend.iter().map(|c| c.spend.cents())),
        previous_spend: dollars(previous.iter().map(|c| c.spend.cents())),
        categories,
        merchants: top_merchants(counted.iter().map(|(t, _)| *t)),
        largest: largest(outflows, &accounts),
        budget_period,
        review_count,
        attention,
    })
}

fn top_merchants<'a>(transactions: impl Iterator<Item = &'a Transaction>) -> Vec<MerchantLine> {
    let mut totals: HashMap<&str, (i64, u64)> = HashMap::new();
    for t in transactions {
        let (cents, count) = totals.entry(t.merchant_or_name()).or_default();
        *cents += t.spend().cents();
        *count += 1;
    }
    let mut lines: Vec<_> = totals
        .into_iter()
        .filter(|(_, (cents, _))| *cents > 0)
        .map(|(name, (cents, count))| MerchantLine {
            name: name.to_owned(),
            spend: Money::usd(cents),
            count,
        })
        .collect();
    lines.sort_by_cached_key(|m| (std::cmp::Reverse(m.spend.cents()), m.name.to_lowercase()));
    lines.truncate(TOP_MERCHANTS);
    lines
}

fn largest(
    mut outflows: Vec<(&Transaction, &str)>,
    accounts: &HashMap<String, String>,
) -> Vec<TransactionLine> {
    outflows.sort_by(|(a, _), (b, _)| {
        (b.spend().cents(), &a.transaction_id).cmp(&(a.spend().cents(), &b.transaction_id))
    });
    outflows
        .into_iter()
        .take(LARGEST_TRANSACTIONS)
        .map(|(t, category)| TransactionLine {
            date: t.period_date(),
            name: t.merchant_or_name().to_owned(),
            account: accounts
                .get(&t.account_id)
                .cloned()
                .unwrap_or_else(|| t.account_id.clone()),
            category: category.to_owned(),
            spend: t.spend(),
        })
        .collect()
}
