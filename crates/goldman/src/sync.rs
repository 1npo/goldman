//! Syncing: fetch what Plaid has for each linked Item, store it, then link, classify,
//! and alert on what changed.
//!
//! [`sync_item`] reads the Item's cursor, fetches every page with no transaction
//! open, then applies all pages and the new cursor in **one** transaction. An error
//! before the commit leaves the old cursor in place, so syncing again is always safe.
//!
//! Linking a removed bank again (and Replace): the new Item downloads history that
//! goldman already has, so each account it takes over is retired and hidden from the
//! new account's first day on, and what the user set on the hidden rows (a category, a
//! link, an unlinked pair) moves to their new copies.
//!
//! Pending → posted: Plaid reports the posted transaction as new, with
//! `pending_transaction_id` naming the pending one (which it also removes). The posted
//! transaction joins the pending one's lineage and inherits its category, and the
//! pending one is soft-removed if Plaid hasn't removed it already.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Duration;

use jiff::Timestamp;
use jiff::civil::Date;

use crate::domain::alerts::{Alert, AlertRun, AlertSettings, evaluate_alerts, send_alerts, unsent};
use crate::domain::classify::{Classifier, ClassifySummary, classify_transactions};
use crate::domain::notify::{Notification, Notifier};
use crate::domain::reconcile::reconcile_database;
use crate::domain::refunds::link_refunds_in;
use crate::domain::{
    Account, BalanceSnapshot, Classification, ClassificationSource, Clock, Item, ItemSource,
    ItemStatus, LinkMethod, Money, RefundLink, SyncCursor, Transaction, TransactionLink,
};
use crate::error::{Error, Result};
use crate::secrets::Secret;
use crate::services::plaid::{
    AccountInfo, MUTATION_DURING_PAGINATION, Plaid, PlaidError, PlaidTransaction, SyncPage,
};
use crate::services::tokens::{Resume, TokenEntry};
use crate::storage::{Database, TransactionFilter, Tx};

/// Times a sync starts over after the data changed mid-pagination.
pub const MAX_RESTARTS: usize = 3;
/// Tries per Plaid call while it fails with a transient error.
pub const MAX_ATTEMPTS: u32 = 3;
/// The wait before the second try; it doubles for each later one.
pub const BACKOFF: Duration = Duration::from_secs(2);

/// Waits between retries. Production passes [`std::thread::sleep`]; tests record.
pub type Sleep<'a> = &'a dyn Fn(Duration);

/// An Item to sync: its id, its access token, and what the token store knows.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkedItem {
    pub item_id: String,
    pub access_token: Secret,
    pub institution_id: Option<String>,
    pub institution_name: Option<String>,
    /// Items this one replaced (a duplicate relink); see [`sync_item`].
    pub replaces: Vec<String>,
    /// The accounts this one takes over; `None` hides what `replaces` had by Item.
    pub resumes: Option<Vec<Resume>>,
}

impl LinkedItem {
    /// The institution's name, else the Item id: how messages name the Item.
    #[must_use]
    pub fn label(&self) -> &str {
        self.institution_name.as_deref().unwrap_or(&self.item_id)
    }
}

impl From<TokenEntry> for LinkedItem {
    fn from(entry: TokenEntry) -> Self {
        Self {
            item_id: entry.item_id,
            access_token: entry.access_token,
            institution_id: entry.institution_id,
            institution_name: entry.institution_name,
            replaces: entry.replaces,
            resumes: entry.resumes,
        }
    }
}

/// What one sync changed. The id lists are what to classify and alert on.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct SyncResult {
    pub item_id: String,
    pub added: usize,
    pub modified: usize,
    pub removed: usize,
    pub new_transaction_ids: Vec<String>,
    /// Changed transactions that weren't new in this sync, each once.
    pub modified_transaction_ids: Vec<String>,
}

// --- Fetching ---------------------------------------------------------------------

/// `call()`, tried up to [`MAX_ATTEMPTS`] times while Plaid fails transiently.
fn retrying<T>(
    sleep: Sleep,
    mut call: impl FnMut() -> Result<T, PlaidError>,
) -> Result<T, PlaidError> {
    let mut delay = BACKOFF;
    for attempt in 1.. {
        match call() {
            Err(e) if e.transient && attempt < MAX_ATTEMPTS => {
                tracing::warn!("{e}; retrying in {} s", delay.as_secs());
                sleep(delay);
                delay *= 2;
            }
            result => return result,
        }
    }
    unreachable!("the loop returns by the last attempt")
}

