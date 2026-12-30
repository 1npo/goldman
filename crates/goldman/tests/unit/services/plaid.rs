//! The Plaid client over an in-memory transport: what it sends, how it reads Plaid's
//! answers, and how it reports failures.

use std::sync::Arc;

use crate::fakes::http::{FakeHttp, Reply};
use goldman::config::PlaidEnvironment;
use goldman::domain::recurring::{Frequency, StreamStatus};
use goldman::domain::{Currency, Money};
use goldman::secrets::Secret;
use goldman::services::plaid::{
    AccountInfo, ItemInfo, Plaid, PlaidClient, PlaidSettings, PlaidTransaction, host,
};
use goldman::system::NetworkError;
use jiff::civil::date;
use serde_json::{Value, json};

const TOKEN: &str = "access-sandbox-00000000-test";

fn token() -> Secret {
    Secret::new(TOKEN.to_owned())
}

fn settings() -> PlaidSettings {
    PlaidSettings {
        environment: PlaidEnvironment::Sandbox,
        country_codes: vec!["US".to_owned(), "CA".to_owned()],
        days_requested: 730,
        webhook_url: String::new(),
    }
}

fn client_with(server: &Arc<FakeHttp>, settings: PlaidSettings) -> PlaidClient {
    PlaidClient::with_transport(
        settings,
        Secret::new("fake-client-id".to_owned()),
        Secret::new("fake-plaid-secret".to_owned()),
        server.clone(),
    )
    .with_base_url(&server.url)
}

fn client(server: &Arc<FakeHttp>) -> PlaidClient {
    client_with(server, settings())
}

/// A recorded Plaid answer, embedded at build time so the test reads no file.
fn fixture(name: &str) -> Value {
    let text = match name {
        "sync_mixed_page" => include_str!("../../fixtures/plaid/sync_mixed_page.json"),
        "recurring_get" => include_str!("../../fixtures/plaid/recurring_get.json"),
        "sandbox_sync_initial_1" => {
            include_str!("../../fixtures/plaid/sandbox_sync_initial_1.json")
        }
        "sandbox_sync_initial_2" => {
            include_str!("../../fixtures/plaid/sandbox_sync_initial_2.json")
        }
        "sandbox_sync_initial_3" => {
            include_str!("../../fixtures/plaid/sandbox_sync_initial_3.json")
        }
        "sandbox_sync_initial_4" => {
            include_str!("../../fixtures/plaid/sandbox_sync_initial_4.json")
        }
        "sandbox_sync_initial_5" => {
            include_str!("../../fixtures/plaid/sandbox_sync_initial_5.json")
        }
        "sandbox_sync_initial_6" => {
            include_str!("../../fixtures/plaid/sandbox_sync_initial_6.json")
        }
        "sandbox_sync_initial_7" => {
            include_str!("../../fixtures/plaid/sandbox_sync_initial_7.json")
        }
        "sandbox_sync_initial_8" => {
            include_str!("../../fixtures/plaid/sandbox_sync_initial_8.json")
        }
        "sandbox_sync_initial_9" => {
            include_str!("../../fixtures/plaid/sandbox_sync_initial_9.json")
        }
        "sandbox_sync_initial_10" => {
            include_str!("../../fixtures/plaid/sandbox_sync_initial_10.json")
        }
        "sandbox_sync_initial_11" => {
            include_str!("../../fixtures/plaid/sandbox_sync_initial_11.json")
        }
        "sandbox_sync_initial_12" => {
            include_str!("../../fixtures/plaid/sandbox_sync_initial_12.json")
        }
        "sandbox_sync_initial_13" => {
            include_str!("../../fixtures/plaid/sandbox_sync_initial_13.json")
        }
        "sandbox_sync_initial_14" => {
            include_str!("../../fixtures/plaid/sandbox_sync_initial_14.json")
        }
        other => panic!("no fixture named {other}"),
    };
    serde_json::from_str(text).unwrap()
}

fn serving(path: &str, body: &Value) -> Arc<FakeHttp> {
    let server = FakeHttp::start();
    server.reply(path, [Reply::json(body)]);
    server
}

fn failing(status: u16, body: &str) -> Arc<FakeHttp> {
    let server = FakeHttp::start();
    for path in [
        "/item/get",
        "/transactions/recurring/get",
        "/transactions/sync",
    ] {
        server.reply(path, [Reply::status(status, body)]);
    }
    server
}

