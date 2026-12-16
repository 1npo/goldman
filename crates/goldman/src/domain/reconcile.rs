//! Linking detail transactions to the card or bank charge that paid for them.
//!
//! A purchase can be on record twice: an Amazon order line or a PayPal payment (a
//! *detail*) and the card charge that paid for it (the *settlement*). Only one may
//! count toward spend. The detail carries the description, so a link from the detail
//! to the settlement hides the settlement from listings and totals (see
//! [`TransactionLink`]).
//!
//! The rule is deliberately conservative. A [`Claim`] is a set of details that one
//! charge should cover. A settlement matches a claim only when its amount equals the
//! claim's total to the cent (same currency), it is on the claim's card when the
//! claim names one, and its date is inside the claim's window. Several candidates are
//! ranked by nearest date, then a merchant that looks like the source's. A tie that
//! survives is reported as ambiguous and nothing is linked. Anything inexact stays
//! counted on both sides and appears in the result.
//!
//! [`reconcile`] writes `auto` links through the transaction it is given and never
//! touches a `manual` one; the caller commits (or doesn't, for a dry run). Running it
//! again changes nothing.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;

use jiff::Timestamp;
use jiff::ToSpan;
use jiff::civil::Date;
use regex::Regex;

use crate::domain::{
    AMAZON_ACCOUNT_ID, Account, Clock, LinkMethod, Money, Transaction, TransactionLink,
};
use crate::error::Result;
use crate::storage::{Database, TransactionFilter, Tx};

/// The Plaid account subtype of a PayPal balance account. Its transactions are
/// details.
pub const PAYPAL_SUBTYPE: &str = "paypal";

/// The days a settlement's date may fall before (`earliest`, negative) and after
/// (`latest`) the claim's date, inclusive.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize)]
pub struct Window {
    pub earliest: i32,
    pub latest: i32,
}

/// Real data: the charge posts 0 to 2 days before the ship date.
pub const AMAZON_WINDOW: Window = Window {
    earliest: -5,
    latest: 3,
};
/// A refund shows as a card credit some days after Amazon's refund date.
pub const AMAZON_REFUND_WINDOW: Window = Window {
    earliest: -3,
    latest: 10,
};
/// Real data: the funding charge is 2 days before to 5 days after the PayPal date
/// (most within a day; -2 is rare, and nothing real needed more than +5).
pub const PAYPAL_WINDOW: Window = Window {
    earliest: -2,
    latest: 5,
};

static AMAZON_MERCHANT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)amazon|amzn").expect("valid regex"));
static PAYPAL_MARKER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)paypal").expect("valid regex"));

/// Details that one settlement should cover.
#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct Claim {
    pub source: ClaimSource,
    pub key: String,
    pub detail_ids: Vec<String>,
    /// Signed like a transaction amount (a purchase is negative), so a matching
    /// settlement has exactly this amount.
    pub total: Money,
    pub on: Date,
    pub window: Window,
    /// The card that paid, when the source knows it.
    pub card_last4: Option<String>,
    /// Claims sharing a group (an order) may be charged together as one lump.
    pub group: Option<String>,
    /// Link only when exactly one candidate exists (no tie-breaking).
    pub unique_only: bool,
}

/// Where details come from.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ClaimSource {
    /// Order lines and refunds from an Amazon export, on the Amazon account.
    Amazon,
    /// Payments on a PayPal account.
    PayPal,
}

