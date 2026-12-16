//! A fake [`Plaid`] that serves scripted sync pages and accounts from memory and
//! records every call, plus builders for what Plaid returns.

#![allow(dead_code)]

use std::collections::{BTreeMap, VecDeque};
use std::sync::Mutex;

use goldman::domain::Money;
use goldman::domain::recurring::RecurringStream;
use goldman::secrets::Secret;
use goldman::services::plaid::{
    AccountInfo, ItemInfo, Plaid, PlaidError, PlaidResult, PlaidTransaction, SyncPage,
};
use jiff::civil::{Date, date};

pub const FAKE_ACCESS_TOKEN: &str = "access-sandbox-00000000-test";

/// A distinct fake access token for each `n`.
pub fn fake_token(n: u32) -> String {
    FAKE_ACCESS_TOKEN.replace("00000000", &format!("{n:08}"))
}

pub type Answer = Result<SyncPage, PlaidError>;

/// Queued answers by access token and cursor.
type Script = BTreeMap<(String, Option<String>), VecDeque<Answer>>;

/// Answers `/transactions/sync` for each (access token, cursor) from a queue: each
/// call takes the next answer, and the last one repeats. `/accounts/get` answers
/// from `accounts`, or fails with `ITEM_NOT_FOUND` for an unknown token.
#[derive(Default)]
pub struct FakePlaid {
    sync: Mutex<Script>,
    accounts: Mutex<BTreeMap<String, Vec<AccountInfo>>>,
    /// Calls by method name fail with this error.
    pub failures: Mutex<BTreeMap<&'static str, PlaidError>>,
    /// `(method, access token, cursor)` for each call.
    calls: Mutex<Vec<(&'static str, String, Option<String>)>>,
    /// What `exchange_public_token` returns (item id, access token); an error if unset.
    exchange: Mutex<Option<(String, String)>>,
    items: Mutex<BTreeMap<String, ItemInfo>>,
    institution: Mutex<Option<String>>,
    streams: Mutex<BTreeMap<String, Vec<RecurringStream>>>,
}

impl FakePlaid {
    /// Answers `sync_transactions(token, cursor)` with `answers`, in order.
    pub fn script_sync(
        &self,
        token: &str,
        cursor: Option<&str>,
        answers: impl IntoIterator<Item = Answer>,
    ) {
        self.sync.lock().unwrap().insert(
            (token.to_owned(), cursor.map(str::to_owned)),
            answers.into_iter().collect(),
        );
    }

    /// Chains `pages`: the first answers `start`, each next one the previous page's
    /// `next_cursor`.
    pub fn script_pages(
        &self,
        token: &str,
        pages: impl IntoIterator<Item = SyncPage>,
        start: Option<&str>,
    ) {
        let mut cursor = start.map(str::to_owned);
        for page in pages {
            let next = page.next_cursor.clone();
            self.script_sync(token, cursor.as_deref(), [Ok(page)]);
            cursor = Some(next);
        }
    }

    /// `/accounts/get` for `token` answers `accounts`.
    pub fn set_accounts(&self, token: &str, accounts: Vec<AccountInfo>) {
        self.accounts
            .lock()
            .unwrap()
            .insert(token.to_owned(), accounts);
    }

    /// `exchange_public_token` answers this Item.
    pub fn script_exchange(&self, item_id: &str, access_token: &str) {
        *self.exchange.lock().unwrap() = Some((item_id.to_owned(), access_token.to_owned()));
    }

    /// `get_item(token)` answers `info`.
    pub fn script_item(&self, token: &str, info: ItemInfo) {
        self.items.lock().unwrap().insert(token.to_owned(), info);
    }

    /// `institution_name` answers `name`.
    pub fn script_institution(&self, name: &str) {
        *self.institution.lock().unwrap() = Some(name.to_owned());
    }

    /// `recurring_transactions(token, ..)` answers `streams`.
    pub fn script_recurring(&self, token: &str, streams: Vec<RecurringStream>) {
        self.streams
            .lock()
            .unwrap()
            .insert(token.to_owned(), streams);
    }

    pub fn fail(&self, method: &'static str, error: PlaidError) {
        self.failures.lock().unwrap().insert(method, error);
    }

    /// The cursors of each `sync_transactions` call, in order.
    pub fn sync_cursors(&self) -> Vec<Option<String>> {
        self.called("sync_transactions")
            .into_iter()
            .map(|(_, cursor)| cursor)
            .collect()
    }

    /// `(access token, cursor)` of each call to `method`.
    pub fn called(&self, method: &str) -> Vec<(String, Option<String>)> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(m, _, _)| *m == method)
            .map(|(_, token, cursor)| (token.clone(), cursor.clone()))
            .collect()
    }

    fn record(&self, method: &'static str, token: &str, cursor: Option<&str>) -> PlaidResult<()> {
        self.calls
            .lock()
            .unwrap()
            .push((method, token.to_owned(), cursor.map(str::to_owned)));
        match self.failures.lock().unwrap().get(method) {
            Some(error) => Err(error.clone()),
            None => Ok(()),
        }
    }
}

impl Plaid for FakePlaid {
    fn create_link_token(
        &self,
        _user_id: &str,
        access_token: Option<&Secret>,
    ) -> PlaidResult<String> {
        self.record(
            "create_link_token",
            access_token.map_or("", Secret::expose),
            None,
        )?;
        Ok("link-sandbox-1".to_owned())
    }