fn usd(cents: i64) -> Money {
    Money::new(cents, Currency::USD)
}

mod requests {
    use super::*;

    #[test]
    fn every_call_sends_the_credentials_in_headers_and_the_body_as_json() {
        let server = serving("/item/remove", &json!({}));

        client(&server).remove_item(&token()).unwrap();

        let request = server.only("/item/remove");
        assert_eq!(request.headers["plaid-client-id"], "fake-client-id");
        assert_eq!(request.headers["plaid-secret"], "fake-plaid-secret");
        assert_eq!(request.headers["plaid-version"], "2020-09-14");
        assert_eq!(request.json(), json!({"access_token": TOKEN}));
    }

    #[test]
    fn the_host_follows_the_environment() {
        assert_eq!(host(PlaidEnvironment::Sandbox), "https://sandbox.plaid.com");
        assert_eq!(
            host(PlaidEnvironment::Production),
            "https://production.plaid.com"
        );
    }
}

mod link_token {
    use super::*;

    fn link_server() -> Arc<FakeHttp> {
        serving(
            "/link/token/create",
            &json!({"link_token": "link-sandbox-1"}),
        )
    }

    #[test]
    fn a_new_item_asks_for_transactions() {
        let server = link_server();

        let token = client(&server)
            .create_link_token("goldman-local", None)
            .unwrap();

        assert_eq!(token, "link-sandbox-1");
        assert_eq!(
            server.only("/link/token/create").json(),
            json!({
                "client_name": "goldman",
                "language": "en",
                "country_codes": ["US", "CA"],
                "user": {"client_user_id": "goldman-local"},
                "products": ["transactions"],
                "transactions": {"days_requested": 730},
            })
        );
    }

    #[test]
    fn update_mode_sends_the_access_token_and_no_products() {
        let server = link_server();

        client(&server)
            .create_link_token("goldman-local", Some(&token()))
            .unwrap();

        let request = server.only("/link/token/create").json();
        assert_eq!(request["access_token"], TOKEN);
        assert_eq!(
            request["update"],
            json!({"account_selection_enabled": true})
        );
        assert!(request.get("products").is_none());
        assert!(request.get("transactions").is_none());
    }

    #[test]
    fn the_webhook_is_sent_when_set() {
        let server = link_server();
        let configured = client_with(
            &server,
            PlaidSettings {
                webhook_url: "https://relay.example/plaid".to_owned(),
                ..settings()
            },
        );

        configured.create_link_token("goldman-local", None).unwrap();

        let request = server.only("/link/token/create").json();
        assert_eq!(request["webhook"], "https://relay.example/plaid");
        assert!(request.get("redirect_uri").is_none());
    }
}

mod items {
    use super::*;

    #[test]
    fn exchanging_a_public_token_gives_the_item_and_its_access_token() {
        let server = serving(
            "/item/public_token/exchange",
            &json!({"item_id": "item-1", "access_token": TOKEN}),
        );

        let (item_id, access_token) = client(&server)
            .exchange_public_token("public-sandbox-1")
            .unwrap();

        assert_eq!(item_id, "item-1");
        assert_eq!(access_token, token());
        assert_eq!(
            server.only("/item/public_token/exchange").json(),
            json!({"public_token": "public-sandbox-1"})
        );
    }

    #[test]
    fn get_item_reads_the_institution_and_error() {
        let server = serving(
            "/item/get",
            &json!({"item": {"item_id": "item-1", "institution_id": "ins_109508",
                             "error": {"error_code": "ITEM_LOGIN_REQUIRED"}}}),
        );

        let item = client(&server).get_item(&token()).unwrap();

        assert_eq!(
            item,
            ItemInfo {
                item_id: "item-1".to_owned(),
                institution_id: Some("ins_109508".to_owned()),
                error_code: Some("ITEM_LOGIN_REQUIRED".to_owned()),
            }
        );
    }

    #[test]
    fn an_item_without_error_or_institution() {
        let server = serving(
            "/item/get",
            &json!({"item": {"item_id": "item-1", "error": null}}),
        );

        let item = client(&server).get_item(&token()).unwrap();

        assert_eq!(item.institution_id, None);
        assert_eq!(item.error_code, None);
    }

