//! Budget-threshold and large-charge alerts, sent at most once each.
//!
//! Evaluation is stateless: [`evaluate_alerts`] looks at the data as it is now and
//! returns every alert that applies; the sent log (through
//! [`send_once`](crate::domain::notify::send_once)) is what makes repeats no-ops. So it
//! is safe to evaluate after every sync, recategorization, or by hand.
//!
//! - **Threshold alerts.** For each budget, the fraction of its cap spent in the
//!   period (pending included, refunds subtracted). Every threshold at or under that
//!   fraction is crossed. One alert names the highest crossed threshold and *covers*
//!   the lower ones, so a later drop and rise never re-announces a lower threshold.
//!   Keyed `(budget_threshold, period start, category, threshold)`. Contributions never
//!   alert: their budget is a target to reach.
//! - **Large-charge alerts.** A single charge whose spend is over the limit, keyed by
//!   its lineage, so the posted version of an alerted pending charge stays quiet.
//!   Charges in categories that don't count toward spend (transfers, card payments)
//!   never alert; charges not yet categorized do.
//!
//! Only recent data alerts: transactions dated within [`RECENT_DAYS`] of today, and
//! periods that overlap that window, so a newly linked Item's two years of history
//! can't flood the inbox.

use std::collections::{BTreeMap, HashMap, HashSet};

use jiff::civil::{Date, Weekday};
use jiff::{Timestamp, ToSpan};

use crate::domain::categories::budget_categories_by_transaction_category;
use crate::domain::notify::{CLAIM_TTL, Notification, Notifier, NotifierError, send_once};
use crate::domain::{
    Budget, Category, Clock, Money, Period, PeriodKind, SentLogKey, SentStatus, Transaction,
};
use crate::error::{Error, Result};
use crate::storage::{Database, TransactionFilter, Tx};

pub const THRESHOLD_KIND: &str = "budget_threshold";
pub const CHARGE_KIND: &str = "single_charge";
pub const ALERT_KINDS: [&str; 2] = [THRESHOLD_KIND, CHARGE_KIND];
/// How far back (in days before today) a transaction or period can still alert.
pub const RECENT_DAYS: i32 = 7;

/// A budget's spend has reached one or more thresholds in `period`.
///
/// `crossed` is every threshold reached, lowest first; the alert is about the last.
/// `transaction` is the newest recent charge in the category, if there is one.
#[derive(Clone, PartialEq, Debug)]
pub struct ThresholdAlert {
    pub category: Category,
    pub budget: Budget,
    pub period: Period,
    pub spent: Money,
    pub crossed: Vec<f64>,
    pub transaction: Option<Transaction>,
}

impl ThresholdAlert {
    /// The cap of the budget in effect (an ended budget never alerts).
    #[must_use]
    pub fn cap(&self) -> Money {
        self.budget.cap.expect("a budget in effect has a cap")
    }

    #[must_use]
    pub fn threshold(&self) -> f64 {
        *self.crossed.last().expect("an alert crosses a threshold")
    }

    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn fraction(&self) -> f64 {
        self.spent.cents() as f64 / self.cap().cents() as f64
    }

    #[must_use]
    pub fn remaining(&self) -> Money {
        self.cap() - self.spent
    }

    fn key_for(&self, threshold: f64) -> SentLogKey {
        SentLogKey {
            period_start: Some(self.period.start()),
            category_id: Some(self.category.id),
            threshold: Some(threshold),
            ..SentLogKey::new(THRESHOLD_KIND)
        }
    }

    #[must_use]
    pub fn key(&self) -> SentLogKey {
        self.key_for(self.threshold())
    }

    /// The keys of the lower thresholds crossed.
    #[must_use]
    pub fn covers(&self) -> Vec<SentLogKey> {
        let lower = &self.crossed[..self.crossed.len() - 1];
        lower.iter().map(|t| self.key_for(*t)).collect()
    }
}

/// One charge over the single-charge limit. `category` is None until classified.
#[derive(Clone, PartialEq, Debug)]
pub struct ChargeAlert {
    pub transaction: Transaction,
    pub account_name: String,
    pub category: Option<Category>,
    pub limit: Money,
}