/// Every page after `start`, or `None` when Plaid's data changed mid-pagination.
fn fetch_all(
    plaid: &impl Plaid,
    item: &LinkedItem,
    start: Option<&str>,
    sleep: Sleep,
) -> Result<Option<Vec<SyncPage>>, PlaidError> {
    let mut pages: Vec<SyncPage> = Vec::new();
    loop {
        let cursor = pages.last().map_or(start, |p| Some(p.next_cursor.as_str()));
        let page = match retrying(sleep, || {
            plaid.sync_transactions(&item.access_token, cursor)
        }) {
            Err(e) if e.code.as_deref() == Some(MUTATION_DURING_PAGINATION) => {
                tracing::info!(
                    "{}: data changed during pagination; restarting",
                    item.label()
                );
                return Ok(None);
            }
            result => result?,
        };
        let more = page.has_more;
        pages.push(page);
        if !more {
            return Ok(Some(pages));
        }
    }
}

/// The Item's accounts with their balances. A failure is logged and gives none: the
/// transactions are worth storing without them.
fn fetch_balances(plaid: &impl Plaid, item: &LinkedItem, sleep: Sleep) -> Vec<AccountInfo> {
    retrying(sleep, || plaid.get_accounts(&item.access_token)).unwrap_or_else(|e| {
        tracing::warn!("{}: could not read balances: {e}", item.label());
        Vec::new()
    })
}

fn stored_cursor(tx: &impl Tx, item_id: &str) -> Result<Option<String>> {
    Ok(tx.sync_cursor(item_id)?.map(|c| c.cursor))
}

// --- Applying ---------------------------------------------------------------------

#[derive(Default)]
struct Tally {
    new: Vec<String>,
    modified: Vec<String>,
    removed: usize,
}

impl Tally {
    fn result(self, item_id: &str) -> SyncResult {
        let mut modified: Vec<String> = Vec::new();
        for id in self.modified {
            if !self.new.contains(&id) && !modified.contains(&id) {
                modified.push(id);
            }
        }
        SyncResult {
            item_id: item_id.to_owned(),
            added: self.new.len(),
            modified: modified.len(),
            removed: self.removed,
            new_transaction_ids: self.new,
            modified_transaction_ids: modified,
        }
    }
}

/// Stores the Item if it is new; a good sync clears `login_required`.
fn ensure_item(tx: &mut impl Tx, item: &LinkedItem, now: Timestamp) -> Result<()> {
    match tx.item(&item.item_id)? {
        None => tx.upsert_item(&Item {
            item_id: item.item_id.clone(),
            institution_id: item.institution_id.clone(),
            institution_name: item.institution_name.clone(),
            status: ItemStatus::Ok,
            error_code: None,
            updated_at: now,
            source: ItemSource::Plaid,
        }),
        Some(stored) if stored.status == ItemStatus::LoginRequired => {
            tx.set_item_status(&item.item_id, ItemStatus::Ok, None, now)
        }
        Some(_) => Ok(()),
    }
}

/// Stores each account's details, keeping when it was retired.
fn upsert_accounts<'a>(
    tx: &mut impl Tx,
    item_id: &str,
    accounts: impl IntoIterator<Item = &'a AccountInfo>,
) -> Result<()> {
    for info in accounts {
        let retired_at = tx.account(&info.account_id)?.and_then(|a| a.retired_at);
        tx.upsert_account(&Account {
            account_id: info.account_id.clone(),
            item_id: item_id.to_owned(),
            name: info.name.clone(),
            official_name: info.official_name.clone(),
            mask: info.mask.clone(),
            kind: info.kind.clone(),
            subtype: info.subtype.clone(),
            retired_at,
        })?;
    }
    Ok(())
}

