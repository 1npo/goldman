//! The storage contracts in `storage::Tx`, checked on every backend.

use crate::backends::backend_cases;
use crate::support::*;
use goldman::Error;
use goldman::domain::{
    Account, AllOf, BalanceSnapshot, Budget, Category, Classification, ClassificationSource,
    Condition, Conditions, Currency, ItemSource, ItemStatus, LinkMethod, Money, Period, PeriodKind,
    Rule, RuleField, RuleOrigin, SentLogKey, SentStatus, SyncCursor, TextOp, TransactionCategory,
    TransactionLink,
};
use goldman::storage::{Database, TransactionFilter, Tx};
use jiff::civil::Weekday;

fn month(y: i16, m: i8) -> Period {
    Period::containing(PeriodKind::Month, day(y, m, 1), Weekday::Monday)
}

fn budget(category_id: i64, cap: Option<i64>, from: jiff::civil::Date) -> Budget {
    Budget {
        id: 0,
        category_id,
        period_kind: PeriodKind::Month,
        cap: cap.map(Money::usd),
        effective_from: from,
        thresholds: None,
    }
}

fn rule(priority: i64, tc: i64) -> Rule {
    Rule {
        id: 0,
        priority,
        when: Condition::text(RuleField::Merchant, TextOp::Exact, "Trader Joe's").into(),
        transaction_category_id: tc,
        created_from: RuleOrigin::User,
        enabled: true,
    }
}

fn classify(tx: &mut impl Tx, txn: &str, tc: Option<i64>) -> Classification {
    tx.insert_classification(&Classification::new(
        txn,
        tc,
        ClassificationSource::Manual,
        t0(),
    ))
    .unwrap()
}

fn link(detail: &str, settlement: &str, method: LinkMethod) -> TransactionLink {
    TransactionLink {
        detail_id: detail.to_owned(),
        settlement_id: settlement.to_owned(),
        method,
        created_at: t0(),
        confidence: None,
    }
}

fn ids(txns: &[goldman::domain::Transaction]) -> Vec<&str> {
    txns.iter().map(|t| t.transaction_id.as_str()).collect()
}

fn names(categories: &[Category]) -> Vec<&str> {
    categories.iter().map(|c| c.name.as_str()).collect()
}

fn key(kind: &str) -> SentLogKey {
    SentLogKey::new(kind)
}

