//! Syncing Items from a fake Plaid into each storage backend, and what runs after.

// Confidences are copied, not computed, so they compare exactly.
#![allow(clippy::float_cmp)]
// Builders set fields plainly; speed doesn't matter here.
#![allow(clippy::assigning_clones)]

use std::cell::{Cell, RefCell};
use std::time::Duration;

use crate::backends::backend_cases;
use crate::fakes::plaid::*;
use crate::support::*;
use goldman::Error;
use goldman::domain::alerts::{Alert, AlertSettings};
use goldman::domain::classify::{Classifier, ClassifierAnswer, ClassifierError, ClassifySummary};
use goldman::domain::notify::Notification;
use goldman::domain::{
    Classification, ClassificationSource, Currency, FixedClock, ItemStatus, Money, SyncCursor,
};
use goldman::secrets::Secret;
use goldman::services::plaid::{
    MUTATION_DURING_PAGINATION, Plaid, PlaidError, PlaidResult, SyncPage,
};
use goldman::storage::{Database, Tx};
use goldman::sync::{
    AlertCheck, LinkedItem, SyncResult, check_alerts, classify_synced, sync_item, sync_items,
};
use jiff::civil::date;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};

fn now() -> Timestamp {
    "2026-11-22T12:00:00Z".parse().unwrap()
}

fn clock() -> FixedClock {
    FixedClock::new(now(), TimeZone::UTC)
}

fn hours(n: i64) -> SignedDuration {
    SignedDuration::from_hours(n)
}

fn linked() -> LinkedItem {
    LinkedItem {
        item_id: "item-1".to_owned(),
        access_token: Secret::new(FAKE_ACCESS_TOKEN.to_owned()),
        institution_id: Some("ins_109508".to_owned()),
        institution_name: Some("First Platypus Bank".to_owned()),
        replaces: Vec::new(),
    }
}

fn second() -> LinkedItem {
    LinkedItem {
        item_id: "item-2".to_owned(),
        access_token: Secret::new(fake_token(2)),
        institution_id: None,
        institution_name: Some("Ally".to_owned()),
        replaces: Vec::new(),
    }
}

fn usd(cents: i64) -> Money {
    Money::new(cents, Currency::USD)
}

/// Records the waits instead of sleeping.
#[derive(Default)]
struct Sleeps(RefCell<Vec<Duration>>);

impl Sleeps {
    fn waits(&self) -> Vec<u64> {
        self.0.borrow().iter().map(Duration::as_secs).collect()
    }
}

fn run_with(
    db: &impl Database,
    plaid: &impl Plaid,
    item: &LinkedItem,
    clock: &FixedClock,
) -> goldman::Result<SyncResult> {
    sync_item(db, plaid, item, clock, &|_| {})
}

fn run(db: &impl Database, plaid: &FakePlaid, clock: &FixedClock) -> SyncResult {
    run_with(db, plaid, &linked(), clock).unwrap()
}

fn plaid_error(result: goldman::Result<SyncResult>) -> PlaidError {
    match result {
        Err(Error::Plaid(e)) => e,
        other => panic!("expected a Plaid error, got {other:?}"),
    }
}

fn stored(db: &impl Database, id: &str) -> Option<goldman::domain::Transaction> {
    db.begin().unwrap().transaction(id).unwrap()
}

fn cursor(db: &impl Database) -> Option<String> {
    db.begin()
        .unwrap()
        .sync_cursor("item-1")
        .unwrap()
        .map(|c| c.cursor)
}

fn snapshots(db: &impl Database, account_id: &str) -> Vec<goldman::domain::BalanceSnapshot> {
    db.begin()
        .unwrap()
        .balance_history(Some(account_id), None)
        .unwrap()
}

fn with(page: SyncPage, change: impl FnOnce(&mut SyncPage)) -> SyncPage {
    let mut page = page;
    change(&mut page);
    page
}

fn pending(id: &str) -> goldman::services::plaid::PlaidTransaction {
    goldman::services::plaid::PlaidTransaction {
        pending: true,
        ..plaid_txn(id, "10.00")
    }
}

fn posted_after(id: &str, pending_id: &str) -> goldman::services::plaid::PlaidTransaction {
    goldman::services::plaid::PlaidTransaction {
        pending_transaction_id: Some(pending_id.to_owned()),
        ..plaid_txn(id, "10.00")
    }
}

/// A first sync that stores `txns`, leaving the cursor at `c1`.
fn seed(
    db: &impl Database,
    plaid: &FakePlaid,
    clock: &FixedClock,
    txns: Vec<goldman::services::plaid::PlaidTransaction>,
) {
    let first = with(page(), |p| {
        p.added = txns;
        p.next_cursor = "c1".to_owned();
    });
    plaid.script_pages(FAKE_ACCESS_TOKEN, [first], None);
    run(db, plaid, clock);
}

/// A later sync from cursor `after`, whose one page is `change`d from an empty one,
/// leaving the cursor at `<after>+`.
fn then_sync(
    db: &impl Database,
    plaid: &FakePlaid,
    clock: &FixedClock,
    after: Option<&str>,
    change: impl FnOnce(&mut SyncPage),
) -> SyncResult {
    let next = format!("{}+", after.unwrap_or("None"));
    let later = with(page(), |p| {
        p.next_cursor = next;
        change(p);
    });
    plaid.script_pages(FAKE_ACCESS_TOKEN, [later], after);
    run(db, plaid, clock)
}

fn checking_with_balances() -> goldman::services::plaid::AccountInfo {
    goldman::services::plaid::AccountInfo {
        current_balance: Some(usd(100_000)),
        available_balance: Some(usd(90_000)),
        ..account_info("acct-1")
    }
}

mod balances {
    use super::*;

