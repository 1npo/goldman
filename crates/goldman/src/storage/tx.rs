//! The storage interface: a [`Database`] hands out [`Tx`]s, each one atomic database
//! transaction across every kind of record.
//!
//! Each method's doc is its contract; `tests/cases/conformance.rs` checks both backends
//! (SQLite and [`super::MemoryDb`]) against it. Shared rules:
//!
//! - A reference to a missing record (an account's Item, a budget's category) is
//!   [`Error::NotFound`](crate::Error::NotFound). Breaking a unique key is
//!   [`Error::Duplicate`](crate::Error::Duplicate). A record that breaks its own rules
//!   (see the model's `validate` methods) is [`Error::Invalid`](crate::Error::Invalid).
//! - Changes are visible inside the transaction at once, and to other transactions
//!   only after [`Tx::commit`]. Dropping a `Tx` without committing discards them.
//! - Writing transactions are serialized, so keep them short and never call a
//!   network service inside one.
//! - Names (of categories and transaction categories) are unique and compared
//!   ignoring ASCII case, and listed in that order.

use std::collections::{BTreeMap, BTreeSet};

use jiff::Timestamp;
use jiff::civil::Date;

use crate::domain::{
    Account, BalanceSnapshot, Budget, BudgetStatus, Category, CategorySpend, Classification, Item,
    ItemStatus, MonthSpend, Period, RefundLink, Rule, SentLogEntry, SentLogKey, SyncCursor,
    Transaction, TransactionCategory, TransactionLink,
};
use crate::error::Result;

/// A storage backend.
pub trait Database: Send + Sync {
    type Tx<'a>: Tx
    where
        Self: 'a;

    /// Starts a transaction, waiting for any other writer to finish.
    fn begin(&self) -> Result<Self::Tx<'_>>;
}

/// A shared database is a database, so several owners can hold one.
impl<D: Database> Database for std::sync::Arc<D> {
    type Tx<'a>
        = D::Tx<'a>
    where
        Self: 'a;

    fn begin(&self) -> Result<Self::Tx<'_>> {
        (**self).begin()
    }
}

/// Which transactions [`Tx::transactions`] lists. `since` (inclusive) and `until`
/// (exclusive) apply to `period_date`.
#[derive(Clone, Default, Debug)]
pub struct TransactionFilter {
    pub since: Option<Date>,
    pub until: Option<Date>,
    pub account_id: Option<String>,
    pub include_removed: bool,
    /// Also list settlements that have a live detail (see [`TransactionLink`]).
    pub include_superseded: bool,
    pub limit: Option<usize>,
}

/// One atomic transaction. See the [module docs](self) for the rules every method
/// follows.
pub trait Tx {
    /// Makes the changes durable.
    fn commit(self) -> Result<()>
    where
        Self: Sized;

    // --- Items -------------------------------------------------------------------

    /// Inserts `item`, or replaces every field of the stored Item with its id.
    fn upsert_item(&mut self, item: &Item) -> Result<()>;
    fn item(&self, item_id: &str) -> Result<Option<Item>>;
    /// Every Item, removed ones included, ordered by id.
    fn items(&self) -> Result<Vec<Item>>;
    /// Sets the status and error code, and `updated_at = at`.
    fn set_item_status(
        &mut self,
        item_id: &str,
        status: ItemStatus,
        error_code: Option<&str>,
        at: Timestamp,
    ) -> Result<()>;

    // --- Accounts ----------------------------------------------------------------

    /// Inserts `account`, or replaces every field of the stored one.
    fn upsert_account(&mut self, account: &Account) -> Result<()>;
    fn account(&self, account_id: &str) -> Result<Option<Account>>;
    /// Accounts (of one Item, if given) ordered by id, without retired ones unless
    /// `include_retired`.
    fn accounts(&self, item_id: Option<&str>, include_retired: bool) -> Result<Vec<Account>>;
    /// Sets `retired_at = at` on the Item's unretired accounts; returns how many.
    fn retire_accounts(&mut self, item_id: &str, at: Timestamp) -> Result<usize>;

