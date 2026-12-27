//! A month's plan: what comes in, how it is allocated to budgets, and where it went.
//!
//! Every dollar of a month's income goes to some budget. Spending less than a budget is
//! fine and spending more is not, except for contributions (savings, donations), whose
//! budget is a target to reach. [`BudgetStatus::standing`] is that judgement;
//! [`month_plan`] is everything the Budgets view shows.
//!
//! Income is estimated by [`upcoming_income`] from what came in before: money that has
//! arrived every one or two weeks or every month is expected to keep arriving, so a month
//! with three paydays is expected to bring in three paychecks.

use std::collections::{BTreeMap, HashSet};

use jiff::ToSpan;
use jiff::civil::Date;

use super::insights::{Entry, entries, income_total};
use super::{BudgetStatus, CategorySpend, Currency, Money, Period};
use crate::error::Result;
use crate::storage::Tx;

/// The share of a cap from which a budget is close to it.
pub const NEAR: f64 = 0.8;
/// How far back to look for regular income.
const HISTORY_DAYS: i32 = 200;
/// How late income may be and still be expected.
const LATE_DAYS: i32 = 5;
/// How far a gap between two arrivals may be from the usual one.
const SLACK_DAYS: i32 = 3;

/// How a budget is doing.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    /// Within the cap, or exactly at it.
    Ok,
    /// Within the cap but close to it, with the period still running.
    Near,
    /// Past the cap.
    Over,
    /// A contribution under its target.
    Short,
    /// A contribution at its target or past it.
    Met,
}

impl BudgetStatus {
    /// How the budget is doing; `running` when its period isn't over.
    #[must_use]
    pub fn standing(&self, running: bool) -> Standing {
        let left = self.remaining.cents();
        if self.category.is_contribution {
            if left > 0 {
                Standing::Short
            } else {
                Standing::Met
            }
        } else if left < 0 {
            Standing::Over
        } else if running && left > 0 && self.fraction >= NEAR {
            Standing::Near
        } else {
            Standing::Ok
        }
    }
}

/// Income expected on `date`.
#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct UpcomingIncome {
    pub name: String,
    pub date: Date,
    pub amount: Money,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Cadence {
    Days(i32),
    Monthly,
}

/// How often dates (sorted, at least three) recur, if they do.
fn cadence(dates: &[Date]) -> Option<Cadence> {
    let gaps: Vec<i32> = dates.windows(2).map(|w| (w[1] - w[0]).get_days()).collect();
    if gaps.len() < 2 {
        return None;
    }
    let mut sorted = gaps.clone();
    sorted.sort_unstable();
    let (cadence, usual) = match sorted[sorted.len() / 2] {
        6..=8 => (Cadence::Days(7), 7),
        13..=15 => (Cadence::Days(14), 14),
        27..=32 => (Cadence::Monthly, 30),
        _ => return None,
    };
    let regular = gaps
        .iter()
        .filter(|g| (**g - usual).abs() <= SLACK_DAYS)
        .count();
    (regular * 3 >= gaps.len() * 2).then_some(cadence)
}

/// The arrivals expected after the last of `dates` and before `until`.
fn next_dates(cadence: Cadence, dates: &[Date], until: Date) -> Vec<Date> {
    let last = *dates.last().expect("a cadence has dates");
    let mut next = Vec::new();
    match cadence {
        Cadence::Days(step) => {
            // A paycheck posted a day late doesn't move the ones after it: keep to the
            // weekday most of them had.
            let phase = |d: Date| (d - Date::constant(2000, 1, 1)).get_days().rem_euclid(step);
            let mut counts: BTreeMap<i32, usize> = BTreeMap::new();
            for d in dates {
                *counts.entry(phase(*d)).or_default() += 1;
            }
            let usual = dates
                .iter()
                .map(|d| phase(*d))
                .max_by_key(|p| counts[p])
                .expect("a cadence has dates");
            let mut day = last + (step / 2).days();
            while phase(day) != usual {
                day += 1.day();
            }
            while day < until {
                next.push(day);
                day += step.days();
            }
        }
        Cadence::Monthly => {
            for n in 1.. {
                let day = last + n.months(); // clamped to the month's last day
                if day >= until {
                    break;
                }
                next.push(day);
            }
        }
    }
    next
}

