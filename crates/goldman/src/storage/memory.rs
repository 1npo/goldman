//! An in-memory backend with the same contracts as SQLite, for tests that want no
//! file. A transaction works on a copy of the state and holds the lock until it ends,
//! so writers are serialized as with `BEGIN IMMEDIATE`; commit swaps the copy in.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, MutexGuard};

use jiff::Timestamp;
use jiff::civil::Date;

use super::sqlite::status;
use super::tx::{Database, TransactionFilter, Tx, trend_months};
use crate::domain::{
    Account, BalanceSnapshot, Budget, BudgetStatus, Category, CategorySpend, Classification, Item,
    ItemStatus, LinkMethod, Money, MonthSpend, Period, RefundLink, Rule, SentLogEntry, SentLogKey,
    SentStatus, SyncCursor, Transaction, TransactionCategory, TransactionLink, UNCLASSIFIED,
};
use crate::error::{Error, Result};

#[derive(Clone, Default)]
struct State {
    items: BTreeMap<String, Item>,
    accounts: BTreeMap<String, Account>,
    /// In insertion order, which breaks ties on `taken_at`.
    balances: Vec<BalanceSnapshot>,
    transactions: BTreeMap<String, Transaction>,
    links: BTreeMap<String, TransactionLink>,
    rejections: BTreeSet<(String, String)>,
    refund_links: BTreeMap<String, RefundLink>,
    settings: BTreeMap<String, String>,
    categories: BTreeMap<i64, Category>,
    transaction_categories: BTreeMap<i64, TransactionCategory>,
    /// In id order: a budget's id is its index + 1.
    budgets: Vec<Budget>,
    /// In id order: a classification's id is its index + 1.
    classifications: Vec<Classification>,
    rules: BTreeMap<i64, Rule>,
    cursors: BTreeMap<String, SyncCursor>,
    /// In claim order, which breaks ties on `claimed_at`.
    sent_log: Vec<SentLogEntry>,
}

/// An empty database in memory.
#[derive(Default)]
pub struct MemoryDb {
    state: Mutex<State>,
}

impl MemoryDb {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

impl Database for MemoryDb {
    type Tx<'a> = MemoryTx<'a>;

    fn begin(&self) -> Result<MemoryTx<'_>> {
        let committed = self
            .state
            .lock()
            .map_err(|_| Error::Storage("The in-memory database is poisoned".to_owned()))?;
        let work = committed.clone();
        Ok(MemoryTx { committed, work })
    }
}

pub struct MemoryTx<'a> {
    committed: MutexGuard<'a, State>,
    work: State,
}

fn missing(what: &str) -> Error {
    Error::NotFound(format!("{what}: a record it refers to does not exist"))
}

fn duplicate(what: &str) -> Error {
    Error::Duplicate(format!("{what}: a record with the same key exists"))
}

/// A name as SQLite's NOCASE collation compares it.
fn nocase(name: &str) -> String {
    name.to_ascii_lowercase()
}

fn next_id<T>(map: &BTreeMap<i64, T>) -> i64 {
    map.keys().next_back().map_or(1, |k| k + 1)
}

fn sorted_by_name<T: Clone>(rows: impl Iterator<Item = (String, i64, T)>) -> Vec<T> {
    let mut rows: Vec<_> = rows
        .map(|(name, id, row)| (nocase(&name), id, row))
        .collect();
    rows.sort_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)));
    rows.into_iter().map(|r| r.2).collect()
}

