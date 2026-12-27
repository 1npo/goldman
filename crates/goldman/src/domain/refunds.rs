//! Refunds linked to the purchase they give money back for.
//!
//! A linked refund counts as its purchase does: under the purchase's budget category and
//! on the purchase's day, whatever category the refund has. So a $15 purchase that is
//! returned leaves its budget where it was, even when the money comes back next month.
//! [`counted_transactions`] is that view of the transactions; the storage layer's totals
//! follow the same rule.
//!
//! [`link_refunds`] links only what is certain, and leaves the rest to the user: an
//! Amazon refund to the line of its own order, and any other refund to the one purchase
//! from the same merchant for the same amount in the [`REFUND_DAYS`] before it.

use std::collections::{BTreeMap, HashMap};

use jiff::civil::Date;
use jiff::{Timestamp, ToSpan};

use super::categories::budget_categories_by_transaction_category;
use super::orders::order_id;
use super::reports::INCOME_CATEGORY;
use super::{Category, Clock, LinkMethod, RefundLink, Transaction};
use crate::error::{Error, Result};
use crate::storage::{Database, TransactionFilter, Tx};

/// How long before a refund to look for its purchase when linking automatically.
pub const REFUND_DAYS: i32 = 90;
/// How long before a refund to offer purchases to link by hand.
pub const CANDIDATE_DAYS: i32 = 365;
/// A purchase can be dated after its refund by this much (a late posting date).
const LATE_DAYS: i32 = 3;

/// Each linked refund's purchase, by the refund's id, leaving out removed purchases.
pub fn refunded_purchases(tx: &impl Tx) -> Result<HashMap<String, Transaction>> {
    let mut found = HashMap::new();
    for link in tx.refund_links()? {
        if let Some(purchase) = tx
            .transaction(&link.purchase_id)?
            .filter(|p| p.removed_at.is_none())
        {
            found.insert(link.refund_id, purchase);
        }
    }
    Ok(found)
}

/// The budget category of a transaction's current classification.
fn budget_category<'a>(
    tx: &impl Tx,
    budget_of: &'a BTreeMap<i64, Category>,
    transaction_id: &str,
) -> Result<Option<&'a Category>> {
    Ok(tx
        .current_classification(transaction_id)?
        .and_then(|c| c.transaction_category_id)
        .and_then(|id| budget_of.get(&id)))
}

/// The live transactions that count in `[since, until)`, newest first, each with its
/// budget category. A linked refund has its purchase's day and category.
pub fn counted_transactions(
    tx: &impl Tx,
    since: Date,
    until: Date,
) -> Result<Vec<(Transaction, Option<Category>)>> {
    let budget_of = budget_categories_by_transaction_category(tx)?;
    let purchases = refunded_purchases(tx)?;
    let mut counted = Vec::new();
    for t in tx.transactions(&TransactionFilter {
        since: Some(since),
        until: Some(until),
        ..TransactionFilter::default()
    })? {
        if !purchases.contains_key(&t.transaction_id) {
            let category = budget_category(tx, &budget_of, &t.transaction_id)?.cloned();
            counted.push((t, category));
        }
    }
    for (refund_id, purchase) in &purchases {
        let day = purchase.period_date();
        if !(since..until).contains(&day) {
            continue;
        }
        let Some(mut refund) = tx
            .transaction(refund_id)?
            .filter(|r| r.removed_at.is_none())
        else {
            continue;
        };
        if tx.is_superseded(refund_id)? {
            continue;
        }
        refund.authorized_date = Some(day);
        let category = budget_category(tx, &budget_of, &purchase.transaction_id)?.cloned();
        counted.push((refund, category));
    }
    counted.sort_by(|(a, _), (b, _)| {
        (b.period_date(), &a.transaction_id).cmp(&(a.period_date(), &b.transaction_id))
    });
    Ok(counted)
}

/// Whether `t` can be linked as a refund, or be a purchase that is refunded.
fn settled(t: &Transaction) -> bool {
    !t.pending && t.removed_at.is_none()
}