impl ClaimSource {
    pub const ALL: [Self; 2] = [Self::Amazon, Self::PayPal];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Amazon => "amazon",
            Self::PayPal => "paypal",
        }
    }

    /// Whether transactions on `account` are this source's details.
    #[must_use]
    pub fn handles(self, account: &Account) -> bool {
        match self {
            Self::Amazon => account.account_id == AMAZON_ACCOUNT_ID,
            Self::PayPal => account.subtype.as_deref() == Some(PAYPAL_SUBTYPE),
        }
    }

    /// Whether a settlement looks like this source's merchant.
    #[must_use]
    pub fn looks_like(self, txn: &Transaction) -> bool {
        let text = format!(
            "{} {}",
            txn.merchant_name.as_deref().unwrap_or(""),
            txn.name
        );
        match self {
            Self::Amazon => AMAZON_MERCHANT.is_match(&text),
            Self::PayPal => PAYPAL_MARKER.is_match(&text) || paypal_processor(txn),
        }
    }

    /// The claims the (unlinked) details make. Pending, removed, and zero-amount
    /// details make none.
    ///
    /// Amazon: order lines grouped by (order, ship day), one claim each, on the card
    /// the lines name if they all name one; each refund is its own claim. PayPal: each
    /// payment is its own claim, on any card (PayPal doesn't say which paid).
    #[must_use]
    pub fn claims_from(self, details: &[Transaction]) -> Vec<Claim> {
        let live = details
            .iter()
            .filter(|t| !t.pending && t.removed_at.is_none());
        let claims = match self {
            Self::Amazon => amazon_claims(live),
            Self::PayPal => live
                .map(|t| Claim {
                    source: self,
                    key: t.transaction_id.clone(),
                    detail_ids: vec![t.transaction_id.clone()],
                    total: t.amount,
                    on: t.date,
                    window: PAYPAL_WINDOW,
                    card_last4: None,
                    group: None,
                    unique_only: false,
                })
                .collect(),
        };
        claims
            .into_iter()
            .filter(|c| c.total.cents() != 0)
            .collect()
    }
}

/// The top-level keys of the transaction's raw JSON, if it holds an object.
fn raw(txn: &Transaction) -> serde_json::Map<String, serde_json::Value> {
    match serde_json::from_str(&txn.raw_json) {
        Ok(serde_json::Value::Object(map)) => map,
        _ => serde_json::Map::new(),
    }
}

fn raw_text(txn: &Transaction, key: &str) -> Option<String> {
    raw(txn)
        .get(key)
        .and_then(serde_json::Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn paypal_processor(txn: &Transaction) -> bool {
    raw(txn)
        .get("payment_meta")
        .and_then(|m| m.get("payment_processor"))
        .and_then(serde_json::Value::as_str)
        .is_some_and(|p| PAYPAL_MARKER.is_match(p))
}

fn amazon_claims<'a>(details: impl Iterator<Item = &'a Transaction>) -> Vec<Claim> {
    let mut shipments: BTreeMap<(String, Date), Vec<&Transaction>> = BTreeMap::new();
    let mut claims = Vec::new();
    for t in details {
        if t.transaction_id.starts_with("amazon:refund:") {
            claims.push(Claim {
                source: ClaimSource::Amazon,
                key: t.transaction_id.clone(),
                detail_ids: vec![t.transaction_id.clone()],
                total: t.amount,
                on: t.date,
                window: AMAZON_REFUND_WINDOW,
                card_last4: None,
                group: None,
                unique_only: true,
            });
        } else if let Some(order) = raw_text(t, "Order ID") {
            shipments.entry((order, t.date)).or_default().push(t);
        }
    }
    for ((order, day), lines) in shipments {
        let cards: HashSet<_> = lines.iter().map(|t| raw_text(t, "card_last4")).collect();
        let card = if cards.len() == 1 {
            cards.into_iter().next().flatten()
        } else {
            None
        };
        let mut detail_ids: Vec<_> = lines.iter().map(|t| t.transaction_id.clone()).collect();
        detail_ids.sort();
        claims.push(Claim {
            source: ClaimSource::Amazon,
            key: format!("amazon:{order}:{day}"),
            detail_ids,
            total: Money::new(
                lines.iter().map(|t| t.amount.cents()).sum(),
                lines[0].amount.currency(),
            ),
            on: day,
            window: AMAZON_WINDOW,
            unique_only: card.is_none(),
            card_last4: card,
            group: Some(order),
        });
    }
    claims
}

/// Whether transactions on `account` are details (Amazon, PayPal), never charges.
#[must_use]
pub fn is_detail_account(account: &Account) -> bool {
    ClaimSource::ALL.iter().any(|s| s.handles(account))
}

// --- Results -------------------------------------------------------------------------

#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct LinkedClaim {
    pub claim: Claim,
    pub settlement_id: String,
    pub confidence: f64,
}

#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct AmbiguousClaim {
    pub claim: Claim,
    pub candidate_ids: Vec<String>,
}

/// A charge that looks like a source's merchant but no details explain.
#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct UnmatchedCharge {
    pub transaction_id: String,
    pub amount: Money,
    pub on: Date,
    pub source: ClaimSource,
}