/// One snapshot per live account that reported any balance.
fn snapshot_balances(tx: &mut impl Tx, balances: &[AccountInfo], now: Timestamp) -> Result<()> {
    for info in balances {
        let live = tx
            .account(&info.account_id)?
            .is_some_and(|a| a.retired_at.is_none());
        let reported = [
            info.current_balance,
            info.available_balance,
            info.credit_limit,
        ];
        if live && reported.iter().any(Option::is_some) {
            tx.add_balance(&BalanceSnapshot {
                account_id: info.account_id.clone(),
                taken_at: now,
                current: info.current_balance,
                available: info.available_balance,
                limit: info.credit_limit,
            })?;
        }
    }
    Ok(())
}

/// The posted transaction takes the pending one's category, if it had one.
fn inherit_category(tx: &mut impl Tx, pending: &Transaction, posted: &Transaction) -> Result<()> {
    let Some(previous) = tx.current_classification(&pending.transaction_id)? else {
        return Ok(());
    };
    if previous.transaction_category_id.is_none() {
        return Ok(());
    }
    tx.insert_classification(&Classification {
        confidence: previous.confidence,
        ..Classification::new(
            &posted.transaction_id,
            previous.transaction_category_id,
            ClassificationSource::Inherited,
            posted.updated_at,
        )
    })?;
    Ok(())
}

fn upsert(tx: &mut impl Tx, p: &PlaidTransaction, now: Timestamp, tally: &mut Tally) -> Result<()> {
    let stored = tx.transaction(&p.transaction_id)?;
    let pending = match &p.pending_transaction_id {
        Some(id) => tx.transaction(id)?,
        None => None,
    };
    let (lineage_id, first_seen_at, removed_at) = if let Some(s) = &stored {
        (s.lineage_id.clone(), s.first_seen_at, s.removed_at)
    } else {
        let lineage = match (&pending, &p.pending_transaction_id) {
            (Some(pending), _) => pending.lineage_id.clone(),
            (None, Some(pending_id)) => pending_id.clone(),
            (None, None) => p.transaction_id.clone(),
        };
        (lineage, now, None)
    };
    let txn = Transaction {
        transaction_id: p.transaction_id.clone(),
        account_id: p.account_id.clone(),
        lineage_id,
        pending_transaction_id: p.pending_transaction_id.clone(),
        amount: p.amount,
        date: p.date,
        authorized_date: p.authorized_date,
        name: p.name.clone(),
        merchant_name: p.merchant_name.clone(),
        pfc_primary: p.pfc_primary.clone(),
        pfc_detailed: p.pfc_detailed.clone(),
        pending: p.pending,
        raw_json: p.raw_json.clone(),
        first_seen_at,
        updated_at: now,
        removed_at,
    };
    tx.upsert_transaction(&txn)?;
    if stored.is_some() {
        tally.modified.push(txn.transaction_id);
        return Ok(());
    }
    tally.new.push(txn.transaction_id.clone());
    if let Some(pending) = pending {
        inherit_category(tx, &pending, &txn)?;
        tx.mark_removed(&pending.transaction_id, now)?;
    }
    Ok(())
}

fn remove(tx: &mut impl Tx, transaction_id: &str, now: Timestamp, tally: &mut Tally) -> Result<()> {
    match tx.mark_removed(transaction_id, now) {
        Ok(_) => tally.removed += 1,
        Err(Error::NotFound(_)) => {
            tracing::debug!("Plaid removed {transaction_id}, which goldman never stored");
        }
        Err(e) => return Err(e),
    }
    Ok(())
}

/// The account's transactions that aren't removed.
fn account_transactions(tx: &impl Tx, account_id: &str) -> Result<Vec<Transaction>> {
    tx.transactions(&TransactionFilter {
        account_id: Some(account_id.to_owned()),
        include_superseded: true,
        ..TransactionFilter::default()
    })
}

/// The Item's transactions that aren't removed, on all its accounts.
fn item_transactions(tx: &impl Tx, item_id: &str) -> Result<Vec<Transaction>> {
    let mut all = Vec::new();
    for account in tx.accounts(Some(item_id), true)? {
        all.extend(account_transactions(tx, &account.account_id)?);
    }
    Ok(all)
}

