//! Builders with defaults, so tests state only what matters.

#![allow(dead_code, unused_macros, unused_imports)]

use goldman::domain::{
    Account, Category, Item, ItemSource, ItemStatus, Money, Transaction, TransactionCategory,
};
use goldman::storage::Tx;
use jiff::Timestamp;
use jiff::civil::{Date, date};

/// A fixed instant for timestamps: 2026-11-21 12:00 UTC.
pub fn t0() -> Timestamp {
    "2026-11-21T12:00:00Z".parse().unwrap()
}

/// `t0` plus `hours`.
pub fn t(hours: i64) -> Timestamp {
    t0() + jiff::SignedDuration::from_hours(hours)
}

pub fn day(y: i16, m: i8, d: i8) -> Date {
    date(y, m, d)
}

pub fn item(item_id: &str) -> Item {
    Item {
        item_id: item_id.to_owned(),
        institution_id: Some("ins_109508".to_owned()),
        institution_name: Some("First Platypus Bank".to_owned()),
        status: ItemStatus::Ok,
        error_code: None,
        updated_at: t0(),
        source: ItemSource::Plaid,
    }
}

pub fn account(account_id: &str, item_id: &str) -> Account {
    Account {
        account_id: account_id.to_owned(),
        item_id: item_id.to_owned(),
        name: "Plaid Checking".to_owned(),
        official_name: Some("Plaid Gold Standard 0% Interest Checking".to_owned()),
        mask: Some("0000".to_owned()),
        kind: "depository".to_owned(),
        subtype: Some("checking".to_owned()),
        retired_at: None,
    }
}

/// A posted purchase of `spend` dollars (`"12.34"` makes `amount` -$12.34) on `on`.
pub fn txn(transaction_id: &str, spend: &str, on: Date) -> Transaction {
    Transaction {
        transaction_id: transaction_id.to_owned(),
        account_id: "acct-1".to_owned(),
        lineage_id: transaction_id.to_owned(),
        pending_transaction_id: None,
        amount: -Money::parse(spend).unwrap(),
        date: on,
        authorized_date: None,
        name: "TRADER JOES #123".to_owned(),
        merchant_name: Some("Trader Joe's".to_owned()),
        pfc_primary: Some("FOOD_AND_DRINK".to_owned()),
        pfc_detailed: Some("FOOD_AND_DRINK_GROCERIES".to_owned()),
        pending: false,
        raw_json: "{}".to_owned(),
        first_seen_at: t0(),
        updated_at: t0(),
        removed_at: None,
    }
}

/// Stores `item-1` with account `acct-1`.
pub fn seed_account(tx: &mut impl Tx) {
    tx.upsert_item(&item("item-1")).unwrap();
    tx.upsert_account(&account("acct-1", "item-1")).unwrap();
}

/// Stores a budget category and a transaction category of the same name under it;
/// returns both.
pub fn seed_category(tx: &mut impl Tx, name: &str) -> (Category, TransactionCategory) {
    let category = tx.insert_category(&Category::new(name)).unwrap();
    let tc = tx
        .insert_transaction_category(&TransactionCategory::new(name, category.id))
        .unwrap();
    (category, tc)
}

/// Records what it sends, or fails every send with `fail_with`.
#[derive(Default)]
pub struct FakeNotifier {
    pub sent: std::sync::Mutex<Vec<goldman::domain::notify::Notification>>,
    pub fail_with: Option<String>,
    /// Fail this many sends ("smtp down") before working.
    pub failures: std::sync::Mutex<u32>,
    /// Sends tried, failed ones included.
    pub tries: std::sync::Mutex<u32>,
}

impl FakeNotifier {
    pub fn failing(message: &str) -> Self {
        Self {
            fail_with: Some(message.to_owned()),
            ..Self::default()
        }
    }

    /// Fails the first `times` sends, then works.
    pub fn failing_first(times: u32) -> Self {
        Self {
            failures: std::sync::Mutex::new(times),
            ..Self::default()
        }
    }

    pub fn sent(&self) -> Vec<goldman::domain::notify::Notification> {
        self.sent.lock().unwrap().clone()
    }
}

impl goldman::domain::notify::Notifier for FakeNotifier {
    fn send(
        &self,
        notification: &goldman::domain::notify::Notification,
    ) -> Result<(), goldman::domain::notify::NotifierError> {
        *self.tries.lock().unwrap() += 1;
        if let Some(message) = &self.fail_with {
            return Err(goldman::domain::notify::NotifierError(message.clone()));
        }
        let mut failures = self.failures.lock().unwrap();
        if *failures > 0 {
            *failures -= 1;
            return Err(goldman::domain::notify::NotifierError(
                "smtp down".to_owned(),
            ));
        }
        self.sent.lock().unwrap().push(notification.clone());
        Ok(())
    }
}

/// A service-account key file with a freshly made RSA key (made once: generating one
/// takes a moment). Its project is `goldman-test`.
pub static SERVICE_ACCOUNT_KEY: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_RSA_SHA256).unwrap();
    serde_json::json!({
        "type": "service_account",
        "project_id": "goldman-test",
        "private_key_id": "test",
        "private_key": key.serialize_pem(),
        "client_email": "goldman-home@goldman-test.iam.gserviceaccount.com",
    })
    .to_string()
});