    backend_cases! {
        fn each_sync_stores_a_snapshot_from_accounts_get(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            plaid.set_accounts(FAKE_ACCESS_TOKEN, vec![checking_with_balances()]);
            plaid.script_pages(FAKE_ACCESS_TOKEN, [page()], None);

            run(&db, &plaid, &clock);

            assert_eq!(plaid.called("get_accounts"), [(FAKE_ACCESS_TOKEN.to_owned(), None)]);
            let snaps = snapshots(&db, "acct-1");
            assert_eq!(snaps.len(), 1);
            assert_eq!(snaps[0].taken_at, now());
            assert_eq!(
                (snaps[0].current, snaps[0].available, snaps[0].limit),
                (Some(usd(100_000)), Some(usd(90_000)), None)
            );
        }

        fn snapshots_accumulate_even_when_nothing_changed(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            plaid.set_accounts(FAKE_ACCESS_TOKEN, vec![checking_with_balances()]);
            plaid.script_pages(FAKE_ACCESS_TOKEN, [page()], None);
            run(&db, &plaid, &clock);
            clock.advance(hours(1));
            plaid.script_pages(FAKE_ACCESS_TOKEN, [with(page(), |p| p.next_cursor = "c2".to_owned())], Some("cursor-1"));

            run(&db, &plaid, &clock);

            let taken: Vec<_> = snapshots(&db, "acct-1").iter().map(|s| s.taken_at).collect();
            assert_eq!(taken, [now(), now() + hours(1)]);
        }

        fn credit_cards_keep_what_is_owed_and_their_limit(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            let card = goldman::services::plaid::AccountInfo {
                kind: "credit".to_owned(),
                current_balance: Some(usd(42_000)),
                available_balance: Some(usd(458_000)),
                credit_limit: Some(usd(500_000)),
                ..account_info("acct-card")
            };
            plaid.set_accounts(FAKE_ACCESS_TOKEN, vec![card.clone()]);
            plaid.script_pages(FAKE_ACCESS_TOKEN, [with(page(), |p| p.accounts = vec![card])], None);

            run(&db, &plaid, &clock);

            let snaps = snapshots(&db, "acct-card");
            assert_eq!((snaps[0].current, snaps[0].limit), (Some(usd(42_000)), Some(usd(500_000))));
        }

        fn accounts_missing_from_the_sync_page_are_still_stored(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            plaid.set_accounts(FAKE_ACCESS_TOKEN, vec![checking_with_balances()]);
            plaid.script_pages(FAKE_ACCESS_TOKEN, [with(page(), |p| p.accounts.clear())], None);

            run(&db, &plaid, &clock);

            assert!(db.begin().unwrap().account("acct-1").unwrap().is_some());
            assert_eq!(snapshots(&db, "acct-1").len(), 1);
        }

        fn retired_accounts_and_empty_balances_get_no_snapshot(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            plaid.set_accounts(FAKE_ACCESS_TOKEN, vec![checking_with_balances(), account_info("acct-empty")]);
            plaid.script_pages(FAKE_ACCESS_TOKEN, [page()], None);
            run(&db, &plaid, &clock);
            let mut tx = db.begin().unwrap();
            tx.retire_accounts("item-1", now()).unwrap();
            tx.commit().unwrap();
            plaid.script_pages(FAKE_ACCESS_TOKEN, [with(page(), |p| p.next_cursor = "c2".to_owned())], Some("cursor-1"));

            run(&db, &plaid, &clock);

            assert_eq!(snapshots(&db, "acct-1").len(), 1);
            assert!(snapshots(&db, "acct-empty").is_empty());
        }

        fn a_balance_failure_does_not_fail_the_sync(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            plaid.set_accounts(FAKE_ACCESS_TOKEN, vec![checking_with_balances()]);
            plaid.fail("get_accounts", PlaidError::new("down").with_code("INTERNAL_SERVER_ERROR"));
            plaid.script_pages(FAKE_ACCESS_TOKEN, [with(page(), |p| p.added = vec![plaid_txn("txn-1", "10.00")])], None);

            let result = run(&db, &plaid, &clock);

            assert_eq!(result.added, 1);
            assert!(snapshots(&db, "acct-1").is_empty());
        }

        fn a_transient_balance_failure_is_retried_three_times(db) {
            let (plaid, clock, sleeps) = (FakePlaid::default(), clock(), Sleeps::default());
            plaid.set_accounts(FAKE_ACCESS_TOKEN, vec![checking_with_balances()]);
            plaid.fail("get_accounts", PlaidError::new("busy").transient());
            plaid.script_pages(FAKE_ACCESS_TOKEN, [page()], None);

            sync_item(&db, &plaid, &linked(), &clock, &|d| sleeps.0.borrow_mut().push(d)).unwrap();

            assert_eq!(plaid.called("get_accounts").len(), 3);
            assert_eq!(sleeps.waits(), [2, 4]);
        }
    }
}

mod sync_item {
    use super::*;