/// Retires what `item` replaced or takes over without counting history twice. This
/// runs on every sync, because a later historical update can move the new history's
/// first day earlier, and then hides more.
fn retire_replaced(tx: &mut impl Tx, item: &LinkedItem, now: Timestamp) -> Result<()> {
    for old_id in &item.replaces {
        let Some(old) = tx.item(old_id)? else {
            continue;
        };
        if old.status != ItemStatus::Removed {
            tx.set_item_status(old_id, ItemStatus::Removed, None, now)?;
        }
        tx.retire_accounts(old_id, now)?;
    }
    match &item.resumes {
        Some(resumes) => take_over(tx, resumes, now),
        None => hide_replaced_items(tx, item, now),
    }
}

/// For a link made before goldman recorded which accounts it takes over: the new Item
/// downloads the same history again, so the replaced Items' transactions dated on or
/// after its earliest one are soft-removed.
fn hide_replaced_items(tx: &mut impl Tx, item: &LinkedItem, now: Timestamp) -> Result<()> {
    let Some(cutoff) = first_day(&item_transactions(tx, &item.item_id)?) else {
        return Ok(());
    };
    for old_id in &item.replaces {
        let overlap: Vec<Transaction> = item_transactions(tx, old_id)?
            .into_iter()
            .filter(|t| t.date >= cutoff)
            .collect();
        for t in &overlap {
            tx.mark_removed(&t.transaction_id, now)?;
        }
        if !overlap.is_empty() {
            tracing::info!(
                "Hid {} transactions of replaced Item {old_id} dated {cutoff} or later",
                overlap.len()
            );
        }
    }
    Ok(())
}

fn first_day(transactions: &[Transaction]) -> Option<Date> {
    transactions.iter().map(|t| t.date).min()
}

/// Retires each old account `resumes` names and soft-removes its transactions dated on
/// or after its new account's earliest one, carrying over what the user set on them.
fn take_over(tx: &mut impl Tx, resumes: &[Resume], now: Timestamp) -> Result<()> {
    // One new account can take over several old ones (a bank linked again twice).
    let mut taking: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for resume in resumes {
        taking
            .entry(&resume.account_id)
            .or_default()
            .push(&resume.takes_over);
    }
    let mut hidden = Vec::new();
    let mut copies = HashMap::new();
    for (new_id, old_ids) in taking {
        let new = account_transactions(tx, new_id)?;
        let cutoff = first_day(&new);
        let mut overlap = Vec::new();
        // An account that took itself over would hide all of its own history.
        for old_id in old_ids.into_iter().filter(|old| *old != new_id) {
            let Some(old) = tx.account(old_id)? else {
                continue;
            };
            if old.retired_at.is_none() {
                tx.upsert_account(&Account {
                    retired_at: Some(now),
                    ..old
                })?;
            }
            if let Some(cutoff) = cutoff {
                let old = account_transactions(tx, old_id)?;
                overlap.extend(old.into_iter().filter(|t| t.date >= cutoff));
            }
        }
        copies.extend(copies_of(&overlap, &new));
        hidden.extend(overlap);
    }
    if hidden.is_empty() {
        return Ok(());
    }
    for t in &hidden {
        tx.mark_removed(&t.transaction_id, now)?;
    }
    tracing::info!(
        "Hid {} transactions that a new link downloads again",
        hidden.len()
    );
    carry_over(tx, &hidden, &copies, now)
}

/// What a transaction and its copy share.
fn likeness(t: &Transaction) -> (Date, Money, &str) {
    (t.date, t.amount, &t.name)
}

/// The id of the one transaction with each likeness; `None` for a likeness several share.
fn lone(transactions: &[Transaction]) -> HashMap<(Date, Money, &str), Option<&str>> {
    let mut found = HashMap::new();
    for t in transactions {
        found
            .entry(likeness(t))
            .and_modify(|id| *id = None)
            .or_insert(Some(t.transaction_id.as_str()));
    }
    found
}

/// Each hidden transaction's copy, by id: the new one with its date, amount, and
/// description, when there is exactly one of each.
fn copies_of(hidden: &[Transaction], new: &[Transaction]) -> HashMap<String, String> {
    let new = lone(new);
    lone(hidden)
        .into_iter()
        .filter_map(|(like, old)| Some((old?.to_owned(), new.get(&like).copied()??.to_owned())))
        .collect()
}