    #[test]
    fn the_institution_name_is_looked_up_in_the_configured_countries() {
        let server = serving(
            "/institutions/get_by_id",
            &json!({"institution": {"name": "First Platypus Bank"}}),
        );

        let name = client(&server).institution_name("ins_109508").unwrap();

        assert_eq!(name.as_deref(), Some("First Platypus Bank"));
        assert_eq!(
            server.only("/institutions/get_by_id").json(),
            json!({"institution_id": "ins_109508", "country_codes": ["US", "CA"]})
        );
    }

    #[test]
    fn update_webhook_sends_the_url() {
        let server = serving("/item/webhook/update", &json!({}));

        client(&server)
            .update_webhook(&token(), "https://relay.example/plaid")
            .unwrap();

        assert_eq!(
            server.only("/item/webhook/update").json(),
            json!({"access_token": TOKEN, "webhook": "https://relay.example/plaid"})
        );
    }

    #[test]
    fn refresh_sends_the_access_token() {
        let server = serving("/transactions/refresh", &json!({}));

        client(&server).refresh_transactions(&token()).unwrap();

        assert_eq!(
            server.only("/transactions/refresh").json(),
            json!({"access_token": TOKEN})
        );
    }
}

mod sandbox {
    use super::*;

    #[test]
    fn reset_login_sends_the_access_token() {
        let server = serving("/sandbox/item/reset_login", &json!({}));

        client(&server).sandbox_reset_login(&token()).unwrap();

        assert_eq!(
            server.only("/sandbox/item/reset_login").json(),
            json!({"access_token": TOKEN})
        );
    }

    #[test]
    fn fire_webhook_sends_the_transactions_type_and_code() {
        let server = serving("/sandbox/item/fire_webhook", &json!({}));

        client(&server)
            .sandbox_fire_webhook(&token(), "SYNC_UPDATES_AVAILABLE")
            .unwrap();

        assert_eq!(
            server.only("/sandbox/item/fire_webhook").json(),
            json!({"access_token": TOKEN, "webhook_type": "TRANSACTIONS",
                   "webhook_code": "SYNC_UPDATES_AVAILABLE"})
        );
    }

    #[test]
    fn both_refuse_outside_the_sandbox_without_calling_plaid() {
        let server = FakeHttp::start();
        let production = client_with(
            &server,
            PlaidSettings {
                environment: PlaidEnvironment::Production,
                ..settings()
            },
        );

        let reset = production.sandbox_reset_login(&token()).unwrap_err();
        let fire = production
            .sandbox_fire_webhook(&token(), "SYNC_UPDATES_AVAILABLE")
            .unwrap_err();

        assert_eq!(
            reset.to_string(),
            "sandbox/item/reset_login works only in the sandbox"
        );
        assert_eq!(
            fire.to_string(),
            "sandbox/item/fire_webhook works only in the sandbox"
        );
        assert!(server.received().is_empty());
    }
}

mod accounts {
    use super::*;

    #[test]
    fn accounts_are_read_with_optional_fields() {
        let server = serving(
            "/accounts/get",
            &json!({"accounts": [
                {"account_id": "acc-1", "name": "Plaid Checking",
                 "official_name": "Plaid Gold Standard 0% Interest Checking",
                 "mask": "0000", "type": "depository", "subtype": "checking"},
                {"account_id": "acc-2", "name": "Plaid Credit Card", "mask": "3333",
                 "type": "credit", "subtype": null},
            ]}),
        );

        let accounts = client(&server).get_accounts(&token()).unwrap();

        assert_eq!(
            accounts,
            [
                AccountInfo {
                    account_id: "acc-1".to_owned(),
                    name: "Plaid Checking".to_owned(),
                    official_name: Some("Plaid Gold Standard 0% Interest Checking".to_owned()),
                    mask: Some("0000".to_owned()),
                    kind: "depository".to_owned(),
                    subtype: Some("checking".to_owned()),
                    current_balance: None,
                    available_balance: None,
                    credit_limit: None,
                },
                AccountInfo {
                    account_id: "acc-2".to_owned(),
                    name: "Plaid Credit Card".to_owned(),
                    official_name: None,
                    mask: Some("3333".to_owned()),
                    kind: "credit".to_owned(),
                    subtype: None,
                    current_balance: None,
                    available_balance: None,
                    credit_limit: None,
                },
            ]
        );
    }

