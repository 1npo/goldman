//! A month's plan: what comes in, how it is allocated to budgets, and where it went.
//!
//! Every dollar of a month's income goes to some budget. Spending less than a budget is
//! fine and spending more is not, except for contributions (savings, donations), whose
//! budget is a target to reach. [`BudgetStatus::standing`] is that judgement;
//! [`month_plan`] is everything the Budgets view shows.
//!
//! Income is estimated by [`upcoming_income`] from what came in before: money that has
//! arrived every one or two weeks or every month is expected to keep arriving, so a month
//! with three paydays is expected to bring in three paychecks. A paycheck counts on its
//! payday ([`super::paydays`]), not on the day it was deposited.
//!
//! Interest on what was put away is a contribution, not income: it counts toward the
//! contribution target, so the paychecks need to cover only the rest of it.

use std::collections::{BTreeMap, HashSet};

use jiff::ToSpan;
use jiff::civil::Date;

use super::insights::{Entry, entries, income_total};
use super::paydays::{
    LATE_DAYS as LATE_PAY_DAYS, MAX_EARLY_SPAN, Paydays, Stream, count_on_paydays, stream,
};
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
pub(super) enum Cadence {
    Days(i32),
    Monthly,
}

/// How often dates (sorted, at least three) recur, if they do.
pub(super) fn cadence(dates: &[Date]) -> Option<Cadence> {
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
    upcoming_of(history, Entry::income_cents, period, today)
        .into_iter()
        .map(|(_, u)| u)
        .collect()
}

/// What is still to come in `period` of the regular arrivals that `cents` counts, each
/// with the stream it belongs to.
fn upcoming_of(
    history: &[Entry],
    cents: fn(&Entry) -> i64,
    period: &Period,
    today: Date,
) -> Vec<(Stream, UpcomingIncome)> {
    let mut streams: BTreeMap<Stream, BTreeMap<Date, i64>> = BTreeMap::new();
    for e in history.iter().filter(|e| cents(e) > 0) {
        *streams
            .entry(stream(e))
            .or_default()
            .entry(e.day())
            .or_default() += cents(e);
    }
    let names: BTreeMap<String, &str> = history
        .iter()
        .map(|e| (e.merchant().to_lowercase(), e.merchant()))
        .collect();
    let earliest = today - LATE_DAYS.days();
    let mut upcoming = Vec::new();
    for (stream, arrivals) in &streams {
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
                .map(|date| {
                    let name = names[&stream.1].to_owned();
                    (stream.clone(), UpcomingIncome { name, date, amount })
                }),
        );
    }
    upcoming.sort_by(|(_, a), (_, b)| (a.date, &a.name).cmp(&(b.date, &b.name)));
    upcoming
}

/// A budget and how it is doing.
#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct PlanLine {
    #[serde(flatten)]
    pub status: BudgetStatus,
    pub standing: Standing,
    /// As [`CategorySpend::payments`].
    pub payments: u64,
}

/// Money in: what has arrived, and what the whole month should bring.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize)]
pub struct MoneyIn {
    pub received: Money,
    pub expected: Money,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    Paychecks,
    /// Everything else under `income`.
    Other,
}

/// Part of the month's income.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize)]
pub struct IncomeSource {
    pub kind: SourceKind,
    #[serde(flatten)]
    pub money: MoneyIn,
}

#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct MonthPlan {
    pub period: Period,
    /// Income that has arrived.
    pub income: Money,
    /// That and `upcoming`: what the month should bring in.
    pub expected_income: Money,
    pub upcoming: Vec<UpcomingIncome>,
    /// The income by source; they add up to `income` and `expected_income`.
    pub sources: Vec<IncomeSource>,
    /// What contributions earn. It is in `contributed`, and not in the income.
    pub interest: MoneyIn,
    /// The caps and the contribution targets, added up.
    pub allocated: Money,
    /// Expected income and interest with no budget to go to, which is the surplus to
    /// contribute (negative: more was budgeted than should come in).
    pub unallocated: Money,
    /// Spending outside contributions, with or without a budget.
    pub spent: Money,
    /// The caps outside contributions.
    pub spending_cap: Money,
    pub contributed: Money,
    pub contribution_target: Money,
    /// Income and interest received, less everything spent and contributed.
    pub left: Money,
    pub budgets: Vec<PlanLine>,
    /// Spending in categories with no monthly budget, or with no category yet.
    #[serde(serialize_with = "with_payments")]
    pub unbudgeted: Vec<CategorySpend>,
}

