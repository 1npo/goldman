//! Budget categories and transaction categories: the logic behind `goldman budget`'s
//! category commands and `goldman txn-category`.
//!
//! A transaction category (`utility-electric`) belongs to one budget category
//! (`utilities`). Budgets, alerts, and spend reports use the budget category; the
//! classifier, the rules, and the review queue use the transaction category.

use std::collections::BTreeMap;

use jiff::Timestamp;
use jiff::civil::{Date, Weekday};

use super::budgets::latest_budget;
use super::{Budget, Category, Period, TransactionCategory};
use crate::error::{Error, Result};
use crate::storage::Tx;

/// `(name, counts_toward_spend)` for `goldman budget init`, in order.
pub const DEFAULT_CATEGORIES: [(&str, bool); 14] = [
    ("groceries", true),
    ("dining", true),
    ("transport", true),
    ("shopping", true),
    ("utilities", true),
    ("housing", true),
    ("health", true),
    ("entertainment", true),
    ("travel", true),
    ("subscriptions", true),
    ("income", false),
    ("transfers", false),
    ("credit-card-payments", false),
    ("uncategorized", true),
];

/// The budget category named `name` (ignoring case and surrounding space).
pub(super) fn find_category(tx: &impl Tx, name: &str) -> Result<Category> {
    tx.category_by_name(name.trim())?
        .ok_or_else(|| Error::Budget(format!("No category named \"{name}\"")))
}

/// Creates the default budget categories that don't exist yet; returns them.
/// `with_transaction_categories` also gives every budget category without one a
/// transaction category of the same name.
pub fn init_categories(
    tx: &mut impl Tx,
    with_transaction_categories: bool,
) -> Result<Vec<Category>> {
    let mut created = Vec::new();
    for (name, counts) in DEFAULT_CATEGORIES {
        if tx.category_by_name(name)?.is_none() {
            created.push(add_category(tx, name, counts, false)?);
        }
    }
    if with_transaction_categories {
        init_transaction_categories(tx)?;
    }
    Ok(created)
}

/// Adds a budget category. `with_transaction_category` also adds a transaction
/// category of the same name under it, unless one by that name exists.
pub fn add_category(
    tx: &mut impl Tx,
    name: &str,
    counts_toward_spend: bool,
    with_transaction_category: bool,
) -> Result<Category> {
    let category = tx.insert_category(&Category {
        counts_toward_spend,
        ..Category::new(name.trim())
    })?;
    if with_transaction_category && tx.transaction_category_by_name(&category.name)?.is_none() {
        tx.insert_transaction_category(&TransactionCategory::new(&category.name, category.id))?;
    }
    Ok(category)
}

pub fn rename_category(tx: &mut impl Tx, old: &str, new: &str) -> Result<Category> {
    let category = Category {
        name: new.trim().to_owned(),
        ..find_category(tx, old)?
    };
    tx.update_category(&category)?;
    Ok(category)
}

/// Says whether the category's budget is a target to reach (savings, donations) rather
/// than a limit. Only a category that counts toward spending can be one.
pub fn set_contribution(tx: &mut impl Tx, name: &str, contribution: bool) -> Result<Category> {
    let category = Category {
        is_contribution: contribution,
        ..find_category(tx, name)?
    };
    tx.update_category(&category)?;
    Ok(category)
}

/// Archives a category. Refuses while it has unarchived transaction categories, or a
/// budget unless `force`, which first ends the budget from the start of the current
/// period (or from its newest version's date, if that is later).
pub fn archive_category(
    tx: &mut impl Tx,
    name: &str,
    at: Timestamp,
    today: Date,
    force: bool,
    week_start: Weekday,
) -> Result<Category> {
    let category = find_category(tx, name)?;
    let quoted = &category.name;
    if category.archived_at.is_some() {
        return Err(Error::Budget(format!(
            "Category \"{quoted}\" is already archived"
        )));
    }
    let members = tx.transaction_categories_of(category.id)?;
    if !members.is_empty() {
        let names: Vec<_> = members.iter().map(|t| t.name.as_str()).collect();
        return Err(Error::Budget(format!(
            "Category \"{quoted}\" still has transaction categories ({}); assign them to \
             another category or archive them first",
            names.join(", ")
        )));
    }
    if let Some(budget) = latest_budget(tx, category.id)? {
        if !force {
            return Err(Error::Budget(format!(
                "Category \"{quoted}\" has a budget; end it first or use --force"
            )));
        }
        let current = Period::containing(budget.period_kind, today, week_start);
        tx.insert_budget(&Budget {
            cap: None,
            effective_from: current.start().max(budget.effective_from),
            ..budget
        })?;
    }
    let archived = Category {
        archived_at: Some(at),
        ..category
    };
    tx.update_category(&archived)?;
    Ok(archived)
}

/// Undoes [`archive_category`]. A budget the archive ended stays ended, and the
/// category's transaction categories stay as they are.
pub fn restore_category(tx: &mut impl Tx, name: &str) -> Result<Category> {
    let category = find_category(tx, name)?;
    if category.archived_at.is_none() {
        return Err(Error::Budget(format!(
            "Category \"{}\" is not archived",
            category.name
        )));
    }
    let restored = Category {
        archived_at: None,
        ..category
    };
    tx.update_category(&restored)?;
    Ok(restored)
}

// --- Transaction categories --------------------------------------------------------

fn find_transaction_category(tx: &impl Tx, name: &str) -> Result<TransactionCategory> {
    tx.transaction_category_by_name(name.trim())?
        .ok_or_else(|| Error::NotFound(format!("No transaction category named \"{name}\"")))
}

