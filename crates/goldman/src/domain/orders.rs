//! An Amazon order-history export turned into transactions.
//!
//! Amazon is an Item with one Account, and every order line is a [`Transaction`] in
//! it, so lines classify, budget, and report like any other purchase. Ids are stable
//! across exports, so importing the same or an overlapping export again changes only
//! what changed (an order that has since shipped).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::Hash;

use jiff::Timestamp;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::domain::classify::{Classifier, classify_transactions, review_queue};
use crate::domain::reconcile::{ReconcileResult, reconcile_database};
use crate::domain::refunds::link_refunds_in;
use crate::domain::{
    AMAZON_ACCOUNT_ID, AMAZON_ITEM_ID, Account, Classification, ClassificationSource, Clock, Item,
    ItemSource, ItemStatus, Money, Transaction, python_json,
};
use crate::error::{Error, Result};
use crate::storage::{Database, TransactionFilter, Tx};

const MERCHANT: &str = "Amazon";
const ID_PREFIX: &str = "amazon:";
const REFUND_PREFIX: &str = "amazon:refund:";

/// One line of an order, as the export gives it.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct OrderLine {
    pub order_id: String,
    pub asin: String,
    /// `1`, `2`, … for repeats of one ASIN within an order, over the whole export
    /// ([`OrderExport::number`]).
    pub n: usize,
    pub product_name: String,
    pub order_date: Date,
    /// None until it ships.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ship_date: Option<Date>,
    /// What the line cost.
    pub total: Money,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_last4: Option<String>,
    /// The export's columns worth keeping (no names or addresses).
    pub raw: BTreeMap<String, String>,
}

impl OrderLine {
    #[must_use]
    pub fn kind(&self) -> OrderKind {
        if self.raw.get("Digital").is_some_and(|d| d == "yes") {
            OrderKind::Digital
        } else {
            OrderKind::Orders
        }
    }

    /// The day the line is dated: when it shipped, else when it was ordered.
    #[must_use]
    pub fn date(&self) -> Date {
        self.ship_date.unwrap_or(self.order_date)
    }
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Refund {
    pub order_id: String,
    /// `1`, `2`, … for one order's refunds of a day, over the whole export.
    pub n: usize,
    /// Positive: money back.
    pub amount: Money,
    pub date: Date,
    /// The product of the order's first line, which names the refund even when that
    /// line isn't imported with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product: Option<String>,
}

/// A kind of order data a person can choose to import.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OrderKind {
    Orders,
    Digital,
    Returns,
}

/// What an export holds, or the part of it that was chosen.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct OrderExport {
    pub lines: Vec<OrderLine>,
    pub refunds: Vec<Refund>,
    pub rows_read: usize,
    /// Rows that couldn't be used, counted by reason.
    pub skipped: BTreeMap<String, usize>,
}

impl OrderExport {
    /// Numbers the repeats and names each refund's product. To be done once, over
    /// everything an export holds and before any selection, so that a line's id and a
    /// refund's name don't depend on what else is imported with them.
    pub fn number(&mut self) {
        let numbers: Vec<usize> =
            numbered(self.lines.iter().map(|l| (&l.order_id, &l.asin))).collect();
        for (line, n) in self.lines.iter_mut().zip(numbers) {
            line.n = n;
        }
        let numbers: Vec<usize> =
            numbered(self.refunds.iter().map(|r| (&r.order_id, r.date))).collect();
        let mut products: HashMap<&str, &str> = HashMap::new();
        for line in &self.lines {
            products.entry(&line.order_id).or_insert(&line.product_name);
        }
        for (refund, n) in self.refunds.iter_mut().zip(numbers) {
            refund.n = n;
            refund.product = products
                .get(refund.order_id.as_str())
                .filter(|p| !p.is_empty())
                .map(|p| (*p).to_owned());
        }
    }

    /// The lines and refunds of `kinds` dated `from` to `to`, both ends included. The
    /// counts of rows read and skipped stay those of the whole export.
    #[must_use]
    pub fn select(&self, kinds: &[OrderKind], from: Date, to: Date) -> Self {
        let dates = from..=to;
        Self {
            lines: self
                .lines
                .iter()
                .filter(|l| kinds.contains(&l.kind()) && dates.contains(&l.date()))
                .cloned()
                .collect(),
            refunds: self
                .refunds
                .iter()
                .filter(|r| kinds.contains(&OrderKind::Returns) && dates.contains(&r.date))
                .cloned()
                .collect(),
            rows_read: self.rows_read,
            skipped: self.skipped.clone(),
        }
    }