    // --- Balances: one snapshot per account per sync, never changed --------------

    fn add_balance(&mut self, snapshot: &BalanceSnapshot) -> Result<()>;
    /// The newest snapshot (the last added wins a tie on `taken_at`).
    fn latest_balance(&self, account_id: &str) -> Result<Option<BalanceSnapshot>>;
    /// The newest snapshot of every account that has one, retired accounts
    /// included, ordered by account id.
    fn latest_balances(&self) -> Result<Vec<BalanceSnapshot>>;
    /// Snapshots (of one account, if given) taken at or after `since`, oldest first.
    fn balance_history(
        &self,
        account_id: Option<&str>,
        since: Option<Timestamp>,
    ) -> Result<Vec<BalanceSnapshot>>;

    // --- Transactions ------------------------------------------------------------

    /// Inserts `txn`, or replaces the stored one's fields except `first_seen_at`,
    /// which keeps its first value.
    fn upsert_transaction(&mut self, txn: &Transaction) -> Result<()>;
    /// The transaction, even if it was removed.
    fn transaction(&self, transaction_id: &str) -> Result<Option<Transaction>>;
    /// Soft-deletes: sets `removed_at` and `updated_at` to `at` unless already
    /// removed. True if it changed.
    fn mark_removed(&mut self, transaction_id: &str, at: Timestamp) -> Result<bool>;
    /// Every transaction in the lineage, removed ones included, oldest
    /// `first_seen_at` first (ties by id).
    fn lineage(&self, lineage_id: &str) -> Result<Vec<Transaction>>;
    /// Matching transactions, newest `period_date` first (ties by id).
    fn transactions(&self, filter: &TransactionFilter) -> Result<Vec<Transaction>>;

    // --- Links from details to the settlement that paid for them ------------------

    /// Stores `link`, replacing the detail's existing link. A manual link also
    /// clears a rejection of the pair.
    fn add_link(&mut self, link: &TransactionLink) -> Result<()>;
    /// Deletes the detail's link. False if it had none.
    fn remove_link(&mut self, detail_id: &str) -> Result<bool>;
    fn link_for_detail(&self, detail_id: &str) -> Result<Option<TransactionLink>>;
    /// Links to the settlement, ordered by detail id, including those whose detail
    /// was removed (they supersede nothing).
    fn links_for_settlement(&self, settlement_id: &str) -> Result<Vec<TransactionLink>>;
    /// Settlements that have at least one link, ordered by id.
    fn settlements_with_links(&self) -> Result<Vec<String>>;
    /// Remembers that the pair must not be linked automatically. Idempotent.
    fn reject_link(&mut self, detail_id: &str, settlement_id: &str, at: Timestamp) -> Result<()>;
    /// Settlements rejected for any of the details.
    fn rejected_for(&self, detail_ids: &[&str]) -> Result<BTreeSet<String>>;
    /// Every rejected pair, refunds' included, as `(detail or refund, settlement or
    /// purchase)`, ordered.
    fn link_rejections(&self) -> Result<Vec<(String, String)>>;

    // --- Links from refunds to the purchase they refund ---------------------------

    /// Stores `link`, replacing the refund's existing one. A manual link also clears a
    /// rejection of the pair (see [`Tx::reject_link`], which refunds share).
    fn add_refund_link(&mut self, link: &RefundLink) -> Result<()>;
    /// Deletes the refund's link. False if it had none.
    fn remove_refund_link(&mut self, refund_id: &str) -> Result<bool>;
    /// Every refund link, ordered by refund id, including those whose purchase or
    /// refund was removed (they do nothing).
    fn refund_links(&self) -> Result<Vec<RefundLink>>;

    // --- Settings ----------------------------------------------------------------

    /// The JSON value stored under `key`, if any.
    fn setting(&self, key: &str) -> Result<Option<String>>;
    fn set_setting(&mut self, key: &str, value: &str) -> Result<()>;

    // --- Budget categories -------------------------------------------------------