    fn with_balances(balances: &[Value]) -> Arc<FakeHttp> {
        let accounts: Vec<Value> = balances
            .iter()
            .enumerate()
            .map(|(n, b)| {
                json!({"account_id": format!("acc-{n}"), "name": "Account",
                       "type": if n == 0 { "depository" } else { "credit" }, "balances": b})
            })
            .collect();
        serving("/accounts/get", &json!({ "accounts": accounts }))
    }

    #[test]
    fn balances_are_kept_in_plaids_sign() {
        let server = with_balances(&[
            json!({"current": 110.5, "available": 100, "limit": null, "iso_currency_code": "USD"}),
            json!({"current": 420.0, "available": 4580.0, "limit": 5000.0}),
        ]);

        let accounts = client(&server).get_accounts(&token()).unwrap();

        let (checking, card) = (&accounts[0], &accounts[1]);
        assert_eq!(checking.current_balance, Some(usd(11050)));
        assert_eq!(checking.available_balance, Some(usd(10000)));
        assert_eq!(checking.credit_limit, None);
        assert_eq!(card.current_balance, Some(usd(42000)));
        assert_eq!(card.credit_limit, Some(usd(500_000)));
    }

    #[test]
    fn a_negative_balance_and_its_currency_are_kept() {
        let server = with_balances(&[
            json!({"current": -25.1, "available": null, "iso_currency_code": "CAD"}),
        ]);

        let accounts = client(&server).get_accounts(&token()).unwrap();

        let cad = Currency::new("CAD").unwrap();
        assert_eq!(accounts[0].current_balance, Some(Money::new(-2510, cad)));
        assert_eq!(accounts[0].available_balance, None);
    }

    #[test]
    fn no_balances_object_means_no_balances() {
        let server = serving(
            "/accounts/get",
            &json!({"accounts": [{"account_id": "a", "name": "A", "type": "other"}]}),
        );

        let accounts = client(&server).get_accounts(&token()).unwrap();

        assert_eq!(accounts[0].current_balance, None);
    }
}

mod sync {
    use super::*;

    fn mixed() -> Arc<FakeHttp> {
        serving("/transactions/sync", &fixture("sync_mixed_page"))
    }

    #[test]
    fn the_first_call_sends_no_cursor_and_asks_for_500() {
        let server = mixed();

        client(&server).sync_transactions(&token(), None).unwrap();

        assert_eq!(
            server.only("/transactions/sync").json(),
            json!({"access_token": TOKEN, "count": 500})
        );
    }

    #[test]
    fn a_later_call_sends_the_cursor() {
        let server = mixed();

        client(&server)
            .sync_transactions(&token(), Some("cursor-1"))
            .unwrap();

        assert_eq!(
            server.only("/transactions/sync").json()["cursor"],
            "cursor-1"
        );
    }

    #[test]
    fn a_purchase_is_negative_money_with_its_dates_and_category() {
        let page = client(&mixed()).sync_transactions(&token(), None).unwrap();

        let purchase = &page.added[0];
        assert_eq!(
            purchase,
            &PlaidTransaction {
                transaction_id: "txn-posted-1".to_owned(),
                account_id: "acct-checking".to_owned(),
                pending_transaction_id: Some("txn-pending-1".to_owned()),
                amount: usd(-1234),
                date: date(2026, 11, 20),
                authorized_date: Some(date(2026, 11, 19)),
                name: "TRADER JOES #123".to_owned(),
                merchant_name: Some("Trader Joe's".to_owned()),
                pfc_primary: Some("FOOD_AND_DRINK".to_owned()),
                pfc_detailed: Some("FOOD_AND_DRINK_GROCERIES".to_owned()),
                pending: false,
                raw_json: purchase.raw_json.clone(),
            }
        );
    }

    #[test]
    fn a_deposit_is_positive_and_missing_fields_are_none() {
        let page = client(&mixed()).sync_transactions(&token(), None).unwrap();

        let deposit = &page.added[1];
        assert_eq!(deposit.amount, usd(50000));
        assert_eq!(deposit.authorized_date, None);
        assert_eq!(deposit.merchant_name, None);
        assert_eq!(deposit.pfc_primary, None);
        assert_eq!(deposit.pfc_detailed, None);
    }