    /// Refuses what [`OrderExport::number`] never makes, for an export that came from
    /// outside: an empty order id, a repeat numbered `0`, or one id twice.
    pub fn check(&self) -> Result<()> {
        let lines = self.lines.iter().map(|l| (&l.order_id, l.n));
        let refunds = self.refunds.iter().map(|r| (&r.order_id, r.n));
        for (order_id, n) in lines.chain(refunds) {
            if order_id.is_empty() {
                return Err(Error::Invalid("An order has no order id".to_owned()));
            }
            if n == 0 {
                return Err(Error::Invalid(format!(
                    "Order {order_id} has a line numbered 0"
                )));
            }
        }
        let mut seen = HashSet::new();
        for id in line_ids(&self.lines)
            .into_iter()
            .chain(refund_ids(&self.refunds))
        {
            if let Some(id) = seen.replace(id) {
                return Err(Error::Invalid(format!("{id} is there twice")));
            }
        }
        Ok(())
    }
}

/// How many transactions an import added, updated, or left alone.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize)]
pub struct Tally {
    pub added: usize,
    pub updated: usize,
    pub unchanged: usize,
}

#[derive(Clone, PartialEq, Eq, Debug, Default, serde::Serialize)]
pub struct Applied {
    pub lines: Tally,
    pub refunds: Tally,
    /// Lines and refunds dated before the start date.
    pub before_start: usize,
    /// The transactions added or updated, for classification.
    pub changed_ids: Vec<String>,
}

/// The oldest day of the orders to import.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Since {
    /// From the oldest transaction that isn't Amazon's, so that years of history from
    /// before goldman was linked to anything don't flood the review queue.
    Default,
    All,
    From(Date),
}

#[derive(Debug, serde::Serialize)]
pub struct ImportReport {
    /// Rows read from the export's files.
    pub rows_read: usize,
    /// Rows that couldn't be used, by reason: the export's own reasons, and `before
    /// the start date`.
    pub skipped: BTreeMap<String, usize>,
    /// The start date used.
    pub since: Option<Date>,
    pub applied: Applied,
    /// What linking to card charges did; None for a dry run.
    pub reconciled: Option<ReconcileResult>,
    /// Amazon transactions in the review queue; None for a dry run.
    pub waiting: Option<usize>,
}

/// The day of the oldest transaction that isn't Amazon's.
pub fn default_since(tx: &impl Tx) -> Result<Option<Date>> {
    let everything = TransactionFilter {
        include_removed: true,
        include_superseded: true,
        ..TransactionFilter::default()
    };
    Ok(tx
        .transactions(&everything)?
        .iter()
        .filter(|t| t.account_id != AMAZON_ACCOUNT_ID)
        .map(Transaction::period_date)
        .min())
}

/// `1`, `2`, … for each repeat of a key, in order.
fn numbered<K: Hash + Eq>(keys: impl Iterator<Item = K>) -> impl Iterator<Item = usize> {
    let mut seen = HashMap::new();
    keys.map(move |key| {
        let n = seen.entry(key).or_insert(0);
        *n += 1;
        *n
    })
}

/// `amazon:<order>:<asin>:<n>`.
#[must_use]
pub fn line_ids(lines: &[OrderLine]) -> Vec<String> {
    lines
        .iter()
        .map(|l| format!("{ID_PREFIX}{}:{}:{}", l.order_id, l.asin, l.n))
        .collect()
}

/// `amazon:refund:<order>:<date>:<n>`.
#[must_use]
pub fn refund_ids(refunds: &[Refund]) -> Vec<String> {
    refunds
        .iter()
        .map(|r| format!("{REFUND_PREFIX}{}:{}:{}", r.order_id, r.date, r.n))
        .collect()
}