    backend_cases! {
        fn the_first_sync_stores_the_item_accounts_transactions_and_cursor(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            plaid.script_pages(FAKE_ACCESS_TOKEN, [with(page(), |p| p.added = vec![plaid_txn("txn-1", "12.34")])], None);

            let result = run(&db, &plaid, &clock);

            assert_eq!(result, SyncResult {
                item_id: "item-1".to_owned(),
                added: 1,
                modified: 0,
                removed: 0,
                new_transaction_ids: vec!["txn-1".to_owned()],
                modified_transaction_ids: vec![],
            });
            let tx = db.begin().unwrap();
            let item = tx.item("item-1").unwrap().unwrap();
            assert_eq!(item.institution_name.as_deref(), Some("First Platypus Bank"));
            assert_eq!(item.status, ItemStatus::Ok);
            assert_eq!(item.source, goldman::domain::ItemSource::Plaid);
            let accounts: Vec<_> = tx.accounts(Some("item-1"), false).unwrap().into_iter().map(|a| a.account_id).collect();
            assert_eq!(accounts, ["acct-1"]);
            let txn = tx.transaction("txn-1").unwrap().unwrap();
            assert_eq!(txn.amount, usd(-1234));
            assert_eq!(txn.lineage_id, "txn-1");
            assert_eq!((txn.first_seen_at, txn.updated_at), (now(), now()));
            assert_eq!(txn.raw_json, r#"{"transaction_id": "txn-1"}"#);
            assert_eq!(tx.sync_cursor("item-1").unwrap(), Some(SyncCursor {
                item_id: "item-1".to_owned(),
                cursor: "cursor-1".to_owned(),
                last_synced_at: now(),
            }));
        }

        fn pages_are_followed_until_has_more_is_false(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            let pages = [("txn-1", "c1", true), ("txn-2", "c2", true), ("txn-3", "c3", false)]
                .map(|(id, next, more)| with(page(), |p| {
                    p.added = vec![plaid_txn(id, "1.00")];
                    p.next_cursor = next.to_owned();
                    p.has_more = more;
                }));
            plaid.script_pages(FAKE_ACCESS_TOKEN, pages, None);

            let result = run(&db, &plaid, &clock);

            assert_eq!(result.new_transaction_ids, ["txn-1", "txn-2", "txn-3"]);
            assert_eq!(plaid.sync_cursors(), [None, Some("c1".to_owned()), Some("c2".to_owned())]);
            assert_eq!(cursor(&db).as_deref(), Some("c3"));
        }

        fn a_second_sync_starts_from_the_stored_cursor(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            seed(&db, &plaid, &clock, vec![plaid_txn("txn-1", "1.00")]);

            let result = then_sync(&db, &plaid, &clock, Some("c1"), |_| {});

            assert_eq!((result.added, result.modified, result.removed), (0, 0, 0));
            assert_eq!(plaid.sync_cursors().last().unwrap().as_deref(), Some("c1"));
            assert_eq!(cursor(&db).as_deref(), Some("c1+"));
        }

        fn a_mutation_restarts_from_the_first_cursor_not_the_last_page(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            let mutation = PlaidError::new("changed").with_code(MUTATION_DURING_PAGINATION);
            plaid.script_sync(FAKE_ACCESS_TOKEN, None, [
                Ok(with(page(), |p| { p.added = vec![plaid_txn("txn-stale", "1.00")]; p.next_cursor = "c1".to_owned(); p.has_more = true; })),
                Ok(with(page(), |p| { p.added = vec![plaid_txn("txn-1", "1.00")]; p.next_cursor = "c1b".to_owned(); p.has_more = true; })),
            ]);
            plaid.script_sync(FAKE_ACCESS_TOKEN, Some("c1"), [Err(mutation)]);
            plaid.script_sync(FAKE_ACCESS_TOKEN, Some("c1b"), [Ok(with(page(), |p| p.next_cursor = "c2".to_owned()))]);

            let result = run(&db, &plaid, &clock);

            assert_eq!(plaid.sync_cursors(), [None, Some("c1".to_owned()), None, Some("c1b".to_owned())]);
            assert_eq!(result.new_transaction_ids, ["txn-1"]);
            assert!(stored(&db, "txn-stale").is_none());
            assert_eq!(cursor(&db).as_deref(), Some("c2"));
        }

        fn too_many_mutations_give_up_and_store_nothing(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            plaid.script_sync(FAKE_ACCESS_TOKEN, None, [Ok(with(page(), |p| {
                p.added = vec![plaid_txn("txn-1", "1.00")];
                p.next_cursor = "c1".to_owned();
                p.has_more = true;
            }))]);
            plaid.script_sync(FAKE_ACCESS_TOKEN, Some("c1"), [Err(PlaidError::new("changed").with_code(MUTATION_DURING_PAGINATION))]);

            let error = plaid_error(run_with(&db, &plaid, &linked(), &clock));

            assert_eq!(error.code.as_deref(), Some(MUTATION_DURING_PAGINATION));
            assert!(error.transient);
            assert_eq!(error.to_string(), "Sync of First Platypus Bank gave up after 3 restarts");
            assert_eq!(plaid.sync_cursors().len(), 8);
            assert!(stored(&db, "txn-1").is_none());
            assert_eq!(cursor(&db), None);
        }

        fn a_transient_error_is_retried_with_backoff(db) {
            let (plaid, clock, sleeps) = (FakePlaid::default(), clock(), Sleeps::default());
            let busy = PlaidError::new("rate limited").with_code("RATE_LIMIT_EXCEEDED").transient();
            plaid.script_sync(FAKE_ACCESS_TOKEN, None, [
                Err(busy.clone()),
                Err(busy),
                Ok(with(page(), |p| p.added = vec![plaid_txn("txn-1", "1.00")])),
            ]);

            let result = sync_item(&db, &plaid, &linked(), &clock, &|d| sleeps.0.borrow_mut().push(d)).unwrap();

            assert_eq!(result.added, 1);
            assert_eq!(sleeps.waits(), [2, 4]);
        }

        fn a_transient_error_three_times_fails_and_stores_nothing(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            let busy = PlaidError::new("rate limited").with_code("RATE_LIMIT_EXCEEDED").transient();
            plaid.script_sync(FAKE_ACCESS_TOKEN, None, [Err(busy)]);

            let error = plaid_error(run_with(&db, &plaid, &linked(), &clock));

            assert_eq!(error.to_string(), "rate limited");
            assert_eq!(plaid.sync_cursors().len(), 3);
            assert!(db.begin().unwrap().item("item-1").unwrap().is_none());
        }

        fn an_error_on_a_later_page_stores_nothing(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            plaid.script_sync(FAKE_ACCESS_TOKEN, None, [Ok(with(page(), |p| {
                p.added = vec![plaid_txn("txn-1", "1.00")];
                p.next_cursor = "c1".to_owned();
                p.has_more = true;
            }))]);
            plaid.script_sync(FAKE_ACCESS_TOKEN, Some("c1"), [Err(PlaidError::new("boom").with_code("X"))]);

            plaid_error(run_with(&db, &plaid, &linked(), &clock));

            assert!(stored(&db, "txn-1").is_none());
            assert_eq!(cursor(&db), None);
        }

        fn a_newer_cursor_stored_meanwhile_restarts_from_it(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            plaid.script_pages(FAKE_ACCESS_TOKEN, [with(page(), |p| { p.added = vec![plaid_txn("txn-1", "1.00")]; p.next_cursor = "c1".to_owned(); })], None);
            plaid.script_pages(FAKE_ACCESS_TOKEN, [with(page(), |p| { p.added = vec![plaid_txn("txn-2", "1.00")]; p.next_cursor = "c2".to_owned(); })], Some("c1"));
            let racing = Racing { plaid: &plaid, db: &db, clock: &clock, raced: Cell::new(false) };

            let result = run_with(&db, &racing, &linked(), &clock).unwrap();

            assert_eq!(result.new_transaction_ids, ["txn-2"]);
            assert_eq!(cursor(&db).as_deref(), Some("c2"));
        }

        fn an_empty_next_cursor_is_not_stored(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            plaid.script_pages(FAKE_ACCESS_TOKEN, [with(page(), |p| p.next_cursor.clear())], None);

            run(&db, &plaid, &clock);

            assert_eq!(cursor(&db), None);
        }

        fn a_good_sync_clears_login_required(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            plaid.script_pages(FAKE_ACCESS_TOKEN, [page()], None);
            run(&db, &plaid, &clock);
            let mut tx = db.begin().unwrap();
            tx.set_item_status("item-1", ItemStatus::LoginRequired, Some("ITEM_LOGIN_REQUIRED"), now()).unwrap();
            tx.commit().unwrap();
            clock.advance(hours(1));
            plaid.script_pages(FAKE_ACCESS_TOKEN, [with(page(), |p| p.next_cursor = "c2".to_owned())], Some("cursor-1"));

            run(&db, &plaid, &clock);

            let item = db.begin().unwrap().item("item-1").unwrap().unwrap();
            assert_eq!((item.status, item.error_code, item.updated_at), (ItemStatus::Ok, None, now() + hours(1)));
        }

        fn account_details_update_but_retirement_is_kept(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            plaid.script_pages(FAKE_ACCESS_TOKEN, [page()], None);
            run(&db, &plaid, &clock);
            let mut tx = db.begin().unwrap();
            tx.retire_accounts("item-1", now()).unwrap();
            tx.commit().unwrap();
            let renamed = goldman::services::plaid::AccountInfo { name: "Renamed Checking".to_owned(), ..account_info("acct-1") };
            plaid.script_pages(FAKE_ACCESS_TOKEN, [with(page(), |p| { p.accounts = vec![renamed]; p.next_cursor = "c2".to_owned(); })], Some("cursor-1"));

            run(&db, &plaid, &clock);

            let account = db.begin().unwrap().account("acct-1").unwrap().unwrap();
            assert_eq!(account.name, "Renamed Checking");
            assert_eq!(account.retired_at, Some(now()));
        }
    }
}

/// Lets another sync of the same Item commit while this one is fetching.
struct Racing<'a, D> {
    plaid: &'a FakePlaid,
    db: &'a D,
    clock: &'a FixedClock,
    raced: Cell<bool>,
}