/// The rows a sync just hid, and their copies among the new ones.
struct Hidden<'a> {
    ids: HashSet<&'a str>,
    copies: &'a HashMap<String, String>,
}

impl Hidden<'_> {
    fn has(&self, id: &str) -> bool {
        self.ids.contains(id)
    }

    /// Where one side of a pair is now: its copy if it was hidden, itself if it is
    /// still there, else nowhere.
    fn now_at(&self, tx: &impl Tx, id: &str) -> Result<Option<String>> {
        if self.has(id) {
            return Ok(self.copies.get(id).cloned());
        }
        Ok(tx
            .transaction(id)?
            .filter(|t| t.removed_at.is_none())
            .map(|t| t.transaction_id))
    }
}

/// Moves what the user set on the `hidden` rows to their `copies`, where a choice
/// already on a copy wins, and leaves no link on a hidden row. Automatic links are
/// only deleted: reconciling finds them again.
fn carry_over(
    tx: &mut impl Tx,
    hidden: &[Transaction],
    copies: &HashMap<String, String>,
    now: Timestamp,
) -> Result<()> {
    carry_categories(tx, hidden, copies, now)?;
    let hidden = Hidden {
        ids: hidden.iter().map(|t| t.transaction_id.as_str()).collect(),
        copies,
    };
    carry_charge_links(tx, &hidden)?;
    carry_refund_links(tx, &hidden)?;
    carry_unlinked_pairs(tx, &hidden, now)
}

/// The transaction's category, if the user chose it: by hand, or on the pending
/// transaction it was inherited from.
fn chosen_by_hand(tx: &impl Tx, t: &Transaction) -> Result<Option<Classification>> {
    let Some(current) = tx.current_classification(&t.transaction_id)? else {
        return Ok(None);
    };
    match current.source {
        ClassificationSource::Manual => Ok(Some(current)),
        ClassificationSource::Inherited => {
            for earlier in tx.lineage(&t.lineage_id)? {
                let was = tx.current_classification(&earlier.transaction_id)?;
                if was.is_some_and(|w| {
                    w.source == ClassificationSource::Manual
                        && w.transaction_category_id == current.transaction_category_id
                }) {
                    return Ok(Some(current));
                }
            }
            Ok(None)
        }
        ClassificationSource::Rule | ClassificationSource::Jev => Ok(None),
    }
}

fn carry_categories(
    tx: &mut impl Tx,
    hidden: &[Transaction],
    copies: &HashMap<String, String>,
    now: Timestamp,
) -> Result<()> {
    for old in hidden {
        let Some(copy) = copies.get(&old.transaction_id) else {
            continue;
        };
        let Some(choice) = chosen_by_hand(tx, old)? else {
            continue;
        };
        let Some(copy) = tx.transaction(copy)? else {
            continue;
        };
        if chosen_by_hand(tx, &copy)?.is_some() {
            continue;
        }
        tx.insert_classification(&Classification {
            confidence: choice.confidence,
            ..Classification::new(
                &copy.transaction_id,
                choice.transaction_category_id,
                ClassificationSource::Manual,
                now,
            )
        })?;
    }
    Ok(())
}

/// Whether the transaction has a charge link the user made, to a charge still there.
fn linked_by_hand(tx: &impl Tx, detail_id: &str) -> Result<bool> {
    let Some(link) = tx.link_for_detail(detail_id)? else {
        return Ok(false);
    };
    Ok(link.method == LinkMethod::Manual
        && tx
            .transaction(&link.settlement_id)?
            .is_some_and(|t| t.removed_at.is_none()))
}