/// Creates the Amazon Item and account if they are missing. Existing ones are left
/// alone, so a repeat import writes nothing.
fn ensure_account(tx: &mut impl Tx, now: Timestamp) -> Result<()> {
    if tx.item(AMAZON_ITEM_ID)?.is_none() {
        tx.upsert_item(&Item {
            item_id: AMAZON_ITEM_ID.to_owned(),
            institution_id: None,
            institution_name: Some(MERCHANT.to_owned()),
            status: ItemStatus::Ok,
            error_code: None,
            updated_at: now,
            source: ItemSource::Amazon,
        })?;
    }
    if tx.account(AMAZON_ACCOUNT_ID)?.is_none() {
        tx.upsert_account(&Account {
            account_id: AMAZON_ACCOUNT_ID.to_owned(),
            item_id: AMAZON_ITEM_ID.to_owned(),
            name: "Amazon orders".to_owned(),
            official_name: None,
            mask: None,
            kind: "other".to_owned(),
            subtype: Some("amazon".to_owned()),
            retired_at: None,
        })?;
    }
    Ok(())
}

/// A transaction on the Amazon account.
fn transaction(
    id: String,
    amount: Money,
    date: Date,
    name: String,
    pending: bool,
    raw: &BTreeMap<String, String>,
    now: Timestamp,
) -> Transaction {
    let raw: serde_json::Map<String, Value> = raw
        .iter()
        .map(|(k, v)| (k.clone(), Value::String(v.clone())))
        .collect();
    Transaction {
        lineage_id: id.clone(),
        transaction_id: id,
        account_id: AMAZON_ACCOUNT_ID.to_owned(),
        pending_transaction_id: None,
        amount,
        date,
        authorized_date: None,
        name,
        merchant_name: Some(MERCHANT.to_owned()),
        pfc_primary: None,
        pfc_detailed: None,
        pending,
        raw_json: python_json(&Value::Object(raw)),
        first_seen_at: now,
        updated_at: now,
        removed_at: None,
    }
}

fn line_transaction(line: &OrderLine, id: String, now: Timestamp) -> Transaction {
    let mut raw = line.raw.clone();
    raw.insert(
        "card_last4".to_owned(),
        line.card_last4.clone().unwrap_or_default(),
    );
    let name = if line.product_name.is_empty() {
        "Amazon item".to_owned()
    } else {
        line.product_name.clone()
    };
    transaction(
        id,
        -line.total,
        line.date(),
        name,
        line.ship_date.is_none(),
        &raw,
        now,
    )
}