impl MemoryTx<'_> {
    fn has_transaction(&self, id: &str) -> bool {
        self.work.transactions.contains_key(id)
    }

    fn sent_index(&self, key: &SentLogKey) -> Option<usize> {
        let columns = key.columns();
        self.work
            .sent_log
            .iter()
            .position(|e| e.key.columns() == columns)
    }

    fn superseded(&self, id: &str) -> bool {
        self.work.links.values().any(|l| {
            l.settlement_id == id
                && self
                    .work
                    .transactions
                    .get(&l.detail_id)
                    .is_some_and(|d| d.removed_at.is_none())
        })
    }

    /// The budget category a transaction's spend counts under, as the
    /// `v_transactions` view finds it.
    fn budget_category(&self, transaction_id: &str) -> Option<&Category> {
        let current = self
            .work
            .classifications
            .iter()
            .find(|c| c.is_current && c.transaction_id == transaction_id)?;
        let tc = self
            .work
            .transaction_categories
            .get(&current.transaction_category_id?)?;
        self.work.categories.get(&tc.budget_category_id)
    }

    /// The live purchase a refund is linked to.
    fn refunded_purchase(&self, refund_id: &str) -> Option<&Transaction> {
        let link = self.work.refund_links.get(refund_id)?;
        self.work
            .transactions
            .get(&link.purchase_id)
            .filter(|p| p.removed_at.is_none())
    }

    /// Transactions that count toward spend in `[start, end)`, with their category.
    fn counted(&self, start: Date, end: Date) -> Vec<(&Transaction, Option<&Category>)> {
        self.work
            .transactions
            .values()
            .filter(|t| t.removed_at.is_none() && !self.superseded(&t.transaction_id))
            .filter(|t| self.work.accounts.contains_key(&t.account_id))
            .map(|t| (t, self.refunded_purchase(&t.transaction_id).unwrap_or(t)))
            .filter(|(_, counts_as)| (start..end).contains(&counts_as.period_date()))
            .map(|(t, counts_as)| (t, self.budget_category(&counts_as.transaction_id)))
            .filter(|(_, c)| c.is_none_or(|c| c.counts_toward_spend))
            .collect()
    }

    fn check_category_name(&self, name: &str, except: i64, what: &str) -> Result<()> {
        let key = nocase(name);
        if self
            .work
            .categories
            .values()
            .any(|c| c.id != except && nocase(&c.name) == key)
        {
            return Err(duplicate(what));
        }
        Ok(())
    }

    fn check_transaction_category_name(&self, name: &str, except: i64, what: &str) -> Result<()> {
        let key = nocase(name);
        if self
            .work
            .transaction_categories
            .values()
            .any(|c| c.id != except && nocase(&c.name) == key)
        {
            return Err(duplicate(what));
        }
        Ok(())
    }
}