/// The unbudgeted entries with their payments, which [`CategorySpend`] leaves out.
fn with_payments<S: serde::Serializer>(
    rows: &[CategorySpend],
    to: S,
) -> std::result::Result<S::Ok, S::Error> {
    #[derive(serde::Serialize)]
    struct Row<'a> {
        #[serde(flatten)]
        spend: &'a CategorySpend,
        payments: u64,
    }
    to.collect_seq(rows.iter().map(|spend| Row {
        spend,
        payments: spend.payments,
    }))
}

/// What came in `period` from the streams `wanted`, and with it what is still to come.
fn money_in(
    history: &[Entry],
    cents: fn(&Entry) -> i64,
    upcoming: &[(Stream, UpcomingIncome)],
    period: &Period,
    wanted: impl Fn(&Stream) -> bool,
) -> MoneyIn {
    let received = Money::usd(
        history
            .iter()
            .filter(|e| period.contains(e.day()) && wanted(&stream(e)))
            .map(cents)
            .sum(),
    );
    let to_come = upcoming.iter().filter(|(s, _)| wanted(s));
    MoneyIn {
        received,
        expected: received + Money::sum(to_come.map(|(_, u)| u.amount), Currency::USD),
    }
}

/// The income still to come, and the month's income split into paychecks and the rest
/// (left out when there is none).
fn income_sources(
    history: &[Entry],
    paychecks: &HashSet<Stream>,
    period: &Period,
    today: Date,
) -> (Vec<UpcomingIncome>, Vec<IncomeSource>) {
    let upcoming = upcoming_of(history, Entry::income_cents, period, today);
    let sources = [SourceKind::Paychecks, SourceKind::Other]
        .map(|kind| IncomeSource {
            kind,
            money: money_in(history, Entry::income_cents, &upcoming, period, |s| {
                paychecks.contains(s) == (kind == SourceKind::Paychecks)
            }),
        })
        .into_iter()
        .filter(|s| s.kind == SourceKind::Paychecks || s.money.expected.cents() != 0)
        .collect();
    (upcoming.into_iter().map(|(_, u)| u).collect(), sources)
}

/// The plan of the calendar month `period`, as of `today`.
pub fn month_plan(tx: &impl Tx, period: Period, today: Date) -> Result<MonthPlan> {
    let statuses = tx.budget_status(&period)?;
    let by_category = tx.spend_by_category(&period)?;
    let since = today.min(period.start()) - HISTORY_DAYS.days();
    // A paycheck may be deposited just after the month its payday is in.
    let until = period.end().max(today.tomorrow().expect("date in range")) + LATE_PAY_DAYS.days();
    let mut history = entries(tx, since - MAX_EARLY_SPAN.days(), until)?;
    let paychecks = count_on_paydays(&mut history, Paydays::load(tx)?);

    let (upcoming, sources) = income_sources(&history, &paychecks, &period, today);
    let income = income_total(&history, &period);
    let expected_income = Money::sum(sources.iter().map(|s| s.money.expected), Currency::USD);
    let interest = money_in(
        &history,
        Entry::earned_cents,
        &upcoming_of(&history, Entry::earned_cents, &period, today),
        &period,
        |_| true,
    );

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
    let payments: BTreeMap<Option<i64>, u64> = by_category
        .iter()
        .map(|c| (c.category_id, c.payments))
        .collect();
    let running = today < period.end();
    Ok(MonthPlan {
        period,
        income,
        expected_income,
        upcoming,
        sources,
        interest,
        allocated,
        unallocated: expected_income + interest.expected - allocated,
        spent,
        spending_cap,
        contributed,
        contribution_target,
        left: income + interest.received - spent - contributed,
        unbudgeted: by_category
            .into_iter()
            .filter(|c| c.spend.cents() != 0)
            .filter(|c| c.category_id.is_none_or(|id| !budgeted.contains(&id)))
            .collect(),
        budgets: statuses
            .into_iter()
            .map(|status| PlanLine {
                standing: status.standing(running),
                payments: payments.get(&Some(status.category.id)).map_or(0, |p| *p),
                status,
            })
            .collect(),
    })
}