/// Whether the user linked a purchase that is still there to the charge.
fn explained_by_hand(tx: &impl Tx, settlement_id: &str) -> Result<bool> {
    for link in tx.links_for_settlement(settlement_id)? {
        if link.method == LinkMethod::Manual
            && tx
                .transaction(&link.detail_id)?
                .is_some_and(|t| t.removed_at.is_none())
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn carry_charge_links(tx: &mut impl Tx, hidden: &Hidden) -> Result<()> {
    let mut links: BTreeMap<String, TransactionLink> = BTreeMap::new();
    for id in &hidden.ids {
        let found = tx
            .link_for_detail(id)?
            .into_iter()
            .chain(tx.links_for_settlement(id)?);
        links.extend(found.map(|l| (l.detail_id.clone(), l)));
    }
    for detail_id in links.keys() {
        tx.remove_link(detail_id)?;
    }
    // A link of a purchase that stayed comes first: it beats one moved onto the same
    // purchase. Every move is decided before any is made, so that the choices found
    // on a copy are the user's own and not ones just moved there.
    let mut links: Vec<TransactionLink> = links.into_values().collect();
    links.sort_by_key(|l| hidden.has(&l.detail_id));
    let mut moved: Vec<TransactionLink> = Vec::new();
    for link in links {
        if link.method != LinkMethod::Manual {
            continue;
        }
        let (Some(detail), Some(settlement)) = (
            hidden.now_at(tx, &link.detail_id)?,
            hidden.now_at(tx, &link.settlement_id)?,
        ) else {
            continue;
        };
        if moved.iter().any(|m| m.detail_id == detail)
            || linked_by_hand(tx, &detail)?
            || (hidden.has(&link.settlement_id) && explained_by_hand(tx, &settlement)?)
            || tx.rejected_for(&[&detail])?.contains(&settlement)
        {
            continue;
        }
        moved.push(TransactionLink {
            detail_id: detail,
            settlement_id: settlement,
            ..link
        });
    }
    for link in &moved {
        tx.add_link(link)?;
    }
    Ok(())
}

fn carry_refund_links(tx: &mut impl Tx, hidden: &Hidden) -> Result<()> {
    let (gone, kept): (Vec<RefundLink>, Vec<RefundLink>) = tx
        .refund_links()?
        .into_iter()
        .partition(|l| hidden.has(&l.refund_id) || hidden.has(&l.purchase_id));
    for link in &gone {
        tx.remove_refund_link(&link.refund_id)?;
    }
    for link in gone {
        if link.method != LinkMethod::Manual {
            continue;
        }
        let (Some(refund_id), Some(purchase_id)) = (
            hidden.now_at(tx, &link.refund_id)?,
            hidden.now_at(tx, &link.purchase_id)?,
        ) else {
            continue;
        };
        let chosen = kept
            .iter()
            .any(|l| l.method == LinkMethod::Manual && l.refund_id == refund_id);
        if chosen || tx.rejected_for(&[&refund_id])?.contains(&purchase_id) {
            continue;
        }
        tx.add_refund_link(&RefundLink {
            refund_id,
            purchase_id,
            ..link
        })?;
    }
    Ok(())
}

/// Unlinked pairs, charges' and refunds' alike, stay unlinked between the copies.
fn carry_unlinked_pairs(tx: &mut impl Tx, hidden: &Hidden, now: Timestamp) -> Result<()> {
    for (first, second) in tx.link_rejections()? {
        if !hidden.has(&first) && !hidden.has(&second) {
            continue;
        }
        let (Some(first), Some(second)) = (hidden.now_at(tx, &first)?, hidden.now_at(tx, &second)?)
        else {
            continue;
        };
        // A link the user made between the copies is the newer choice.
        if let Some(link) = tx.link_for_detail(&first)?
            && link.settlement_id == second
        {
            if link.method == LinkMethod::Manual {
                continue;
            }
            tx.remove_link(&first)?;
        }
        if let Some(link) = tx
            .refund_links()?
            .into_iter()
            .find(|l| l.refund_id == first && l.purchase_id == second)
        {
            if link.method == LinkMethod::Manual {
                continue;
            }
            tx.remove_refund_link(&first)?;
        }
        tx.reject_link(&first, &second, now)?;
    }
    Ok(())
}

fn apply(
    tx: &mut impl Tx,
    item: &LinkedItem,
    pages: &[SyncPage],
    balances: &[AccountInfo],
    now: Timestamp,
) -> Result<SyncResult> {
    ensure_item(tx, item, now)?;
    // `/accounts/get` first, then what the pages say, each account once.
    let mut accounts: Vec<&AccountInfo> = Vec::new();
    for info in balances
        .iter()
        .chain(pages.iter().flat_map(|p| &p.accounts))
    {
        match accounts
            .iter_mut()
            .find(|a| a.account_id == info.account_id)
        {
            Some(known) => *known = info,
            None => accounts.push(info),
        }
    }
    upsert_accounts(tx, &item.item_id, accounts)?;
    snapshot_balances(tx, balances, now)?;
    let mut tally = Tally::default();
    for page in pages {
        for p in page.added.iter().chain(&page.modified) {
            upsert(tx, p, now, &mut tally)?;
        }
        for transaction_id in &page.removed {
            remove(tx, transaction_id, now, &mut tally)?;
        }
    }
    if !item.replaces.is_empty() || item.resumes.is_some() {
        retire_replaced(tx, item, now)?;
    }
    let next_cursor = &pages
        .last()
        .expect("a sync fetches at least one page")
        .next_cursor;
    if !next_cursor.is_empty() {
        tx.set_sync_cursor(&SyncCursor {
            item_id: item.item_id.clone(),
            cursor: next_cursor.clone(),
            last_synced_at: now,
        })?;
    }
    Ok(tally.result(&item.item_id))
}

// --- Entry points -----------------------------------------------------------------

/// Fetches and stores everything new for `item` since its cursor, and a snapshot of
/// each account's balances (skipped when `/accounts/get` fails).
///
/// Starts over from the first cursor (up to [`MAX_RESTARTS`] times) when Plaid reports
/// the data changed during pagination, or when another sync stored a newer cursor
/// meanwhile. A Plaid failure is [`Error::Plaid`] (check
/// [`PlaidError::is_login_required`]); nothing is stored then.
pub fn sync_item(
    db: &impl Database,
    plaid: &impl Plaid,
    item: &LinkedItem,
    clock: &dyn Clock,
    sleep: Sleep,
) -> Result<SyncResult> {
    for _ in 0..=MAX_RESTARTS {
        let start = stored_cursor(&db.begin()?, &item.item_id)?;
        let Some(pages) = fetch_all(plaid, item, start.as_deref(), sleep)? else {
            continue;
        };
        let balances = fetch_balances(plaid, item, sleep);
        let mut tx = db.begin()?;
        if stored_cursor(&tx, &item.item_id)? != start {
            tracing::info!(
                "{}: another sync stored a newer cursor; restarting",
                item.label()
            );
            continue;
        }
        let result = apply(&mut tx, item, &pages, &balances, clock.now().timestamp())?;
        tx.commit()?;
        return Ok(result);
    }
    Err(PlaidError::new(format!(
        "Sync of {} gave up after {MAX_RESTARTS} restarts",
        item.label()
    ))
    .with_code(MUTATION_DURING_PAGINATION)
    .transient()
    .into())
}

/// How one Item's sync went: what it stored, or the Plaid error that stopped it.
#[derive(Clone, Debug, PartialEq)]
pub struct ItemOutcome {
    pub item: LinkedItem,
    pub result: Result<SyncResult, PlaidError>,
}

/// How one Item's sync ended, for clients that show a table.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemResultKind {
    Ok,
    NeedsLogin,
    Failed,
}

/// One Item's sync as numbers, the structured form of [`ItemOutcome::summary`].
#[derive(Clone, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub struct ItemResult {
    pub item_id: String,
    pub institution: String,
    pub added: usize,
    pub modified: usize,
    pub removed: usize,
    pub outcome: ItemResultKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl ItemOutcome {
    /// This sync as numbers and an outcome.
    #[must_use]
    pub fn detail(&self) -> ItemResult {
        let mut out = ItemResult {
            item_id: self.item.item_id.clone(),
            institution: self.item.label().to_owned(),
            added: 0,
            modified: 0,
            removed: 0,
            outcome: ItemResultKind::Ok,
            error: None,
        };
        match &self.result {
            Ok(r) => {
                out.added = r.added;
                out.modified = r.modified;
                out.removed = r.removed;
            }
            Err(e) if e.is_login_required() => out.outcome = ItemResultKind::NeedsLogin,
            Err(e) => {
                out.outcome = ItemResultKind::Failed;
                out.error = Some(e.to_string());
            }
        }
        out
    }

    /// One line for the user: `First Platypus Bank: +3 ~1 -0`.
    #[must_use]
    pub fn summary(&self) -> String {
        let label = self.item.label();
        match &self.result {
            Ok(r) => format!("{label}: +{} ~{} -{}", r.added, r.modified, r.removed),
            Err(e) if e.is_login_required() => {
                format!("{label}: needs a new login; run goldman link and choose Fix login")
            }
            Err(e) => format!("{label}: failed: {e}"),
        }
    }
}

fn mark_login_required(
    db: &impl Database,
    item: &LinkedItem,
    error: &PlaidError,
    now: Timestamp,
) -> Result<()> {
    let mut tx = db.begin()?;
    ensure_item(&mut tx, item, now)?;
    tx.set_item_status(
        &item.item_id,
        ItemStatus::LoginRequired,
        error.code.as_deref(),
        now,
    )?;
    tx.commit()
}

/// Syncs each Item in turn. A Plaid error stops only that Item: an Item that needs a
/// new login is marked `login_required`, and other errors are logged and reported.
/// Storage errors stop the run.
pub fn sync_items(
    db: &impl Database,
    plaid: &impl Plaid,
    items: &[LinkedItem],
    clock: &dyn Clock,
    sleep: Sleep,
) -> Result<Vec<ItemOutcome>> {
    let mut outcomes = Vec::with_capacity(items.len());
    for item in items {
        let result = match sync_item(db, plaid, item, clock, sleep) {
            Ok(result) => {
                tracing::info!(
                    "synced {} +{} ~{} -{}",
                    item.label(),
                    result.added,
                    result.modified,
                    result.removed
                );
                Ok(result)
            }
            Err(Error::Plaid(e)) if e.is_login_required() => {
                tracing::warn!("{} needs a new login: {e}", item.label());
                mark_login_required(db, item, &e, clock.now().timestamp())?;
                Err(e)
            }
            Err(Error::Plaid(e)) => {
                tracing::error!("Sync of {} failed: {e}", item.label());
                Err(e)
            }
            Err(e) => return Err(e),
        };
        outcomes.push(ItemOutcome {
            item: item.clone(),
            result,
        });
    }
    Ok(outcomes)
}

// --- After a sync -----------------------------------------------------------------

/// Links new charges to the order lines that explain them, then classifies what the
/// syncs added or changed (those not yet classified), then links refunds to the
/// purchases they refund. `None` when there was nothing to classify.
pub fn classify_synced<'a>(
    db: &impl Database,
    results: impl IntoIterator<Item = &'a SyncResult>,
    classifier: Option<&dyn Classifier>,
    clock: &dyn Clock,
) -> Result<Option<ClassifySummary>> {
    reconcile_database(db, clock, None, false)?;
    let ids: Vec<&str> = results
        .into_iter()
        .flat_map(|r| {
            r.new_transaction_ids
                .iter()
                .chain(&r.modified_transaction_ids)
        })
        .map(String::as_str)
        .collect();
    if ids.is_empty() {
        link_refunds_in(db, clock)?;
        return Ok(None);
    }
    let summary = classify_transactions(db, &ids, classifier, clock, &[])?;
    link_refunds_in(db, clock)?;
    Ok(Some(summary))
}

/// What checking alerts after a sync did.
#[derive(Debug)]
pub enum AlertCheck {
    /// Nothing new to send.
    Quiet,
    /// Some were due but there is no way to send them (email isn't set up).
    NotSent { due: Vec<Alert>, why: String },
    /// Sent what it could; [`AlertRun::error`] says why it stopped early.
    Sent(AlertRun),
}

/// Evaluates alerts now and sends those not sent yet. `notifier` is only needed when
/// something is due: pass the reason there is none (email not configured) as `Err`.
pub fn check_alerts<'n>(
    db: &impl Database,
    settings: &AlertSettings,
    notifier: impl FnOnce() -> Result<&'n dyn Notifier, String>,
    render: impl Fn(&Alert) -> Notification,
    clock: &dyn Clock,
) -> Result<AlertCheck> {
    let alerts = evaluate_alerts(db, clock.today(), settings)?;
    let due = unsent(db, alerts, clock.now().timestamp())?;
    if due.is_empty() {
        return Ok(AlertCheck::Quiet);
    }
    match notifier() {
        Err(why) => Ok(AlertCheck::NotSent { due, why }),
        Ok(notifier) => send_alerts(db, notifier, &due, render, clock).map(AlertCheck::Sent),
    }
}
