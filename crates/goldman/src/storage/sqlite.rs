//! The SQLite backend.
//!
//! Text formats match the Python build's, so either can read what the other wrote:
//! timestamps are UTC with microseconds and an explicit offset
//! (`2026-11-21T12:00:00.000000+00:00`, which sorts as text), days are `YYYY-MM-DD`,
//! money is integer cents plus a currency column, and flags are 0 or 1.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use jiff::civil::Date;
use rusqlite::types::FromSql;
use rusqlite::{Connection, ErrorCode, Params, Row, ToSql, named_params, params};

use super::tx::{Database, TransactionFilter, Tx, trend_months};
use crate::domain::{
    AMOUNT_FIELD, AMOUNT_OP, Account, AllOf, BalanceSnapshot, Budget, BudgetStatus, Category,
    CategorySpend, Classification, Condition, Conditions, Currency, Item, ItemStatus, LinkMethod,
    Money, MonthSpend, Period, RefundLink, Rule, SentLogEntry, SentLogKey, SyncCursor, Transaction,
    TransactionCategory, TransactionLink, UNCLASSIFIED, python_float,
};
use crate::error::{Error, Result};

/// A database file. Each transaction opens its own short-lived connection, so it is
/// safe to share across threads.
#[derive(Clone, Debug)]
pub struct SqliteDb {
    path: PathBuf,
}