/// What a run did.
#[derive(Clone, PartialEq, Debug, Default, serde::Serialize)]
pub struct ReconcileResult {
    pub linked: Vec<LinkedClaim>,
    pub ambiguous: Vec<AmbiguousClaim>,
    pub unmatched_claims: Vec<Claim>,
    pub unmatched_charges: Vec<UnmatchedCharge>,
    /// Auto links removed because the charge or a detail changed or went away.
    pub dropped_stale: usize,
    /// Settlements whose manual links no longer add up to the charge (kept).
    pub stale_manual: Vec<String>,
}

impl ReconcileResult {
    /// The total of the linked claims, as a positive amount.
    #[must_use]
    pub fn linked_dollars(&self) -> Money {
        Money::usd(
            self.linked
                .iter()
                .map(|l| l.claim.total.cents().abs())
                .sum(),
        )
    }
}

// --- Matching (pure) -----------------------------------------------------------------

fn offset(claim: &Claim, settlement: &Transaction) -> i32 {
    (settlement.period_date() - claim.on).get_days()
}

/// Whether the settlement's date is inside the claim's window.
#[must_use]
pub fn in_window(claim: &Claim, settlement: &Transaction) -> bool {
    (claim.window.earliest..=claim.window.latest).contains(&offset(claim, settlement))
}

/// A candidate settlement and its account's mask.
type Candidate = (Transaction, Option<String>);

/// The settlements that could pay for `claim`: exact amount, in the window, on the
/// claim's card when it names one.
fn eligible<'a>(
    claim: &Claim,
    pool: impl IntoIterator<Item = &'a Candidate>,
) -> Vec<&'a Transaction> {
    pool.into_iter()
        .filter(|(t, mask)| {
            t.amount == claim.total
                && in_window(claim, t)
                && claim
                    .card_last4
                    .as_ref()
                    .is_none_or(|card| mask.as_ref() == Some(card))
        })
        .map(|(t, _)| t)
        .collect()
}

/// What to do with a claim's eligible settlements.
enum Choice<'a> {
    None,
    Link(&'a Transaction),
    Tied(Vec<&'a Transaction>),
}

fn choose<'a>(claim: &Claim, found: &[&'a Transaction]) -> Choice<'a> {
    match found {
        [] => Choice::None,
        [only] => Choice::Link(only),
        _ if claim.unique_only => Choice::Tied(found.to_vec()),
        _ => {
            // Smaller is better: nearest date, then a merchant that looks right. (The
            // card is already a filter in `eligible`.)
            let rank = |t: &Transaction| (offset(claim, t).abs(), !claim.source.looks_like(t));
            let mut ranked = found.to_vec();
            ranked.sort_by(|a, b| (rank(a), &a.transaction_id).cmp(&(rank(b), &b.transaction_id)));
            let best = rank(ranked[0]);
            let tied: Vec<_> = ranked.into_iter().filter(|t| rank(t) == best).collect();
            if tied.len() == 1 {
                Choice::Link(tied[0])
            } else {
                Choice::Tied(tied)
            }
        }
    }
}

/// One claim for several of an order's claims charged together, dated at the
/// earliest, with a window wide enough for every member's.
fn lump(claims: &[&Claim]) -> Claim {
    let first = claims
        .iter()
        .min_by_key(|c| c.on)
        .expect("a lump has members");
    let shift = |c: &Claim| (c.on - first.on).get_days();
    let cards: HashSet<_> = claims.iter().map(|c| c.card_last4.clone()).collect();
    let mut keys: Vec<_> = claims.iter().map(|c| c.key.as_str()).collect();
    keys.sort_unstable();
    let mut detail_ids: Vec<_> = claims.iter().flat_map(|c| c.detail_ids.clone()).collect();
    detail_ids.sort();
    Claim {
        source: first.source,
        key: keys.join("+"),
        detail_ids,
        total: Money::new(
            claims.iter().map(|c| c.total.cents()).sum(),
            first.total.currency(),
        ),
        on: first.on,
        window: Window {
            earliest: claims
                .iter()
                .map(|c| shift(c) + c.window.earliest)
                .min()
                .unwrap_or(0),
            latest: claims
                .iter()
                .map(|c| shift(c) + c.window.latest)
                .max()
                .unwrap_or(0),
        },
        card_last4: if cards.len() == 1 {
            cards.into_iter().next().flatten()
        } else {
            None
        },
        group: first.group.clone(),
        unique_only: claims.iter().any(|c| c.unique_only),
    }
}