    /// Stores a new category and returns it with its id.
    fn insert_category(&mut self, category: &Category) -> Result<Category>;
    fn category(&self, id: i64) -> Result<Option<Category>>;
    /// The category whose name matches ignoring ASCII case, archived or not.
    fn category_by_name(&self, name: &str) -> Result<Option<Category>>;
    /// Categories by name, without archived ones unless `include_archived`.
    fn categories(&self, include_archived: bool) -> Result<Vec<Category>>;
    /// Replaces the stored fields of the category with `category.id`.
    fn update_category(&mut self, category: &Category) -> Result<()>;

    // --- Transaction categories --------------------------------------------------

    /// Stores a new transaction category and returns it with its id.
    fn insert_transaction_category(
        &mut self,
        category: &TransactionCategory,
    ) -> Result<TransactionCategory>;
    fn transaction_category(&self, id: i64) -> Result<Option<TransactionCategory>>;
    /// The one whose name matches ignoring ASCII case, archived or not.
    fn transaction_category_by_name(&self, name: &str) -> Result<Option<TransactionCategory>>;
    /// The unarchived transaction categories of a budget category, by name.
    fn transaction_categories_of(&self, category_id: i64) -> Result<Vec<TransactionCategory>>;
    /// Transaction categories by name, without archived ones unless
    /// `include_archived`.
    fn transaction_categories(&self, include_archived: bool) -> Result<Vec<TransactionCategory>>;
    /// How many transactions each transaction category has now, by its id, leaving out
    /// categories with none. Superseded settlements count, as they do in the transaction
    /// list; removed transactions don't.
    fn transaction_counts(&self) -> Result<BTreeMap<i64, i64>>;
    /// Replaces the stored fields of the one with `category.id`.
    fn update_transaction_category(&mut self, category: &TransactionCategory) -> Result<()>;

    // --- Budgets: versions, never changed -----------------------------------------

    /// Stores a new version and returns it with its id.
    fn insert_budget(&mut self, budget: &Budget) -> Result<Budget>;
    /// The version in effect for the whole of `period`: the latest one with
    /// `effective_from <= period.start()` (the later id wins a tie), of any period
    /// kind. None if there is none or it ended the budget. The caller decides what a
    /// version of another kind means for `period`.
    fn budget_in_effect(&self, category_id: i64, period: &Period) -> Result<Option<Budget>>;
    /// Every version of the category's budget, by `effective_from`, then id.
    fn budget_history(&self, category_id: i64) -> Result<Vec<Budget>>;

    // --- Classifications ---------------------------------------------------------

    /// Stores `classification` as the transaction's current one (whatever its
    /// `is_current`), marks any earlier one not current, and returns it with its id.
    fn insert_classification(&mut self, classification: &Classification) -> Result<Classification>;
    fn current_classification(&self, transaction_id: &str) -> Result<Option<Classification>>;
    /// Every classification of the transaction, oldest first.
    fn classification_history(&self, transaction_id: &str) -> Result<Vec<Classification>>;
    /// Makes the transaction's classification `id` its current one again, or, with
    /// `None`, leaves it with no current classification. Nothing is deleted. Not found
    /// if `id` is not one of that transaction's.
    fn restore_classification(&mut self, transaction_id: &str, id: Option<i64>) -> Result<()>;

    // --- Rules -------------------------------------------------------------------

    /// Stores a new rule, conditions included, and returns it with its id. Doesn't validate it: see
    /// [`crate::domain::classify::add_rule`].
    fn insert_rule(&mut self, rule: &Rule) -> Result<Rule>;
    fn rule(&self, id: i64) -> Result<Option<Rule>>;
    /// Rules in the order they are tried: priority, then id. Without disabled ones
    /// unless `include_disabled`.
    fn rules(&self, include_disabled: bool) -> Result<Vec<Rule>>;
    fn set_rule_enabled(&mut self, id: i64, enabled: bool) -> Result<()>;
    /// Replaces every field of the rule with `rule.id`, all its conditions included (its
    /// id and `created_from` stay).
    /// Doesn't validate it: see [`crate::domain::classify::update_rule`].
    fn update_rule(&mut self, rule: &Rule) -> Result<Rule>;
    /// Deletes the rule and its conditions. The classifications it made stay, no longer naming it.
    fn delete_rule(&mut self, id: i64) -> Result<()>;