impl<D: Database> Plaid for Racing<'_, D> {
    fn create_link_token(
        &self,
        user_id: &str,
        access_token: Option<&Secret>,
    ) -> PlaidResult<String> {
        self.plaid.create_link_token(user_id, access_token)
    }
    fn exchange_public_token(&self, public_token: &str) -> PlaidResult<(String, Secret)> {
        self.plaid.exchange_public_token(public_token)
    }
    fn get_item(&self, access_token: &Secret) -> PlaidResult<goldman::services::plaid::ItemInfo> {
        self.plaid.get_item(access_token)
    }
    fn get_accounts(
        &self,
        access_token: &Secret,
    ) -> PlaidResult<Vec<goldman::services::plaid::AccountInfo>> {
        self.plaid.get_accounts(access_token)
    }
    fn institution_name(&self, institution_id: &str) -> PlaidResult<Option<String>> {
        self.plaid.institution_name(institution_id)
    }
    fn remove_item(&self, access_token: &Secret) -> PlaidResult<()> {
        self.plaid.remove_item(access_token)
    }
    fn update_webhook(&self, access_token: &Secret, url: &str) -> PlaidResult<()> {
        self.plaid.update_webhook(access_token, url)
    }
    fn sync_transactions(
        &self,
        access_token: &Secret,
        cursor: Option<&str>,
    ) -> PlaidResult<SyncPage> {
        if !self.raced.replace(true) {
            sync_item(self.db, self.plaid, &linked(), self.clock, &|_| {}).unwrap();
        }
        self.plaid.sync_transactions(access_token, cursor)
    }
    fn refresh_transactions(&self, access_token: &Secret) -> PlaidResult<()> {
        self.plaid.refresh_transactions(access_token)
    }
    fn recurring_transactions(
        &self,
        access_token: &Secret,
        account_ids: &[String],
    ) -> PlaidResult<Vec<goldman::domain::recurring::RecurringStream>> {
        self.plaid.recurring_transactions(access_token, account_ids)
    }
    fn sandbox_reset_login(&self, access_token: &Secret) -> PlaidResult<()> {
        self.plaid.sandbox_reset_login(access_token)
    }
    fn sandbox_fire_webhook(&self, access_token: &Secret, webhook_code: &str) -> PlaidResult<()> {
        self.plaid.sandbox_fire_webhook(access_token, webhook_code)
    }
}

mod pending_to_posted {
    use super::*;

    backend_cases! {
        fn the_posted_joins_the_pending_lineage_and_the_pending_is_removed(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            seed(&db, &plaid, &clock, vec![goldman::services::plaid::PlaidTransaction { pending: true, ..plaid_txn("txn-p", "20.00") }]);
            clock.advance(hours(1));
            let posted = goldman::services::plaid::PlaidTransaction { pending_transaction_id: Some("txn-p".to_owned()), ..plaid_txn("txn-q", "22.50") };

            let result = then_sync(&db, &plaid, &clock, Some("c1"), |p| {
                p.added = vec![posted];
                p.removed = vec!["txn-p".to_owned()];
            });

            assert_eq!((result.added, result.modified, result.removed), (1, 0, 1));
            let q = stored(&db, "txn-q").unwrap();
            assert_eq!((q.lineage_id.as_str(), q.amount), ("txn-p", usd(-2250)));
            assert_eq!(stored(&db, "txn-p").unwrap().removed_at, Some(now() + hours(1)));
        }

        fn the_pending_is_removed_even_if_plaid_does_not_remove_it(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            seed(&db, &plaid, &clock, vec![pending("txn-p")]);

            let result = then_sync(&db, &plaid, &clock, Some("c1"), |p| p.added = vec![posted_after("txn-q", "txn-p")]);

            assert_eq!(result.removed, 0);
            assert_eq!(stored(&db, "txn-p").unwrap().removed_at, Some(now()));
        }

        fn the_lineage_follows_a_chain_back_to_its_root(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            seed(&db, &plaid, &clock, vec![pending("txn-a")]);
            then_sync(&db, &plaid, &clock, Some("c1"), |p| {
                p.added = vec![goldman::services::plaid::PlaidTransaction { pending: true, ..posted_after("txn-b", "txn-a") }];
            });

            then_sync(&db, &plaid, &clock, Some("c1+"), |p| p.added = vec![posted_after("txn-c", "txn-b")]);

            assert_eq!(stored(&db, "txn-c").unwrap().lineage_id, "txn-a");
        }

        fn an_unknown_pending_id_becomes_the_lineage(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());

            seed(&db, &plaid, &clock, vec![posted_after("txn-q", "txn-never-seen")]);

            assert_eq!(stored(&db, "txn-q").unwrap().lineage_id, "txn-never-seen");
        }

        fn the_posted_inherits_the_pending_category_and_confidence(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            seed(&db, &plaid, &clock, vec![pending("txn-p")]);
            let mut tx = db.begin().unwrap();
            let (_, groceries) = seed_category(&mut tx, "groceries");
            tx.insert_classification(&Classification {
                confidence: Some(0.91),
                model: Some("jev-1".to_owned()),
                ..Classification::new("txn-p", Some(groceries.id), ClassificationSource::Jev, now())
            }).unwrap();
            tx.commit().unwrap();
            clock.advance(SignedDuration::from_mins(5));

            then_sync(&db, &plaid, &clock, Some("c1"), |p| {
                p.added = vec![posted_after("txn-q", "txn-p")];
                p.removed = vec!["txn-p".to_owned()];
            });

            let inherited = db.begin().unwrap().current_classification("txn-q").unwrap().unwrap();
            assert_eq!(inherited.transaction_category_id, Some(groceries.id));
            assert_eq!(inherited.source, ClassificationSource::Inherited);
            assert_eq!(inherited.confidence, Some(0.91));
            assert_eq!(inherited.model, None);
            assert_eq!(inherited.created_at, now() + SignedDuration::from_mins(5));
        }