fn refund_transaction(refund: &Refund, id: String, now: Timestamp) -> Transaction {
    let name = match refund.product.as_deref().filter(|p| !p.is_empty()) {
        Some(product) => format!("Refund: {product}"),
        None => "Amazon refund".to_owned(),
    };
    let raw = [
        ("Order ID", refund.order_id.clone()),
        ("Refund Amount", refund.amount.decimal()),
        ("Refund Date", refund.date.to_string()),
        ("Currency", refund.amount.currency().to_string()),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect();
    transaction(id, refund.amount, refund.date, name, false, &raw, now)
}

/// Whether importing `new` over `stored` would change nothing, timestamps aside.
fn same(stored: &Transaction, new: &Transaction) -> bool {
    let candidate = Transaction {
        first_seen_at: stored.first_seen_at,
        updated_at: stored.updated_at,
        ..new.clone()
    };
    candidate == *stored
}

/// Stores the lines and refunds dated `since` or later as transactions. One already
/// stored and identical is left untouched; a changed one (an order that shipped) is
/// updated. Nothing is ever removed, so a smaller later export doesn't undo history.
pub fn apply_export(
    tx: &mut impl Tx,
    lines: &[OrderLine],
    refunds: &[Refund],
    clock: &dyn Clock,
    since: Option<Date>,
) -> Result<Applied> {
    let now = clock.now().timestamp();
    ensure_account(tx, now)?;
    let candidates = lines
        .iter()
        .zip(line_ids(lines))
        .map(|(line, id)| (line_transaction(line, id, now), false))
        .chain(
            refunds
                .iter()
                .zip(refund_ids(refunds))
                .map(|(refund, id)| (refund_transaction(refund, id, now), true)),
        );

    let mut applied = Applied::default();
    for (txn, is_refund) in candidates {
        if since.is_some_and(|since| txn.date < since) {
            applied.before_start += 1;
            continue;
        }
        let tally = if is_refund {
            &mut applied.refunds
        } else {
            &mut applied.lines
        };
        let stored = tx.transaction(&txn.transaction_id)?;
        match &stored {
            Some(stored) if same(stored, &txn) => {
                tally.unchanged += 1;
                continue;
            }
            Some(_) => tally.updated += 1,
            None => tally.added += 1,
        }
        tx.upsert_transaction(&txn)?;
        applied.changed_ids.push(txn.transaction_id);
    }
    Ok(applied)
}

/// The Amazon order a stored order line or refund belongs to.
pub(super) fn order_id(txn: &Transaction) -> Option<String> {
    let raw: Value = serde_json::from_str(&txn.raw_json).ok()?;
    raw.get("Order ID")?
        .as_str()
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
}

/// Gives each refund the category of its order's lines, as an inherited
/// classification, when they all have one and it is the same. Returns how many were
/// given. A refund that is already classified is left alone; one whose order has no
/// lines, an uncategorized line, or lines in different categories is left for the
/// classifier.
pub fn inherit_refund_categories(
    tx: &mut impl Tx,
    refund_ids: &[&str],
    clock: &dyn Clock,
) -> Result<usize> {
    let mut wanted = Vec::new();
    for id in refund_ids {
        let Some(order) = tx.transaction(id)?.as_ref().and_then(order_id) else {
            continue;
        };
        if tx.current_classification(id)?.is_none() {
            wanted.push((*id, order));
        }
    }
    if wanted.is_empty() {
        return Ok(0);
    }
    let orders: HashSet<&String> = wanted.iter().map(|(_, order)| order).collect();
    let mut categories: HashMap<String, HashSet<Option<i64>>> = HashMap::new();
    let amazon = TransactionFilter {
        account_id: Some(AMAZON_ACCOUNT_ID.to_owned()),
        include_superseded: true,
        ..TransactionFilter::default()
    };
    for txn in tx.transactions(&amazon)? {
        if txn.transaction_id.starts_with(REFUND_PREFIX) {
            continue;
        }
        if let Some(order) = order_id(&txn).filter(|o| orders.contains(o)) {
            let current = tx.current_classification(&txn.transaction_id)?;
            categories
                .entry(order)
                .or_default()
                .insert(current.and_then(|c| c.transaction_category_id));
        }
    }
    let mut given = 0;
    for (id, order) in wanted {
        let Some(found) = categories.get(&order).filter(|found| found.len() == 1) else {
            continue;
        };
        let Some(category) = found.iter().next().copied().flatten() else {
            continue;
        };
        tx.insert_classification(&Classification {
            confidence: Some(1.0),
            ..Classification::new(
                id,
                Some(category),
                ClassificationSource::Inherited,
                clock.now().timestamp(),
            )
        })?;
        given += 1;
    }
    Ok(given)
}

/// The whole import: stores the export, links its lines to the card charges that paid
/// for them, then classifies the new or changed lines, and the refunds after them so
/// that they can take their order's category. A dry run only reports what storing
/// would change.
pub fn import_orders(
    db: &impl Database,
    export: &OrderExport,
    since: Since,
    classifier: Option<&dyn Classifier>,
    clock: &dyn Clock,
    dry_run: bool,
) -> Result<ImportReport> {
    let mut tx = db.begin()?;
    let since = match since {
        Since::Default => default_since(&tx)?,
        Since::All => None,
        Since::From(day) => Some(day),
    };
    let applied = apply_export(&mut tx, &export.lines, &export.refunds, clock, since)?;
    let mut skipped = export.skipped.clone();
    if applied.before_start > 0 {
        *skipped
            .entry("before the start date".to_owned())
            .or_default() += applied.before_start;
    }
    if dry_run {
        return Ok(ImportReport {
            rows_read: export.rows_read,
            skipped,
            since,
            applied,
            reconciled: None,
            waiting: None,
        });
    }
    tx.commit()?;

    let reconciled = reconcile_database(db, clock, None, false)?;
    let (refunds, lines): (Vec<&str>, Vec<&str>) = applied
        .changed_ids
        .iter()
        .map(String::as_str)
        .partition(|id| id.starts_with(REFUND_PREFIX));
    classify_transactions(db, &lines, classifier, clock, &[])?;
    let mut tx = db.begin()?;
    inherit_refund_categories(&mut tx, &refunds, clock)?;
    tx.commit()?;
    classify_transactions(db, &refunds, classifier, clock, &[])?;
    link_refunds_in(db, clock)?;
    let waiting = review_queue(&db.begin()?)?
        .iter()
        .filter(|q| q.transaction.account_id == AMAZON_ACCOUNT_ID)
        .count();
    Ok(ImportReport {
        rows_read: export.rows_read,
        skipped,
        since,
        applied,
        reconciled: Some(reconciled),
        waiting: Some(waiting),
    })
}