/// The named transaction category, which must not be archived.
pub fn find_active(tx: &impl Tx, name: &str) -> Result<TransactionCategory> {
    tx.transaction_category_by_name(name.trim())?
        .filter(|c| c.archived_at.is_none())
        .ok_or_else(|| Error::NotFound(format!("No transaction category named \"{name}\"")))
}

/// The named budget category, which must not be archived, as a transaction
/// category's new home.
fn budget_category(tx: &impl Tx, name: &str) -> Result<Category> {
    let found = tx
        .category_by_name(name.trim())?
        .ok_or_else(|| Error::Budget(format!("No budget category named \"{name}\"")))?;
    if found.archived_at.is_some() {
        return Err(Error::Budget(format!(
            "Budget category \"{}\" is archived",
            found.name
        )));
    }
    Ok(found)
}

/// A trimmed description, `None` when blank.
fn description(text: Option<&str>) -> Option<String> {
    text.map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
}

/// Gives each unarchived budget category that has no transaction category of its
/// name one, assigned to it; returns the new ones. Safe to run again.
pub fn init_transaction_categories(tx: &mut impl Tx) -> Result<Vec<TransactionCategory>> {
    let mut created = Vec::new();
    for category in tx.categories(false)? {
        if tx.transaction_category_by_name(&category.name)?.is_none() {
            created.push(tx.insert_transaction_category(&TransactionCategory::new(
                &category.name,
                category.id,
            ))?);
        }
    }
    Ok(created)
}

/// Adds a transaction category under a budget category.
pub fn add_transaction_category(
    tx: &mut impl Tx,
    name: &str,
    budget_category_name: &str,
    hint: Option<&str>,
) -> Result<TransactionCategory> {
    let parent = budget_category(tx, budget_category_name)?;
    tx.insert_transaction_category(&TransactionCategory {
        description: description(hint),
        ..TransactionCategory::new(name.trim(), parent.id)
    })
}

pub fn rename_transaction_category(
    tx: &mut impl Tx,
    old: &str,
    new: &str,
) -> Result<TransactionCategory> {
    let category = TransactionCategory {
        name: new.trim().to_owned(),
        ..find_transaction_category(tx, old)?
    };
    tx.update_transaction_category(&category)?;
    Ok(category)
}

/// Moves a transaction category to another budget category. Its past transactions
/// move with it: spend is always counted under the current assignment.
pub fn assign_transaction_category(
    tx: &mut impl Tx,
    name: &str,
    budget_category_name: &str,
) -> Result<TransactionCategory> {
    let parent = budget_category(tx, budget_category_name)?;
    let category = TransactionCategory {
        budget_category_id: parent.id,
        ..find_transaction_category(tx, name)?
    };
    tx.update_transaction_category(&category)?;
    Ok(category)
}

/// Sets the hint the classifier reads (blank clears it).
pub fn describe_transaction_category(
    tx: &mut impl Tx,
    name: &str,
    hint: Option<&str>,
) -> Result<TransactionCategory> {
    let category = TransactionCategory {
        description: description(hint),
        ..find_transaction_category(tx, name)?
    };
    tx.update_transaction_category(&category)?;
    Ok(category)
}

/// Archives a transaction category: it is no longer offered to the classifier or for
/// new choices; transactions already in it keep it. Refused while an enabled rule
/// sends transactions to it.
pub fn archive_transaction_category(
    tx: &mut impl Tx,
    name: &str,
    at: Timestamp,
) -> Result<TransactionCategory> {
    let category = find_transaction_category(tx, name)?;
    if category.archived_at.is_some() {
        return Err(Error::Budget(format!(
            "Transaction category \"{}\" is already archived",
            category.name
        )));
    }
    let rules: Vec<_> = tx
        .rules(false)?
        .into_iter()
        .filter(|r| r.transaction_category_id == category.id)
        .map(|r| r.id.to_string())
        .collect();
    if !rules.is_empty() {
        return Err(Error::Budget(format!(
            "Transaction category \"{}\" is used by rule {}; disable the rule first",
            category.name,
            rules.join(", ")
        )));
    }
    let archived = TransactionCategory {
        archived_at: Some(at),
        ..category
    };
    tx.update_transaction_category(&archived)?;
    Ok(archived)
}

/// Undoes [`archive_transaction_category`]. Refused while its budget category is
/// archived, since an archived one takes no transaction categories.
pub fn restore_transaction_category(tx: &mut impl Tx, name: &str) -> Result<TransactionCategory> {
    let category = find_transaction_category(tx, name)?;
    if category.archived_at.is_none() {
        return Err(Error::Budget(format!(
            "Transaction category \"{}\" is not archived",
            category.name
        )));
    }
    if let Some(parent) = tx
        .category(category.budget_category_id)?
        .filter(|c| c.archived_at.is_some())
    {
        return Err(Error::Budget(format!(
            "Transaction category \"{}\" belongs to \"{}\", which is archived; restore that \
             first, or move it to another category",
            category.name, parent.name
        )));
    }
    let restored = TransactionCategory {
        archived_at: None,
        ..category
    };
    tx.update_transaction_category(&restored)?;
    Ok(restored)
}

/// Each transaction category's id (archived ones too) to its budget category, for
/// turning a classification into what budgets and reports count.
pub fn budget_categories_by_transaction_category(tx: &impl Tx) -> Result<BTreeMap<i64, Category>> {
    let budget: BTreeMap<_, _> = tx
        .categories(true)?
        .into_iter()
        .map(|c| (c.id, c))
        .collect();
    Ok(tx
        .transaction_categories(true)?
        .into_iter()
        .filter_map(|t| Some((t.id, budget.get(&t.budget_category_id)?.clone())))
        .collect())
}