        fn a_pending_waiting_for_review_passes_on_nothing(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            seed(&db, &plaid, &clock, vec![pending("txn-p")]);
            let mut tx = db.begin().unwrap();
            tx.insert_classification(&Classification::new("txn-p", None, ClassificationSource::Jev, now())).unwrap();
            tx.commit().unwrap();

            then_sync(&db, &plaid, &clock, Some("c1"), |p| p.added = vec![posted_after("txn-q", "txn-p")]);

            assert_eq!(db.begin().unwrap().current_classification("txn-q").unwrap(), None);
        }
    }
}

mod modified_and_removed {
    use super::*;

    backend_cases! {
        fn modified_updates_fields_and_keeps_first_seen_and_the_category(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            seed(&db, &plaid, &clock, vec![goldman::services::plaid::PlaidTransaction { pending: true, ..plaid_txn("txn-1", "4.50") }]);
            let mut tx = db.begin().unwrap();
            let (_, coffee) = seed_category(&mut tx, "Coffee");
            tx.insert_classification(&Classification::new("txn-1", Some(coffee.id), ClassificationSource::Manual, now())).unwrap();
            tx.commit().unwrap();
            clock.advance(hours(24));
            let changed = goldman::services::plaid::PlaidTransaction { date: date(2026, 11, 21), ..plaid_txn("txn-1", "5.25") };

            let result = then_sync(&db, &plaid, &clock, Some("c1"), |p| p.modified = vec![changed]);

            let txn = stored(&db, "txn-1").unwrap();
            assert_eq!((result.added, result.modified), (0, 1));
            assert_eq!(result.modified_transaction_ids, ["txn-1"]);
            assert_eq!(txn.amount, usd(-525));
            assert_eq!(txn.date, date(2026, 11, 21));
            assert!(!txn.pending);
            assert_eq!((txn.first_seen_at, txn.updated_at), (now(), now() + hours(24)));
            let current = db.begin().unwrap().current_classification("txn-1").unwrap().unwrap();
            assert_eq!(current.transaction_category_id, Some(coffee.id));
        }

        fn modified_for_an_unknown_transaction_is_stored_as_new(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());

            let result = then_sync(&db, &plaid, &clock, None, |p| p.modified = vec![plaid_txn("t", "1.00")]);

            assert_eq!((result.added, result.modified), (1, 0));
            assert_eq!(result.new_transaction_ids, ["t"]);
        }

        fn added_then_modified_in_one_sync_counts_once_as_new(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            plaid.script_pages(FAKE_ACCESS_TOKEN, [
                with(page(), |p| { p.added = vec![plaid_txn("t", "1.00")]; p.next_cursor = "c1".to_owned(); p.has_more = true; }),
                with(page(), |p| { p.modified = vec![plaid_txn("t", "2.00")]; p.next_cursor = "c2".to_owned(); }),
            ], None);

            let result = run(&db, &plaid, &clock);

            assert_eq!((result.added, result.modified), (1, 0));
            assert!(result.modified_transaction_ids.is_empty());
            assert_eq!(stored(&db, "t").unwrap().amount, usd(-200));
        }

        fn modified_twice_in_one_sync_is_listed_once(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            seed(&db, &plaid, &clock, vec![plaid_txn("t", "1.00")]);
            plaid.script_pages(FAKE_ACCESS_TOKEN, [
                with(page(), |p| { p.modified = vec![plaid_txn("t", "2.00")]; p.next_cursor = "c2".to_owned(); p.has_more = true; }),
                with(page(), |p| { p.modified = vec![plaid_txn("t", "3.00")]; p.next_cursor = "c3".to_owned(); }),
            ], Some("c1"));

            let result = run(&db, &plaid, &clock);

            assert_eq!(result.modified_transaction_ids, ["t"]);
            assert_eq!(result.modified, 1);
        }

        fn removed_is_a_soft_delete(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            seed(&db, &plaid, &clock, vec![plaid_txn("txn-1", "1.00")]);
            clock.advance(hours(2));

            let result = then_sync(&db, &plaid, &clock, Some("c1"), |p| p.removed = vec!["txn-1".to_owned()]);

            assert_eq!(result.removed, 1);
            assert_eq!(stored(&db, "txn-1").unwrap().removed_at, Some(now() + hours(2)));
        }

        fn removing_an_unknown_transaction_is_ignored(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());

            let result = then_sync(&db, &plaid, &clock, None, |p| p.removed = vec!["txn-ghost".to_owned()]);

            assert_eq!(result.removed, 0);
            assert_eq!(cursor(&db).as_deref(), Some("None+"));
        }

        fn a_removed_transaction_stays_removed_if_plaid_modifies_it(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            seed(&db, &plaid, &clock, vec![plaid_txn("txn-1", "1.00")]);
            then_sync(&db, &plaid, &clock, Some("c1"), |p| p.removed = vec!["txn-1".to_owned()]);
            clock.advance(hours(1));

            then_sync(&db, &plaid, &clock, Some("c1+"), |p| p.modified = vec![plaid_txn("txn-1", "1.00")]);

            assert_eq!(stored(&db, "txn-1").unwrap().removed_at, Some(now()));
        }
    }
}

const OLD_TOKEN: &str = "access-sandbox-00000009-test";

fn old_item() -> LinkedItem {
    LinkedItem {
        item_id: "item-old".to_owned(),
        access_token: Secret::new(OLD_TOKEN.to_owned()),
        institution_id: None,
        institution_name: None,
        replaces: Vec::new(),
    }
}

fn replacing() -> LinkedItem {
    LinkedItem {
        replaces: vec!["item-old".to_owned()],
        ..linked()
    }
}

fn seed_old_item(db: &impl Database, plaid: &FakePlaid, clock: &FixedClock) {
    let old = |id: &str, on| goldman::services::plaid::PlaidTransaction {
        account_id: "acct-old".to_owned(),
        ..plaid_txn_on(id, on)
    };
    plaid.script_pages(
        OLD_TOKEN,
        [with(page(), |p| {
            p.accounts = vec![account_info("acct-old")];
            p.added = vec![
                old("old-1", date(2026, 9, 30)),
                old("old-2", date(2026, 10, 1)),
                old("old-3", date(2026, 11, 5)),
            ];
        })],
        None,
    );
    run_with(db, plaid, &old_item(), clock).unwrap();
}