backend_cases! {
    fn a_setting_is_none_until_stored_and_then_replaced(db) {
        let mut tx = db.begin().unwrap();
        assert_eq!(tx.setting("color").unwrap(), None);
        tx.set_setting("color", "1").unwrap();
        tx.set_setting("color", "2").unwrap();
        tx.set_setting("size", "3").unwrap();
        tx.commit().unwrap();
        let tx = db.begin().unwrap();
        assert_eq!(tx.setting("color").unwrap().as_deref(), Some("2"));
        assert_eq!(tx.setting("size").unwrap().as_deref(), Some("3"));
    }

    // --- Items and accounts ------------------------------------------------------

    fn upserting_an_item_twice_replaces_its_fields(db) {
        let mut tx = db.begin().unwrap();
        tx.upsert_item(&item("item-1")).unwrap();
        let changed = goldman::domain::Item {
            institution_name: Some("Renamed".to_owned()),
            status: ItemStatus::LoginRequired,
            error_code: Some("ITEM_LOGIN_REQUIRED".to_owned()),
            source: ItemSource::Amazon,
            ..item("item-1")
        };
        tx.upsert_item(&changed).unwrap();
        assert_eq!(tx.item("item-1").unwrap(), Some(changed));
        assert_eq!(tx.items().unwrap().len(), 1);
        assert_eq!(tx.item("nope").unwrap(), None);
    }

    fn items_are_listed_by_id(db) {
        let mut tx = db.begin().unwrap();
        for id in ["b", "c", "a"] {
            tx.upsert_item(&item(id)).unwrap();
        }
        let ids: Vec<_> = tx.items().unwrap().into_iter().map(|i| i.item_id).collect();
        assert_eq!(ids, ["a", "b", "c"]);
    }

    fn item_source_defaults_to_plaid_and_round_trips(db) {
        let mut tx = db.begin().unwrap();
        tx.upsert_item(&item("p")).unwrap();
        tx.upsert_item(&goldman::domain::Item { source: ItemSource::Amazon, ..item("a") })
            .unwrap();
        assert_eq!(tx.item("p").unwrap().unwrap().source, ItemSource::Plaid);
        assert_eq!(tx.item("a").unwrap().unwrap().source, ItemSource::Amazon);
    }

    fn setting_item_status_sets_error_and_time(db) {
        let mut tx = db.begin().unwrap();
        tx.upsert_item(&item("item-1")).unwrap();
        tx.set_item_status("item-1", ItemStatus::LoginRequired, Some("ITEM_LOGIN_REQUIRED"), t(1))
            .unwrap();
        let found = tx.item("item-1").unwrap().unwrap();
        assert_eq!(found.status, ItemStatus::LoginRequired);
        assert_eq!(found.error_code.as_deref(), Some("ITEM_LOGIN_REQUIRED"));
        assert_eq!(found.updated_at, t(1));
    }

    fn setting_status_of_a_missing_item_is_not_found(db) {
        let mut tx = db.begin().unwrap();
        let err = tx.set_item_status("nope", ItemStatus::Ok, None, t0()).unwrap_err();
        assert!(matches!(&err, Error::NotFound(m) if m == "No Item nope"), "{err:?}");
    }

    fn an_account_round_trips_every_field(db) {
        let mut tx = db.begin().unwrap();
        tx.upsert_item(&item("item-1")).unwrap();
        let bare = Account {
            official_name: None,
            mask: None,
            subtype: None,
            ..account("acct-1", "item-1")
        };
        tx.upsert_account(&bare).unwrap();
        assert_eq!(tx.account("acct-1").unwrap(), Some(bare));
        let full = Account { retired_at: Some(t(2)), ..account("acct-2", "item-1") };
        tx.upsert_account(&full).unwrap();
        assert_eq!(tx.account("acct-2").unwrap(), Some(full));
    }

    fn an_account_without_its_item_is_not_found(db) {
        let mut tx = db.begin().unwrap();
        let err = tx.upsert_account(&account("acct-1", "nope")).unwrap_err();
        assert!(matches!(err, Error::NotFound(_)), "{err:?}");
    }

    fn accounts_filter_by_item_ordered_by_id(db) {
        let mut tx = db.begin().unwrap();
        tx.upsert_item(&item("i1")).unwrap();
        tx.upsert_item(&item("i2")).unwrap();
        for (a, i) in [("b", "i1"), ("c", "i2"), ("a", "i1")] {
            tx.upsert_account(&account(a, i)).unwrap();
        }
        let of = |item: Option<&str>| -> Vec<String> {
            tx.accounts(item, false).unwrap().into_iter().map(|a| a.account_id).collect()
        };
        assert_eq!(of(Some("i1")), ["a", "b"]);
        assert_eq!(of(None), ["a", "b", "c"]);
    }

    fn retiring_hides_accounts_unless_asked_and_counts_them(db) {
        let mut tx = db.begin().unwrap();
        tx.upsert_item(&item("i1")).unwrap();
        tx.upsert_account(&account("a", "i1")).unwrap();
        tx.upsert_account(&account("b", "i1")).unwrap();
        assert_eq!(tx.retire_accounts("i1", t(1)).unwrap(), 2);
        assert_eq!(tx.retire_accounts("i1", t(2)).unwrap(), 0);
        assert!(tx.accounts(Some("i1"), false).unwrap().is_empty());
        let all = tx.accounts(Some("i1"), true).unwrap();
        assert_eq!(all.len(), 2);
        assert!(all.iter().all(|a| a.retired_at == Some(t(1))));
    }

    // --- Balances ----------------------------------------------------------------

    fn balances_round_trip_and_keep_the_currency(db) {
        let mut tx = db.begin().unwrap();
        seed_account(&mut tx);
        let eur = Currency::new("EUR").unwrap();
        let full = BalanceSnapshot {
            account_id: "acct-1".to_owned(),
            taken_at: t0(),
            current: Some(Money::new(12_345, eur)),
            available: Some(Money::new(10_000, eur)),
            limit: Some(Money::new(50_000, eur)),
        };
        tx.add_balance(&full).unwrap();
        assert_eq!(tx.latest_balance("acct-1").unwrap(), Some(full));
    }

    fn missing_balances_stay_missing(db) {
        let mut tx = db.begin().unwrap();
        seed_account(&mut tx);
        let bare = BalanceSnapshot {
            account_id: "acct-1".to_owned(),
            taken_at: t0(),
            current: Some(Money::usd(100)),
            available: None,
            limit: None,
        };
        tx.add_balance(&bare).unwrap();
        assert_eq!(tx.latest_balance("acct-1").unwrap(), Some(bare));
    }

    fn latest_balance_is_the_newest_even_when_added_out_of_order(db) {
        let mut tx = db.begin().unwrap();
        seed_account(&mut tx);
        assert_eq!(tx.latest_balance("acct-1").unwrap(), None);
        for (hours, cents) in [(2, 200), (1, 100)] {
            tx.add_balance(&snapshot("acct-1", hours, cents)).unwrap();
        }
        assert_eq!(tx.latest_balance("acct-1").unwrap().unwrap().current, Some(Money::usd(200)));
    }

    fn equal_times_resolve_to_the_last_added(db) {
        let mut tx = db.begin().unwrap();
        seed_account(&mut tx);
        tx.add_balance(&snapshot("acct-1", 1, 100)).unwrap();
        tx.add_balance(&snapshot("acct-1", 1, 200)).unwrap();
        assert_eq!(tx.latest_balance("acct-1").unwrap().unwrap().current, Some(Money::usd(200)));
        assert_eq!(tx.latest_balances().unwrap()[0].current, Some(Money::usd(200)));
    }

    fn latest_balances_has_one_per_account_ordered_by_id(db) {
        let mut tx = db.begin().unwrap();
        seed_account(&mut tx);
        tx.upsert_account(&account("acct-0", "item-1")).unwrap();
        tx.add_balance(&snapshot("acct-1", 1, 100)).unwrap();
        tx.add_balance(&snapshot("acct-1", 2, 200)).unwrap();
        tx.add_balance(&snapshot("acct-0", 1, 5)).unwrap();
        let latest: Vec<_> = tx
            .latest_balances()
            .unwrap()
            .into_iter()
            .map(|s| (s.account_id, s.current.unwrap().cents()))
            .collect();
        assert_eq!(latest, [("acct-0".to_owned(), 5), ("acct-1".to_owned(), 200)]);
    }

    fn balance_history_is_oldest_first_and_filters(db) {
        let mut tx = db.begin().unwrap();
        seed_account(&mut tx);
        tx.upsert_account(&account("acct-2", "item-1")).unwrap();
        tx.add_balance(&snapshot("acct-1", 3, 300)).unwrap();
        tx.add_balance(&snapshot("acct-1", 1, 100)).unwrap();
        tx.add_balance(&snapshot("acct-2", 2, 999)).unwrap();
        let cents = |s: Vec<BalanceSnapshot>| -> Vec<i64> {
            s.into_iter().map(|s| s.current.unwrap().cents()).collect()
        };
        assert_eq!(cents(tx.balance_history(None, None).unwrap()), [100, 999, 300]);
        assert_eq!(cents(tx.balance_history(Some("acct-1"), None).unwrap()), [100, 300]);
        assert_eq!(cents(tx.balance_history(None, Some(t(2))).unwrap()), [999, 300]);
    }

    fn uncommitted_balances_are_discarded(db) {
        {
            let mut tx = db.begin().unwrap();
            seed_account(&mut tx);
            tx.commit().unwrap();
        }
        {
            let mut tx = db.begin().unwrap();
            tx.add_balance(&snapshot("acct-1", 1, 100)).unwrap();
        }
        assert_eq!(db.begin().unwrap().latest_balance("acct-1").unwrap(), None);
    }

    fn a_balance_of_an_unknown_account_is_not_found(db) {
        let mut tx = db.begin().unwrap();
        let err = tx.add_balance(&snapshot("nope", 1, 1)).unwrap_err();
        assert!(matches!(err, Error::NotFound(_)), "{err:?}");
    }

    // --- Transactions ------------------------------------------------------------

    fn a_transaction_round_trips_every_field(db) {
        let mut tx = db.begin().unwrap();
        seed_account(&mut tx);
        let full = goldman::domain::Transaction {
            lineage_id: "pending-1".to_owned(),
            pending_transaction_id: Some("pending-1".to_owned()),
            amount: Money::new(-1234, Currency::new("CAD").unwrap()),
            authorized_date: Some(day(2026, 11, 30)),
            merchant_name: None,
            pfc_primary: None,
            pfc_detailed: None,
            pending: true,
            raw_json: r#"{"a": 1}"#.to_owned(),
            removed_at: Some(t(3)),
            ..txn("txn-1", "1", day(2026, 12, 1))
        };
        tx.upsert_transaction(&full).unwrap();
        assert_eq!(tx.transaction("txn-1").unwrap(), Some(full));
        assert_eq!(tx.transaction("nope").unwrap(), None);
    }

    fn upserting_twice_keeps_one_row_and_the_first_seen_time(db) {
        let mut tx = db.begin().unwrap();
        seed_account(&mut tx);
        tx.upsert_transaction(&txn("txn-1", "10", day(2026, 11, 20))).unwrap();
        let later = goldman::domain::Transaction {
            name: "CHANGED".to_owned(),
            first_seen_at: t(5),
            updated_at: t(5),
            ..txn("txn-1", "11", day(2026, 11, 20))
        };
        tx.upsert_transaction(&later).unwrap();
        let found = tx.transaction("txn-1").unwrap().unwrap();
        assert_eq!(found.name, "CHANGED");
        assert_eq!(found.amount, Money::usd(-1100));
        assert_eq!(found.first_seen_at, t0());
        assert_eq!(found.updated_at, t(5));
        assert_eq!(tx.transactions(&TransactionFilter::default()).unwrap().len(), 1);
    }

    fn a_transaction_of_an_unknown_account_is_not_found(db) {
        let mut tx = db.begin().unwrap();
        let err = tx.upsert_transaction(&txn("txn-1", "1", day(2026, 11, 1))).unwrap_err();
        assert!(matches!(err, Error::NotFound(_)), "{err:?}");
    }

    fn removing_soft_deletes_and_hides_from_the_list(db) {
        let mut tx = db.begin().unwrap();
        seed_account(&mut tx);
        tx.upsert_transaction(&txn("txn-1", "1", day(2026, 11, 1))).unwrap();
        assert!(tx.mark_removed("txn-1", t(1)).unwrap());
        let found = tx.transaction("txn-1").unwrap().unwrap();
        assert_eq!((found.removed_at, found.updated_at), (Some(t(1)), t(1)));
        assert!(tx.transactions(&TransactionFilter::default()).unwrap().is_empty());
        let all = TransactionFilter { include_removed: true, ..Default::default() };
        assert_eq!(tx.transactions(&all).unwrap().len(), 1);
        assert!(!tx.mark_removed("txn-1", t(2)).unwrap());
        let again = tx.transaction("txn-1").unwrap().unwrap();
        assert_eq!((again.removed_at, again.updated_at), (Some(t(1)), t(1)));
    }

    fn removing_a_missing_transaction_is_not_found(db) {
        let mut tx = db.begin().unwrap();
        let err = tx.mark_removed("nope", t0()).unwrap_err();
        assert!(matches!(&err, Error::NotFound(m) if m == "No transaction nope"), "{err:?}");
    }

    fn a_lineage_lists_the_chain_oldest_first_including_removed(db) {
        let mut tx = db.begin().unwrap();
        seed_account(&mut tx);
        let member = |id: &str, lineage: &str, seen: i64| goldman::domain::Transaction {
            lineage_id: lineage.to_owned(),
            first_seen_at: t(seen),
            ..txn(id, "1", day(2026, 11, 1))
        };
        tx.upsert_transaction(&member("posted", "p", 2)).unwrap();
        tx.upsert_transaction(&member("p", "p", 1)).unwrap();
        tx.upsert_transaction(&member("b-tie", "p", 2)).unwrap();
        tx.upsert_transaction(&member("other", "other", 0)).unwrap();
        tx.mark_removed("p", t(3)).unwrap();
        assert_eq!(ids(&tx.lineage("p").unwrap()), ["p", "b-tie", "posted"]);
    }

    fn the_list_filters_on_period_date_newest_first(db) {
        let mut tx = db.begin().unwrap();
        seed_account(&mut tx);
        tx.upsert_account(&account("acct-2", "item-1")).unwrap();
        tx.upsert_transaction(&txn("oct", "1", day(2026, 10, 31))).unwrap();
        tx.upsert_transaction(&txn("nov-b", "1", day(2026, 11, 15))).unwrap();
        tx.upsert_transaction(&txn("nov-a", "1", day(2026, 11, 15))).unwrap();
        // Dated in December, authorized in November: its period date is Nov 30.
        tx.upsert_transaction(&goldman::domain::Transaction {
            authorized_date: Some(day(2026, 11, 30)),
            account_id: "acct-2".to_owned(),
            ..txn("auth", "1", day(2026, 12, 1))
        })
        .unwrap();
        tx.upsert_transaction(&txn("dec", "1", day(2026, 12, 1))).unwrap();
        let list = |f: TransactionFilter| -> Vec<String> {
            tx.transactions(&f).unwrap().into_iter().map(|t| t.transaction_id).collect()
        };
        assert_eq!(list(TransactionFilter::default()), ["dec", "auth", "nov-a", "nov-b", "oct"]);
        let november = TransactionFilter {
            since: Some(day(2026, 11, 1)),
            until: Some(day(2026, 12, 1)),
            ..Default::default()
        };
        assert_eq!(list(november), ["auth", "nov-a", "nov-b"]);
        let since = TransactionFilter { since: Some(day(2026, 11, 30)), ..Default::default() };
        assert_eq!(list(since), ["dec", "auth"]);
        let until = TransactionFilter { until: Some(day(2026, 11, 15)), ..Default::default() };
        assert_eq!(list(until), ["oct"]);
        let account = TransactionFilter {
            account_id: Some("acct-2".to_owned()),
            ..Default::default()
        };
        assert_eq!(list(account), ["auth"]);
        assert_eq!(list(TransactionFilter { limit: Some(2), ..Default::default() }), ["dec", "auth"]);
        assert!(list(TransactionFilter { limit: Some(0), ..Default::default() }).is_empty());
    }

    // --- Links -------------------------------------------------------------------

    fn a_link_round_trips_every_field(db) {
        let mut tx = db.begin().unwrap();
        seed_linkable(&mut tx);
        let auto = TransactionLink { confidence: Some(0.9), ..link("d1", "s", LinkMethod::Auto) };
        tx.add_link(&auto).unwrap();
        assert_eq!(tx.link_for_detail("d1").unwrap(), Some(auto));
        let manual = link("d2", "s", LinkMethod::Manual);
        tx.add_link(&manual).unwrap();
        assert_eq!(tx.link_for_detail("d2").unwrap(), Some(manual));
        assert_eq!(tx.link_for_detail("s").unwrap(), None);
    }

    fn a_new_link_replaces_the_details_old_one(db) {
        let mut tx = db.begin().unwrap();
        seed_linkable(&mut tx);
        tx.add_link(&link("d1", "s", LinkMethod::Auto)).unwrap();
        tx.add_link(&link("d1", "s2", LinkMethod::Manual)).unwrap();
        assert_eq!(tx.link_for_detail("d1").unwrap().unwrap().settlement_id, "s2");
        assert!(tx.links_for_settlement("s").unwrap().is_empty());
    }

    fn links_for_a_settlement_are_ordered_by_detail(db) {
        let mut tx = db.begin().unwrap();
        seed_linkable(&mut tx);
        tx.add_link(&link("d2", "s", LinkMethod::Auto)).unwrap();
        tx.add_link(&link("d1", "s", LinkMethod::Auto)).unwrap();
        tx.add_link(&link("s", "s2", LinkMethod::Auto)).unwrap();
        let details: Vec<_> = tx
            .links_for_settlement("s")
            .unwrap()
            .into_iter()
            .map(|l| l.detail_id)
            .collect();
        assert_eq!(details, ["d1", "d2"]);
        assert_eq!(tx.settlements_with_links().unwrap(), ["s", "s2"]);
    }

    fn removing_a_link_says_whether_there_was_one(db) {
        let mut tx = db.begin().unwrap();
        seed_linkable(&mut tx);
        tx.add_link(&link("d1", "s", LinkMethod::Auto)).unwrap();
        assert!(tx.remove_link("d1").unwrap());
        assert!(!tx.remove_link("d1").unwrap());
        assert_eq!(tx.link_for_detail("d1").unwrap(), None);
    }

    fn a_link_to_a_missing_transaction_is_not_found(db) {
        let mut tx = db.begin().unwrap();
        seed_linkable(&mut tx);
        for l in [link("d1", "nope", LinkMethod::Auto), link("nope", "s", LinkMethod::Auto)] {
            let err = tx.add_link(&l).unwrap_err();
            assert!(matches!(err, Error::NotFound(_)), "{err:?}");
        }
    }

    fn a_link_to_itself_is_refused(db) {
        let mut tx = db.begin().unwrap();
        seed_linkable(&mut tx);
        let err = tx.add_link(&link("s", "s", LinkMethod::Manual)).unwrap_err();
        assert!(
            matches!(&err, Error::Invalid(m) if m == "A transaction cannot be linked to itself"),
            "{err:?}"
        );
    }

    fn a_superseded_settlement_is_left_out_of_the_list_unless_asked(db) {
        let mut tx = db.begin().unwrap();
        seed_linkable(&mut tx);
        let default = TransactionFilter::default();
        let with = TransactionFilter { include_superseded: true, ..Default::default() };
        tx.add_link(&link("d1", "s", LinkMethod::Auto)).unwrap();
        assert!(!ids(&tx.transactions(&default).unwrap()).contains(&"s"));
        assert!(ids(&tx.transactions(&with).unwrap()).contains(&"s"));
        assert!(tx.is_superseded("s").unwrap());
        assert!(!tx.is_superseded("d1").unwrap());
        tx.remove_link("d1").unwrap();
        assert!(ids(&tx.transactions(&default).unwrap()).contains(&"s"));
        assert!(!tx.is_superseded("s").unwrap());
    }

    fn a_removed_detail_does_not_hide_its_settlement(db) {
        let mut tx = db.begin().unwrap();
        seed_linkable(&mut tx);
        tx.add_link(&link("d1", "s", LinkMethod::Auto)).unwrap();
        tx.add_link(&link("d2", "s", LinkMethod::Auto)).unwrap();
        tx.mark_removed("d1", t(1)).unwrap();
        // One live detail still hides it.
        assert!(!ids(&tx.transactions(&TransactionFilter::default()).unwrap()).contains(&"s"));
        tx.mark_removed("d2", t(1)).unwrap();
        assert!(ids(&tx.transactions(&TransactionFilter::default()).unwrap()).contains(&"s"));
        assert_eq!(tx.links_for_settlement("s").unwrap().len(), 2);
    }

    fn rejections_are_remembered_per_pair(db) {
        let mut tx = db.begin().unwrap();
        seed_linkable(&mut tx);
        tx.reject_link("d1", "s", t0()).unwrap();
        tx.reject_link("d1", "s", t0()).unwrap();
        tx.reject_link("d2", "s2", t0()).unwrap();
        let set = |ids: &[&str]| -> Vec<String> {
            tx.rejected_for(ids).unwrap().into_iter().collect()
        };
        assert_eq!(set(&["d1"]), ["s"]);
        assert_eq!(set(&["d1", "d2"]), ["s", "s2"]);
        assert!(set(&["s"]).is_empty());
        let err = tx.reject_link("d1", "nope", t0()).unwrap_err();
        assert!(matches!(err, Error::NotFound(_)), "{err:?}");
    }

    fn every_rejected_pair_is_listed_in_order(db) {
        let mut tx = db.begin().unwrap();
        seed_linkable(&mut tx);
        assert!(tx.link_rejections().unwrap().is_empty());
        tx.reject_link("d2", "s2", t0()).unwrap();
        tx.reject_link("d1", "s", t0()).unwrap();
        let pair = |d: &str, s: &str| (d.to_owned(), s.to_owned());
        assert_eq!(tx.link_rejections().unwrap(), [pair("d1", "s"), pair("d2", "s2")]);
    }

    /// DOMAIN-B004.
    fn a_manual_link_of_the_pair_clears_the_rejection_and_an_auto_one_does_not(db) {
        let mut tx = db.begin().unwrap();
        seed_linkable(&mut tx);
        tx.reject_link("d1", "s", t0()).unwrap();
        tx.add_link(&link("d1", "s", LinkMethod::Auto)).unwrap();
        assert_eq!(tx.rejected_for(&["d1"]).unwrap().len(), 1);
        tx.add_link(&link("d1", "s", LinkMethod::Manual)).unwrap();
        assert!(tx.rejected_for(&["d1"]).unwrap().is_empty());
    }

    // --- Categories --------------------------------------------------------------

    fn a_category_gets_an_id_and_round_trips(db) {
        let mut tx = db.begin().unwrap();
        let added = tx
            .insert_category(&Category { counts_toward_spend: false, ..Category::new("income") })
            .unwrap();
        assert!(added.id > 0);
        assert_eq!(added.name, "income");
        assert!(!added.counts_toward_spend);
        assert_eq!(tx.category(added.id).unwrap(), Some(added));
        assert_eq!(tx.category(999).unwrap(), None);
    }

    fn category_names_clash_ignoring_case(db) {
        let mut tx = db.begin().unwrap();
        tx.insert_category(&Category::new("groceries")).unwrap();
        let err = tx.insert_category(&Category::new("GROCERIES")).unwrap_err();
        assert!(matches!(err, Error::Duplicate(_)), "{err:?}");
    }

    fn a_blank_category_name_is_invalid(db) {
        let mut tx = db.begin().unwrap();
        let err = tx.insert_category(&Category::new("  ")).unwrap_err();
        assert!(matches!(&err, Error::Invalid(m) if m == "Category name must not be empty"));
    }

    fn category_by_name_ignores_case_and_finds_archived(db) {
        let mut tx = db.begin().unwrap();
        let archived = tx
            .insert_category(&Category { archived_at: Some(t0()), ..Category::new("Dining") })
            .unwrap();
        assert_eq!(tx.category_by_name("dINING").unwrap(), Some(archived));
        assert_eq!(tx.category_by_name("nope").unwrap(), None);
    }

    fn categories_are_listed_by_name_without_archived(db) {
        let mut tx = db.begin().unwrap();
        for name in ["travel", "groceries", "dining"] {
            tx.insert_category(&Category::new(name)).unwrap();
        }
        tx.insert_category(&Category { archived_at: Some(t0()), ..Category::new("Archived") })
            .unwrap();
        assert_eq!(names(&tx.categories(false).unwrap()), ["dining", "groceries", "travel"]);
        assert_eq!(
            names(&tx.categories(true).unwrap()),
            ["Archived", "dining", "groceries", "travel"]
        );
    }

    fn updating_a_category_renames_archives_and_changes_counting(db) {
        let mut tx = db.begin().unwrap();
        let c = tx.insert_category(&Category::new("food")).unwrap();
        let changed = Category {
            name: "Food & drink".to_owned(),
            counts_toward_spend: false,
            archived_at: Some(t(1)),
            ..c
        };
        tx.update_category(&changed).unwrap();
        assert_eq!(tx.category(changed.id).unwrap(), Some(changed));
    }

    fn renaming_onto_another_category_is_a_duplicate_but_changing_case_is_not(db) {
        let mut tx = db.begin().unwrap();
        let food = tx.insert_category(&Category::new("Food")).unwrap();
        tx.insert_category(&Category::new("travel")).unwrap();
        let err = tx
            .update_category(&Category { name: "TRAVEL".to_owned(), ..food.clone() })
            .unwrap_err();
        assert!(matches!(err, Error::Duplicate(_)), "{err:?}");
        tx.update_category(&Category { name: "FOOD".to_owned(), ..food.clone() })
            .unwrap();
        assert_eq!(tx.category(food.id).unwrap().unwrap().name, "FOOD");
    }

    fn updating_a_missing_category_is_not_found(db) {
        let mut tx = db.begin().unwrap();
        let err = tx.update_category(&Category { id: 42, ..Category::new("x") }).unwrap_err();
        assert!(matches!(&err, Error::NotFound(m) if m == "No category 42"), "{err:?}");
    }

    // --- Transaction categories ----------------------------------------------------

    fn a_transaction_category_gets_an_id_and_round_trips(db) {
        let mut tx = db.begin().unwrap();
        let utilities = tx.insert_category(&Category::new("utilities")).unwrap();
        let gas = tx
            .insert_transaction_category(&TransactionCategory {
                description: Some("Gas bills".to_owned()),
                ..TransactionCategory::new("utility-gas", utilities.id)
            })
            .unwrap();
        assert!(gas.id > 0);
        assert_eq!(tx.transaction_category(gas.id).unwrap(), Some(gas.clone()));
        assert_eq!(tx.transaction_category(999).unwrap(), None);
        assert_eq!(tx.transaction_category_by_name("UTILITY-GAS").unwrap(), Some(gas));
        assert_eq!(tx.transaction_category_by_name("nope").unwrap(), None);
    }

    fn transaction_category_names_clash_ignoring_case(db) {
        let mut tx = db.begin().unwrap();
        let (a, _) = seed_category(&mut tx, "a");
        let b = tx.insert_category(&Category::new("b")).unwrap();
        tx.insert_transaction_category(&TransactionCategory::new("gas", a.id)).unwrap();
        let err = tx
            .insert_transaction_category(&TransactionCategory::new("GAS", b.id))
            .unwrap_err();
        assert!(matches!(err, Error::Duplicate(_)), "{err:?}");
    }

    fn a_transaction_category_needs_its_budget_category(db) {
        let mut tx = db.begin().unwrap();
        let err = tx
            .insert_transaction_category(&TransactionCategory::new("gas", 99))
            .unwrap_err();
        assert!(matches!(err, Error::NotFound(_)), "{err:?}");
        let err = tx.insert_transaction_category(&TransactionCategory::new(" ", 99)).unwrap_err();
        assert!(matches!(&err, Error::Invalid(m) if m == "Transaction category name must not be empty"));
    }

    fn transaction_categories_are_listed_by_name_without_archived(db) {
        let mut tx = db.begin().unwrap();
        let c = tx.insert_category(&Category::new("c")).unwrap();
        let other = tx.insert_category(&Category::new("other")).unwrap();
        tx.insert_transaction_category(&TransactionCategory::new("b", c.id)).unwrap();
        tx.insert_transaction_category(&TransactionCategory::new("A", c.id)).unwrap();
        tx.insert_transaction_category(&TransactionCategory {
            archived_at: Some(t0()),
            ..TransactionCategory::new("old", c.id)
        })
        .unwrap();
        tx.insert_transaction_category(&TransactionCategory::new("elsewhere", other.id))
            .unwrap();
        let names = |v: Vec<TransactionCategory>| -> Vec<String> {
            v.into_iter().map(|c| c.name).collect()
        };
        assert_eq!(names(tx.transaction_categories(false).unwrap()), ["A", "b", "elsewhere"]);
        assert_eq!(
            names(tx.transaction_categories(true).unwrap()),
            ["A", "b", "elsewhere", "old"]
        );
        assert_eq!(names(tx.transaction_categories_of(c.id).unwrap()), ["A", "b"]);
    }

    fn updating_a_transaction_category_renames_describes_archives_and_reassigns(db) {
        let mut tx = db.begin().unwrap();
        let (_, gas) = seed_category(&mut tx, "utilities");
        let housing = tx.insert_category(&Category::new("housing")).unwrap();
        let changed = TransactionCategory {
            name: "gas".to_owned(),
            description: Some("Natural gas".to_owned()),
            archived_at: Some(t(1)),
            budget_category_id: housing.id,
            ..gas
        };
        tx.update_transaction_category(&changed).unwrap();
        assert_eq!(tx.transaction_category(changed.id).unwrap(), Some(changed));
    }

    fn updating_a_transaction_category_checks_its_id_and_name(db) {
        let mut tx = db.begin().unwrap();
        let (c, a) = seed_category(&mut tx, "A");
        let b = tx.insert_transaction_category(&TransactionCategory::new("b", c.id)).unwrap();
        let err = tx
            .update_transaction_category(&TransactionCategory { name: "a".to_owned(), ..b })
            .unwrap_err();
        assert!(matches!(err, Error::Duplicate(_)), "{err:?}");
        let err = tx
            .update_transaction_category(&TransactionCategory { id: 99, ..a })
            .unwrap_err();
        assert!(matches!(&err, Error::NotFound(m) if m == "No transaction category 99"));
    }

    // --- Budgets -----------------------------------------------------------------

    fn a_budget_gets_an_id_and_round_trips_thresholds(db) {
        let mut tx = db.begin().unwrap();
        let (c, _) = seed_category(&mut tx, "groceries");
        let added = tx
            .insert_budget(&Budget {
                thresholds: Some(vec![0.5, 0.9]),
                period_kind: PeriodKind::Quarter,
                ..budget(c.id, Some(60_000), day(2026, 10, 1))
            })
            .unwrap();
        assert!(added.id > 0);
        assert_eq!(tx.budget_history(c.id).unwrap(), [added]);
        let ended = tx.insert_budget(&budget(c.id, None, day(2027, 1, 1))).unwrap();
        assert_eq!(tx.budget_history(c.id).unwrap()[1], ended);
    }

    fn a_budget_needs_its_category_and_a_positive_cap(db) {
        let mut tx = db.begin().unwrap();
        let err = tx.insert_budget(&budget(99, Some(100), day(2026, 11, 1))).unwrap_err();
        assert!(matches!(err, Error::NotFound(_)), "{err:?}");
        let (c, _) = seed_category(&mut tx, "groceries");
        for cents in [0, -100] {
            let err = tx.insert_budget(&budget(c.id, Some(cents), day(2026, 11, 1))).unwrap_err();
            assert!(matches!(&err, Error::Invalid(m)
                if m == "A budget cap must be positive (use None to end it)"));
        }
        let err = tx
            .insert_budget(&Budget {
                thresholds: Some(vec![0.5, 0.0]),
                ..budget(c.id, Some(100), day(2026, 11, 1))
            })
            .unwrap_err();
        assert!(matches!(&err, Error::Invalid(m) if m == "Budget thresholds must be positive fractions"));
    }

    fn the_budget_in_effect_is_the_latest_on_or_before_the_period_start(db) {
        let mut tx = db.begin().unwrap();
        let (c, _) = seed_category(&mut tx, "groceries");
        assert_eq!(tx.budget_in_effect(c.id, &month(2026, 11)).unwrap(), None);
        tx.insert_budget(&budget(c.id, Some(100), day(2026, 11, 1))).unwrap();
        tx.insert_budget(&budget(c.id, Some(200), day(2026, 11, 15))).unwrap();
        let cap = |p: Period| tx.budget_in_effect(c.id, &p).unwrap().map(|b| b.cap.unwrap().cents());
        assert_eq!(cap(month(2026, 11)), Some(100));
        assert_eq!(cap(month(2026, 12)), Some(200));
        assert_eq!(cap(month(2026, 10)), None);
    }

    fn an_ended_budget_is_not_in_effect(db) {
        let mut tx = db.begin().unwrap();
        let (c, _) = seed_category(&mut tx, "groceries");
        tx.insert_budget(&budget(c.id, Some(100), day(2026, 10, 1))).unwrap();
        tx.insert_budget(&budget(c.id, None, day(2026, 11, 1))).unwrap();
        assert_eq!(tx.budget_in_effect(c.id, &month(2026, 11)).unwrap(), None);
    }

    fn the_later_version_wins_a_tie_on_the_effective_date(db) {
        let mut tx = db.begin().unwrap();
        let (c, _) = seed_category(&mut tx, "groceries");
        tx.insert_budget(&budget(c.id, Some(100), day(2026, 11, 1))).unwrap();
        tx.insert_budget(&budget(c.id, Some(200), day(2026, 11, 1))).unwrap();
        let found = tx.budget_in_effect(c.id, &month(2026, 11)).unwrap().unwrap();
        assert_eq!(found.cap, Some(Money::usd(200)));
    }

    fn a_version_of_another_kind_is_returned_for_the_caller_to_judge(db) {
        let mut tx = db.begin().unwrap();
        let (c, _) = seed_category(&mut tx, "groceries");
        tx.insert_budget(&Budget {
            period_kind: PeriodKind::Week,
            ..budget(c.id, Some(100), day(2026, 11, 1))
        })
        .unwrap();
        let found = tx.budget_in_effect(c.id, &month(2026, 11)).unwrap().unwrap();
        assert_eq!(found.period_kind, PeriodKind::Week);
    }

    fn budget_history_is_by_effective_date_then_id(db) {
        let mut tx = db.begin().unwrap();
        let (c, _) = seed_category(&mut tx, "groceries");
        let (other, _) = seed_category(&mut tx, "dining");
        tx.insert_budget(&budget(c.id, Some(300), day(2026, 12, 1))).unwrap();
        tx.insert_budget(&budget(c.id, Some(100), day(2026, 11, 1))).unwrap();
        tx.insert_budget(&budget(c.id, Some(200), day(2026, 11, 1))).unwrap();
        tx.insert_budget(&budget(other.id, Some(999), day(2026, 1, 1))).unwrap();
        let caps: Vec<_> = tx
            .budget_history(c.id)
            .unwrap()
            .into_iter()
            .map(|b| b.cap.unwrap().cents())
            .collect();
        assert_eq!(caps, [100, 200, 300]);
    }

    // --- Classifications and rules -----------------------------------------------

    fn the_first_classification_becomes_current(db) {
        let mut tx = db.begin().unwrap();
        seed_account(&mut tx);
        let (_, tc) = seed_category(&mut tx, "groceries");
        tx.upsert_transaction(&txn("txn-1", "1", day(2026, 11, 1))).unwrap();
        assert_eq!(tx.current_classification("txn-1").unwrap(), None);
        assert!(tx.classification_history("txn-1").unwrap().is_empty());
        let added = classify(&mut tx, "txn-1", Some(tc.id));
        assert!(added.id > 0 && added.is_current);
        assert_eq!(tx.current_classification("txn-1").unwrap(), Some(added));
    }

    fn a_new_classification_replaces_the_current_and_keeps_history(db) {
        let mut tx = db.begin().unwrap();
        seed_account(&mut tx);
        let (_, a) = seed_category(&mut tx, "a");
        let (_, b) = seed_category(&mut tx, "b");
        tx.upsert_transaction(&txn("txn-1", "1", day(2026, 11, 1))).unwrap();
        let first = classify(&mut tx, "txn-1", Some(a.id));
        // `is_current: false` on input is ignored.
        let second = tx
            .insert_classification(&Classification {
                is_current: false,
                ..Classification::new("txn-1", Some(b.id), ClassificationSource::Jev, t(1))
            })
            .unwrap();
        assert!(second.is_current);
        let history = tx.classification_history("txn-1").unwrap();
        assert_eq!(history, [Classification { is_current: false, ..first }, second.clone()]);
        assert_eq!(tx.current_classification("txn-1").unwrap(), Some(second));
    }

    fn transactions_are_counted_by_their_current_category(db) {
        let mut tx = db.begin().unwrap();
        seed_linkable(&mut tx);
        let (_, a) = seed_category(&mut tx, "a");
        let (_, b) = seed_category(&mut tx, "b");
        seed_category(&mut tx, "unused");
        assert!(tx.transaction_counts().unwrap().is_empty());
        classify(&mut tx, "d1", Some(a.id));
        classify(&mut tx, "d1", Some(b.id)); // only the current one counts
        classify(&mut tx, "d2", Some(b.id));
        classify(&mut tx, "s", Some(a.id));
        classify(&mut tx, "s2", None);
        tx.add_link(&link("d1", "s", LinkMethod::Auto)).unwrap(); // superseded, still listed
        assert_eq!(
            tx.transaction_counts().unwrap().into_iter().collect::<Vec<_>>(),
            [(a.id, 1), (b.id, 2)]
        );
        tx.mark_removed("d2", t(1)).unwrap();
        assert_eq!(tx.transaction_counts().unwrap().get(&b.id), Some(&1));
    }

    fn a_classification_round_trips_its_rule_and_a_queued_one_its_model(db) {
        let mut tx = db.begin().unwrap();
        seed_account(&mut tx);
        let (_, tc) = seed_category(&mut tx, "groceries");
        tx.upsert_transaction(&txn("txn-1", "1", day(2026, 11, 1))).unwrap();
        tx.upsert_transaction(&txn("txn-2", "1", day(2026, 11, 1))).unwrap();
        let r = tx.insert_rule(&rule(100, tc.id)).unwrap();
        let by_rule = tx
            .insert_classification(&Classification {
                confidence: Some(1.0),
                rule_id: Some(r.id),
                ..Classification::new("txn-1", Some(tc.id), ClassificationSource::Rule, t0())
            })
            .unwrap();
        assert_eq!(by_rule.rule_id, Some(r.id));
        let queued = tx
            .insert_classification(&Classification {
                model: Some("jev-1".to_owned()),
                confidence: Some(0.4),
                ..Classification::new("txn-2", None, ClassificationSource::Jev, t0())
            })
            .unwrap();
        assert_eq!(tx.current_classification("txn-2").unwrap(), Some(queued));
    }

    fn a_classification_with_a_missing_reference_is_not_found_and_changes_nothing(db) {
        let mut tx = db.begin().unwrap();
        seed_account(&mut tx);
        let (_, tc) = seed_category(&mut tx, "groceries");
        tx.upsert_transaction(&txn("txn-1", "1", day(2026, 11, 1))).unwrap();
        let first = classify(&mut tx, "txn-1", Some(tc.id));
        let bad = [
            Classification::new("nope", Some(tc.id), ClassificationSource::Manual, t0()),
            Classification::new("txn-1", Some(999), ClassificationSource::Manual, t0()),
            Classification {
                rule_id: Some(999),
                ..Classification::new("txn-1", Some(tc.id), ClassificationSource::Rule, t0())
            },
        ];
        for c in bad {
            let err = tx.insert_classification(&c).unwrap_err();
            assert!(matches!(err, Error::NotFound(_)), "{err:?}");
        }
        assert_eq!(tx.current_classification("txn-1").unwrap(), Some(first.clone()));
        assert_eq!(tx.classification_history("txn-1").unwrap(), [first]);
    }

    fn a_rule_round_trips_every_field(db) {
        let mut tx = db.begin().unwrap();
        let (_, tc) = seed_category(&mut tx, "groceries");
        let cad = Currency::new("CAD").unwrap();
        let mut text: Vec<Condition> = Vec::new();
        for field in RuleField::ALL {
            for op in TextOp::ALL {
                text.push(Condition::text(*field, *op, format!("{op} FOOD.*")));
            }
        }
        // More than ten of each, so that an order by text would show.
        let any = std::iter::once(AllOf { all: text.clone() })
            .chain(text.iter().map(|c| AllOf { all: vec![c.clone()] }))
            .chain([AllOf {
                all: vec![
                    Condition::Amount { min: Some(Money::usd(100)), max: Some(Money::usd(500)) },
                    Condition::Amount { min: None, max: Some(Money::new(-500, cad)) },
                    Condition::Amount { min: Some(Money::usd(0)), max: None },
                ],
            }])
            .collect();
        let full = Rule {
            when: Conditions { any },
            created_from: RuleOrigin::ManualCorrection,
            enabled: false,
            ..rule(5, tc.id)
        };
        let added = tx.insert_rule(&full).unwrap();
        assert!(added.id > 0);
        assert_eq!(added, Rule { id: added.id, ..full });
        assert_eq!(tx.rule(added.id).unwrap(), Some(added.clone()));
        let other = tx.insert_rule(&rule(6, tc.id)).unwrap();
        assert_eq!(tx.rules(true).unwrap(), [added, other]);
    }

    fn editing_a_rule_replaces_all_its_conditions(db) {
        let mut tx = db.begin().unwrap();
        let (_, tc) = seed_category(&mut tx, "groceries");
        let a = Condition::text(RuleField::Name, TextOp::Contains, "a");
        let three = Conditions {
            any: vec![AllOf { all: vec![a.clone(), a.clone()] }, AllOf { all: vec![a.clone()] }],
        };
        let stored = tx.insert_rule(&Rule { when: three, ..rule(1, tc.id) }).unwrap();
        let other = tx.insert_rule(&rule(2, tc.id)).unwrap();
        let edited = tx.update_rule(&Rule { when: a.into(), ..stored.clone() }).unwrap();
        assert_eq!(edited.when, Condition::text(RuleField::Name, TextOp::Contains, "a").into());
        assert_eq!(tx.rules(true).unwrap(), [edited, other]);
    }

    fn a_deleted_rules_conditions_do_not_reach_the_next_rule_with_its_id(db) {
        let mut tx = db.begin().unwrap();
        let (_, tc) = seed_category(&mut tx, "groceries");
        let old = Conditions {
            any: vec![AllOf { all: vec![Condition::text(RuleField::Name, TextOp::Contains, "old")] }; 2],
        };
        let gone = tx.insert_rule(&Rule { when: old, ..rule(1, tc.id) }).unwrap();
        tx.delete_rule(gone.id).unwrap();
        let next = tx.insert_rule(&rule(1, tc.id)).unwrap();
        assert_eq!(next.id, gone.id);
        assert_eq!(next.when, rule(1, tc.id).when);
        assert_eq!(tx.rules(true).unwrap(), [next]);
    }

    fn a_rule_needs_its_transaction_category(db) {
        let mut tx = db.begin().unwrap();
        let err = tx.insert_rule(&rule(1, 99)).unwrap_err();
        assert!(matches!(err, Error::NotFound(_)), "{err:?}");
    }

    fn rules_are_listed_by_priority_then_id_without_disabled(db) {
        let mut tx = db.begin().unwrap();
        let (_, tc) = seed_category(&mut tx, "groceries");
        let a = tx.insert_rule(&rule(20, tc.id)).unwrap();
        let b = tx.insert_rule(&rule(10, tc.id)).unwrap();
        let c = tx.insert_rule(&Rule { enabled: false, ..rule(10, tc.id) }).unwrap();
        let d = tx.insert_rule(&rule(10, tc.id)).unwrap();
        let list = |all: bool| -> Vec<i64> {
            tx.rules(all).unwrap().into_iter().map(|r| r.id).collect()
        };
        assert_eq!(list(false), [b.id, d.id, a.id]);
        assert_eq!(list(true), [b.id, c.id, d.id, a.id]);
    }

    fn enabling_and_disabling_a_rule(db) {
        let mut tx = db.begin().unwrap();
        let (_, tc) = seed_category(&mut tx, "groceries");
        let r = tx.insert_rule(&rule(1, tc.id)).unwrap();
        tx.set_rule_enabled(r.id, false).unwrap();
        assert!(!tx.rule(r.id).unwrap().unwrap().enabled);
        tx.set_rule_enabled(r.id, true).unwrap();
        assert!(tx.rule(r.id).unwrap().unwrap().enabled);
        let err = tx.set_rule_enabled(99, true).unwrap_err();
        assert!(matches!(&err, Error::NotFound(m) if m == "No rule 99"), "{err:?}");
    }

    // --- Sync cursors ------------------------------------------------------------

    fn a_cursor_is_set_read_and_replaced(db) {
        let mut tx = db.begin().unwrap();
        tx.upsert_item(&item("item-1")).unwrap();
        assert_eq!(tx.sync_cursor("item-1").unwrap(), None);
        let cursor = |c: &str, hours| SyncCursor {
            item_id: "item-1".to_owned(),
            cursor: c.to_owned(),
            last_synced_at: t(hours),
        };
        tx.set_sync_cursor(&cursor("one", 1)).unwrap();
        tx.set_sync_cursor(&cursor("two", 2)).unwrap();
        assert_eq!(tx.sync_cursor("item-1").unwrap(), Some(cursor("two", 2)));
        let err = tx
            .set_sync_cursor(&SyncCursor { item_id: "nope".to_owned(), ..cursor("x", 0) })
            .unwrap_err();
        assert!(matches!(err, Error::NotFound(_)), "{err:?}");
    }

    // --- The sent log ------------------------------------------------------------

    fn the_first_claim_wins_and_a_later_one_loses(db) {
        let mut tx = db.begin().unwrap();
        assert!(tx.claim(&key("report-daily"), t0()).unwrap());
        tx.commit().unwrap();
        let mut tx = db.begin().unwrap();
        assert!(!tx.claim(&key("report-daily"), t(1)).unwrap());
        tx.mark_sent(&key("report-daily"), t(1)).unwrap();
        assert!(!tx.claim(&key("report-daily"), t(2)).unwrap());
    }

    fn keys_differing_in_one_part_are_independent(db) {
        let mut tx = db.begin().unwrap();
        let base = SentLogKey {
            kind: "budget_threshold".to_owned(),
            period_start: Some(day(2026, 11, 1)),
            category_id: Some(3),
            threshold: Some(0.8),
            subject_id: Some("lin".to_owned()),
        };
        assert!(tx.claim(&base, t0()).unwrap());
        let variants = [
            SentLogKey { kind: "other".to_owned(), ..base.clone() },
            SentLogKey { period_start: Some(day(2026, 12, 1)), ..base.clone() },
            SentLogKey { category_id: Some(4), ..base.clone() },
            SentLogKey { threshold: Some(1.0), ..base.clone() },
            SentLogKey { subject_id: Some("other".to_owned()), ..base.clone() },
        ];
        for k in variants {
            assert!(tx.claim(&k, t0()).unwrap(), "{k}");
        }
    }

    fn an_empty_subject_and_a_whole_threshold_are_the_same_keys(db) {
        let mut tx = db.begin().unwrap();
        let k = SentLogKey { threshold: Some(250.0), subject_id: Some(String::new()), ..key("x") };
        assert!(tx.claim(&k, t0()).unwrap());
        let same = SentLogKey { threshold: Some(250.0), ..key("x") };
        assert!(!tx.claim(&same, t0()).unwrap());
        assert_eq!(tx.sent_log_entry(&same).unwrap().unwrap().key, same);
    }

    fn an_entry_round_trips_its_key(db) {
        let mut tx = db.begin().unwrap();
        let full = SentLogKey {
            kind: "budget_threshold".to_owned(),
            period_start: Some(day(2026, 11, 1)),
            category_id: Some(3),
            threshold: Some(0.8),
            subject_id: Some("lin".to_owned()),
        };
        for k in [key("bare"), full] {
            tx.claim(&k, t0()).unwrap();
            let entry = tx.sent_log_entry(&k).unwrap().unwrap();
            assert_eq!(entry.key, k);
            assert_eq!(entry.status, SentStatus::Claimed);
            assert_eq!((entry.claimed_at, entry.sent_at), (t0(), None));
        }
        assert_eq!(tx.sent_log_entry(&key("never")).unwrap(), None);
    }

    fn marking_sent_sets_status_and_time_and_keeps_the_claim_time(db) {
        let mut tx = db.begin().unwrap();
        tx.claim(&key("k"), t0()).unwrap();
        tx.mark_sent(&key("k"), t(1)).unwrap();
        let entry = tx.sent_log_entry(&key("k")).unwrap().unwrap();
        assert_eq!(entry.status, SentStatus::Sent);
        assert_eq!((entry.claimed_at, entry.sent_at), (t0(), Some(t(1))));
        let err = tx.mark_sent(&key("never"), t0()).unwrap_err();
        assert!(matches!(&err, Error::NotFound(m) if m.starts_with("Sent-log key was never claimed: ")));
    }

    fn reclaiming_takes_over_only_a_stale_unsent_claim(db) {
        let mut tx = db.begin().unwrap();
        tx.claim(&key("stale"), t0()).unwrap();
        tx.claim(&key("fresh"), t(1)).unwrap();
        tx.claim(&key("sent"), t0()).unwrap();
        tx.mark_sent(&key("sent"), t0()).unwrap();
        assert!(tx.reclaim(&key("stale"), t(2), t(1)).unwrap());
        assert_eq!(tx.sent_log_entry(&key("stale")).unwrap().unwrap().claimed_at, t(2));
        // "Before" is strict: a claim made at the cutoff is fresh.
        assert!(!tx.reclaim(&key("fresh"), t(2), t(1)).unwrap());
        assert_eq!(tx.sent_log_entry(&key("fresh")).unwrap().unwrap().claimed_at, t(1));
        assert!(!tx.reclaim(&key("sent"), t(2), t(1)).unwrap());
        assert!(!tx.reclaim(&key("unknown"), t(2), t(1)).unwrap());
    }

    fn stale_claims_are_unsent_claims_before_the_cutoff_oldest_first(db) {
        let mut tx = db.begin().unwrap();
        tx.claim(&key("b"), t(1)).unwrap();
        tx.claim(&key("a"), t0()).unwrap();
        tx.claim(&key("cutoff"), t(2)).unwrap();
        tx.claim(&key("sent"), t0()).unwrap();
        tx.mark_sent(&key("sent"), t0()).unwrap();
        let kinds: Vec<_> = tx.stale_claims(t(2)).unwrap().into_iter().map(|e| e.key.kind).collect();
        assert_eq!(kinds, ["a", "b"]);
    }

    fn the_log_since_includes_the_boundary(db) {
        let mut tx = db.begin().unwrap();
        tx.claim(&key("late"), t(2)).unwrap();
        tx.claim(&key("early"), t0()).unwrap();
        tx.claim(&key("edge"), t(1)).unwrap();
        let kinds = |since| -> Vec<String> {
            tx.sent_log(since).unwrap().into_iter().map(|e| e.key.kind).collect()
        };
        assert_eq!(kinds(None), ["early", "edge", "late"]);
        assert_eq!(kinds(Some(t(1))), ["edge", "late"]);
    }

    fn an_empty_kind_is_invalid(db) {
        let mut tx = db.begin().unwrap();
        let err = tx.claim(&key(""), t0()).unwrap_err();
        assert!(matches!(&err, Error::Invalid(m) if m == "SentLogKey.kind must not be empty"));
    }

    // --- Transactions of the database --------------------------------------------

    fn commit_makes_changes_visible_to_later_transactions(db) {
        let mut tx = db.begin().unwrap();
        tx.upsert_item(&item("item-1")).unwrap();
        assert!(tx.item("item-1").unwrap().is_some(), "visible inside at once");
        tx.commit().unwrap();
        assert!(db.begin().unwrap().item("item-1").unwrap().is_some());
    }

    /// STORAGE-B001.
    fn dropping_without_commit_rolls_back(db) {
        {
            let mut tx = db.begin().unwrap();
            tx.upsert_item(&item("kept")).unwrap();
            tx.commit().unwrap();
        }
        let failed = (|| -> goldman::Result<()> {
            let mut tx = db.begin()?;
            tx.upsert_item(&item("dropped"))?;
            tx.upsert_account(&account("acct-1", "nope"))?;
            tx.commit()
        })();
        assert!(matches!(failed, Err(Error::NotFound(_))));
        let tx = db.begin().unwrap();
        assert!(tx.item("kept").unwrap().is_some());
        assert!(tx.item("dropped").unwrap().is_none());
    }

    // --- Analytics ---------------------------------------------------------------

    fn spend_by_category_sums_current_spend_largest_first(db) {
        let mut tx = db.begin().unwrap();
        seed_account(&mut tx);
        let (dining, dining_tc) = seed_category(&mut tx, "Dining");
        let (_, groceries_tc) = seed_category(&mut tx, "groceries");
        let (_, transfers_tc) = seed_category(&mut tx, "transfers");
        let mut transfers = tx.category_by_name("transfers").unwrap().unwrap();
        transfers.counts_toward_spend = false;
        tx.update_category(&transfers).unwrap();
        let mut archived = tx.category(dining.id).unwrap().unwrap();
        archived.archived_at = Some(t0());
        tx.update_category(&archived).unwrap();
        let rows = [
            ("g1", "30", Some(groceries_tc.id)),
            ("g2", "20", Some(groceries_tc.id)),
            ("refund", "-5", Some(groceries_tc.id)),
            ("d1", "45", Some(dining_tc.id)),
            ("t1", "500", Some(transfers_tc.id)),
            ("u1", "7", None),
        ];
        for (id, spend, tc) in rows {
            tx.upsert_transaction(&txn(id, spend, day(2026, 11, 10))).unwrap();
            if let Some(tc) = tc {
                classify(&mut tx, id, Some(tc));
            }
        }
        // The current classification wins.
        classify(&mut tx, "d1", Some(groceries_tc.id));
        classify(&mut tx, "d1", Some(dining_tc.id));
        // Removed transactions and those outside the period don't count; the
        // authorized date decides the period.
        tx.upsert_transaction(&txn("gone", "100", day(2026, 11, 10))).unwrap();
        tx.mark_removed("gone", t0()).unwrap();
        tx.upsert_transaction(&txn("dec", "100", day(2026, 12, 1))).unwrap();
        tx.upsert_transaction(&goldman::domain::Transaction {
            authorized_date: Some(day(2026, 11, 30)),
            ..txn("auth", "3", day(2026, 12, 1))
        })
        .unwrap();
        let rows: Vec<_> = tx
            .spend_by_category(&month(2026, 11))
            .unwrap()
            .into_iter()
            .map(|r| (r.name, r.spend.cents(), r.count, r.category_id.is_some()))
            .collect();
        assert_eq!(rows, [
            ("Dining".to_owned(), 4500, 1, true),
            ("groceries".to_owned(), 4500, 3, true),
            ("unclassified".to_owned(), 1000, 2, false),
        ]);
        assert!(tx.spend_by_category(&month(2026, 10)).unwrap().is_empty());
    }

    fn spend_rolls_up_from_transaction_categories_and_moves_when_reassigned(db) {
        let mut tx = db.begin().unwrap();
        seed_account(&mut tx);
        let (utilities, _) = seed_category(&mut tx, "utilities");
        let (dining, _) = seed_category(&mut tx, "dining");
        let electric = tx
            .insert_transaction_category(&TransactionCategory::new("electric", utilities.id))
            .unwrap();
        let gas = tx
            .insert_transaction_category(&TransactionCategory::new("gas", utilities.id))
            .unwrap();
        tx.insert_budget(&budget(utilities.id, Some(10_000), day(2026, 11, 1))).unwrap();
        for (id, spend, tc) in [("e", "40", electric.id), ("g", "25", gas.id)] {
            tx.upsert_transaction(&txn(id, spend, day(2026, 11, 10))).unwrap();
            classify(&mut tx, id, Some(tc));
        }
        let spend = |tx: &_| -> Vec<(String, i64)> {
            Tx::spend_by_category(tx, &month(2026, 11))
                .unwrap()
                .into_iter()
                .map(|r| (r.name, r.spend.cents()))
                .collect()
        };
        assert_eq!(spend(&tx), [("utilities".to_owned(), 6500)]);
        assert_eq!(tx.budget_status(&month(2026, 11)).unwrap()[0].spent, Money::usd(6500));
        tx.update_transaction_category(&TransactionCategory { budget_category_id: dining.id, ..gas })
            .unwrap();
        assert_eq!(spend(&tx), [("utilities".to_owned(), 4000), ("dining".to_owned(), 2500)]);
        assert_eq!(tx.budget_status(&month(2026, 11)).unwrap()[0].spent, Money::usd(4000));
    }

    fn a_superseded_settlement_is_left_out_of_spend_and_budgets(db) {
        let mut tx = db.begin().unwrap();
        seed_linkable(&mut tx);
        let (shopping, tc) = seed_category(&mut tx, "shopping");
        tx.insert_budget(&budget(shopping.id, Some(10_000), day(2026, 11, 1))).unwrap();
        for id in ["d1", "d2", "s", "s2"] {
            classify(&mut tx, id, Some(tc.id));
        }
        let spent = |tx: &_| Tx::budget_status(tx, &month(2026, 11)).unwrap()[0].spent.cents();
        assert_eq!(spent(&tx), 8000);
        tx.add_link(&link("d1", "s", LinkMethod::Auto)).unwrap();
        tx.add_link(&link("d2", "s", LinkMethod::Auto)).unwrap();
        let rows = tx.spend_by_category(&month(2026, 11)).unwrap();
        assert_eq!((rows[0].spend.cents(), rows[0].count), (5000, 3));
        assert_eq!(spent(&tx), 5000);
        tx.remove_link("d1").unwrap();
        tx.remove_link("d2").unwrap();
        assert_eq!(spent(&tx), 8000);
    }

    fn budget_status_lists_budgets_of_the_periods_kind_in_effect_at_its_start(db) {
        let mut tx = db.begin().unwrap();
        seed_account(&mut tx);
        let (groceries, gtc) = seed_category(&mut tx, "groceries");
        let (dining, _) = seed_category(&mut tx, "Dining");
        let (weekly, _) = seed_category(&mut tx, "coffee");
        let (gone, _) = seed_category(&mut tx, "archived");
        tx.insert_budget(&budget(groceries.id, Some(60_000), day(2026, 11, 1))).unwrap();
        // Effective mid-month: applies from December.
        tx.insert_budget(&budget(groceries.id, Some(70_000), day(2026, 11, 15))).unwrap();
        tx.insert_budget(&budget(dining.id, Some(20_000), day(2026, 10, 1))).unwrap();
        tx.insert_budget(&Budget {
            period_kind: PeriodKind::Week,
            ..budget(weekly.id, Some(2_000), day(2026, 10, 1))
        })
        .unwrap();
        tx.insert_budget(&budget(gone.id, Some(1), day(2026, 10, 1))).unwrap();
        let mut archived = gone.clone();
        archived.archived_at = Some(t0());
        tx.update_category(&archived).unwrap();
        tx.upsert_transaction(&txn("g", "650", day(2026, 11, 10))).unwrap();
        classify(&mut tx, "g", Some(gtc.id));
        let rows = tx.budget_status(&month(2026, 11)).unwrap();
        let summary: Vec<_> = rows
            .iter()
            .map(|s| (s.category.name.as_str(), s.budget.cap.unwrap().cents(), s.spent.cents(),
                      s.remaining.cents()))
            .collect();
        assert_eq!(summary, [("Dining", 20_000, 0, 20_000), ("groceries", 60_000, 65_000, -5_000)]);
        assert!((rows[1].fraction - 65_000.0 / 60_000.0).abs() < 1e-12);
        assert!(rows[0].fraction.abs() < f64::EPSILON);
        let december = tx.budget_status(&month(2026, 12)).unwrap();
        assert_eq!(december[1].budget.cap, Some(Money::usd(70_000)));
        let week = Period::containing(PeriodKind::Week, day(2026, 11, 10), Weekday::Monday);
        let weekly_rows = tx.budget_status(&week).unwrap();
        assert_eq!(weekly_rows.len(), 1);
        assert_eq!(weekly_rows[0].category.name, "coffee");
    }

    fn the_monthly_trend_is_oldest_first_with_zero_months(db) {
        let mut tx = db.begin().unwrap();
        seed_account(&mut tx);
        tx.upsert_transaction(&txn("sep", "10", day(2026, 9, 5))).unwrap();
        tx.upsert_transaction(&txn("nov-1", "20", day(2026, 11, 1))).unwrap();
        tx.upsert_transaction(&txn("nov-2", "5", day(2026, 11, 30))).unwrap();
        tx.upsert_transaction(&txn("aug", "99", day(2026, 8, 31))).unwrap();
        let trend: Vec<_> = tx
            .monthly_trend(3, day(2026, 11, 22))
            .unwrap()
            .into_iter()
            .map(|m| (m.month.label(), m.spend.cents()))
            .collect();
        assert_eq!(trend, [
            ("2026-09".to_owned(), 1000),
            ("2026-10".to_owned(), 0),
            ("2026-11".to_owned(), 2500),
        ]);
        let err = tx.monthly_trend(0, day(2026, 11, 22)).unwrap_err();
        assert!(matches!(&err, Error::Invalid(m) if m == "months must be at least 1, got 0"));
    }
}

fn snapshot(account_id: &str, hours: i64, cents: i64) -> BalanceSnapshot {
    BalanceSnapshot {
        account_id: account_id.to_owned(),
        taken_at: t(hours),
        current: Some(Money::usd(cents)),
        available: None,
        limit: None,
    }
}

/// Details `d1` ($10), `d2` ($20) and settlements `s` ($30), `s2` ($20), in
/// November.
fn seed_linkable(tx: &mut impl Tx) {
    seed_account(tx);
    for (id, spend) in [("d1", "10"), ("d2", "20"), ("s", "30"), ("s2", "20")] {
        tx.upsert_transaction(&txn(id, spend, day(2026, 11, 10)))
            .unwrap();
    }
}