impl Tx for MemoryTx<'_> {
    fn commit(mut self) -> Result<()> {
        *self.committed = std::mem::take(&mut self.work);
        Ok(())
    }

    fn upsert_item(&mut self, item: &Item) -> Result<()> {
        self.work.items.insert(item.item_id.clone(), item.clone());
        Ok(())
    }

    fn item(&self, item_id: &str) -> Result<Option<Item>> {
        Ok(self.work.items.get(item_id).cloned())
    }

    fn items(&self) -> Result<Vec<Item>> {
        Ok(self.work.items.values().cloned().collect())
    }

    fn set_item_status(
        &mut self,
        item_id: &str,
        status: ItemStatus,
        error_code: Option<&str>,
        at: Timestamp,
    ) -> Result<()> {
        let item = self
            .work
            .items
            .get_mut(item_id)
            .ok_or_else(|| Error::NotFound(format!("No Item {item_id}")))?;
        item.status = status;
        item.error_code = error_code.map(str::to_owned);
        item.updated_at = at;
        Ok(())
    }

    fn upsert_account(&mut self, account: &Account) -> Result<()> {
        if !self.work.items.contains_key(&account.item_id) {
            return Err(missing("Saving an account"));
        }
        self.work
            .accounts
            .insert(account.account_id.clone(), account.clone());
        Ok(())
    }

    fn account(&self, account_id: &str) -> Result<Option<Account>> {
        Ok(self.work.accounts.get(account_id).cloned())
    }

    fn accounts(&self, item_id: Option<&str>, include_retired: bool) -> Result<Vec<Account>> {
        Ok(self
            .work
            .accounts
            .values()
            .filter(|a| item_id.is_none_or(|i| a.item_id == i))
            .filter(|a| include_retired || a.retired_at.is_none())
            .cloned()
            .collect())
    }

    fn retire_accounts(&mut self, item_id: &str, at: Timestamp) -> Result<usize> {
        let mut count = 0;
        for a in self.work.accounts.values_mut() {
            if a.item_id == item_id && a.retired_at.is_none() {
                a.retired_at = Some(at);
                count += 1;
            }
        }
        Ok(count)
    }

    fn add_balance(&mut self, snapshot: &BalanceSnapshot) -> Result<()> {
        if !self.work.accounts.contains_key(&snapshot.account_id) {
            return Err(missing("Saving a balance"));
        }
        self.work.balances.push(snapshot.clone());
        Ok(())
    }

    fn latest_balance(&self, account_id: &str) -> Result<Option<BalanceSnapshot>> {
        Ok(self.balance_history(Some(account_id), None)?.pop())
    }

    fn latest_balances(&self) -> Result<Vec<BalanceSnapshot>> {
        let mut latest = BTreeMap::new();
        for s in self.balance_history(None, None)? {
            latest.insert(s.account_id.clone(), s);
        }
        Ok(latest.into_values().collect())
    }

    fn balance_history(
        &self,
        account_id: Option<&str>,
        since: Option<Timestamp>,
    ) -> Result<Vec<BalanceSnapshot>> {
        let mut rows: Vec<_> = self
            .work
            .balances
            .iter()
            .enumerate()
            .filter(|(_, s)| account_id.is_none_or(|a| s.account_id == a))
            .filter(|(_, s)| since.is_none_or(|t| s.taken_at >= t))
            .collect();
        rows.sort_by_key(|(i, s)| (s.taken_at, *i));
        Ok(rows.into_iter().map(|(_, s)| s.clone()).collect())
    }

    fn upsert_transaction(&mut self, txn: &Transaction) -> Result<()> {
        if !self.work.accounts.contains_key(&txn.account_id) {
            return Err(missing("Saving a transaction"));
        }
        let mut row = txn.clone();
        if let Some(old) = self.work.transactions.get(&txn.transaction_id) {
            row.first_seen_at = old.first_seen_at;
        }
        self.work
            .transactions
            .insert(row.transaction_id.clone(), row);
        Ok(())
    }

    fn transaction(&self, transaction_id: &str) -> Result<Option<Transaction>> {
        Ok(self.work.transactions.get(transaction_id).cloned())
    }

    fn mark_removed(&mut self, transaction_id: &str, at: Timestamp) -> Result<bool> {
        let txn = self
            .work
            .transactions
            .get_mut(transaction_id)
            .ok_or_else(|| Error::NotFound(format!("No transaction {transaction_id}")))?;
        if txn.removed_at.is_some() {
            return Ok(false);
        }
        txn.removed_at = Some(at);
        txn.updated_at = at;
        Ok(true)
    }

    fn lineage(&self, lineage_id: &str) -> Result<Vec<Transaction>> {
        let mut rows: Vec<_> = self
            .work
            .transactions
            .values()
            .filter(|t| t.lineage_id == lineage_id)
            .cloned()
            .collect();
        rows.sort_by(|a, b| {
            (a.first_seen_at, &a.transaction_id).cmp(&(b.first_seen_at, &b.transaction_id))
        });
        Ok(rows)
    }

    fn transactions(&self, f: &TransactionFilter) -> Result<Vec<Transaction>> {
        let mut rows: Vec<_> = self
            .work
            .transactions
            .values()
            .filter(|t| f.include_removed || t.removed_at.is_none())
            .filter(|t| f.since.is_none_or(|d| t.period_date() >= d))
            .filter(|t| f.until.is_none_or(|d| t.period_date() < d))
            .filter(|t| f.account_id.as_ref().is_none_or(|a| &t.account_id == a))
            .filter(|t| f.include_superseded || !self.superseded(&t.transaction_id))
            .cloned()
            .collect();
        rows.sort_by(|a, b| {
            b.period_date()
                .cmp(&a.period_date())
                .then_with(|| a.transaction_id.cmp(&b.transaction_id))
        });
        rows.truncate(f.limit.unwrap_or(usize::MAX));
        Ok(rows)
    }

    fn add_link(&mut self, link: &TransactionLink) -> Result<()> {
        link.validate()?;
        if !self.has_transaction(&link.detail_id) || !self.has_transaction(&link.settlement_id) {
            return Err(missing("Saving a transaction link"));
        }
        self.work.links.insert(link.detail_id.clone(), link.clone());
        if link.method == LinkMethod::Manual {
            self.work
                .rejections
                .remove(&(link.detail_id.clone(), link.settlement_id.clone()));
        }
        Ok(())
    }

    fn remove_link(&mut self, detail_id: &str) -> Result<bool> {
        Ok(self.work.links.remove(detail_id).is_some())
    }

    fn link_for_detail(&self, detail_id: &str) -> Result<Option<TransactionLink>> {
        Ok(self.work.links.get(detail_id).cloned())
    }

    fn links_for_settlement(&self, settlement_id: &str) -> Result<Vec<TransactionLink>> {
        Ok(self
            .work
            .links
            .values()
            .filter(|l| l.settlement_id == settlement_id)
            .cloned()
            .collect())
    }

    fn settlements_with_links(&self) -> Result<Vec<String>> {
        let ids: BTreeSet<_> = self
            .work
            .links
            .values()
            .map(|l| l.settlement_id.clone())
            .collect();
        Ok(ids.into_iter().collect())
    }

    fn reject_link(&mut self, detail_id: &str, settlement_id: &str, _at: Timestamp) -> Result<()> {
        if !self.has_transaction(detail_id) || !self.has_transaction(settlement_id) {
            return Err(missing("Saving a link rejection"));
        }
        self.work
            .rejections
            .insert((detail_id.to_owned(), settlement_id.to_owned()));
        Ok(())
    }

    fn rejected_for(&self, detail_ids: &[&str]) -> Result<BTreeSet<String>> {
        Ok(self
            .work
            .rejections
            .iter()
            .filter(|(d, _)| detail_ids.contains(&d.as_str()))
            .map(|(_, s)| s.clone())
            .collect())
    }

    fn link_rejections(&self) -> Result<Vec<(String, String)>> {
        Ok(self.work.rejections.iter().cloned().collect())
    }

    fn add_refund_link(&mut self, link: &RefundLink) -> Result<()> {
        link.validate()?;
        if !self.has_transaction(&link.refund_id) || !self.has_transaction(&link.purchase_id) {
            return Err(missing("Saving a refund link"));
        }
        self.work
            .refund_links
            .insert(link.refund_id.clone(), link.clone());
        if link.method == LinkMethod::Manual {
            self.work
                .rejections
                .remove(&(link.refund_id.clone(), link.purchase_id.clone()));
        }
        Ok(())
    }

    fn remove_refund_link(&mut self, refund_id: &str) -> Result<bool> {
        Ok(self.work.refund_links.remove(refund_id).is_some())
    }

    fn refund_links(&self) -> Result<Vec<RefundLink>> {
        Ok(self.work.refund_links.values().cloned().collect())
    }

    fn setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self.work.settings.get(key).cloned())
    }

    fn set_setting(&mut self, key: &str, value: &str) -> Result<()> {
        self.work.settings.insert(key.to_owned(), value.to_owned());
        Ok(())
    }

    fn insert_category(&mut self, category: &Category) -> Result<Category> {
        category.validate()?;
        let what = format!("Adding category {}", crate::error::quote(&category.name));
        self.check_category_name(&category.name, 0, &what)?;
        let stored = Category {
            id: next_id(&self.work.categories),
            ..category.clone()
        };
        self.work.categories.insert(stored.id, stored.clone());
        Ok(stored)
    }

    fn category(&self, id: i64) -> Result<Option<Category>> {
        Ok(self.work.categories.get(&id).cloned())
    }

    fn category_by_name(&self, name: &str) -> Result<Option<Category>> {
        let key = nocase(name);
        Ok(self
            .work
            .categories
            .values()
            .find(|c| nocase(&c.name) == key)
            .cloned())
    }

    fn categories(&self, include_archived: bool) -> Result<Vec<Category>> {
        Ok(sorted_by_name(
            self.work
                .categories
                .values()
                .filter(|c| include_archived || c.archived_at.is_none())
                .map(|c| (c.name.clone(), c.id, c.clone())),
        ))
    }

    fn update_category(&mut self, category: &Category) -> Result<()> {
        category.validate()?;
        if !self.work.categories.contains_key(&category.id) {
            return Err(Error::NotFound(format!("No category {}", category.id)));
        }
        let what = format!("Updating category {}", crate::error::quote(&category.name));
        self.check_category_name(&category.name, category.id, &what)?;
        self.work.categories.insert(category.id, category.clone());
        Ok(())
    }

    fn insert_transaction_category(
        &mut self,
        category: &TransactionCategory,
    ) -> Result<TransactionCategory> {
        category.validate()?;
        let what = format!(
            "Adding transaction category {}",
            crate::error::quote(&category.name)
        );
        self.check_transaction_category_name(&category.name, 0, &what)?;
        if !self
            .work
            .categories
            .contains_key(&category.budget_category_id)
        {
            return Err(missing(&what));
        }
        let stored = TransactionCategory {
            id: next_id(&self.work.transaction_categories),
            ..category.clone()
        };
        self.work
            .transaction_categories
            .insert(stored.id, stored.clone());
        Ok(stored)
    }

    fn transaction_category(&self, id: i64) -> Result<Option<TransactionCategory>> {
        Ok(self.work.transaction_categories.get(&id).cloned())
    }

    fn transaction_category_by_name(&self, name: &str) -> Result<Option<TransactionCategory>> {
        let key = nocase(name);
        Ok(self
            .work
            .transaction_categories
            .values()
            .find(|c| nocase(&c.name) == key)
            .cloned())
    }

    fn transaction_categories_of(&self, category_id: i64) -> Result<Vec<TransactionCategory>> {
        Ok(sorted_by_name(
            self.work
                .transaction_categories
                .values()
                .filter(|c| c.budget_category_id == category_id && c.archived_at.is_none())
                .map(|c| (c.name.clone(), c.id, c.clone())),
        ))
    }

    fn transaction_categories(&self, include_archived: bool) -> Result<Vec<TransactionCategory>> {
        Ok(sorted_by_name(
            self.work
                .transaction_categories
                .values()
                .filter(|c| include_archived || c.archived_at.is_none())
                .map(|c| (c.name.clone(), c.id, c.clone())),
        ))
    }

    fn transaction_counts(&self) -> Result<BTreeMap<i64, i64>> {
        let mut counts = BTreeMap::new();
        for c in self.work.classifications.iter().filter(|c| c.is_current) {
            let live = self
                .work
                .transactions
                .get(&c.transaction_id)
                .is_some_and(|t| t.removed_at.is_none());
            if let Some(id) = c.transaction_category_id.filter(|_| live) {
                *counts.entry(id).or_insert(0) += 1;
            }
        }
        Ok(counts)
    }

    fn update_transaction_category(&mut self, category: &TransactionCategory) -> Result<()> {
        category.validate()?;
        if !self.work.transaction_categories.contains_key(&category.id) {
            return Err(Error::NotFound(format!(
                "No transaction category {}",
                category.id
            )));
        }
        let what = format!(
            "Updating transaction category {}",
            crate::error::quote(&category.name)
        );
        self.check_transaction_category_name(&category.name, category.id, &what)?;
        if !self
            .work
            .categories
            .contains_key(&category.budget_category_id)
        {
            return Err(missing(&what));
        }
        self.work
            .transaction_categories
            .insert(category.id, category.clone());
        Ok(())
    }

    fn insert_budget(&mut self, budget: &Budget) -> Result<Budget> {
        budget.validate()?;
        if !self.work.categories.contains_key(&budget.category_id) {
            return Err(missing("Adding a budget"));
        }
        let stored = Budget {
            id: i64::try_from(self.work.budgets.len()).expect("few budgets") + 1,
            ..budget.clone()
        };
        self.work.budgets.push(stored.clone());
        Ok(stored)
    }

    fn budget_in_effect(&self, category_id: i64, period: &Period) -> Result<Option<Budget>> {
        let latest = self
            .work
            .budgets
            .iter()
            .filter(|b| b.category_id == category_id && b.effective_from <= period.start())
            .max_by_key(|b| (b.effective_from, b.id));
        Ok(latest.filter(|b| b.cap.is_some()).cloned())
    }

    fn budget_history(&self, category_id: i64) -> Result<Vec<Budget>> {
        let mut rows: Vec<_> = self
            .work
            .budgets
            .iter()
            .filter(|b| b.category_id == category_id)
            .cloned()
            .collect();
        rows.sort_by_key(|b| (b.effective_from, b.id));
        Ok(rows)
    }

    fn insert_classification(&mut self, c: &Classification) -> Result<Classification> {
        let refers_ok = self.has_transaction(&c.transaction_id)
            && c.transaction_category_id
                .is_none_or(|id| self.work.transaction_categories.contains_key(&id))
            && c.rule_id.is_none_or(|id| self.work.rules.contains_key(&id));
        if !refers_ok {
            return Err(missing("Classifying a transaction"));
        }
        for old in &mut self.work.classifications {
            if old.transaction_id == c.transaction_id {
                old.is_current = false;
            }
        }
        let stored = Classification {
            id: i64::try_from(self.work.classifications.len()).expect("few rows") + 1,
            is_current: true,
            ..c.clone()
        };
        self.work.classifications.push(stored.clone());
        Ok(stored)
    }

    fn current_classification(&self, transaction_id: &str) -> Result<Option<Classification>> {
        Ok(self
            .work
            .classifications
            .iter()
            .find(|c| c.is_current && c.transaction_id == transaction_id)
            .cloned())
    }

    fn classification_history(&self, transaction_id: &str) -> Result<Vec<Classification>> {
        Ok(self
            .work
            .classifications
            .iter()
            .filter(|c| c.transaction_id == transaction_id)
            .cloned()
            .collect())
    }

    fn restore_classification(&mut self, transaction_id: &str, id: Option<i64>) -> Result<()> {
        let rows = &mut self.work.classifications;
        if let Some(id) = id
            && !rows
                .iter()
                .any(|c| c.id == id && c.transaction_id == transaction_id)
        {
            return Err(Error::NotFound(format!(
                "No classification {id} of transaction {transaction_id}"
            )));
        }
        for c in rows
            .iter_mut()
            .filter(|c| c.transaction_id == transaction_id)
        {
            c.is_current = Some(c.id) == id;
        }
        Ok(())
    }

    fn insert_rule(&mut self, rule: &Rule) -> Result<Rule> {
        if !self
            .work
            .transaction_categories
            .contains_key(&rule.transaction_category_id)
        {
            return Err(missing("Adding a rule"));
        }
        let stored = Rule {
            id: next_id(&self.work.rules),
            ..rule.clone()
        };
        self.work.rules.insert(stored.id, stored.clone());
        Ok(stored)
    }

    fn rule(&self, id: i64) -> Result<Option<Rule>> {
        Ok(self.work.rules.get(&id).cloned())
    }

    fn rules(&self, include_disabled: bool) -> Result<Vec<Rule>> {
        let mut rows: Vec<_> = self
            .work
            .rules
            .values()
            .filter(|r| include_disabled || r.enabled)
            .cloned()
            .collect();
        rows.sort_by_key(|r| (r.priority, r.id));
        Ok(rows)
    }

    fn update_rule(&mut self, rule: &Rule) -> Result<Rule> {
        if !self
            .work
            .transaction_categories
            .contains_key(&rule.transaction_category_id)
        {
            return Err(missing("Changing a rule"));
        }
        let stored = self
            .work
            .rules
            .get_mut(&rule.id)
            .ok_or_else(|| Error::NotFound(format!("No rule {}", rule.id)))?;
        *stored = Rule {
            created_from: stored.created_from,
            ..rule.clone()
        };
        Ok(stored.clone())
    }

    fn delete_rule(&mut self, id: i64) -> Result<()> {
        if self.work.rules.remove(&id).is_none() {
            return Err(Error::NotFound(format!("No rule {id}")));
        }
        for c in &mut self.work.classifications {
            if c.rule_id == Some(id) {
                c.rule_id = None;
            }
        }
        Ok(())
    }

    fn set_rule_enabled(&mut self, id: i64, enabled: bool) -> Result<()> {
        self.work
            .rules
            .get_mut(&id)
            .ok_or_else(|| Error::NotFound(format!("No rule {id}")))?
            .enabled = enabled;
        Ok(())
    }

    fn sync_cursor(&self, item_id: &str) -> Result<Option<SyncCursor>> {
        Ok(self.work.cursors.get(item_id).cloned())
    }

    fn set_sync_cursor(&mut self, cursor: &SyncCursor) -> Result<()> {
        if !self.work.items.contains_key(&cursor.item_id) {
            return Err(missing("Saving a sync cursor"));
        }
        self.work
            .cursors
            .insert(cursor.item_id.clone(), cursor.clone());
        Ok(())
    }

    fn claim(&mut self, key: &SentLogKey, at: Timestamp) -> Result<bool> {
        key.validate()?;
        if self.sent_index(key).is_some() {
            return Ok(false);
        }
        // Store the key as it reads back from its columns (an empty subject is none).
        let [kind, period, category, threshold, subject] = key.columns();
        let key = SentLogKey::from_columns([&kind, &period, &category, &threshold, &subject])?;
        self.work.sent_log.push(SentLogEntry {
            key,
            status: SentStatus::Claimed,
            claimed_at: at,
            sent_at: None,
        });
        Ok(true)
    }

    fn reclaim(
        &mut self,
        key: &SentLogKey,
        at: Timestamp,
        stale_before: Timestamp,
    ) -> Result<bool> {
        let Some(i) = self.sent_index(key) else {
            return Ok(false);
        };
        let entry = &mut self.work.sent_log[i];
        if entry.status != SentStatus::Claimed || entry.claimed_at >= stale_before {
            return Ok(false);
        }
        entry.claimed_at = at;
        Ok(true)
    }

    fn mark_sent(&mut self, key: &SentLogKey, at: Timestamp) -> Result<()> {
        let i = self
            .sent_index(key)
            .ok_or_else(|| Error::NotFound(format!("Sent-log key was never claimed: {key}")))?;
        let entry = &mut self.work.sent_log[i];
        entry.status = SentStatus::Sent;
        entry.sent_at = Some(at);
        Ok(())
    }

    fn sent_log_entry(&self, key: &SentLogKey) -> Result<Option<SentLogEntry>> {
        Ok(self.sent_index(key).map(|i| self.work.sent_log[i].clone()))
    }

    fn stale_claims(&self, older_than: Timestamp) -> Result<Vec<SentLogEntry>> {
        Ok(self
            .sent_log(None)?
            .into_iter()
            .filter(|e| e.status == SentStatus::Claimed && e.claimed_at < older_than)
            .collect())
    }

    fn sent_log(&self, since: Option<Timestamp>) -> Result<Vec<SentLogEntry>> {
        let mut rows: Vec<_> = self
            .work
            .sent_log
            .iter()
            .enumerate()
            .filter(|(_, e)| since.is_none_or(|s| e.claimed_at >= s))
            .collect();
        rows.sort_by_key(|(i, e)| (e.claimed_at, *i));
        Ok(rows.into_iter().map(|(_, e)| e.clone()).collect())
    }

    fn spend_by_category(&self, period: &Period) -> Result<Vec<CategorySpend>> {
        let mut by_category: BTreeMap<Option<i64>, CategorySpend> = BTreeMap::new();
        let mut paid: BTreeSet<(Option<i64>, &str)> = BTreeSet::new();
        for (txn, category) in self.counted(period.start(), period.end()) {
            let row = by_category
                .entry(category.map(|c| c.id))
                .or_insert_with(|| CategorySpend {
                    category_id: category.map(|c| c.id),
                    name: category.map_or(UNCLASSIFIED, |c| &c.name).to_owned(),
                    spend: Money::usd(0),
                    count: 0,
                    payments: 0,
                });
            row.spend = Money::usd(row.spend.cents() + txn.spend_in(category).cents());
            row.count += 1;
            let payment = self
                .work
                .links
                .get(&txn.transaction_id)
                .map_or(&txn.transaction_id, |l| &l.settlement_id);
            if txn.amount.cents() < 0 && paid.insert((row.category_id, payment)) {
                row.payments += 1;
            }
        }
        let mut rows: Vec<_> = by_category.into_values().collect();
        rows.sort_by(|a, b| {
            b.spend
                .cents()
                .cmp(&a.spend.cents())
                .then_with(|| nocase(&a.name).cmp(&nocase(&b.name)))
        });
        Ok(rows)
    }

    fn budget_status(&self, period: &Period) -> Result<Vec<BudgetStatus>> {
        let counted = self.counted(period.start(), period.end());
        let mut rows = Vec::new();
        for category in self.categories(false)? {
            let Some(budget) = self.budget_in_effect(category.id, period)? else {
                continue;
            };
            if budget.period_kind != period.kind() {
                continue;
            }
            let cents: i64 = counted
                .iter()
                .filter(|(_, c)| c.is_some_and(|c| c.id == category.id))
                .map(|(t, c)| t.spend_in(*c).cents())
                .sum();
            let currency = budget.cap.expect("in effect").currency();
            rows.push(status(category, budget, Money::new(cents, currency)));
        }
        Ok(rows)
    }

    fn monthly_trend(&self, months: u32, today: Date) -> Result<Vec<MonthSpend>> {
        trend_months(months, today)?
            .into_iter()
            .map(|month| {
                let cents = self
                    .counted(month.start(), month.end())
                    .iter()
                    .map(|(t, c)| t.spend_in(*c).cents())
                    .sum();
                Ok(MonthSpend {
                    month,
                    spend: Money::usd(cents),
                })
            })
            .collect()
    }
}