mod replacement {
    use super::*;

    backend_cases! {
        fn the_old_item_is_removed_its_accounts_retired_and_the_overlap_hidden(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            seed_old_item(&db, &plaid, &clock);
            clock.advance(hours(24));
            plaid.script_pages(FAKE_ACCESS_TOKEN, [with(page(), |p| {
                p.added = vec![plaid_txn_on("new-1", date(2026, 10, 1)), plaid_txn_on("new-2", date(2026, 11, 5))];
            })], None);

            run_with(&db, &plaid, &replacing(), &clock).unwrap();

            let later = now() + hours(24);
            let tx = db.begin().unwrap();
            assert_eq!(tx.item("item-old").unwrap().unwrap().status, ItemStatus::Removed);
            assert_eq!(tx.account("acct-old").unwrap().unwrap().retired_at, Some(later));
            drop(tx);
            assert_eq!(stored(&db, "old-1").unwrap().removed_at, None);
            assert_eq!(stored(&db, "old-2").unwrap().removed_at, Some(later));
            assert_eq!(stored(&db, "old-3").unwrap().removed_at, Some(later));
        }

        fn earlier_history_on_a_later_sync_hides_more(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            seed_old_item(&db, &plaid, &clock);
            plaid.script_pages(FAKE_ACCESS_TOKEN, [with(page(), |p| p.added = vec![plaid_txn_on("new-2", date(2026, 11, 5))])], None);
            run_with(&db, &plaid, &replacing(), &clock).unwrap();
            assert_eq!(stored(&db, "old-2").unwrap().removed_at, None);
            plaid.script_pages(FAKE_ACCESS_TOKEN, [with(page(), |p| {
                p.added = vec![plaid_txn_on("new-0", date(2026, 9, 1))];
                p.next_cursor = "c2".to_owned();
            })], Some("cursor-1"));

            run_with(&db, &plaid, &replacing(), &clock).unwrap();

            assert_eq!(stored(&db, "old-1").unwrap().removed_at, Some(now()));
            assert_eq!(stored(&db, "old-2").unwrap().removed_at, Some(now()));
        }

        fn a_new_item_without_transactions_hides_nothing_yet(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            seed_old_item(&db, &plaid, &clock);
            plaid.script_pages(FAKE_ACCESS_TOKEN, [with(page(), |p| p.next_cursor.clear())], None);

            run_with(&db, &plaid, &replacing(), &clock).unwrap();

            assert_eq!(db.begin().unwrap().item("item-old").unwrap().unwrap().status, ItemStatus::Removed);
            assert_eq!(stored(&db, "old-3").unwrap().removed_at, None);
        }

        fn an_unknown_replaced_item_is_ignored(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            plaid.script_pages(FAKE_ACCESS_TOKEN, [with(page(), |p| p.added = vec![plaid_txn("t", "1.00")])], None);
            let item = LinkedItem { replaces: vec!["item-never-synced".to_owned()], ..linked() };

            let result = run_with(&db, &plaid, &item, &clock).unwrap();

            assert_eq!(result.added, 1);
        }
    }
}

mod sync_items {
    use super::*;

    backend_cases! {
        fn every_item_is_synced_in_order(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            plaid.script_pages(FAKE_ACCESS_TOKEN, [with(page(), |p| p.added = vec![plaid_txn("a", "1.00")])], None);
            plaid.script_pages(&fake_token(2), [with(page(), |p| {
                p.accounts = vec![account_info("acct-2")];
                p.added = vec![goldman::services::plaid::PlaidTransaction { account_id: "acct-2".to_owned(), ..plaid_txn("b", "1.00") }];
            })], None);

            let outcomes = sync_items(&db, &plaid, &[linked(), second()], &clock, &|_| {}).unwrap();

            let summary: Vec<_> = outcomes.iter().map(|o| (o.item.item_id.as_str(), o.result.as_ref().map(|r| r.added).ok())).collect();
            assert_eq!(summary, [("item-1", Some(1)), ("item-2", Some(1))]);
            assert_eq!(outcomes[0].summary(), "First Platypus Bank: +1 ~0 -0");
        }

        fn login_required_marks_the_item_and_moves_on(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            plaid.script_sync(FAKE_ACCESS_TOKEN, None, [Err(PlaidError::new("Plaid says log in again").with_code("ITEM_LOGIN_REQUIRED"))]);
            plaid.script_pages(&fake_token(2), [page()], None);

            let outcomes = sync_items(&db, &plaid, &[linked(), second()], &clock, &|_| {}).unwrap();

            assert!(outcomes[0].result.as_ref().unwrap_err().is_login_required());
            assert!(outcomes[1].result.is_ok());
            assert_eq!(outcomes[0].summary(), "First Platypus Bank: needs a new login; run goldman link and choose Fix login");
            let item = db.begin().unwrap().item("item-1").unwrap().unwrap();
            assert_eq!(item.status, ItemStatus::LoginRequired);
            assert_eq!(item.error_code.as_deref(), Some("ITEM_LOGIN_REQUIRED"));
            assert_eq!(item.institution_name.as_deref(), Some("First Platypus Bank"));
            assert_eq!(item.updated_at, now());
        }

        fn login_required_on_a_known_item_keeps_its_details_and_cursor(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            plaid.script_pages(FAKE_ACCESS_TOKEN, [page()], None);
            sync_items(&db, &plaid, &[linked()], &clock, &|_| {}).unwrap();
            plaid.script_sync(FAKE_ACCESS_TOKEN, Some("cursor-1"), [Err(PlaidError::new("x").with_code("ITEM_LOGIN_REQUIRED"))]);
            clock.advance(hours(4));

            sync_items(&db, &plaid, &[linked()], &clock, &|_| {}).unwrap();

            let item = db.begin().unwrap().item("item-1").unwrap().unwrap();
            assert_eq!(item.status, ItemStatus::LoginRequired);
            assert_eq!(item.updated_at, now() + hours(4));
            assert_eq!(cursor(&db).as_deref(), Some("cursor-1"));
        }

        fn other_plaid_errors_are_reported_and_the_rest_still_sync(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            let broken = PlaidError::new("Plaid transactions/sync failed (ITEM_NOT_FOUND)").with_code("ITEM_NOT_FOUND");
            plaid.script_sync(FAKE_ACCESS_TOKEN, None, [Err(broken.clone())]);
            plaid.script_pages(&fake_token(2), [page()], None);

            let outcomes = sync_items(&db, &plaid, &[linked(), second()], &clock, &|_| {}).unwrap();

            assert_eq!(outcomes[0].result, Err(broken));
            assert_eq!(outcomes[0].summary(), "First Platypus Bank: failed: Plaid transactions/sync failed (ITEM_NOT_FOUND)");
            assert!(outcomes[1].result.is_ok());
            assert!(db.begin().unwrap().item("item-1").unwrap().is_none());
        }

        fn an_unnamed_item_is_labelled_by_its_id(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            plaid.script_pages(OLD_TOKEN, [page()], None);

            let outcomes = sync_items(&db, &plaid, &[old_item()], &clock, &|_| {}).unwrap();

            assert_eq!(outcomes[0].summary(), "item-old: +0 ~0 -0");
        }
    }
}