    #[test]
    fn raw_json_is_the_whole_record_as_python_wrote_it() {
        let server = serving(
            "/transactions/sync",
            &json!({"added": [{
                "transaction_id": "t", "account_id": "a", "amount": 12.5, "count": -500,
                "date": "2026-11-20", "name": "CAFÉ 😀", "pending": false,
                "nested": {"z": null, "b": [1.0, "x\"\\\n\u{7f}"]},
                "iso_currency_code": "USD",
            }], "next_cursor": "c", "has_more": false}),
        );

        let page = client(&server).sync_transactions(&token(), None).unwrap();

        // json.dumps(record, sort_keys=True): sorted keys, ", " and ": ", ASCII only,
        // floats as repr, integers as integers.
        assert_eq!(
            page.added[0].raw_json,
            r#"{"account_id": "a", "amount": 12.5, "count": -500, "date": "2026-11-20", "iso_currency_code": "USD", "name": "CAF\u00c9 \ud83d\ude00", "nested": {"b": [1.0, "x\"\\\n\u007f"], "z": null}, "pending": false, "transaction_id": "t"}"#
        );
    }

    /// The Python SDK typed these fields before goldman wrote the record: floats
    /// (`amount`, `running_balance`, `location.lat`, `location.lon`) and datetimes
    /// (`datetime`, `authorized_datetime`, written back by `isoformat()`). The expected
    /// text is what plaid-python 47 gave for each input.
    #[test]
    fn raw_json_writes_the_sdk_typed_fields_as_python_did() {
        let server = serving(
            "/transactions/sync",
            &json!({"added": [{
                "transaction_id": "t", "account_id": "a", "amount": 5, "count": 3,
                "running_balance": -12, "location": {"lat": 40, "lon": -73.5, "zip": 10001},
                "date": "2026-11-20", "name": "n", "pending": false,
                "iso_currency_code": "USD",
                "datetime": "2026-11-20T12:00:00Z",
                "authorized_datetime": "2026-11-20T12:00:00.1234567+0530",
            }, {
                "transaction_id": "u", "account_id": "a", "amount": 0,
                "date": "2026-11-20", "name": "n", "pending": false,
                "iso_currency_code": "USD",
                "datetime": "2026-11-20T07:00:00.5-05:00",
                "authorized_datetime": "2026-11-20T12:00:00",
            }, {
                "transaction_id": "v", "account_id": "a", "amount": 1,
                "date": "2026-11-20", "name": "n", "pending": false,
                "iso_currency_code": "USD",
                "datetime": null, "authorized_datetime": "2026-11-20T12:00:00.000Z",
            }], "next_cursor": "c", "has_more": false}),
        );

        let page = client(&server).sync_transactions(&token(), None).unwrap();

        let raw: Vec<&str> = page.added.iter().map(|t| t.raw_json.as_str()).collect();
        assert_eq!(
            raw,
            [
                r#"{"account_id": "a", "amount": 5.0, "authorized_datetime": "2026-11-20T12:00:00.123456+05:30", "count": 3, "date": "2026-11-20", "datetime": "2026-11-20T12:00:00+00:00", "iso_currency_code": "USD", "location": {"lat": 40.0, "lon": -73.5, "zip": 10001}, "name": "n", "pending": false, "running_balance": -12.0, "transaction_id": "t"}"#,
                r#"{"account_id": "a", "amount": 0.0, "authorized_datetime": "2026-11-20T12:00:00", "date": "2026-11-20", "datetime": "2026-11-20T07:00:00.500000-05:00", "iso_currency_code": "USD", "name": "n", "pending": false, "transaction_id": "u"}"#,
                r#"{"account_id": "a", "amount": 1.0, "authorized_datetime": "2026-11-20T12:00:00+00:00", "date": "2026-11-20", "datetime": null, "iso_currency_code": "USD", "name": "n", "pending": false, "transaction_id": "v"}"#,
            ]
        );
    }

