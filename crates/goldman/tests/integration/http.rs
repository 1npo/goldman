//! The real HTTP transport and the real clients, over loopback sockets. What each client
//! sends and how it reads answers is tested in `tests/unit/services/` with a fake
//! transport; this file checks only what a fake cannot: that bytes cross a socket.

use std::net::TcpListener;
use std::time::Duration;

use goldman::config::Env;
use goldman::config::PlaidEnvironment;
use goldman::domain::TransactionCategory;
use goldman::domain::classify::Classifier;
use goldman::secrets::Secret;
use goldman::services::jev::JevClient;
use goldman::services::plaid::{Plaid, PlaidClient, PlaidSettings};
use goldman::services::pubsub::{MessageSource, PubSubClient};
use goldman::system::{HttpRequest, HttpTransport, NetworkError, ReqwestTransport};
use serde_json::json;

use crate::harness::mock_http::{MockServer, Reply};
use crate::support::{SERVICE_ACCOUNT_KEY, account, day, txn};

mod transport {
    use super::*;

    #[test]
    fn a_request_is_a_json_post_with_its_headers_and_body() {
        let server = MockServer::start();
        server.reply("/echo", [Reply::json(&json!({"ok": true}))]);
        let request = HttpRequest::post_json(format!("{}/echo", server.url), &json!({"a": 1}))
            .header("X-Test", "yes")
            .bearer("tok");

        let response = ReqwestTransport::new(None).post(&request).unwrap();

        assert_eq!(response.status, 200);
        assert_eq!(response.body, r#"{"ok":true}"#);
        let received = server.only("/echo");
        assert_eq!(received.method, "POST");
        assert_eq!(received.headers["content-type"], "application/json");
        assert_eq!(received.headers["x-test"], "yes");
        assert_eq!(received.headers["authorization"], "Bearer tok");
        assert!(received.headers["user-agent"].starts_with("goldman/"));
        assert_eq!(received.json(), json!({"a": 1}));
    }

    #[test]
    fn an_error_status_is_an_answer_with_its_headers_and_body() {
        let server = MockServer::start();
        server.reply(
            "/busy",
            [Reply::status(429, "slow down").header("Retry-After", "7")],
        );
        let request = HttpRequest::post_json(format!("{}/busy", server.url), &json!({}));

        let response = ReqwestTransport::new(None).post(&request).unwrap();

        assert_eq!(response.status, 429);
        assert_eq!(response.body, "slow down");
        assert_eq!(response.header("retry-after"), Some("7"));
    }

    #[test]
    fn nothing_listening_is_a_connect_error() {
        let url = {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            format!("http://{}", listener.local_addr().unwrap())
        };
        let request = HttpRequest::post_json(url, &json!({}));

        let error = ReqwestTransport::new(None).post(&request).unwrap_err();

        assert!(error.connect, "{error:?}");
        assert!(!error.timed_out, "{error:?}");
    }

    #[test]
    fn a_server_that_never_answers_times_out_by_the_requests_own_limit() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let request = HttpRequest::post_json(
            format!("http://{}", listener.local_addr().unwrap()),
            &json!({}),
        )
        .timeout(Duration::from_millis(200));

        let error = ReqwestTransport::new(None).post(&request).unwrap_err();

        assert_eq!(
            error,
            NetworkError {
                timed_out: true,
                connect: false
            }
        );
    }
}

mod clients {
    use super::*;

    #[test]
    fn the_plaid_client_calls_a_server() {
        let server = MockServer::start();
        server.reply("/item/remove", [Reply::json(&json!({}))]);
        let client = PlaidClient::new(
            PlaidSettings {
                environment: PlaidEnvironment::Sandbox,
                country_codes: vec!["US".to_owned()],
                days_requested: 730,
                webhook_url: String::new(),
            },
            Secret::new("id".to_owned()),
            Secret::new("secret".to_owned()),
        )
        .with_base_url(&server.url);

        client
            .remove_item(&Secret::new("access-token".to_owned()))
            .unwrap();

        assert_eq!(server.only("/item/remove").headers["plaid-client-id"], "id");
    }

    #[test]
    fn the_jev_client_calls_a_server_and_waits_for_a_retry() {
        let server = MockServer::start();
        server.reply(
            "/v1/systemone",
            [
                Reply::status(503, "busy").header("retry-after-ms", "1"),
                Reply::json(&json!({
                    "model": "jev-test",
                    "answers": {"category": {"type": "choice", "choice": "dining", "confidence": 0.9}},
                })),
            ],
        );
        let client = JevClient::new(Secret::new("key".to_owned())).with_base_url(&server.url);
        let categories = [TransactionCategory {
            id: 2,
            ..TransactionCategory::new("dining", 9)
        }];

        let answer = client
            .classify(
                &txn("txn-1", "12.60", day(2026, 11, 20)),
                &categories,
                &account("acct-1", "item-1"),
            )
            .unwrap();

        assert_eq!(answer.transaction_category_id, 2);
        assert_eq!(server.received().len(), 2);
    }

    #[test]
    fn the_pubsub_client_acknowledges_through_a_server_with_a_signed_token() {
        let server = MockServer::start();
        let path = "/v1/projects/goldman-test/subscriptions/goldman-plaid:acknowledge";
        server.reply(path, [Reply::json(&json!({}))]);
        let client = PubSubClient::new(
            "goldman-plaid",
            Some(&Secret::new(SERVICE_ACCOUNT_KEY.clone())),
            &Env::default(),
        )
        .unwrap()
        .with_base_url(&server.url);

        client.ack(&["a-1"]).unwrap();

        let request = server.only(path);
        assert!(request.headers["authorization"].starts_with("Bearer "));
        assert_eq!(request.json(), json!({"ackIds": ["a-1"]}));
    }
}