mod recorded_sandbox {
    use super::*;

    /// The recorded sandbox answers, embedded at build time so the test reads no file.
    const RECORDED: [&str; 14] = [
        include_str!("../fixtures/plaid/sandbox_sync_initial_1.json"),
        include_str!("../fixtures/plaid/sandbox_sync_initial_2.json"),
        include_str!("../fixtures/plaid/sandbox_sync_initial_3.json"),
        include_str!("../fixtures/plaid/sandbox_sync_initial_4.json"),
        include_str!("../fixtures/plaid/sandbox_sync_initial_5.json"),
        include_str!("../fixtures/plaid/sandbox_sync_initial_6.json"),
        include_str!("../fixtures/plaid/sandbox_sync_initial_7.json"),
        include_str!("../fixtures/plaid/sandbox_sync_initial_8.json"),
        include_str!("../fixtures/plaid/sandbox_sync_initial_9.json"),
        include_str!("../fixtures/plaid/sandbox_sync_initial_10.json"),
        include_str!("../fixtures/plaid/sandbox_sync_initial_11.json"),
        include_str!("../fixtures/plaid/sandbox_sync_initial_12.json"),
        include_str!("../fixtures/plaid/sandbox_sync_initial_13.json"),
        include_str!("../fixtures/plaid/sandbox_sync_initial_14.json"),
    ];

    fn recorded_pages() -> Vec<SyncPage> {
        RECORDED
            .iter()
            .map(|text| {
                let answer: serde_json::Value = serde_json::from_str(text).unwrap();
                goldman::services::plaid::sync_page(&answer).unwrap()
            })
            .collect()
    }

    backend_cases! {
        fn the_first_sync_stores_every_transaction_once_and_a_second_is_idempotent(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            let pages = recorded_pages();
            let total: usize = pages.iter().map(|p| p.added.len()).sum();
            let last = pages.last().unwrap().next_cursor.clone();
            plaid.script_pages(FAKE_ACCESS_TOKEN, pages, None);

            let first = run(&db, &plaid, &clock);
            assert_eq!(first.added, total);

            plaid.script_pages(FAKE_ACCESS_TOKEN, [with(SyncPage::default(), |p| p.next_cursor = last.clone())], Some(&last));
            let second = run(&db, &plaid, &clock);

            assert_eq!((second.added, second.modified, second.removed), (0, 0, 0));
            let live = db.begin().unwrap().transactions(&goldman::storage::TransactionFilter::default()).unwrap();
            assert_eq!(live.len(), total);
        }

        fn a_mutation_on_page_two_restarts_from_the_original_cursor(db) {
            let (plaid, clock) = (FakePlaid::default(), clock());
            let pages = recorded_pages();
            let total: usize = pages.iter().map(|p| p.added.len()).sum();
            plaid.script_pages(FAKE_ACCESS_TOKEN, pages.clone(), None);
            let page_two_cursor = pages[0].next_cursor.clone();
            plaid.script_sync(FAKE_ACCESS_TOKEN, Some(&page_two_cursor), [
                Err(PlaidError::new("changed").with_code(MUTATION_DURING_PAGINATION)),
                Ok(pages[1].clone()),
            ]);

            let result = run(&db, &plaid, &clock);

            assert_eq!(result.added, total);
            assert_eq!(plaid.sync_cursors().iter().filter(|c| c.is_none()).count(), 2);
        }
    }
}

// --- After a sync -----------------------------------------------------------------

/// Answers every transaction with `answer` and records the ids it was asked about.
struct FakeClassifier {
    answer: Result<ClassifierAnswer, ClassifierError>,
    asked: std::sync::Mutex<Vec<String>>,
}