/// Income still to come in `period`, by date, from the regular income in `history`. A
/// paycheck is expected to be what the last one was; monthly income such as interest,
/// the average of the last three. Irregular income, and income that stopped, isn't
/// expected.
#[must_use]
pub fn upcoming_income(history: &[Entry], period: &Period, today: Date) -> Vec<UpcomingIncome> {
    let mut streams: BTreeMap<(&str, String), BTreeMap<Date, i64>> = BTreeMap::new();
    for e in history.iter().filter(|e| e.income_cents() > 0) {
        let name = e.merchant().to_lowercase();
        *streams
            .entry((&e.txn.account_id, name))
            .or_default()
            .entry(e.day())
            .or_default() += e.income_cents();
    }
    let names: BTreeMap<String, &str> = history
        .iter()
        .map(|e| (e.merchant().to_lowercase(), e.merchant()))
        .collect();
    let earliest = today - LATE_DAYS.days();
    let mut upcoming = Vec::new();
    for ((_, key), arrivals) in &streams {
        let dates: Vec<Date> = arrivals.keys().copied().collect();
        let Some(cadence) = cadence(&dates) else {
            continue;
        };
        let expected = next_dates(cadence, &dates, period.end().max(today));
        // The first one missed by more than a few days: this income has stopped.
        if expected.first().is_some_and(|d| *d < earliest) {
            continue;
        }
        let take = if cadence == Cadence::Monthly { 3 } else { 1 };
        let recent: Vec<i64> = arrivals.values().rev().take(take).copied().collect();
        let count = i64::try_from(recent.len()).expect("a few");
        let amount = Money::usd(recent.iter().sum::<i64>() / count);
        upcoming.extend(
            expected
                .into_iter()
                .filter(|d| period.contains(*d))
                .map(|date| UpcomingIncome {
                    name: names[key].to_owned(),
                    date,
                    amount,
                }),
        );
    }
    upcoming.sort_by(|a, b| (a.date, &a.name).cmp(&(b.date, &b.name)));
    upcoming
}

/// A budget and how it is doing.
#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct PlanLine {
    #[serde(flatten)]
    pub status: BudgetStatus,
    pub standing: Standing,
}

#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct MonthPlan {
    pub period: Period,
    /// Income that has arrived.
    pub income: Money,
    /// That and `upcoming`: what the month should bring in.
    pub expected_income: Money,
    pub upcoming: Vec<UpcomingIncome>,
    /// The caps and the contribution targets, added up.
    pub allocated: Money,
    /// Expected income with no budget to go to (negative: more was budgeted than
    /// should come in).
    pub unallocated: Money,
    /// Spending outside contributions, with or without a budget.
    pub spent: Money,
    /// The caps outside contributions.
    pub spending_cap: Money,
    pub contributed: Money,
    pub contribution_target: Money,
    /// Expected income less everything spent and contributed.
    pub left: Money,
    pub budgets: Vec<PlanLine>,
    /// Spending in categories with no monthly budget, or with no category yet.
    pub unbudgeted: Vec<CategorySpend>,
}

/// The plan of the calendar month `period`, as of `today`.
pub fn month_plan(tx: &impl Tx, period: Period, today: Date) -> Result<MonthPlan> {
    let statuses = tx.budget_status(&period)?;
    let by_category = tx.spend_by_category(&period)?;
    let since = today.min(period.start()) - HISTORY_DAYS.days();
    let until = period.end().max(today.tomorrow().expect("date in range"));
    let history = entries(tx, since, until)?;

    let income = income_total(&history, &period);
    let upcoming = upcoming_income(&history, &period, today);
    let expected_income = income + Money::sum(upcoming.iter().map(|u| u.amount), Currency::USD);

    let contributions: HashSet<i64> = tx
        .categories(true)?
        .into_iter()
        .filter(|c| c.is_contribution)
        .map(|c| c.id)
        .collect();
    let is_contribution = |id: Option<i64>| id.is_some_and(|id| contributions.contains(&id));
    let total = |wanted: bool| {
        Money::sum(
            by_category
                .iter()
                .filter(|c| is_contribution(c.category_id) == wanted)
                .map(|c| c.spend),
            Currency::USD,
        )
    };
    let caps = |wanted: bool| {
        Money::sum(
            statuses
                .iter()
                .filter(|s| s.category.is_contribution == wanted)
                .filter_map(|s| s.budget.cap),
            Currency::USD,
        )
    };
    let (spent, contributed) = (total(false), total(true));
    let (spending_cap, contribution_target) = (caps(false), caps(true));
    let allocated = spending_cap + contribution_target;
    let budgeted: HashSet<i64> = statuses.iter().map(|s| s.category.id).collect();
    let running = today < period.end();
    Ok(MonthPlan {
        period,
        income,
        expected_income,
        upcoming,
        allocated,
        unallocated: expected_income - allocated,
        spent,
        spending_cap,
        contributed,
        contribution_target,
        left: expected_income - spent - contributed,
        unbudgeted: by_category
            .into_iter()
            .filter(|c| c.spend.cents() != 0)
            .filter(|c| c.category_id.is_none_or(|id| !budgeted.contains(&id)))
            .collect(),
        budgets: statuses
            .into_iter()
            .map(|status| PlanLine {
                standing: status.standing(running),
                status,
            })
            .collect(),
    })
}
