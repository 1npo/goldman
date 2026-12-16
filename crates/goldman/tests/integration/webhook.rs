//! A webhook arriving at a running server: the message source, the sync it causes, and the
//! `job_finished` event on the server-sent event stream over TLS. What the jobs and the
//! webhook handler do is tested in `tests/unit/server/services.rs`.

use std::io::BufRead as _;
use std::sync::Arc;
use std::time::Duration;

use goldman::server::services::Services;
use jiff::civil::Weekday;
use jiff::tz::TimeZone;

use crate::fakes::services::{Backed, QueueSource, one_page, settings, setup};

#[test]
fn a_fake_webhook_produces_a_sync_and_an_event() {
    let s = setup(false);
    one_page(&s);
    let source = Arc::new(QueueSource::default());
    let events = goldman::server::Bus::new();
    let clock: Arc<dyn goldman::domain::Clock> =
        Arc::new(goldman::domain::SystemClock::new(TimeZone::UTC));
    let services = Arc::new(Services::new(
        Backed(s.rig.clone()),
        s.db.clone(),
        clock.clone(),
        settings(false),
        events.clone(),
    ));
    let dir = tempfile::tempdir().unwrap();
    let server = goldman::server::RunningServer::start(&goldman::server::ServerOptions {
        data_dir: dir.path().to_path_buf(),
        bind: std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
        port: 0,
        database: dir.path().join("goldman.db"),
        databases: Vec::new(),
        clock,
        week_start: Weekday::Monday,
        schedule: goldman::server::schedule::Schedule::default(),
        jobs: None,
        ops: None,
        config_text: None,
        schedule_file: None,
        schedule_table: toml::Table::new(),
        keep: None,
        poll: Duration::from_secs(5),
        events,
        listen: Some(goldman::server::Listen {
            source: source.clone(),
            handler: services,
            environment: "sandbox".to_owned(),
            timing: goldman::server::listener::Timing::new(0, 0),
        }),
    })
    .unwrap();
    let token = goldman::server::DeviceStore::new(dir.path())
        .add("test")
        .unwrap();
    let pem = std::fs::read(dir.path().join("server-cert.pem")).unwrap();
    let client = reqwest::blocking::Client::builder()
        .tls_certs_only([reqwest::Certificate::from_pem(&pem).unwrap()])
        .build()
        .unwrap();
    let response = client
        .get(format!("https://{}/api/v1/events", server.addr()))
        .bearer_auth(&token)
        .timeout(Duration::from_secs(20))
        .send()
        .unwrap();
    let mut lines = std::io::BufReader::new(response).lines();
    assert_eq!(lines.next().unwrap().unwrap(), "event: hello");

    source.queue.lock().unwrap().push(goldman::services::pubsub::InboundMessage {
        ack_id: "ack-1".to_owned(),
        data: br#"{"webhook_type":"TRANSACTIONS","webhook_code":"SYNC_UPDATES_AVAILABLE","item_id":"item-1","environment":"sandbox"}"#.to_vec(),
        attributes: std::collections::BTreeMap::default(),
        message_id: None,
        delivery_attempt: None,
    });

    let event = lines
        .map(Result::unwrap)
        .find(|l| l.starts_with("event:") && !l.contains("hello"))
        .unwrap();
    assert_eq!(event, "event: job_finished");
    assert_eq!(s.rig.plaid.called("sync_transactions").len(), 1);
    assert_eq!(*source.acked.lock().unwrap(), ["ack-1"]);
    server.stop();
}