impl FakeClassifier {
    fn answering(transaction_category_id: i64) -> Self {
        Self {
            answer: Ok(ClassifierAnswer {
                transaction_category_id,
                confidence: 0.9,
                model: Some("jev-1".to_owned()),
            }),
            asked: std::sync::Mutex::default(),
        }
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

impl Classifier for FakeClassifier {
    fn classify(
        &self,
        txn: &goldman::domain::Transaction,
        _categories: &[goldman::domain::TransactionCategory],
        _account: &goldman::domain::Account,
    ) -> Result<ClassifierAnswer, ClassifierError> {
        self.asked.lock().unwrap().push(txn.transaction_id.clone());
        self.answer.clone()
    }
}

fn changed(new: &[&str], modified: &[&str]) -> SyncResult {
    let ids = |ids: &[&str]| ids.iter().map(|&id| id.to_owned()).collect();
    SyncResult {
        item_id: "item-1".to_owned(),
        new_transaction_ids: ids(new),
        modified_transaction_ids: ids(modified),
        ..SyncResult::default()
    }
}

/// `item-1`, `acct-1`, a "groceries" category, and `purchases` of (id, dollars) on
/// 2026-11-20. Returns the transaction category's id.
fn purchases(db: &impl Database, purchases: &[(&str, &str)]) -> (i64, i64) {
    let mut tx = db.begin().unwrap();
    seed_account(&mut tx);
    let (category, tc) = seed_category(&mut tx, "groceries");
    for (id, spend) in purchases {
        tx.upsert_transaction(&txn(id, spend, date(2026, 11, 20)))
            .unwrap();
    }
    tx.commit().unwrap();
    (category.id, tc.id)
}

fn category_of(db: &impl Database, id: &str) -> Option<i64> {
    let tx = db.begin().unwrap();
    tx.current_classification(id)
        .unwrap()?
        .transaction_category_id
}

/// An order line and the card charge on `card-1` that paid for it.
fn an_order_and_its_charge(db: &impl Database) {
    use goldman::domain::{AMAZON_ACCOUNT_ID, AMAZON_ITEM_ID, Account, Item, ItemSource};
    let mut tx = db.begin().unwrap();
    tx.upsert_item(&item("item-1")).unwrap();
    tx.upsert_account(&Account {
        mask: Some("1111".to_owned()),
        kind: "credit".to_owned(),
        subtype: Some("credit card".to_owned()),
        ..account("card-1", "item-1")
    })
    .unwrap();
    tx.upsert_item(&Item {
        source: ItemSource::Amazon,
        ..item(AMAZON_ITEM_ID)
    })
    .unwrap();
    tx.upsert_account(&Account {
        mask: None,
        kind: "other".to_owned(),
        subtype: Some("amazon".to_owned()),
        ..account(AMAZON_ACCOUNT_ID, AMAZON_ITEM_ID)
    })
    .unwrap();
    let mut line = txn("amazon:111-1:B000TEST01:1", "10.00", date(2026, 11, 11));
    line.account_id = AMAZON_ACCOUNT_ID.to_owned();
    line.merchant_name = Some("Amazon".to_owned());
    line.raw_json = r#"{"Order ID": "111-1", "card_last4": "1111"}"#.to_owned();
    tx.upsert_transaction(&line).unwrap();
    let mut charge = txn("charge", "10.00", date(2026, 11, 11));
    charge.account_id = "card-1".to_owned();
    charge.merchant_name = Some("Amazon".to_owned());
    charge.name = "AMAZON MKTPL".to_owned();
    tx.upsert_transaction(&charge).unwrap();
    tx.commit().unwrap();
}

mod classify_synced {
    use super::*;

    backend_cases! {
        fn what_every_sync_added_or_changed_is_classified(db) {
            let (_, tc) = purchases(&db, &[("a", "1.00"), ("b", "2.00"), ("c", "3.00"), ("old", "4.00")]);
            let classifier = FakeClassifier::answering(tc);
            let results = [changed(&["a"], &["b"]), changed(&["c"], &[])];

            let summary = classify_synced(&db, &results, Some(&classifier), &clock()).unwrap();

            assert_eq!(summary, Some(ClassifySummary { jev: 3, ..ClassifySummary::default() }));
            assert_eq!(classifier.asked(), ["a", "b", "c"]);
            assert_eq!(category_of(&db, "a"), Some(tc));
            assert_eq!(category_of(&db, "old"), None);
        }

        fn a_changed_transaction_that_has_a_category_keeps_it(db) {
            let (_, tc) = purchases(&db, &[("a", "1.00")]);
            let classifier = FakeClassifier::answering(tc);
            classify_synced(&db, &[changed(&["a"], &[])], Some(&classifier), &clock()).unwrap();

            let summary = classify_synced(&db, &[changed(&[], &["a"])], Some(&classifier), &clock()).unwrap();

            assert_eq!(summary, Some(ClassifySummary::default()));
            assert_eq!(classifier.asked(), ["a"]);
        }

        fn without_a_classifier_they_are_left_unclassified(db) {
            purchases(&db, &[("a", "1.00")]);

            let summary = classify_synced(&db, &[changed(&["a"], &[])], None, &clock()).unwrap();

            assert_eq!(summary, Some(ClassifySummary { unclassified: 1, ..ClassifySummary::default() }));
        }

        fn orders_are_linked_before_anything_is_classified(db) {
            an_order_and_its_charge(&db);
            let classifier = FakeClassifier::answering(1);

            classify_synced(&db, &[changed(&["charge"], &[])], Some(&classifier), &clock()).unwrap();

            assert!(db.begin().unwrap().is_superseded("charge").unwrap());
            assert_eq!(classifier.asked(), Vec::<String>::new());
        }

        fn orders_are_linked_even_when_the_syncs_changed_nothing(db) {
            an_order_and_its_charge(&db);

            let summary = classify_synced(&db, &[changed(&[], &[])], None, &clock()).unwrap();

            assert_eq!(summary, None);
            assert!(db.begin().unwrap().is_superseded("charge").unwrap());
        }
    }
}

fn alert_settings() -> AlertSettings {
    AlertSettings {
        thresholds: vec![1.0],
        single_charge_over: usd(25_000),
        category_limits: std::collections::BTreeMap::new(),
        week_start: jiff::civil::Weekday::Monday,
    }
}

fn render(alert: &Alert) -> Notification {
    let key = alert.key();
    Notification {
        subject: key.subject_id.clone().unwrap_or_default(),
        text: "text".to_owned(),
        html: "html".to_owned(),
        covers: alert.covers(),
        key,
    }
}

mod check_alerts {
    use super::*;

    fn subjects(notifier: &FakeNotifier) -> Vec<String> {
        notifier.sent().into_iter().map(|n| n.subject).collect()
    }

    backend_cases! {
        fn nothing_due_is_quiet_and_needs_no_notifier(db) {
            purchases(&db, &[("small", "10.00")]);

            let check = check_alerts(
                &db,
                &alert_settings(),
                || -> Result<&dyn goldman::domain::notify::Notifier, String> {
                    panic!("no notifier is needed")
                },
                render,
                &clock(),
            )
            .unwrap();

            assert!(matches!(check, AlertCheck::Quiet), "{check:?}");
        }

        fn a_due_alert_is_sent_once(db) {
            purchases(&db, &[("big", "300.00")]);
            let notifier = FakeNotifier::default();
            let check = || {
                check_alerts(&db, &alert_settings(), || Ok(&notifier), render, &clock()).unwrap()
            };

            let AlertCheck::Sent(run) = check() else { panic!("expected a send") };

            assert_eq!((run.sent.len(), run.not_sent, run.error), (1, 0, None));
            assert_eq!(subjects(&notifier), ["big"]);
            assert!(matches!(check(), AlertCheck::Quiet));
            assert_eq!(subjects(&notifier), ["big"]);
        }

        fn without_email_the_due_alerts_are_reported_and_stay_unsent(db) {
            purchases(&db, &[("big", "300.00")]);

            let check = check_alerts(
                &db,
                &alert_settings(),
                || Err("email is not configured".to_owned()),
                render,
                &clock(),
            )
            .unwrap();

            let AlertCheck::NotSent { due, why } = check else { panic!("expected NotSent") };
            assert_eq!((due.len(), why.as_str()), (1, "email is not configured"));
            let notifier = FakeNotifier::default();
            check_alerts(&db, &alert_settings(), || Ok(&notifier), render, &clock()).unwrap();
            assert_eq!(subjects(&notifier), ["big"]);
        }

        fn a_failed_send_says_why_and_how_many_are_left(db) {
            purchases(&db, &[("big", "300.00"), ("bigger", "400.00")]);
            let notifier = FakeNotifier::failing("connection refused");

            let check = check_alerts(&db, &alert_settings(), || Ok(&notifier), render, &clock()).unwrap();

            let AlertCheck::Sent(run) = check else { panic!("expected a run") };
            assert_eq!((run.sent.len(), run.not_sent), (0, 2));
            assert_eq!(run.error.unwrap().0, "connection refused");
        }
    }
}