/// Links a refund to its purchase by hand, whatever the amounts.
pub fn link_refund(
    tx: &mut impl Tx,
    refund_id: &str,
    purchase_id: &str,
    now: Timestamp,
) -> Result<RefundLink> {
    let find = |id: &str| {
        tx.transaction(id)?
            .filter(|t| t.removed_at.is_none())
            .ok_or_else(|| Error::NotFound(format!("No transaction {id}")))
    };
    let (refund, purchase) = (find(refund_id)?, find(purchase_id)?);
    let invalid = |why: &str| Err(Error::Invalid(why.to_owned()));
    if refund.amount.cents() <= 0 {
        return invalid("A refund is money coming in");
    }
    if purchase.amount.cents() >= 0 {
        return invalid("A refund's purchase is money going out");
    }
    if refund.amount.currency() != purchase.amount.currency() {
        return invalid("A refund and its purchase have the same currency");
    }
    if refund.pending || purchase.pending {
        return invalid("Wait until both the refund and the purchase have posted");
    }
    let link = RefundLink {
        refund_id: refund_id.to_owned(),
        purchase_id: purchase_id.to_owned(),
        method: LinkMethod::Manual,
        created_at: now,
    };
    tx.add_refund_link(&link)?;
    Ok(link)
}

/// Undoes a refund's link, or every refund link of a purchase; returns how many. An
/// automatic link is remembered, so it isn't made again.
pub fn unlink_refunds(tx: &mut impl Tx, id: &str, now: Timestamp) -> Result<usize> {
    let links: Vec<_> = tx
        .refund_links()?
        .into_iter()
        .filter(|l| l.refund_id == id || l.purchase_id == id)
        .collect();
    for link in &links {
        tx.remove_refund_link(&link.refund_id)?;
        if link.method == LinkMethod::Auto {
            tx.reject_link(&link.refund_id, &link.purchase_id, now)?;
        }
    }
    Ok(links.len())
}

fn merchant(t: &Transaction) -> Option<String> {
    t.merchant_name
        .as_deref()
        .map(|m| m.trim().to_lowercase())
        .filter(|m| !m.is_empty())
}

/// How likely a purchase is the one refunded, best first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Likeness {
    SameOrder,
    SameMerchantAndAmount,
    SameMerchant,
    SameAmount,
    Other,
}

fn likeness(refund: &Transaction, purchase: &Transaction) -> Likeness {
    let order = order_id(refund);
    let merchant_matches = merchant(refund).is_some() && merchant(refund) == merchant(purchase);
    let amount_matches = purchase.spend() == refund.amount;
    if order.is_some() && order == order_id(purchase) {
        Likeness::SameOrder
    } else if merchant_matches && amount_matches {
        Likeness::SameMerchantAndAmount
    } else if merchant_matches {
        Likeness::SameMerchant
    } else if amount_matches {
        Likeness::SameAmount
    } else {
        Likeness::Other
    }
}

/// Purchases the refund could be for, likeliest first, then the most recent.
pub fn refund_candidates(
    tx: &impl Tx,
    refund: &Transaction,
    limit: usize,
) -> Result<Vec<(Likeness, Transaction)>> {
    let day = refund.period_date();
    let mut found: Vec<_> = tx
        .transactions(&TransactionFilter {
            since: day.checked_sub(CANDIDATE_DAYS.days()).ok(),
            until: day.checked_add((LATE_DAYS + 1).days()).ok(),
            ..TransactionFilter::default()
        })?
        .into_iter()
        .filter(|t| {
            settled(t) && t.amount.cents() < 0 && t.amount.currency() == refund.amount.currency()
        })
        .map(|t| (likeness(refund, &t), t))
        .collect();
    // The list is newest first already, and the sort keeps that order among equals.
    found.sort_by_key(|(like, _)| *like);
    found.truncate(limit);
    Ok(found)
}

