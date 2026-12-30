//! The Pub/Sub client over an in-memory transport, signing with a throwaway key.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use goldman::Error;
use goldman::config::Env;
use goldman::secrets::Secret;
use goldman::services::pubsub::{InboundMessage, MessageSource, PubSubClient};
use goldman::system::NetworkError;
use serde_json::{Value, json};

use crate::fakes::http::{FakeHttp, Reply};
use crate::support::SERVICE_ACCOUNT_KEY as KEY;

const PATH: &str = "projects/goldman-test/subscriptions/goldman-plaid";

fn build(key: &str, server: &Arc<FakeHttp>) -> goldman::Result<PubSubClient> {
    PubSubClient::with_transport(
        "goldman-plaid",
        Some(&Secret::new(key.to_owned())),
        &Env::default(),
        server.clone(),
    )
}

fn client(server: &Arc<FakeHttp>) -> PubSubClient {
    build(&KEY, server).unwrap().with_base_url(&server.url)
}

fn url(method: &str) -> String {
    format!("/v1/{PATH}:{method}")
}

fn refusal(status: u16, name: &str) -> Reply {
    Reply::status(
        status,
        &json!({"error": {"code": status, "status": name, "message": "no"}}).to_string(),
    )
}

const WAIT: Duration = Duration::from_secs(10);

#[test]
fn pulls_messages_with_a_token_signed_by_the_key() {
    let server = FakeHttp::start();
    server.reply(
        &url("pull"),
        [Reply::json(&json!({"receivedMessages": [
            {
                "ackId": "a-1",
                "message": {
                    "data": STANDARD.encode(br#"{"x": 1}"#),
                    "attributes": {"item_id": "item-1"},
                    "messageId": "m-1",
                },
                "deliveryAttempt": 2,
            },
            {"ackId": "a-2", "message": {}},
        ]}))],
    );
    let client = client(&server);

    let messages = client.pull(50, WAIT).unwrap();

    assert_eq!(client.describe(), PATH);
    assert_eq!(
        messages,
        [
            InboundMessage {
                ack_id: "a-1".to_owned(),
                data: br#"{"x": 1}"#.to_vec(),
                attributes: BTreeMap::from([("item_id".to_owned(), "item-1".to_owned())]),
                message_id: Some("m-1".to_owned()),
                delivery_attempt: Some(2),
            },
            InboundMessage {
                ack_id: "a-2".to_owned(),
                data: Vec::new(),
                attributes: BTreeMap::new(),
                message_id: None,
                delivery_attempt: None,
            },
        ]
    );
    let request = server.only(&url("pull"));
    assert_eq!(request.json(), json!({"maxMessages": 50}));
    assert_eq!(request.timeout, Some(WAIT));
    let jwt = request.headers["authorization"]
        .strip_prefix("Bearer ")
        .unwrap();
    let claims = jwt.split('.').nth(1).unwrap();
    let claims: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(claims).unwrap()).unwrap();
    assert_eq!(claims["scope"], "https://www.googleapis.com/auth/pubsub");
    assert_eq!(
        claims["iss"],
        "goldman-home@goldman-test.iam.gserviceaccount.com"
    );
}

/// SERVICES-B004.
#[test]
fn an_empty_or_timed_out_pull_is_no_messages() {
    let server = FakeHttp::start();
    server.reply(
        &url("pull"),
        [Reply::json(&json!({})), refusal(504, "DEADLINE_EXCEEDED")],
    );
    let client = client(&server);

    assert!(client.pull(50, WAIT).unwrap().is_empty());
    assert!(client.pull(50, WAIT).unwrap().is_empty());
}

#[test]
fn acknowledges_and_extends_and_does_nothing_without_ids() {
    let server = FakeHttp::start();
    server.reply(&url("acknowledge"), [Reply::json(&json!({}))]);
    server.reply(&url("modifyAckDeadline"), [Reply::json(&json!({}))]);
    let client = client(&server);

    client.ack(&[]).unwrap();
    client.extend(&[], 60).unwrap();
    assert!(server.received().is_empty());
    client.ack(&["a", "b"]).unwrap();
    client.extend(&["c"], 60).unwrap();

    assert_eq!(
        server.only(&url("acknowledge")).json(),
        json!({"ackIds": ["a", "b"]})
    );
    assert_eq!(
        server.only(&url("modifyAckDeadline")).json(),
        json!({"ackIds": ["c"], "ackDeadlineSeconds": 60})
    );
}

#[test]
fn failures_name_the_subscription_and_say_whether_to_retry() {
    for (status, name, transient) in [
        (503, "UNAVAILABLE", true),
        (500, "INTERNAL", true),
        (429, "RESOURCE_EXHAUSTED", true),
        (403, "PERMISSION_DENIED", false),
        (404, "NOT_FOUND", false),
    ] {
        let server = FakeHttp::start();
        server.reply(&url("pull"), [refusal(status, name)]);

        let error = client(&server).pull(50, WAIT).unwrap_err();

        assert_eq!(error.transient, transient, "{error}");
        assert!(
            error
                .message
                .starts_with(&format!("Pub/Sub pull on {PATH} failed: {name}: no")),
            "{error}"
        );
        assert_eq!(
            error.message.contains("roles/pubsub.subscriber"),
            status == 403,
            "{error}"
        );
    }
}