    fn exchange_public_token(&self, public_token: &str) -> PlaidResult<(String, Secret)> {
        self.record("exchange_public_token", public_token, None)?;
        match self.exchange.lock().unwrap().clone() {
            Some((item_id, token)) => Ok((item_id, Secret::new(token))),
            None => Err(PlaidError::new("Plaid exchange failed").with_code("INVALID_PUBLIC_TOKEN")),
        }
    }

    fn get_item(&self, access_token: &Secret) -> PlaidResult<ItemInfo> {
        self.record("get_item", access_token.expose(), None)?;
        self.items
            .lock()
            .unwrap()
            .get(access_token.expose())
            .cloned()
            .ok_or_else(|| {
                PlaidError::new("Plaid item/get failed (ITEM_NOT_FOUND)")
                    .with_code("ITEM_NOT_FOUND")
            })
    }

    fn get_accounts(&self, access_token: &Secret) -> PlaidResult<Vec<AccountInfo>> {
        self.record("get_accounts", access_token.expose(), None)?;
        self.accounts
            .lock()
            .unwrap()
            .get(access_token.expose())
            .cloned()
            .ok_or_else(|| {
                PlaidError::new("Plaid accounts/get failed (ITEM_NOT_FOUND)")
                    .with_code("ITEM_NOT_FOUND")
            })
    }

    fn institution_name(&self, institution_id: &str) -> PlaidResult<Option<String>> {
        self.record("institution_name", institution_id, None)?;
        Ok(self.institution.lock().unwrap().clone())
    }

    fn remove_item(&self, access_token: &Secret) -> PlaidResult<()> {
        self.record("remove_item", access_token.expose(), None)
    }

    fn update_webhook(&self, access_token: &Secret, url: &str) -> PlaidResult<()> {
        self.record("update_webhook", access_token.expose(), Some(url))
    }

    fn sync_transactions(
        &self,
        access_token: &Secret,
        cursor: Option<&str>,
    ) -> PlaidResult<SyncPage> {
        self.record("sync_transactions", access_token.expose(), cursor)?;
        let mut sync = self.sync.lock().unwrap();
        let key = (access_token.expose().to_owned(), cursor.map(str::to_owned));
        let Some(answers) = sync.get_mut(&key).filter(|a| !a.is_empty()) else {
            return Err(PlaidError::new(format!(
                "Plaid transactions/sync failed: no fake page for cursor {cursor:?}"
            ))
            .with_code("INVALID_FIELD"));
        };
        if answers.len() > 1 {
            answers.pop_front().unwrap()
        } else {
            answers[0].clone()
        }
    }

    fn refresh_transactions(&self, access_token: &Secret) -> PlaidResult<()> {
        self.record("refresh_transactions", access_token.expose(), None)
    }

    fn recurring_transactions(
        &self,
        access_token: &Secret,
        _account_ids: &[String],
    ) -> PlaidResult<Vec<RecurringStream>> {
        self.record("recurring_transactions", access_token.expose(), None)?;
        Ok(self
            .streams
            .lock()
            .unwrap()
            .get(access_token.expose())
            .cloned()
            .unwrap_or_default())
    }

    fn sandbox_reset_login(&self, access_token: &Secret) -> PlaidResult<()> {
        self.record("sandbox_reset_login", access_token.expose(), None)
    }

    fn sandbox_fire_webhook(&self, access_token: &Secret, webhook_code: &str) -> PlaidResult<()> {
        self.record(
            "sandbox_fire_webhook",
            access_token.expose(),
            Some(webhook_code),
        )
    }
}

// --- Builders ---------------------------------------------------------------------

pub fn account_info(account_id: &str) -> AccountInfo {
    AccountInfo {
        account_id: account_id.to_owned(),
        name: "Plaid Checking".to_owned(),
        official_name: Some("Plaid Gold Standard 0% Interest Checking".to_owned()),
        mask: Some("0000".to_owned()),
        kind: "depository".to_owned(),
        subtype: Some("checking".to_owned()),
        current_balance: None,
        available_balance: None,
        credit_limit: None,
    }
}

/// A posted purchase of `spend` dollars (`"12.34"` makes `amount` -$12.34) on
/// 2026-11-20, on `acct-1`.
pub fn plaid_txn(transaction_id: &str, spend: &str) -> PlaidTransaction {
    PlaidTransaction {
        transaction_id: transaction_id.to_owned(),
        account_id: "acct-1".to_owned(),
        pending_transaction_id: None,
        amount: -Money::parse(spend).unwrap(),
        date: date(2026, 11, 20),
        authorized_date: None,
        name: "TRADER JOES #123".to_owned(),
        merchant_name: Some("Trader Joe's".to_owned()),
        pfc_primary: Some("FOOD_AND_DRINK".to_owned()),
        pfc_detailed: Some("FOOD_AND_DRINK_GROCERIES".to_owned()),
        pending: false,
        raw_json: format!(r#"{{"transaction_id": "{transaction_id}"}}"#),
    }
}

/// `plaid_txn` dated `on`.
pub fn plaid_txn_on(transaction_id: &str, on: Date) -> PlaidTransaction {
    PlaidTransaction {
        date: on,
        ..plaid_txn(transaction_id, "10.00")
    }
}

/// A page with one account, `acct-1`, and the cursor `cursor-1`.
pub fn page() -> SyncPage {
    SyncPage {
        accounts: vec![account_info("acct-1")],
        next_cursor: "cursor-1".to_owned(),
        ..SyncPage::default()
    }
}