// --- Running -------------------------------------------------------------------------

/// Frees the details of auto links whose charge is gone or no longer equals the sum
/// of its live details; reports manual links that no longer add up (and keeps them).
fn drop_stale(tx: &mut impl Tx, result: &mut ReconcileResult) -> Result<()> {
    for settlement_id in tx.settlements_with_links()? {
        let settlement = tx
            .transaction(&settlement_id)?
            .filter(|t| t.removed_at.is_none());
        let links = tx.links_for_settlement(&settlement_id)?;
        let mut details = Vec::new();
        for link in &links {
            if let Some(d) = tx
                .transaction(&link.detail_id)?
                .filter(|d| d.removed_at.is_none())
            {
                details.push(d);
            }
        }
        if let Some(s) = &settlement {
            if details.is_empty() {
                continue;
            }
            let currency = s.amount.currency();
            let same_currency = details.iter().all(|d| d.amount.currency() == currency);
            let total: i64 = details.iter().map(|d| d.amount.cents()).sum();
            if same_currency && s.amount.cents() == total {
                continue;
            }
        }
        for link in &links {
            if link.method == LinkMethod::Auto {
                tx.remove_link(&link.detail_id)?;
                result.dropped_stale += 1;
            }
        }
        if settlement.is_some() && links.iter().any(|l| l.method == LinkMethod::Manual) {
            result.stale_manual.push(settlement_id);
        }
    }
    Ok(())
}

/// The unlinked, posted charges on live, non-detail accounts dated from `since`.
fn candidates(
    tx: &impl Tx,
    since: Date,
    accounts: &HashMap<String, Account>,
) -> Result<Vec<Candidate>> {
    let linked: HashSet<_> = tx.settlements_with_links()?.into_iter().collect();
    let mut pool = Vec::new();
    for t in tx.transactions(&TransactionFilter {
        since: Some(since),
        ..TransactionFilter::default()
    })? {
        let Some(account) = accounts.get(&t.account_id) else {
            continue;
        };
        if t.pending
            || linked.contains(&t.transaction_id)
            || is_detail_account(account)
            || account.retired_at.is_some()
            || tx.link_for_detail(&t.transaction_id)?.is_some()
        {
            continue;
        }
        pool.push((t, account.mask.clone()));
    }
    Ok(pool)
}

/// Links every unlinked claim that has exactly one best settlement, at time `now`.
/// Claims dated before `since` are left alone. The caller commits.
pub fn reconcile(tx: &mut impl Tx, now: Timestamp, since: Option<Date>) -> Result<ReconcileResult> {
    let mut result = ReconcileResult::default();
    drop_stale(tx, &mut result)?;
    let accounts: HashMap<_, _> = tx
        .accounts(None, true)?
        .into_iter()
        .map(|a| (a.account_id.clone(), a))
        .collect();
    let mut account_ids: Vec<_> = accounts.keys().cloned().collect();
    account_ids.sort();

    let mut claims = Vec::new();
    for source in ClaimSource::ALL {
        let mut details = Vec::new();
        for id in account_ids
            .iter()
            .filter(|id| source.handles(&accounts[*id]))
        {
            for t in tx.transactions(&TransactionFilter {
                account_id: Some(id.clone()),
                ..TransactionFilter::default()
            })? {
                if tx.link_for_detail(&t.transaction_id)?.is_none() {
                    details.push(t);
                }
            }
        }
        claims.extend(
            source
                .claims_from(&details)
                .into_iter()
                .filter(|c| since.is_none_or(|s| c.on >= s)),
        );
    }
    claims.sort_by(|a, b| (a.on, &a.key).cmp(&(b.on, &b.key)));
    let Some(start) = claims
        .iter()
        .map(|c| c.on + i64::from(c.window.earliest).days())
        .min()
    else {
        return Ok(result);
    };
    let pool = candidates(tx, start, &accounts)?;
    let mut matcher = Matcher {
        pool: &pool,
        taken: HashSet::new(),
        now,
    };

    let mut left = Vec::new();
    for claim in claims {
        if !matcher.attempt(tx, &claim, &mut result)? {
            left.push(claim);
        }
    }

    // Shipments of one order that found no charge may have been charged together.
    let mut by_group: BTreeMap<&str, Vec<&Claim>> = BTreeMap::new();
    for claim in &left {
        if let Some(group) = &claim.group {
            by_group.entry(group).or_default().push(claim);
        }
    }
    let mut lumped = HashSet::new();
    for members in by_group.values().filter(|m| m.len() >= 2) {
        if matcher.attempt(tx, &lump(members), &mut result)? {
            lumped.extend(members.iter().map(|c| c.key.clone()));
        }
    }
    result
        .unmatched_claims
        .extend(left.iter().filter(|c| !lumped.contains(&c.key)).cloned());

    for (t, _) in &pool {
        if matcher.taken.contains(&t.transaction_id) {
            continue;
        }
        for source in ClaimSource::ALL {
            if source.looks_like(t) {
                result.unmatched_charges.push(UnmatchedCharge {
                    transaction_id: t.transaction_id.clone(),
                    amount: t.amount,
                    on: t.period_date(),
                    source,
                });
            }
        }
    }
    Ok(result)
}