    #[test]
    fn modified_removed_accounts_and_paging() {
        let page = client(&mixed()).sync_transactions(&token(), None).unwrap();

        let modified: Vec<_> = page
            .modified
            .iter()
            .map(|t| t.transaction_id.as_str())
            .collect();
        assert_eq!(modified, ["txn-coffee-1"]);
        assert!(page.modified[0].pending);
        assert_eq!(page.removed, ["txn-pending-1"]);
        assert_eq!(
            page.accounts,
            [AccountInfo {
                account_id: "acct-checking".to_owned(),
                name: "Plaid Checking".to_owned(),
                official_name: Some("Plaid Gold Standard 0% Interest Checking".to_owned()),
                mask: Some("0000".to_owned()),
                kind: "depository".to_owned(),
                subtype: Some("checking".to_owned()),
                current_balance: Some(usd(11000)),
                available_balance: Some(usd(10000)),
                credit_limit: None,
            }]
        );
        assert_eq!(page.next_cursor, "cursor-after-mixed-page");
        assert!(!page.has_more);
    }

    #[test]
    fn another_currency_is_kept() {
        let mut data = fixture("sync_mixed_page");
        data["added"][0]["iso_currency_code"] = json!("CAD");
        let server = serving("/transactions/sync", &data);

        let page = client(&server).sync_transactions(&token(), None).unwrap();

        assert_eq!(
            page.added[0].amount,
            Money::new(-1234, Currency::new("CAD").unwrap())
        );
    }

    #[test]
    fn no_currency_means_usd() {
        let mut data = fixture("sync_mixed_page");
        data["added"][0]["iso_currency_code"] = Value::Null;
        let server = serving("/transactions/sync", &data);

        let page = client(&server).sync_transactions(&token(), None).unwrap();

        assert_eq!(page.added[0].amount, usd(-1234));
    }

    #[test]
    fn the_recorded_sandbox_pages_all_parse() {
        for n in 1..=14 {
            let server = serving(
                "/transactions/sync",
                &fixture(&format!("sandbox_sync_initial_{n}")),
            );
            let page = client(&server).sync_transactions(&token(), None).unwrap();
            assert_eq!(page.has_more, n < 14, "page {n}");
            assert!(!page.added.is_empty(), "page {n}");
        }
    }

    #[test]
    fn mutation_during_pagination_keeps_plaids_code_and_is_not_transient() {
        let server = failing(
            400,
            r#"{"error_type": "TRANSACTIONS_ERROR",
                "error_code": "TRANSACTIONS_SYNC_MUTATION_DURING_PAGINATION",
                "error_message": "Underlying transaction data changed"}"#,
        );

        let error = client(&server)
            .sync_transactions(&token(), Some("cursor-1"))
            .unwrap_err();

        assert_eq!(
            error.code.as_deref(),
            Some("TRANSACTIONS_SYNC_MUTATION_DURING_PAGINATION")
        );
        assert!(!error.transient);
    }
}

mod recurring {
    use super::*;

    fn recurring() -> Arc<FakeHttp> {
        serving("/transactions/recurring/get", &fixture("recurring_get"))
    }

    #[test]
    fn sends_the_token_and_account_ids() {
        let server = recurring();

        client(&server)
            .recurring_transactions(&token(), &["acct-1".to_owned(), "acct-2".to_owned()])
            .unwrap();

        assert_eq!(
            server.only("/transactions/recurring/get").json(),
            json!({"access_token": TOKEN, "account_ids": ["acct-1", "acct-2"]})
        );
    }

    #[test]
    fn outflows_come_first_then_inflows() {
        let streams = client(&recurring())
            .recurring_transactions(&token(), &["acct-1".to_owned()])
            .unwrap();

        let names: Vec<_> = streams.iter().map(|s| (s.name(), s.inflow)).collect();
        assert_eq!(
            names,
            [
                ("Netflix", false),
                ("Allstate", false),
                ("OLD GYM", false),
                ("ACME PAYROLL", true)
            ]
        );
    }

    #[test]
    fn a_charge_is_negative_and_a_deposit_positive() {
        let streams = client(&recurring())
            .recurring_transactions(&token(), &["acct-1".to_owned()])
            .unwrap();

        let amount = |id: &str| {
            streams
                .iter()
                .find(|s| s.stream_id == id)
                .unwrap()
                .average_amount
        };
        assert_eq!(amount("stream-netflix"), usd(-1549));
        assert_eq!(amount("stream-pay"), usd(240_000));
    }