    // --- Sync cursors ------------------------------------------------------------

    fn sync_cursor(&self, item_id: &str) -> Result<Option<SyncCursor>>;
    /// Inserts or replaces the Item's cursor.
    fn set_sync_cursor(&mut self, cursor: &SyncCursor) -> Result<()>;

    // --- The sent log: claim a key, send, then mark it sent ----------------------

    /// Records `key` as claimed at `at`. False if the key is already in the log
    /// (claimed or sent), so only one claimant ever wins a key.
    fn claim(&mut self, key: &SentLogKey, at: Timestamp) -> Result<bool>;
    /// Takes over a claim from before `stale_before` that was never marked sent,
    /// setting `claimed_at = at`. False otherwise.
    fn reclaim(&mut self, key: &SentLogKey, at: Timestamp, stale_before: Timestamp)
    -> Result<bool>;
    /// Sets the status to sent and `sent_at = at`. Not found if never claimed.
    fn mark_sent(&mut self, key: &SentLogKey, at: Timestamp) -> Result<()>;
    fn sent_log_entry(&self, key: &SentLogKey) -> Result<Option<SentLogEntry>>;
    /// Claims not marked sent from before `older_than`, oldest first.
    fn stale_claims(&self, older_than: Timestamp) -> Result<Vec<SentLogEntry>>;
    /// Entries claimed at or after `since` (all if None), oldest first.
    fn sent_log(&self, since: Option<Timestamp>) -> Result<Vec<SentLogEntry>>;

    // --- Analytics ---------------------------------------------------------------
    //
    // Only transactions that are neither removed nor superseded count; a
    // transaction's category is the budget category of its current classification's
    // transaction category; spend is `Transaction::spend_in` it, so refunds reduce it and
    // what contributions earn adds to them; categories that
    // don't count toward spend are left out, while transactions with no category yet
    // count, under `category_id: None` and the name `unclassified`. A refund linked to a
    // live purchase has the purchase's category and `period_date` instead of its own.

    /// Spend per category for transactions with `period_date` in `period`, one row
    /// per category that has any, largest spend first (ties by name).
    fn spend_by_category(&self, period: &Period) -> Result<Vec<CategorySpend>>;
    /// One row per unarchived category whose budget in effect for `period` (see
    /// [`Tx::budget_in_effect`]) has `period`'s kind, by category name.
    /// `remaining = cap - spent`; `fraction = spent / cap`.
    fn budget_status(&self, period: &Period) -> Result<Vec<BudgetStatus>>;
    /// Total spend for each of the `months` (at least 1) calendar months ending with
    /// the one holding `today`, oldest first, zero for months with none.
    fn monthly_trend(&self, months: u32, today: Date) -> Result<Vec<MonthSpend>>;

    // --- Derived -----------------------------------------------------------------

    /// Whether `transaction_id` is a settlement with a live (unremoved) detail.
    fn is_superseded(&self, transaction_id: &str) -> Result<bool> {
        for link in self.links_for_settlement(transaction_id)? {
            if self
                .transaction(&link.detail_id)?
                .is_some_and(|d| d.removed_at.is_none())
            {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// The months of [`Tx::monthly_trend`], oldest first.
pub(crate) fn trend_months(months: u32, today: Date) -> Result<Vec<Period>> {
    if months < 1 {
        return Err(crate::Error::Invalid(format!(
            "months must be at least 1, got {months}"
        )));
    }
    let mut periods = vec![Period::containing(
        crate::domain::PeriodKind::Month,
        today,
        jiff::civil::Weekday::Monday,
    )];
    for _ in 1..months {
        periods.insert(0, periods[0].previous());
    }
    Ok(periods)
}