impl SqliteDb {
    /// Opens `path`, creating and migrating it as [`super::open`] does.
    pub fn open(path: &Path) -> Result<Self> {
        super::open(path)?;
        Ok(Self {
            path: path.to_owned(),
        })
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Database for SqliteDb {
    type Tx<'a> = SqliteTx;

    fn begin(&self) -> Result<SqliteTx> {
        let conn = super::connect(&self.path)?;
        conn.execute_batch("BEGIN IMMEDIATE")
            .map_err(|e| fail("Starting a database transaction", &e))?;
        Ok(SqliteTx { conn, open: true })
    }
}

/// One `BEGIN IMMEDIATE` transaction on its own connection. Dropping it rolls back.
pub struct SqliteTx {
    conn: Connection,
    open: bool,
}

impl Drop for SqliteTx {
    fn drop(&mut self) {
        if self.open {
            let _ = self.conn.execute_batch("ROLLBACK");
        }
    }
}

// --- Text formats ------------------------------------------------------------------

/// A timestamp as stored: UTC, microseconds, `+00:00`.
#[must_use]
pub fn ts(at: Timestamp) -> String {
    at.strftime("%Y-%m-%dT%H:%M:%S%.6f+00:00").to_string()
}

fn opt_ts(at: Option<Timestamp>) -> Option<String> {
    at.map(ts)
}

fn opt_day(day: Option<Date>) -> Option<String> {
    day.map(|d| d.to_string())
}

/// Budget thresholds as the Python build's `json.dumps` wrote them: `[0.5, 0.9]`.
fn thresholds_json(thresholds: Option<&[f64]>) -> Option<String> {
    thresholds.map(|ts| {
        let parts: Vec<String> = ts.iter().map(|t| python_float(*t)).collect();
        format!("[{}]", parts.join(", "))
    })
}

fn cents(money: Option<Money>) -> Option<i64> {
    money.map(|m| m.cents())
}

/// The currency of the first amount given, else USD.
fn currency_of(amounts: &[Option<Money>]) -> String {
    amounts
        .iter()
        .flatten()
        .next()
        .map_or(Currency::USD, Money::currency)
        .as_str()
        .to_owned()
}

// --- Errors ------------------------------------------------------------------------

/// `e` as goldman's error, without parameters: a foreign key is not found, a unique
/// key is a duplicate, a busy database says so.
fn fail(what: &str, e: &rusqlite::Error) -> Error {
    if let rusqlite::Error::SqliteFailure(f, _) = e {
        match f.extended_code {
            rusqlite::ffi::SQLITE_CONSTRAINT_FOREIGNKEY => {
                return Error::NotFound(format!("{what}: a record it refers to does not exist"));
            }
            rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE
            | rusqlite::ffi::SQLITE_CONSTRAINT_PRIMARYKEY => {
                return Error::Duplicate(format!("{what}: a record with the same key exists"));
            }
            _ => {}
        }
        if matches!(f.code, ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) {
            return Error::Storage(format!("{what}: the database is busy; try again"));
        }
    }
    Error::Storage(format!("{what}: {e}"))
}

fn col<T: FromSql>(row: &Row, name: &str) -> Result<T> {
    row.get(name)
        .map_err(|e| Error::Storage(format!("Reading column {name}: {e}")))
}

fn col_ts(row: &Row, name: &str) -> Result<Timestamp> {
    let text: String = col(row, name)?;
    parse_ts(&text)
}

fn col_opt_ts(row: &Row, name: &str) -> Result<Option<Timestamp>> {
    col::<Option<String>>(row, name)?
        .map(|t| parse_ts(&t))
        .transpose()
}

fn parse_ts(text: &str) -> Result<Timestamp> {
    text.parse()
        .map_err(|e| Error::Storage(format!("Bad timestamp {text:?} in the database: {e}")))
}

fn col_day(row: &Row, name: &str) -> Result<Date> {
    let text: String = col(row, name)?;
    parse_day(&text)
}

fn col_opt_day(row: &Row, name: &str) -> Result<Option<Date>> {
    col::<Option<String>>(row, name)?
        .map(|t| parse_day(&t))
        .transpose()
}

fn parse_day(text: &str) -> Result<Date> {
    text.parse()
        .map_err(|e| Error::Storage(format!("Bad date {text:?} in the database: {e}")))
}

fn col_enum<T: std::str::FromStr<Err = Error>>(row: &Row, name: &str) -> Result<T> {
    col::<String>(row, name)?.parse()
}

fn col_currency(row: &Row) -> Result<Currency> {
    Currency::new(&col::<String>(row, "currency")?)
}

fn col_money(row: &Row, name: &str, currency: Currency) -> Result<Option<Money>> {
    Ok(col::<Option<i64>>(row, name)?.map(|c| Money::new(c, currency)))
}

// --- Row mapping -------------------------------------------------------------------

fn to_item(row: &Row) -> Result<Item> {
    Ok(Item {
        item_id: col(row, "item_id")?,
        institution_id: col(row, "institution_id")?,
        institution_name: col(row, "institution_name")?,
        status: col_enum(row, "status")?,
        error_code: col(row, "error_code")?,
        updated_at: col_ts(row, "updated_at")?,
        source: col_enum(row, "source")?,
    })
}

fn to_account(row: &Row) -> Result<Account> {
    Ok(Account {
        account_id: col(row, "account_id")?,
        item_id: col(row, "item_id")?,
        name: col(row, "name")?,
        official_name: col(row, "official_name")?,
        mask: col(row, "mask")?,
        kind: col(row, "type")?,
        subtype: col(row, "subtype")?,
        retired_at: col_opt_ts(row, "retired_at")?,
    })
}

fn to_balance(row: &Row) -> Result<BalanceSnapshot> {
    let currency = col_currency(row)?;
    Ok(BalanceSnapshot {
        account_id: col(row, "account_id")?,
        taken_at: col_ts(row, "taken_at")?,
        current: col_money(row, "current_cents", currency)?,
        available: col_money(row, "available_cents", currency)?,
        limit: col_money(row, "limit_cents", currency)?,
    })
}

fn to_transaction(row: &Row) -> Result<Transaction> {
    Ok(Transaction {
        transaction_id: col(row, "transaction_id")?,
        account_id: col(row, "account_id")?,
        lineage_id: col(row, "lineage_id")?,
        pending_transaction_id: col::<Option<String>>(row, "pending_transaction_id")?
            .filter(|p| !p.is_empty()),
        amount: Money::new(col(row, "amount_cents")?, col_currency(row)?),
        date: col_day(row, "date")?,
        authorized_date: col_opt_day(row, "authorized_date")?,
        name: col(row, "name")?,
        merchant_name: col(row, "merchant_name")?,
        pfc_primary: col(row, "plaid_pfc_primary")?,
        pfc_detailed: col(row, "plaid_pfc_detailed")?,
        pending: col(row, "pending")?,
        raw_json: col(row, "raw_json")?,
        first_seen_at: col_ts(row, "first_seen_at")?,
        updated_at: col_ts(row, "updated_at")?,
        removed_at: col_opt_ts(row, "removed_at")?,
    })
}

fn to_link(row: &Row) -> Result<TransactionLink> {
    Ok(TransactionLink {
        detail_id: col(row, "detail_id")?,
        settlement_id: col(row, "settlement_id")?,
        method: col_enum(row, "method")?,
        created_at: col_ts(row, "created_at")?,
        confidence: col(row, "confidence")?,
    })
}

fn to_refund_link(row: &Row) -> Result<RefundLink> {
    Ok(RefundLink {
        refund_id: col(row, "refund_id")?,
        purchase_id: col(row, "purchase_id")?,
        method: col_enum(row, "method")?,
        created_at: col_ts(row, "created_at")?,
    })
}

fn to_category(row: &Row) -> Result<Category> {
    Ok(Category {
        id: col(row, "category_id")?,
        name: col(row, "name")?,
        counts_toward_spend: col(row, "counts_toward_spend")?,
        is_contribution: col(row, "is_contribution")?,
        archived_at: col_opt_ts(row, "archived_at")?,
    })
}

fn to_transaction_category(row: &Row) -> Result<TransactionCategory> {
    Ok(TransactionCategory {
        id: col(row, "transaction_category_id")?,
        name: col(row, "name")?,
        budget_category_id: col(row, "budget_category_id")?,
        description: col(row, "description")?,
        archived_at: col_opt_ts(row, "archived_at")?,
    })
}

fn to_budget(row: &Row) -> Result<Budget> {
    let thresholds = col::<Option<String>>(row, "thresholds_json")?
        .map(|t| {
            serde_json::from_str(&t)
                .map_err(|e| Error::Storage(format!("Bad budget thresholds {t:?}: {e}")))
        })
        .transpose()?;
    Ok(Budget {
        id: col(row, "budget_id")?,
        category_id: col(row, "category_id")?,
        period_kind: col::<String>(row, "period_kind")?
            .parse()
            .map_err(|e| Error::Storage(format!("{e}")))?,
        cap: col_money(row, "cap_cents", col_currency(row)?)?,
        effective_from: col_day(row, "effective_from")?,
        thresholds,
    })
}

fn to_classification(row: &Row) -> Result<Classification> {
    Ok(Classification {
        id: col(row, "id")?,
        transaction_id: col(row, "transaction_id")?,
        transaction_category_id: col(row, "transaction_category_id")?,
        source: col_enum(row, "source")?,
        created_at: col_ts(row, "created_at")?,
        confidence: col(row, "confidence")?,
        rule_id: col(row, "rule_id")?,
        model: col(row, "model")?,
        is_current: col(row, "is_current")?,
    })
}

/// A rule without its conditions, which are in a table of their own.
fn to_bare_rule(row: &Row) -> Result<Rule> {
    Ok(Rule {
        id: col(row, "rule_id")?,
        priority: col(row, "priority")?,
        when: Conditions::default(),
        transaction_category_id: col(row, "transaction_category_id")?,
        created_from: col_enum(row, "created_from")?,
        enabled: col(row, "enabled")?,
    })
}

/// A condition, with its rule and the group it is in.
fn to_condition(row: &Row) -> Result<(i64, i64, Condition)> {
    let condition = if col::<String>(row, "field")? == AMOUNT_FIELD {
        let currency = col_currency(row)?;
        Condition::Amount {
            min: col_money(row, "min_cents", currency)?,
            max: col_money(row, "max_cents", currency)?,
        }
    } else {
        Condition::Text {
            field: col_enum(row, "field")?,
            op: col_enum(row, "op")?,
            value: col(row, "value")?,
        }
    };
    Ok((col(row, "rule_id")?, col(row, "group_no")?, condition))
}

fn to_sync_cursor(row: &Row) -> Result<SyncCursor> {
    Ok(SyncCursor {
        item_id: col(row, "item_id")?,
        cursor: col(row, "cursor")?,
        last_synced_at: col_ts(row, "last_synced_at")?,
    })
}

fn to_sent_log_entry(row: &Row) -> Result<SentLogEntry> {
    let parts: [String; 5] = [
        col(row, "kind")?,
        col(row, "period_start")?,
        col(row, "category_id")?,
        col(row, "threshold")?,
        col(row, "subject_id")?,
    ];
    Ok(SentLogEntry {
        key: SentLogKey::from_columns(parts.each_ref().map(String::as_str))?,
        status: col_enum(row, "status")?,
        claimed_at: col_ts(row, "claimed_at")?,
        sent_at: col_opt_ts(row, "sent_at")?,
    })
}

const KEY_MATCH: &str = "kind = :kind AND period_start = :period_start \
     AND category_id = :category_id AND threshold = :threshold AND subject_id = :subject_id";

// --- Queries -----------------------------------------------------------------------

impl SqliteTx {
    fn run(&self, what: &str, sql: &str, params: impl Params) -> Result<usize> {
        let mut stmt = self.conn.prepare_cached(sql).map_err(|e| fail(what, &e))?;
        stmt.execute(params).map_err(|e| fail(what, &e))
    }

    fn all<T>(
        &self,
        what: &str,
        sql: &str,
        params: impl Params,
        map: fn(&Row) -> Result<T>,
    ) -> Result<Vec<T>> {
        let mut stmt = self.conn.prepare_cached(sql).map_err(|e| fail(what, &e))?;
        let mut rows = stmt.query(params).map_err(|e| fail(what, &e))?;
        let mut out = Vec::new();
        while let Some(row) = rows.next().map_err(|e| fail(what, &e))? {
            out.push(map(row)?);
        }
        Ok(out)
    }

    fn one<T>(
        &self,
        what: &str,
        sql: &str,
        params: impl Params,
        map: fn(&Row) -> Result<T>,
    ) -> Result<Option<T>> {
        Ok(self.all(what, sql, params, map)?.into_iter().next())
    }

    fn last_id(&self) -> i64 {
        self.conn.last_insert_rowid()
    }

    /// `rules` with their conditions read in.
    fn with_conditions(&self, mut rules: Vec<Rule>) -> Result<Vec<Rule>> {
        // All of them, unless there is only one rule to fill in.
        let only = match rules.as_slice() {
            [rule] => Some(rule.id),
            _ => None,
        };
        let rows = self.all(
            "Reading rule conditions",
            "SELECT * FROM rule_conditions WHERE (?1 IS NULL OR rule_id = ?1) \
             ORDER BY rule_id, group_no, position",
            [only],
            to_condition,
        )?;
        let mut groups: BTreeMap<i64, BTreeMap<i64, AllOf>> = BTreeMap::new();
        for (rule, group, condition) in rows {
            let group = groups.entry(rule).or_default().entry(group).or_default();
            group.all.push(condition);
        }
        for rule in &mut rules {
            rule.when.any = groups
                .remove(&rule.id)
                .unwrap_or_default()
                .into_values()
                .collect();
        }
        Ok(rules)
    }

    /// Makes `when` the conditions of the stored rule `id`, in place of any it has.
    fn replace_conditions(&self, what: &str, id: i64, when: &Conditions) -> Result<()> {
        self.run(what, "DELETE FROM rule_conditions WHERE rule_id = ?", [id])?;
        for (group, AllOf { all }) in (0_i64..).zip(&when.any) {
            for (position, condition) in (0_i64..).zip(all) {
                let (field, op, value, min, max) = match condition {
                    Condition::Text { field, op, value } => {
                        (field.as_str(), op.as_str(), Some(value), None, None)
                    }
                    Condition::Amount { min, max } => (AMOUNT_FIELD, AMOUNT_OP, None, *min, *max),
                };
                let currency = (field == AMOUNT_FIELD).then(|| currency_of(&[min, max]));
                self.run(
                    what,
                    "INSERT INTO rule_conditions (rule_id, group_no, position, field, op, \
                     value, min_cents, max_cents, currency) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
                    params![
                        id,
                        group,
                        position,
                        field,
                        op,
                        value,
                        cents(min),
                        cents(max),
                        currency
                    ],
                )?;
            }
        }
        Ok(())
    }
}

fn key_named(cols: &[String; 5]) -> Vec<(&'static str, &dyn ToSql)> {
    vec![
        (":kind", &cols[0]),
        (":period_start", &cols[1]),
        (":category_id", &cols[2]),
        (":threshold", &cols[3]),
        (":subject_id", &cols[4]),
    ]
}

impl Tx for SqliteTx {
    fn commit(mut self) -> Result<()> {
        self.conn
            .execute_batch("COMMIT")
            .map_err(|e| fail("Committing", &e))?;
        self.open = false;
        Ok(())
    }

    fn upsert_item(&mut self, item: &Item) -> Result<()> {
        self.run(
            "Saving an Item",
            "INSERT INTO items (item_id, institution_id, institution_name, status, \
             error_code, updated_at, source) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
             ON CONFLICT (item_id) DO UPDATE SET institution_id = excluded.institution_id, \
             institution_name = excluded.institution_name, status = excluded.status, \
             error_code = excluded.error_code, updated_at = excluded.updated_at, \
             source = excluded.source",
            params![
                item.item_id,
                item.institution_id,
                item.institution_name,
                item.status.as_str(),
                item.error_code,
                ts(item.updated_at),
                item.source.as_str(),
            ],
        )?;
        Ok(())
    }

    fn item(&self, item_id: &str) -> Result<Option<Item>> {
        self.one(
            "Reading an Item",
            "SELECT * FROM items WHERE item_id = ?",
            [item_id],
            to_item,
        )
    }

    fn items(&self) -> Result<Vec<Item>> {
        self.all(
            "Listing Items",
            "SELECT * FROM items ORDER BY item_id",
            [],
            to_item,
        )
    }

    fn set_item_status(
        &mut self,
        item_id: &str,
        status: ItemStatus,
        error_code: Option<&str>,
        at: Timestamp,
    ) -> Result<()> {
        let changed = self.run(
            "Setting Item status",
            "UPDATE items SET status = ?, error_code = ?, updated_at = ? WHERE item_id = ?",
            params![status.as_str(), error_code, ts(at), item_id],
        )?;
        if changed == 0 {
            return Err(Error::NotFound(format!("No Item {item_id}")));
        }
        Ok(())
    }

    fn upsert_account(&mut self, a: &Account) -> Result<()> {
        self.run(
            "Saving an account",
            "INSERT INTO accounts (account_id, item_id, name, official_name, mask, type, \
             subtype, retired_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) \
             ON CONFLICT (account_id) DO UPDATE SET item_id = excluded.item_id, \
             name = excluded.name, official_name = excluded.official_name, \
             mask = excluded.mask, type = excluded.type, subtype = excluded.subtype, \
             retired_at = excluded.retired_at",
            params![
                a.account_id,
                a.item_id,
                a.name,
                a.official_name,
                a.mask,
                a.kind,
                a.subtype,
                opt_ts(a.retired_at),
            ],
        )?;
        Ok(())
    }

    fn account(&self, account_id: &str) -> Result<Option<Account>> {
        self.one(
            "Reading an account",
            "SELECT * FROM accounts WHERE account_id = ?",
            [account_id],
            to_account,
        )
    }

    fn accounts(&self, item_id: Option<&str>, include_retired: bool) -> Result<Vec<Account>> {
        self.all(
            "Listing accounts",
            "SELECT * FROM accounts WHERE (:item_id IS NULL OR item_id = :item_id) \
             AND (:all OR retired_at IS NULL) ORDER BY account_id",
            named_params! {":item_id": item_id, ":all": include_retired},
            to_account,
        )
    }

    fn retire_accounts(&mut self, item_id: &str, at: Timestamp) -> Result<usize> {
        self.run(
            "Retiring accounts",
            "UPDATE accounts SET retired_at = ? WHERE item_id = ? AND retired_at IS NULL",
            params![ts(at), item_id],
        )
    }

    fn add_balance(&mut self, s: &BalanceSnapshot) -> Result<()> {
        self.run(
            "Saving a balance",
            "INSERT INTO balance_snapshots (account_id, taken_at, current_cents, \
             available_cents, limit_cents, currency) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                s.account_id,
                ts(s.taken_at),
                cents(s.current),
                cents(s.available),
                cents(s.limit),
                s.currency().as_str(),
            ],
        )?;
        Ok(())
    }

    fn latest_balance(&self, account_id: &str) -> Result<Option<BalanceSnapshot>> {
        self.one(
            "Reading a balance",
            "SELECT * FROM balance_snapshots WHERE account_id = ? \
             ORDER BY taken_at DESC, snapshot_id DESC LIMIT 1",
            [account_id],
            to_balance,
        )
    }

    fn latest_balances(&self) -> Result<Vec<BalanceSnapshot>> {
        self.all(
            "Listing balances",
            "SELECT b.* FROM balance_snapshots AS b WHERE b.snapshot_id = ( \
             SELECT s.snapshot_id FROM balance_snapshots AS s \
             WHERE s.account_id = b.account_id \
             ORDER BY s.taken_at DESC, s.snapshot_id DESC LIMIT 1) \
             ORDER BY b.account_id",
            [],
            to_balance,
        )
    }

    fn balance_history(
        &self,
        account_id: Option<&str>,
        since: Option<Timestamp>,
    ) -> Result<Vec<BalanceSnapshot>> {
        self.all(
            "Reading balance history",
            "SELECT * FROM balance_snapshots WHERE (:account_id IS NULL OR \
             account_id = :account_id) AND (:since IS NULL OR taken_at >= :since) \
             ORDER BY taken_at, snapshot_id",
            named_params! {":account_id": account_id, ":since": opt_ts(since)},
            to_balance,
        )
    }

    fn upsert_transaction(&mut self, t: &Transaction) -> Result<()> {
        self.run(
            "Saving a transaction",
            "INSERT INTO transactions (transaction_id, account_id, lineage_id, \
             pending_transaction_id, amount_cents, currency, date, authorized_date, \
             period_date, name, merchant_name, plaid_pfc_primary, plaid_pfc_detailed, \
             pending, raw_json, first_seen_at, updated_at, removed_at) VALUES (?1, ?2, \
             ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18) \
             ON CONFLICT (transaction_id) DO UPDATE SET account_id = excluded.account_id, \
             lineage_id = excluded.lineage_id, \
             pending_transaction_id = excluded.pending_transaction_id, \
             amount_cents = excluded.amount_cents, currency = excluded.currency, \
             date = excluded.date, authorized_date = excluded.authorized_date, \
             period_date = excluded.period_date, name = excluded.name, \
             merchant_name = excluded.merchant_name, \
             plaid_pfc_primary = excluded.plaid_pfc_primary, \
             plaid_pfc_detailed = excluded.plaid_pfc_detailed, pending = excluded.pending, \
             raw_json = excluded.raw_json, updated_at = excluded.updated_at, \
             removed_at = excluded.removed_at",
            params![
                t.transaction_id,
                t.account_id,
                t.lineage_id,
                t.pending_transaction_id,
                t.amount.cents(),
                t.amount.currency().as_str(),
                t.date.to_string(),
                opt_day(t.authorized_date),
                t.period_date().to_string(),
                t.name,
                t.merchant_name,
                t.pfc_primary,
                t.pfc_detailed,
                t.pending,
                t.raw_json,
                ts(t.first_seen_at),
                ts(t.updated_at),
                opt_ts(t.removed_at),
            ],
        )?;
        Ok(())
    }

    fn transaction(&self, transaction_id: &str) -> Result<Option<Transaction>> {
        self.one(
            "Reading a transaction",
            "SELECT * FROM transactions WHERE transaction_id = ?",
            [transaction_id],
            to_transaction,
        )
    }

    fn mark_removed(&mut self, transaction_id: &str, at: Timestamp) -> Result<bool> {
        let changed = self.run(
            "Removing a transaction",
            "UPDATE transactions SET removed_at = :at, updated_at = :at \
             WHERE transaction_id = :id AND removed_at IS NULL",
            named_params! {":at": ts(at), ":id": transaction_id},
        )?;
        if changed > 0 {
            return Ok(true);
        }
        if self.transaction(transaction_id)?.is_none() {
            return Err(Error::NotFound(format!("No transaction {transaction_id}")));
        }
        Ok(false)
    }

    fn lineage(&self, lineage_id: &str) -> Result<Vec<Transaction>> {
        self.all(
            "Reading a lineage",
            "SELECT * FROM transactions WHERE lineage_id = ? \
             ORDER BY first_seen_at, transaction_id",
            [lineage_id],
            to_transaction,
        )
    }

    fn transactions(&self, f: &TransactionFilter) -> Result<Vec<Transaction>> {
        let limit = f.limit.map_or(-1, |l| i64::try_from(l).unwrap_or(i64::MAX));
        self.all(
            "Listing transactions",
            "SELECT * FROM transactions \
             WHERE (:removed OR removed_at IS NULL) \
             AND (:since IS NULL OR period_date >= :since) \
             AND (:until IS NULL OR period_date < :until) \
             AND (:account IS NULL OR account_id = :account) \
             AND (:superseded OR NOT EXISTS ( \
              SELECT 1 FROM transaction_links AS l \
              JOIN transactions AS d ON d.transaction_id = l.detail_id \
              WHERE l.settlement_id = transactions.transaction_id \
              AND d.removed_at IS NULL)) \
             ORDER BY period_date DESC, transaction_id LIMIT :limit",
            named_params! {
                ":removed": f.include_removed,
                ":superseded": f.include_superseded,
                ":since": opt_day(f.since),
                ":until": opt_day(f.until),
                ":account": f.account_id,
                ":limit": limit,
            },
            to_transaction,
        )
    }

    fn add_link(&mut self, link: &TransactionLink) -> Result<()> {
        link.validate()?;
        self.run(
            "Saving a transaction link",
            "INSERT INTO transaction_links (detail_id, settlement_id, method, confidence, \
             created_at) VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT (detail_id) DO UPDATE \
             SET settlement_id = excluded.settlement_id, method = excluded.method, \
             confidence = excluded.confidence, created_at = excluded.created_at",
            params![
                link.detail_id,
                link.settlement_id,
                link.method.as_str(),
                link.confidence,
                ts(link.created_at),
            ],
        )?;
        if link.method == LinkMethod::Manual {
            self.run(
                "Clearing a link rejection",
                "DELETE FROM transaction_link_rejections \
                 WHERE detail_id = ? AND settlement_id = ?",
                [&link.detail_id, &link.settlement_id],
            )?;
        }
        Ok(())
    }

    fn remove_link(&mut self, detail_id: &str) -> Result<bool> {
        Ok(self.run(
            "Removing a transaction link",
            "DELETE FROM transaction_links WHERE detail_id = ?",
            [detail_id],
        )? == 1)
    }

    fn link_for_detail(&self, detail_id: &str) -> Result<Option<TransactionLink>> {
        self.one(
            "Reading a transaction link",
            "SELECT * FROM transaction_links WHERE detail_id = ?",
            [detail_id],
            to_link,
        )
    }

    fn links_for_settlement(&self, settlement_id: &str) -> Result<Vec<TransactionLink>> {
        self.all(
            "Reading transaction links",
            "SELECT * FROM transaction_links WHERE settlement_id = ? ORDER BY detail_id",
            [settlement_id],
            to_link,
        )
    }

    fn settlements_with_links(&self) -> Result<Vec<String>> {
        self.all(
            "Reading transaction links",
            "SELECT DISTINCT settlement_id FROM transaction_links ORDER BY settlement_id",
            [],
            |r| col(r, "settlement_id"),
        )
    }

    fn reject_link(&mut self, detail_id: &str, settlement_id: &str, at: Timestamp) -> Result<()> {
        self.run(
            "Saving a link rejection",
            "INSERT OR IGNORE INTO transaction_link_rejections \
             (detail_id, settlement_id, created_at) VALUES (?, ?, ?)",
            params![detail_id, settlement_id, ts(at)],
        )?;
        Ok(())
    }

    fn rejected_for(&self, detail_ids: &[&str]) -> Result<BTreeSet<String>> {
        let mut found = BTreeSet::new();
        for detail_id in detail_ids {
            found.extend(self.all(
                "Reading link rejections",
                "SELECT settlement_id FROM transaction_link_rejections WHERE detail_id = ?",
                [detail_id],
                |r| col(r, "settlement_id"),
            )?);
        }
        Ok(found)
    }

    fn link_rejections(&self) -> Result<Vec<(String, String)>> {
        self.all(
            "Reading link rejections",
            "SELECT detail_id, settlement_id FROM transaction_link_rejections \
             ORDER BY detail_id, settlement_id",
            [],
            |r| Ok((col(r, "detail_id")?, col(r, "settlement_id")?)),
        )
    }

    fn add_refund_link(&mut self, link: &RefundLink) -> Result<()> {
        link.validate()?;
        self.run(
            "Saving a refund link",
            "INSERT INTO refund_links (refund_id, purchase_id, method, created_at) \
             VALUES (?1, ?2, ?3, ?4) ON CONFLICT (refund_id) DO UPDATE \
             SET purchase_id = excluded.purchase_id, method = excluded.method, \
             created_at = excluded.created_at",
            params![
                link.refund_id,
                link.purchase_id,
                link.method.as_str(),
                ts(link.created_at),
            ],
        )?;
        if link.method == LinkMethod::Manual {
            self.run(
                "Clearing a link rejection",
                "DELETE FROM transaction_link_rejections \
                 WHERE detail_id = ? AND settlement_id = ?",
                [&link.refund_id, &link.purchase_id],
            )?;
        }
        Ok(())
    }

    fn remove_refund_link(&mut self, refund_id: &str) -> Result<bool> {
        Ok(self.run(
            "Removing a refund link",
            "DELETE FROM refund_links WHERE refund_id = ?",
            [refund_id],
        )? == 1)
    }

    fn refund_links(&self) -> Result<Vec<RefundLink>> {
        self.all(
            "Reading refund links",
            "SELECT * FROM refund_links ORDER BY refund_id",
            [],
            to_refund_link,
        )
    }

    fn setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .all(
                "Reading a setting",
                "SELECT value FROM settings WHERE key = ?",
                [key],
                |r| col(r, "value"),
            )?
            .pop())
    }

    fn set_setting(&mut self, key: &str, value: &str) -> Result<()> {
        self.run(
            "Saving a setting",
            "INSERT INTO settings (key, value) VALUES (?, ?) \
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            [key, value],
        )?;
        Ok(())
    }

    fn insert_category(&mut self, c: &Category) -> Result<Category> {
        c.validate()?;
        self.run(
            &format!("Adding category {}", crate::error::quote(&c.name)),
            "INSERT INTO categories (name, counts_toward_spend, is_contribution, archived_at) \
             VALUES (?, ?, ?, ?)",
            params![
                c.name,
                c.counts_toward_spend,
                c.is_contribution,
                opt_ts(c.archived_at)
            ],
        )?;
        Ok(self
            .category(self.last_id())?
            .expect("the row just inserted"))
    }

    fn category(&self, id: i64) -> Result<Option<Category>> {
        self.one(
            "Reading a category",
            "SELECT * FROM categories WHERE category_id = ?",
            [id],
            to_category,
        )
    }

    fn category_by_name(&self, name: &str) -> Result<Option<Category>> {
        self.one(
            "Reading a category",
            "SELECT * FROM categories WHERE name = ?",
            [name],
            to_category,
        )
    }

    fn categories(&self, include_archived: bool) -> Result<Vec<Category>> {
        self.all(
            "Listing categories",
            "SELECT * FROM categories WHERE (? OR archived_at IS NULL) \
             ORDER BY name, category_id",
            [include_archived],
            to_category,
        )
    }

    fn update_category(&mut self, c: &Category) -> Result<()> {
        c.validate()?;
        let changed = self.run(
            &format!("Updating category {}", crate::error::quote(&c.name)),
            "UPDATE categories SET name = ?, counts_toward_spend = ?, is_contribution = ?, \
             archived_at = ? WHERE category_id = ?",
            params![
                c.name,
                c.counts_toward_spend,
                c.is_contribution,
                opt_ts(c.archived_at),
                c.id
            ],
        )?;
        if changed == 0 {
            return Err(Error::NotFound(format!("No category {}", c.id)));
        }
        Ok(())
    }

    fn insert_transaction_category(
        &mut self,
        c: &TransactionCategory,
    ) -> Result<TransactionCategory> {
        c.validate()?;
        self.run(
            &format!(
                "Adding transaction category {}",
                crate::error::quote(&c.name)
            ),
            "INSERT INTO transaction_categories (name, budget_category_id, description, \
             archived_at) VALUES (?, ?, ?, ?)",
            params![
                c.name,
                c.budget_category_id,
                c.description,
                opt_ts(c.archived_at)
            ],
        )?;
        Ok(self
            .transaction_category(self.last_id())?
            .expect("the row just inserted"))
    }

    fn transaction_category(&self, id: i64) -> Result<Option<TransactionCategory>> {
        self.one(
            "Reading a transaction category",
            "SELECT * FROM transaction_categories WHERE transaction_category_id = ?",
            [id],
            to_transaction_category,
        )
    }

    fn transaction_category_by_name(&self, name: &str) -> Result<Option<TransactionCategory>> {
        self.one(
            "Reading a transaction category",
            "SELECT * FROM transaction_categories WHERE name = ?",
            [name],
            to_transaction_category,
        )
    }

    fn transaction_categories_of(&self, category_id: i64) -> Result<Vec<TransactionCategory>> {
        self.all(
            "Listing transaction categories",
            "SELECT * FROM transaction_categories \
             WHERE budget_category_id = ? AND archived_at IS NULL \
             ORDER BY name, transaction_category_id",
            [category_id],
            to_transaction_category,
        )
    }

    fn transaction_categories(&self, include_archived: bool) -> Result<Vec<TransactionCategory>> {
        self.all(
            "Listing transaction categories",
            "SELECT * FROM transaction_categories WHERE (? OR archived_at IS NULL) \
             ORDER BY name, transaction_category_id",
            [include_archived],
            to_transaction_category,
        )
    }

    fn transaction_counts(&self) -> Result<BTreeMap<i64, i64>> {
        let rows = self.all(
            "Counting transactions by category",
            "SELECT c.transaction_category_id AS id, count(*) AS n \
             FROM classifications AS c \
             JOIN transactions AS t ON t.transaction_id = c.transaction_id \
             WHERE c.is_current = 1 AND c.transaction_category_id IS NOT NULL \
             AND t.removed_at IS NULL \
             GROUP BY c.transaction_category_id",
            [],
            |row| Ok((col(row, "id")?, col(row, "n")?)),
        )?;
        Ok(rows.into_iter().collect())
    }

    fn update_transaction_category(&mut self, c: &TransactionCategory) -> Result<()> {
        c.validate()?;
        let changed = self.run(
            &format!(
                "Updating transaction category {}",
                crate::error::quote(&c.name)
            ),
            "UPDATE transaction_categories SET name = ?, budget_category_id = ?, \
             description = ?, archived_at = ? WHERE transaction_category_id = ?",
            params![
                c.name,
                c.budget_category_id,
                c.description,
                opt_ts(c.archived_at),
                c.id
            ],
        )?;
        if changed == 0 {
            return Err(Error::NotFound(format!("No transaction category {}", c.id)));
        }
        Ok(())
    }

    fn insert_budget(&mut self, b: &Budget) -> Result<Budget> {
        b.validate()?;
        self.run(
            "Adding a budget",
            "INSERT INTO budgets (category_id, period_kind, cap_cents, currency, \
             effective_from, thresholds_json) VALUES (?, ?, ?, ?, ?, ?)",
            params![
                b.category_id,
                b.period_kind.as_str(),
                cents(b.cap),
                currency_of(&[b.cap]),
                b.effective_from.to_string(),
                thresholds_json(b.thresholds.as_deref()),
            ],
        )?;
        let id = self.last_id();
        Ok(self
            .one(
                "Reading a budget",
                "SELECT * FROM budgets WHERE budget_id = ?",
                [id],
                to_budget,
            )?
            .expect("the row just inserted"))
    }

    fn budget_in_effect(&self, category_id: i64, period: &Period) -> Result<Option<Budget>> {
        let latest = self.one(
            "Reading a budget",
            "SELECT * FROM budgets WHERE category_id = ? AND effective_from <= ? \
             ORDER BY effective_from DESC, budget_id DESC LIMIT 1",
            params![category_id, period.start().to_string()],
            to_budget,
        )?;
        Ok(latest.filter(|b| b.cap.is_some()))
    }

    fn budget_history(&self, category_id: i64) -> Result<Vec<Budget>> {
        self.all(
            "Reading budget history",
            "SELECT * FROM budgets WHERE category_id = ? ORDER BY effective_from, budget_id",
            [category_id],
            to_budget,
        )
    }

    fn insert_classification(&mut self, c: &Classification) -> Result<Classification> {
        // Insert first (not current), so a bad reference fails before any other row
        // changes. Then clear the old current row before setting the new one, so the
        // one-current-per-transaction index never sees two.
        let what = "Classifying a transaction";
        self.run(
            what,
            "INSERT INTO classifications (transaction_id, transaction_category_id, source, \
             confidence, rule_id, model, created_at, is_current) \
             VALUES (?, ?, ?, ?, ?, ?, ?, 0)",
            params![
                c.transaction_id,
                c.transaction_category_id,
                c.source.as_str(),
                c.confidence,
                c.rule_id,
                c.model,
                ts(c.created_at),
            ],
        )?;
        let id = self.last_id();
        self.run(
            what,
            "UPDATE classifications SET is_current = 0 \
             WHERE transaction_id = ? AND is_current = 1",
            [&c.transaction_id],
        )?;
        self.run(
            what,
            "UPDATE classifications SET is_current = 1 WHERE id = ?",
            [id],
        )?;
        Ok(self
            .one(
                "Reading a classification",
                "SELECT * FROM classifications WHERE id = ?",
                [id],
                to_classification,
            )?
            .expect("the row just inserted"))
    }

    fn current_classification(&self, transaction_id: &str) -> Result<Option<Classification>> {
        self.one(
            "Reading a classification",
            "SELECT * FROM classifications WHERE transaction_id = ? AND is_current = 1",
            [transaction_id],
            to_classification,
        )
    }

    fn classification_history(&self, transaction_id: &str) -> Result<Vec<Classification>> {
        self.all(
            "Reading classifications",
            "SELECT * FROM classifications WHERE transaction_id = ? ORDER BY id",
            [transaction_id],
            to_classification,
        )
    }

    fn restore_classification(&mut self, transaction_id: &str, id: Option<i64>) -> Result<()> {
        let what = "Restoring a classification";
        if let Some(id) = id {
            let known: Option<i64> = self.one(
                what,
                "SELECT id FROM classifications WHERE id = ? AND transaction_id = ?",
                params![id, transaction_id],
                |row| col(row, "id"),
            )?;
            if known.is_none() {
                return Err(Error::NotFound(format!(
                    "No classification {id} of transaction {transaction_id}"
                )));
            }
        }
        self.run(
            what,
            "UPDATE classifications SET is_current = 0 \
             WHERE transaction_id = ? AND is_current = 1",
            [transaction_id],
        )?;
        if let Some(id) = id {
            self.run(
                what,
                "UPDATE classifications SET is_current = 1 WHERE id = ?",
                [id],
            )?;
        }
        Ok(())
    }

    fn insert_rule(&mut self, r: &Rule) -> Result<Rule> {
        self.run(
            "Adding a rule",
            "INSERT INTO rules (priority, transaction_category_id, created_from, enabled) \
             VALUES (?, ?, ?, ?)",
            params![
                r.priority,
                r.transaction_category_id,
                r.created_from.as_str(),
                r.enabled,
            ],
        )?;
        let id = self.last_id();
        self.replace_conditions("Adding a rule", id, &r.when)?;
        Ok(self.rule(id)?.expect("the row just inserted"))
    }

    fn rule(&self, id: i64) -> Result<Option<Rule>> {
        let found = self.all(
            "Reading a rule",
            "SELECT * FROM rules WHERE rule_id = ?",
            [id],
            to_bare_rule,
        )?;
        Ok(self.with_conditions(found)?.pop())
    }

    fn rules(&self, include_disabled: bool) -> Result<Vec<Rule>> {
        let found = self.all(
            "Listing rules",
            "SELECT * FROM rules WHERE (? OR enabled = 1) ORDER BY priority, rule_id",
            [include_disabled],
            to_bare_rule,
        )?;
        self.with_conditions(found)
    }

    fn update_rule(&mut self, r: &Rule) -> Result<Rule> {
        let changed = self.run(
            "Changing a rule",
            "UPDATE rules SET priority = ?, transaction_category_id = ?, enabled = ? \
             WHERE rule_id = ?",
            params![r.priority, r.transaction_category_id, r.enabled, r.id],
        )?;
        if changed == 0 {
            return Err(Error::NotFound(format!("No rule {}", r.id)));
        }
        self.replace_conditions("Changing a rule", r.id, &r.when)?;
        Ok(self.rule(r.id)?.expect("the row just changed"))
    }

    fn delete_rule(&mut self, id: i64) -> Result<()> {
        self.run(
            "Deleting a rule",
            "UPDATE classifications SET rule_id = NULL WHERE rule_id = ?",
            [id],
        )?;
        let changed = self.run(
            "Deleting a rule",
            "DELETE FROM rules WHERE rule_id = ?",
            [id],
        )?;
        if changed == 0 {
            return Err(Error::NotFound(format!("No rule {id}")));
        }
        Ok(())
    }

    fn set_rule_enabled(&mut self, id: i64, enabled: bool) -> Result<()> {
        let changed = self.run(
            "Updating a rule",
            "UPDATE rules SET enabled = ? WHERE rule_id = ?",
            params![enabled, id],
        )?;
        if changed == 0 {
            return Err(Error::NotFound(format!("No rule {id}")));
        }
        Ok(())
    }

    fn sync_cursor(&self, item_id: &str) -> Result<Option<SyncCursor>> {
        self.one(
            "Reading a sync cursor",
            "SELECT * FROM sync_cursors WHERE item_id = ?",
            [item_id],
            to_sync_cursor,
        )
    }

    fn set_sync_cursor(&mut self, c: &SyncCursor) -> Result<()> {
        self.run(
            "Saving a sync cursor",
            "INSERT INTO sync_cursors (item_id, cursor, last_synced_at) VALUES (?1, ?2, ?3) \
             ON CONFLICT (item_id) DO UPDATE SET cursor = excluded.cursor, \
             last_synced_at = excluded.last_synced_at",
            params![c.item_id, c.cursor, ts(c.last_synced_at)],
        )?;
        Ok(())
    }

    fn claim(&mut self, key: &SentLogKey, at: Timestamp) -> Result<bool> {
        key.validate()?;
        let cols = key.columns();
        let at = ts(at);
        let mut params = key_named(&cols);
        params.push((":at", &at));
        Ok(self.run(
            "Claiming a sent-log key",
            "INSERT INTO sent_log (kind, period_start, category_id, threshold, subject_id, \
             status, claimed_at) VALUES (:kind, :period_start, :category_id, :threshold, \
             :subject_id, 'claimed', :at) ON CONFLICT DO NOTHING",
            params.as_slice(),
        )? == 1)
    }

    fn reclaim(
        &mut self,
        key: &SentLogKey,
        at: Timestamp,
        stale_before: Timestamp,
    ) -> Result<bool> {
        let cols = key.columns();
        let (at, stale) = (ts(at), ts(stale_before));
        let mut params = key_named(&cols);
        params.push((":at", &at));
        params.push((":stale", &stale));
        Ok(self.run(
            "Reclaiming a sent-log key",
            &format!(
                "UPDATE sent_log SET claimed_at = :at WHERE {KEY_MATCH} \
                 AND status = 'claimed' AND claimed_at < :stale"
            ),
            params.as_slice(),
        )? == 1)
    }

    fn mark_sent(&mut self, key: &SentLogKey, at: Timestamp) -> Result<()> {
        let cols = key.columns();
        let at = ts(at);
        let mut params = key_named(&cols);
        params.push((":at", &at));
        let changed = self.run(
            "Marking a sent-log key sent",
            &format!("UPDATE sent_log SET status = 'sent', sent_at = :at WHERE {KEY_MATCH}"),
            params.as_slice(),
        )?;
        if changed == 0 {
            return Err(Error::NotFound(format!(
                "Sent-log key was never claimed: {key}"
            )));
        }
        Ok(())
    }

    fn sent_log_entry(&self, key: &SentLogKey) -> Result<Option<SentLogEntry>> {
        let cols = key.columns();
        self.one(
            "Reading the sent log",
            &format!("SELECT * FROM sent_log WHERE {KEY_MATCH}"),
            key_named(&cols).as_slice(),
            to_sent_log_entry,
        )
    }

    fn stale_claims(&self, older_than: Timestamp) -> Result<Vec<SentLogEntry>> {
        self.all(
            "Reading the sent log",
            "SELECT * FROM sent_log WHERE status = 'claimed' AND claimed_at < ? \
             ORDER BY claimed_at, id",
            [ts(older_than)],
            to_sent_log_entry,
        )
    }

    fn sent_log(&self, since: Option<Timestamp>) -> Result<Vec<SentLogEntry>> {
        self.all(
            "Reading the sent log",
            "SELECT * FROM sent_log WHERE (:since IS NULL OR claimed_at >= :since) \
             ORDER BY claimed_at, id",
            named_params! {":since": opt_ts(since)},
            to_sent_log_entry,
        )
    }

    fn spend_by_category(&self, period: &Period) -> Result<Vec<CategorySpend>> {
        self.all(
            "Reading spend by category",
            "SELECT s.category_id, coalesce(s.category_name, :unclassified) AS name, \
             sum(s.spend_cents) AS spend_cents, count(*) AS n, \
             count(DISTINCT CASE WHEN t.amount_cents < 0 \
                 THEN coalesce(l.settlement_id, s.transaction_id) END) AS payments \
             FROM v_spend AS s \
             JOIN transactions AS t ON t.transaction_id = s.transaction_id \
             LEFT JOIN transaction_links AS l ON l.detail_id = s.transaction_id \
             WHERE s.period_date >= :start AND s.period_date < :end \
             AND s.counts_toward_spend = 1 \
             GROUP BY s.category_id \
             ORDER BY spend_cents DESC, name COLLATE NOCASE",
            named_params! {
                ":start": period.start().to_string(),
                ":end": period.end().to_string(),
                ":unclassified": UNCLASSIFIED,
            },
            |r| {
                Ok(CategorySpend {
                    category_id: col(r, "category_id")?,
                    name: col(r, "name")?,
                    spend: Money::usd(col(r, "spend_cents")?),
                    count: col::<i64>(r, "n")?.unsigned_abs(),
                    payments: col::<i64>(r, "payments")?.unsigned_abs(),
                })
            },
        )
    }

    fn budget_status(&self, period: &Period) -> Result<Vec<BudgetStatus>> {
        self.all(
            "Reading budget status",
            "WITH \
                in_effect AS ( \
                    SELECT b.*, row_number() OVER ( \
                        PARTITION BY b.category_id \
                        ORDER BY b.effective_from DESC, b.budget_id DESC \
                    ) AS recency \
                    FROM budgets AS b WHERE b.effective_from <= :start \
                ), \
                spent AS ( \
                    SELECT category_id, sum(spend_cents) AS cents FROM v_spend \
                    WHERE period_date >= :start AND period_date < :end \
                    AND counts_toward_spend = 1 AND category_id IS NOT NULL \
                    GROUP BY category_id \
                ) \
             SELECT e.budget_id, e.category_id, e.period_kind, e.cap_cents, e.currency, \
                    e.effective_from, e.thresholds_json, \
                    c.name, c.counts_toward_spend, c.is_contribution, c.archived_at, \
                    coalesce(s.cents, 0) AS spent_cents \
             FROM in_effect AS e \
             JOIN categories AS c ON c.category_id = e.category_id \
             LEFT JOIN spent AS s ON s.category_id = e.category_id \
             WHERE e.recency = 1 AND e.cap_cents IS NOT NULL AND e.period_kind = :kind \
               AND c.archived_at IS NULL \
             ORDER BY c.name, c.category_id",
            named_params! {
                ":start": period.start().to_string(),
                ":end": period.end().to_string(),
                ":kind": period.kind().as_str(),
            },
            |r| {
                let budget = to_budget(r)?;
                let cap = budget.cap.expect("the query keeps capped budgets");
                let spent = Money::new(col(r, "spent_cents")?, cap.currency());
                Ok(status(to_category(r)?, budget, spent))
            },
        )
    }

    fn monthly_trend(&self, months: u32, today: Date) -> Result<Vec<MonthSpend>> {
        let periods = trend_months(months, today)?;
        let rows = self.all(
            "Reading the monthly trend",
            "SELECT substr(period_date, 1, 7) AS month, sum(spend_cents) AS spend_cents \
             FROM v_spend \
             WHERE period_date >= :start AND period_date < :end AND counts_toward_spend = 1 \
             GROUP BY month",
            named_params! {
                ":start": periods[0].start().to_string(),
                ":end": periods[periods.len() - 1].end().to_string(),
            },
            |r| Ok((col::<String>(r, "month")?, col::<i64>(r, "spend_cents")?)),
        )?;
        Ok(periods
            .into_iter()
            .map(|month| {
                let label = month.label();
                let cents = rows.iter().find(|(m, _)| *m == label).map_or(0, |r| r.1);
                MonthSpend {
                    month,
                    spend: Money::usd(cents),
                }
            })
            .collect())
    }
}