#[test]
fn no_connection_is_transient() {
    let server = FakeHttp::start();
    server.fail_with(NetworkError {
        connect: true,
        ..NetworkError::default()
    });
    let client = client(&server);

    assert!(client.ack(&["a"]).unwrap_err().transient);
    assert!(client.pull(1, WAIT).unwrap_err().transient);
}

#[test]
fn check_asks_only_whether_the_subscription_may_be_consumed() {
    let server = FakeHttp::start();
    server.reply(
        &url("testIamPermissions"),
        [
            Reply::json(&json!({"permissions": ["pubsub.subscriptions.consume"]})),
            Reply::json(&json!({})),
        ],
    );
    let client = client(&server);

    client.check().unwrap();
    let error = client.check().unwrap_err();

    assert!(!error.transient);
    assert!(
        error.message.contains("pubsub.subscriptions.consume"),
        "{error}"
    );
    let asked: Vec<String> = server.received().into_iter().map(|r| r.path).collect();
    assert_eq!(asked, vec![url("testIamPermissions"); 2]);
}

#[test]
fn a_bad_key_is_refused_without_echoing_it() {
    let no_project = r#"{"type": "service_account", "client_email": "someone@example.com"}"#;
    let incomplete = r#"{"project_id": "p", "client_email": "someone@example.com"}"#;
    for (key, expected) in [
        ("not json at all", "is not JSON"),
        ("[1, 2, 3, 4]", "service-account key object"),
        (no_project, "has no project_id"),
        (incomplete, "not a usable service-account key"),
    ] {
        let Err(Error::Secret(message)) = build(key, &FakeHttp::start()) else {
            panic!("{key} was accepted");
        };

        assert!(message.contains(expected), "{message}");
        assert!(!message.contains(key), "{message}");
        assert!(!message.contains("someone@"), "{message}");
    }
}

#[test]
fn a_pull_that_times_out_on_the_network_is_no_messages() {
    let server = FakeHttp::start();
    server.fail_with(NetworkError {
        timed_out: true,
        ..NetworkError::default()
    });

    assert!(client(&server).pull(50, WAIT).unwrap().is_empty());
}

#[test]
fn a_timeout_on_an_acknowledge_is_a_transient_error() {
    let server = FakeHttp::start();
    server.fail_with(NetworkError {
        timed_out: true,
        ..NetworkError::default()
    });

    let error = client(&server).ack(&["a"]).unwrap_err();

    assert!(error.transient);
    assert!(
        error.message.contains("network error: timed out"),
        "{error}"
    );
}

mod default_project {
    use goldman::config::Env;
    use goldman::services::pubsub::default_project;

    use crate::fakes::MemFs;

    fn env() -> Env {
        let mut env = Env::default();
        env.set("CLOUDSDK_CONFIG", "/gcloud");
        env
    }

    #[test]
    fn no_files_and_no_variables_name_no_project() {
        assert_eq!(default_project(&env(), &MemFs::new()), None);
    }

    #[test]
    fn the_active_gcloud_configuration_names_the_project() {
        let fs = MemFs::new();
        fs.put(
            "/gcloud/configurations/config_default",
            "[core]\nproject = from-gcloud\n",
        );

        assert_eq!(default_project(&env(), &fs).as_deref(), Some("from-gcloud"));
    }

    #[test]
    fn a_named_active_configuration_is_used_instead_of_default() {
        let fs = MemFs::new();
        fs.put("/gcloud/active_config", "work\n");
        fs.put(
            "/gcloud/configurations/config_work",
            "project = work-project\n",
        );
        fs.put("/gcloud/configurations/config_default", "project = other\n");

        assert_eq!(
            default_project(&env(), &fs).as_deref(),
            Some("work-project")
        );
    }

    #[test]
    fn the_credentials_file_beats_gcloud_configuration() {
        let fs = MemFs::new();
        fs.put(
            "/gcloud/configurations/config_default",
            "project = from-gcloud\n",
        );
        fs.put(
            "/gcloud/application_default_credentials.json",
            r#"{"type": "authorized_user", "quota_project_id": "from-file"}"#,
        );

        assert_eq!(default_project(&env(), &fs).as_deref(), Some("from-file"));
    }

    #[test]
    fn the_environment_beats_every_file() {
        let fs = MemFs::new();
        fs.put(
            "/gcloud/application_default_credentials.json",
            r#"{"project_id": "from-file"}"#,
        );
        let mut env = env();
        env.set("GOOGLE_CLOUD_PROJECT", "from-env");

        assert_eq!(default_project(&env, &fs).as_deref(), Some("from-env"));
    }
}