    #[test]
    fn frequency_status_and_dates_are_read() {
        let streams = client(&recurring())
            .recurring_transactions(&token(), &["acct-1".to_owned()])
            .unwrap();

        let (netflix, gym) = (&streams[0], &streams[2]);
        assert_eq!(netflix.frequency, Frequency::Monthly);
        assert_eq!(netflix.status, StreamStatus::Mature);
        assert!(netflix.is_active);
        assert_eq!(netflix.first_date, date(2026, 1, 5));
        assert_eq!(netflix.predicted_next_date, Some(date(2026, 12, 5)));
        assert_eq!(gym.status, StreamStatus::Tombstoned);
        assert!(!gym.is_active);
        assert_eq!(gym.predicted_next_date, None);
    }

    #[test]
    fn a_plaid_error_is_a_plaid_error() {
        let server = failing(400, r#"{"error_code": "PRODUCTS_NOT_SUPPORTED"}"#);

        let error = client(&server)
            .recurring_transactions(&token(), &["acct-1".to_owned()])
            .unwrap_err();

        assert_eq!(error.code.as_deref(), Some("PRODUCTS_NOT_SUPPORTED"));
    }
}

mod errors {
    use super::*;

    #[test]
    fn the_message_names_the_call_the_code_and_plaids_explanation() {
        let server = FakeHttp::start();
        server.reply(
            "/item/public_token/exchange",
            [Reply::status(
                400,
                r#"{"error_type": "INVALID_INPUT", "error_code": "INVALID_PUBLIC_TOKEN",
                    "error_message": "provided public token is expired"}"#,
            )],
        );

        let error = client(&server)
            .exchange_public_token("public-sandbox-1")
            .unwrap_err();

        assert_eq!(error.code.as_deref(), Some("INVALID_PUBLIC_TOKEN"));
        assert!(!error.transient);
        assert_eq!(
            error.to_string(),
            "Plaid item/public_token/exchange failed (INVALID_PUBLIC_TOKEN): \
             provided public token is expired"
        );
    }

    #[test]
    fn without_a_code_the_status_is_named() {
        let error = client(&failing(502, "Bad gateway"))
            .get_item(&token())
            .unwrap_err();

        assert_eq!(error.code, None);
        assert!(
            error
                .to_string()
                .starts_with("Plaid item/get failed (502): ")
        );
    }

    #[test]
    fn login_required_is_recognised() {
        let server = failing(
            400,
            r#"{"error_type": "ITEM_ERROR", "error_code": "ITEM_LOGIN_REQUIRED"}"#,
        );

        let error = client(&server).get_item(&token()).unwrap_err();

        assert!(error.is_login_required());
        assert!(!error.transient);
    }

    #[test]
    fn rate_limits_outages_and_institution_errors_are_transient() {
        let cases = [
            (
                429,
                r#"{"error_type": "RATE_LIMIT_EXCEEDED", "error_code": "RATE_LIMIT"}"#,
            ),
            (
                500,
                r#"{"error_type": "API_ERROR", "error_code": "INTERNAL_SERVER_ERROR"}"#,
            ),
            (
                400,
                r#"{"error_type": "INSTITUTION_ERROR", "error_code": "INSTITUTION_DOWN"}"#,
            ),
            (502, "Bad gateway"),
        ];
        for (status, body) in cases {
            let error = client(&failing(status, body))
                .get_item(&token())
                .unwrap_err();
            assert!(error.transient, "{status} {body}");
        }
    }

    #[test]
    fn a_network_error_is_transient() {
        let server = FakeHttp::start();
        server.fail_with(NetworkError {
            connect: true,
            ..NetworkError::default()
        });

        let error = client(&server).get_item(&token()).unwrap_err();

        assert!(error.transient);
        assert!(
            error
                .to_string()
                .starts_with("Plaid item/get failed: network error"),
            "{error}"
        );
    }

    /// SERVICES-B001.
    #[test]
    fn the_message_never_contains_the_access_token() {
        let server = failing(
            400,
            &format!(
                r#"{{"error_type": "INVALID_INPUT", "error_code": "INVALID_ACCESS_TOKEN",
                     "error_message": "bad token {TOKEN}"}}"#
            ),
        );

        let error = client(&server).get_item(&token()).unwrap_err();

        assert!(!error.to_string().contains(TOKEN), "{error}");
        assert!(!format!("{error:?}").contains(TOKEN), "{error:?}");
    }
}