/// A [`BudgetStatus`] from its parts.
pub(crate) fn status(category: Category, budget: Budget, spent: Money) -> BudgetStatus {
    let cap = budget.cap.expect("a budget in effect has a cap");
    #[allow(clippy::cast_precision_loss)] // cents are far below 2^52
    let fraction = spent.cents() as f64 / cap.cents() as f64;
    BudgetStatus {
        category,
        remaining: cap - spent,
        budget,
        spent,
        fraction,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_are_utc_text_with_microseconds() {
        let at: Timestamp = "2026-11-21T07:00:00-05:00".parse().unwrap();
        assert_eq!(ts(at), "2026-11-21T12:00:00.000000+00:00");
        assert_eq!(parse_ts(&ts(at)).unwrap(), at);
        let fine: Timestamp = "2026-11-21T12:00:00.123456789Z".parse().unwrap();
        assert_eq!(ts(fine), "2026-11-21T12:00:00.123456+00:00");
    }

    #[test]
    fn thresholds_are_written_as_python_json() {
        assert_eq!(thresholds_json(Some(&[0.5, 0.9])).unwrap(), "[0.5, 0.9]");
        assert_eq!(thresholds_json(Some(&[1.0])).unwrap(), "[1.0]");
        assert_eq!(thresholds_json(None), None);
    }
}
