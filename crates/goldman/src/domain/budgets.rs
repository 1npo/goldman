//! Effective-dated budgets: the logic behind `goldman budget set|end|show|history`.
//!
//! A budget's history is its versions: a version applies from its `effective_from`,
//! and one that starts mid-period takes effect from the next period (see
//! [`Tx::budget_in_effect`]). Nothing here reads the clock: callers pass `today`.

use jiff::civil::{Date, Weekday};

use super::categories::find_category;
use super::{Budget, BudgetStatus, Category, Money, Period, PeriodKind};
use crate::error::{Error, Result};
use crate::storage::Tx;

/// When a new budget version takes effect.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Effective {
    /// From the start of the next period (the default).
    #[default]
    NextPeriod,
    /// From the start of the current period (`--now`).
    CurrentPeriod,
    /// From this day, as given.
    On(Date),
}

impl Effective {
    /// From the CLI's `--effective` and `--now`, which exclude each other.
    pub fn from_flags(effective: Option<Date>, now: bool) -> Result<Self> {
        match (effective, now) {
            (Some(_), true) => Err(Error::Budget(
                "Give either an effective date or --now, not both".to_owned(),
            )),
            (Some(day), false) => Ok(Self::On(day)),
            (None, true) => Ok(Self::CurrentPeriod),
            (None, false) => Ok(Self::NextPeriod),
        }
    }

    fn day(self, kind: PeriodKind, today: Date, week_start: Weekday) -> Date {
        let current = Period::containing(kind, today, week_start);
        match self {
            Self::NextPeriod => current.next().start(),
            Self::CurrentPeriod => current.start(),
            Self::On(day) => day,
        }
    }
}

/// The newest version of the category's budget, or None if it has none or ended.
pub(super) fn latest_budget(tx: &impl Tx, category_id: i64) -> Result<Option<Budget>> {
    Ok(tx
        .budget_history(category_id)?
        .pop()
        .filter(|b| b.cap.is_some()))
}

/// A budget version to add with [`set_budget`].
#[derive(Clone, PartialEq, Debug)]
pub struct NewBudget {
    pub kind: PeriodKind,
    pub cap: Money,
    pub when: Effective,
    /// None uses the configured default.
    pub thresholds: Option<Vec<f64>>,
}

/// Adds a budget version for the named category.
pub fn set_budget(
    tx: &mut impl Tx,
    name: &str,
    new: NewBudget,
    today: Date,
    week_start: Weekday,
) -> Result<Budget> {
    let NewBudget {
        kind,
        cap,
        when,
        thresholds,
    } = new;
    let category = find_category(tx, name)?;
    if category.archived_at.is_some() {
        return Err(Error::Budget(format!(
            "Category \"{}\" is archived",
            category.name
        )));
    }
    if cap.cents() <= 0 {
        return Err(Error::Budget("A budget cap must be positive".to_owned()));
    }
    tx.insert_budget(&Budget {
        id: 0,
        category_id: category.id,
        period_kind: kind,
        cap: Some(cap),
        effective_from: when.day(kind, today, week_start),
        thresholds,
    })
}

/// Ends the category's budget on `effective`, by default at the start of the next
/// period of the budget's kind.
pub fn end_budget(
    tx: &mut impl Tx,
    name: &str,
    effective: Option<Date>,
    today: Date,
    week_start: Weekday,
) -> Result<Budget> {
    let category = find_category(tx, name)?;
    let budget = latest_budget(tx, category.id)?
        .ok_or_else(|| Error::Budget(format!("Category \"{}\" has no budget", category.name)))?;
    let when = effective.map_or(Effective::NextPeriod, Effective::On);
    tx.insert_budget(&Budget {
        cap: None,
        effective_from: when.day(budget.period_kind, today, week_start),
        ..budget
    })
}

/// Each unarchived category's budget version in effect on `today`, by name.
pub fn current_budgets(tx: &impl Tx, today: Date) -> Result<Vec<(Category, Budget)>> {
    let mut current = Vec::new();
    for category in tx.categories(false)? {
        let in_effect = tx
            .budget_history(category.id)?
            .into_iter()
            .rfind(|b| b.effective_from <= today);
        if let Some(budget) = in_effect.filter(|b| b.cap.is_some()) {
            current.push((category, budget));
        }
    }
    Ok(current)
}

/// Every version of the named category's budget, oldest first.
pub fn budget_history(tx: &impl Tx, name: &str) -> Result<Vec<Budget>> {
    tx.budget_history(find_category(tx, name)?.id)
}

/// Cap, spend, and remaining for each budget of `kind` in the period holding `day`.
pub fn budget_status(
    tx: &impl Tx,
    kind: PeriodKind,
    day: Date,
    week_start: Weekday,
) -> Result<Vec<BudgetStatus>> {
    tx.budget_status(&Period::containing(kind, day, week_start))
}