/// The candidate pool and which of its charges are spoken for.
struct Matcher<'a> {
    pool: &'a [Candidate],
    taken: HashSet<String>,
    now: Timestamp,
}

impl Matcher<'_> {
    /// Links the claim, or records it as ambiguous. False when no charge could pay
    /// for it.
    fn attempt(
        &mut self,
        tx: &mut impl Tx,
        claim: &Claim,
        result: &mut ReconcileResult,
    ) -> Result<bool> {
        let detail_ids: Vec<&str> = claim.detail_ids.iter().map(String::as_str).collect();
        let rejected = tx.rejected_for(&detail_ids)?;
        let open = |t: &Transaction| !rejected.contains(&t.transaction_id);
        let free = self
            .pool
            .iter()
            .filter(|(t, _)| !self.taken.contains(&t.transaction_id) && open(t));
        let found = eligible(claim, free);
        match choose(claim, &found) {
            Choice::Link(settlement) => {
                let confidence = if found.len() == 1 { 1.0 } else { 0.9 };
                for detail_id in &claim.detail_ids {
                    tx.add_link(&TransactionLink {
                        detail_id: detail_id.clone(),
                        settlement_id: settlement.transaction_id.clone(),
                        method: LinkMethod::Auto,
                        created_at: self.now,
                        confidence: Some(confidence),
                    })?;
                }
                self.taken.insert(settlement.transaction_id.clone());
                result.linked.push(LinkedClaim {
                    claim: claim.clone(),
                    settlement_id: settlement.transaction_id.clone(),
                    confidence,
                });
                Ok(true)
            }
            Choice::Tied(tied) => {
                let ids: Vec<_> = tied.iter().map(|t| t.transaction_id.clone()).collect();
                self.taken.extend(ids.iter().cloned());
                result.ambiguous.push(AmbiguousClaim {
                    claim: claim.clone(),
                    candidate_ids: ids,
                });
                Ok(true)
            }
            Choice::None => {
                // Every candidate is spoken for: reported, never guessed.
                let claimed: Vec<_> = eligible(claim, self.pool)
                    .into_iter()
                    .filter(|t| self.taken.contains(&t.transaction_id) && open(t))
                    .map(|t| t.transaction_id.clone())
                    .collect();
                if claimed.is_empty() {
                    return Ok(false);
                }
                result.ambiguous.push(AmbiguousClaim {
                    claim: claim.clone(),
                    candidate_ids: claimed,
                });
                Ok(true)
            }
        }
    }
}

/// [`reconcile`] in its own transaction, committed unless `dry_run`.
pub fn reconcile_database(
    db: &impl Database,
    clock: &dyn Clock,
    since: Option<Date>,
    dry_run: bool,
) -> Result<ReconcileResult> {
    let mut tx = db.begin()?;
    let result = reconcile(&mut tx, clock.now().timestamp(), since)?;
    if !dry_run {
        tx.commit()?;
    }
    Ok(result)
}