impl ChargeAlert {
    #[must_use]
    pub fn key(&self) -> SentLogKey {
        SentLogKey {
            subject_id: Some(self.transaction.lineage_id.clone()),
            ..SentLogKey::new(CHARGE_KIND)
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum Alert {
    Threshold(ThresholdAlert),
    Charge(ChargeAlert),
}

impl Alert {
    /// What the sent log dedupes the alert on.
    #[must_use]
    pub fn key(&self) -> SentLogKey {
        match self {
            Self::Threshold(a) => a.key(),
            Self::Charge(a) => a.key(),
        }
    }

    /// Further keys logged as sent with it.
    #[must_use]
    pub fn covers(&self) -> Vec<SentLogKey> {
        match self {
            Self::Threshold(a) => a.covers(),
            Self::Charge(_) => Vec::new(),
        }
    }
}

// --- Pure rules ----------------------------------------------------------------------

/// The thresholds (fractions of `cap`) that `spent` has reached, lowest first and
/// without repeats.
///
/// Each threshold is compared as the decimal it is written as, so $70 of $100 reaches
/// 0.7 although `0.7 * 10000.0` is a little over 7000.
#[must_use]
pub fn crossed_thresholds(spent: Money, cap: Money, thresholds: &[f64]) -> Vec<f64> {
    let mut crossed: Vec<f64> = thresholds
        .iter()
        .copied()
        .filter(|&t| reached(t, cap.cents(), spent.cents()))
        .collect();
    crossed.sort_by(f64::total_cmp);
    crossed.dedup();
    crossed
}

/// `threshold * cap <= spent`, in exact decimal arithmetic.
fn reached(threshold: f64, cap: i64, spent: i64) -> bool {
    // `Display` writes the shortest decimal that reads back as the same f64, never in
    // exponent form, which is the decimal Python's `Decimal(str(t))` sees.
    let text = threshold.to_string();
    let (whole, fraction) = text.split_once('.').unwrap_or((&text, ""));
    let digits = format!("{whole}{fraction}");
    let (Ok(numerator), Ok(places)) = (digits.parse::<i128>(), u32::try_from(fraction.len()))
    else {
        return false;
    };
    let Some(scale) = 10i128.checked_pow(places) else {
        return false;
    };
    match (
        numerator.checked_mul(i128::from(cap)),
        i128::from(spent).checked_mul(scale),
    ) {
        (Some(lhs), Some(rhs)) => lhs <= rhs,
        _ => false,
    }
}

/// True for a current charge whose spend is over `limit`, unless its category doesn't
/// count toward spend. Refunds and other currencies never are.
#[must_use]
pub fn is_large_charge(txn: &Transaction, category: Option<&Category>, limit: Money) -> bool {
    if txn.removed_at.is_some() || txn.amount.currency() != limit.currency() {
        return false;
    }
    if category.is_some_and(|c| !c.counts_toward_spend) {
        return false;
    }
    txn.spend().cents() > limit.cents()
}

/// The single-charge limit for `category`: its own, looked up by its lowercased name
/// in `category_limits`, else `default`. Uncategorized charges use `default`.
#[must_use]
pub fn limit_for(
    category: Option<&Category>,
    default: Money,
    category_limits: &BTreeMap<String, Money>,
) -> Money {
    category
        .and_then(|c| category_limits.get(&c.name.to_lowercase()))
        .copied()
        .unwrap_or(default)
}

/// The periods of `kind` that overlap the last [`RECENT_DAYS`] days and today.
#[must_use]
pub fn recent_periods(kind: PeriodKind, today: Date, week_start: Weekday) -> Vec<Period> {
    let mut period = Period::containing(kind, today - RECENT_DAYS.days(), week_start);
    let mut periods = Vec::new();
    while period.start() <= today {
        periods.push(period);
        period = period.next();
    }
    periods
}

// --- Evaluation ----------------------------------------------------------------------

/// What [`evaluate_alerts`] checks against.
#[derive(Clone, Debug)]
pub struct AlertSettings {
    /// The thresholds of budgets that don't set their own.
    pub thresholds: Vec<f64>,
    pub single_charge_over: Money,
    /// Lowercased category names to their own single-charge limit, replacing
    /// `single_charge_over` for charges in that category.
    pub category_limits: BTreeMap<String, Money>,
    pub week_start: Weekday,
}

/// A recent transaction and the budget category it counts under.
type Categorized = (Transaction, Option<Category>);

/// Every alert that applies to committed data as of `today`, sent or not: threshold
/// alerts first (by period kind, period, category name), then charges, oldest first.
pub fn evaluate_alerts(
    db: &impl Database,
    today: Date,
    settings: &AlertSettings,
) -> Result<Vec<Alert>> {
    let tx = db.begin()?;
    let budget_of = budget_categories_by_transaction_category(&tx)?;
    let accounts: HashMap<_, _> = tx
        .accounts(None, true)?
        .into_iter()
        .map(|a| (a.account_id, a.name))
        .collect();
    let mut everything = tx.transactions(&TransactionFilter {
        since: Some(today - RECENT_DAYS.days()),
        include_superseded: true,
        ..TransactionFilter::default()
    })?;
    everything.reverse(); // oldest first
    let mut superseded = HashSet::new();
    let mut detail_ids = HashSet::new();
    for t in &everything {
        if tx.is_superseded(&t.transaction_id)? {
            superseded.insert(t.transaction_id.clone());
            for link in tx.links_for_settlement(&t.transaction_id)? {
                detail_ids.insert(link.detail_id);
            }
        }
    }
    let mut with_settlements: Vec<Categorized> = Vec::with_capacity(everything.len());
    for t in everything {
        let category = tx
            .current_classification(&t.transaction_id)?
            .and_then(|c| c.transaction_category_id)
            .and_then(|id| budget_of.get(&id).cloned());
        with_settlements.push((t, category));
    }
    let recent: Vec<&Categorized> = with_settlements
        .iter()
        .filter(|(t, _)| !superseded.contains(&t.transaction_id))
        .collect();

    let mut alerts = threshold_alerts(&tx, today, settings, &recent)?;
    // One alert per lineage, in the place of its first member, naming the newest.
    let mut charges: Vec<ChargeAlert> = Vec::new();
    let mut slot: HashMap<String, usize> = HashMap::new();
    for (t, category) in &with_settlements {
        if detail_ids.contains(&t.transaction_id) {
            continue; // the charge that paid for it alerts, once
        }
        let limit = limit_for(
            category.as_ref(),
            settings.single_charge_over,
            &settings.category_limits,
        );
        if !is_large_charge(t, category.as_ref(), limit) {
            continue;
        }
        let alert = ChargeAlert {
            transaction: t.clone(),
            account_name: accounts
                .get(&t.account_id)
                .cloned()
                .unwrap_or_else(|| t.account_id.clone()),
            category: category.clone(),
            limit,
        };
        if let Some(&i) = slot.get(&t.lineage_id) {
            charges[i] = alert;
        } else {
            slot.insert(t.lineage_id.clone(), charges.len());
            charges.push(alert);
        }
    }
    alerts.extend(charges.into_iter().map(Alert::Charge));
    Ok(alerts)
}

fn threshold_alerts(
    tx: &impl Tx,
    today: Date,
    settings: &AlertSettings,
    recent: &[&Categorized],
) -> Result<Vec<Alert>> {
    let mut alerts = Vec::new();
    for kind in PeriodKind::ALL {
        for period in recent_periods(kind, today, settings.week_start) {
            for status in tx.budget_status(&period)? {
                if status.category.is_contribution {
                    continue; // a target: reaching it is no warning
                }
                let cap = status.budget.cap.expect("a budget in effect has a cap");
                let thresholds = status
                    .budget
                    .thresholds
                    .as_deref()
                    .filter(|t| !t.is_empty())
                    .unwrap_or(&settings.thresholds);
                let crossed = crossed_thresholds(status.spent, cap, thresholds);
                if crossed.is_empty() {
                    continue;
                }
                let transaction = newest(recent, status.category.id, &period);
                alerts.push(Alert::Threshold(ThresholdAlert {
                    category: status.category,
                    budget: status.budget,
                    period,
                    spent: status.spent,
                    crossed,
                    transaction,
                }));
            }
        }
    }
    Ok(alerts)
}

/// The newest charge in the category and period.
fn newest(recent: &[&Categorized], category_id: i64, period: &Period) -> Option<Transaction> {
    recent
        .iter()
        .filter(|(t, c)| {
            c.as_ref().is_some_and(|c| c.id == category_id)
                && period.contains(t.period_date())
                && t.spend().cents() > 0
        })
        .map(|(t, _)| t)
        .max_by(|a, b| {
            (a.period_date(), a.first_seen_at, &a.transaction_id).cmp(&(
                b.period_date(),
                b.first_seen_at,
                &b.transaction_id,
            ))
        })
        .cloned()
}

/// The alerts still to send: their key is not logged, or only claimed by a run that
/// stopped more than [`CLAIM_TTL`] before `now`.
pub fn unsent(db: &impl Database, alerts: Vec<Alert>, now: Timestamp) -> Result<Vec<Alert>> {
    let tx = db.begin()?;
    let mut pending = Vec::new();
    for alert in alerts {
        let open = match tx.sent_log_entry(&alert.key())? {
            None => true,
            Some(e) => e.status == SentStatus::Claimed && e.claimed_at < now - CLAIM_TTL,
        };
        if open {
            pending.push(alert);
        }
    }
    Ok(pending)
}

// --- Sending -------------------------------------------------------------------------

/// What [`send_alerts`] did. `error` stopped it; `not_sent` alerts are left for the
/// next run.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct AlertRun {
    pub sent: Vec<Alert>,
    pub error: Option<NotifierError>,
    pub not_sent: usize,
}

/// Sends each alert once. Stops at the first failed send (the mail server is probably
/// down); a later run sends the rest. Storage errors are returned.
pub fn send_alerts(
    db: &impl Database,
    notifier: &dyn Notifier,
    alerts: &[Alert],
    render: impl Fn(&Alert) -> Notification,
    clock: &dyn Clock,
) -> Result<AlertRun> {
    let mut run = AlertRun::default();
    for (index, alert) in alerts.iter().enumerate() {
        match send_once(db, notifier, &render(alert), clock) {
            Ok(crate::domain::notify::SendOutcome::Sent) => run.sent.push(alert.clone()),
            Ok(_) => {}
            Err(Error::Notifier(e)) => {
                tracing::error!("Alert {} not sent: {e}", alert.key());
                run.error = Some(e);
                run.not_sent = alerts.len() - index;
                return Ok(run);
            }
            Err(e) => return Err(e),
        }
    }
    Ok(run)
}