/// Links every refund whose purchase is certain, oldest first; returns how many. Only
/// refunds with a category that is income or counts as spending are looked at, so
/// transfers and card payments never match. The caller commits.
pub fn link_refunds(tx: &mut impl Tx, now: Timestamp) -> Result<usize> {
    let mut made = 0;
    loop {
        // A purchase one refund takes can leave another refund a single choice.
        match link_once(tx, now)? {
            0 => return Ok(made),
            n => made += n,
        }
    }
}

fn link_once(tx: &mut impl Tx, now: Timestamp) -> Result<usize> {
    let mut all = tx.transactions(&TransactionFilter::default())?;
    all.retain(settled);
    all.reverse(); // oldest first
    let mut linked = HashMap::new();
    // What each purchase has had back so far, in cents.
    let mut returned: BTreeMap<String, i64> = BTreeMap::new();
    for link in tx.refund_links()? {
        if let Some(refund) = tx.transaction(&link.refund_id)? {
            *returned.entry(link.purchase_id.clone()).or_default() += refund.amount.cents();
        }
        linked.insert(link.refund_id, link.purchase_id);
    }
    let budget_of = budget_categories_by_transaction_category(tx)?;
    let mut made = 0;
    for refund in all.iter().filter(|t| t.amount.cents() > 0) {
        if linked.contains_key(&refund.transaction_id) {
            continue;
        }
        if !budget_category(tx, &budget_of, &refund.transaction_id)?
            .is_some_and(|c| c.counts_toward_spend || c.name.eq_ignore_ascii_case(INCOME_CATEGORY))
        {
            continue;
        }
        let amount = refund.amount.cents();
        let rejected = tx.rejected_for(&[&refund.transaction_id])?;
        let mut open = Vec::new();
        for p in all.iter().filter(|p| {
            p.amount.cents() < 0
                && p.amount.currency() == refund.amount.currency()
                && likeness(refund, p) <= Likeness::SameMerchantAndAmount
        }) {
            let left = p.spend().cents() - returned.get(&p.transaction_id).unwrap_or(&0);
            if left >= amount
                && !rejected.contains(&p.transaction_id)
                && budget_category(tx, &budget_of, &p.transaction_id)?
                    .is_some_and(|c| c.counts_toward_spend)
            {
                open.push(p);
            }
        }
        let Some(purchase) = certain(refund, &open) else {
            continue;
        };
        tx.add_refund_link(&RefundLink {
            refund_id: refund.transaction_id.clone(),
            purchase_id: purchase.transaction_id.clone(),
            method: LinkMethod::Auto,
            created_at: now,
        })?;
        *returned.entry(purchase.transaction_id.clone()).or_default() += amount;
        made += 1;
    }
    Ok(made)
}

/// The one purchase of `open` that `refund` is surely for.
fn certain<'a>(refund: &Transaction, open: &[&'a Transaction]) -> Option<&'a Transaction> {
    let order: Vec<_> = open
        .iter()
        .filter(|p| likeness(refund, p) == Likeness::SameOrder)
        .copied()
        .collect();
    if order_id(refund).is_some() {
        // Lines of one order for the same amount are alike, so any of them will do.
        return order
            .iter()
            .find(|p| p.spend() == refund.amount)
            .or(if order.len() == 1 {
                order.first()
            } else {
                None
            })
            .copied();
    }
    let day = refund.period_date();
    let mut near = open
        .iter()
        .filter(|p| (0..=REFUND_DAYS).contains(&(day - p.period_date()).get_days()));
    match (near.next(), near.next()) {
        (Some(only), None) => Some(only),
        _ => None,
    }
}

/// [`link_refunds`] in its own transaction.
pub fn link_refunds_in(db: &impl Database, clock: &dyn Clock) -> Result<usize> {
    let mut tx = db.begin()?;
    let made = link_refunds(&mut tx, clock.now().timestamp())?;
    if made > 0 {
        tx.commit()?;
    }
    Ok(made)
}
