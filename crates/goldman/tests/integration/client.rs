//! The API client against a real server over TLS: the fingerprint probe, the pin, the
//! event stream, and finding the server with multicast DNS.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::time::Duration;

use goldman::client::{Client, PinnedTransport, probe};
use goldman::domain::FixedClock;
use goldman::server::{Bus, DeviceStore, Event, RunningServer, ServerOptions};
use goldman::storage::SqliteDb;
use jiff::civil::Weekday;
use jiff::tz::TimeZone;
use serde_json::Value;

use crate::support::t0;

struct Running {
    server: RunningServer,
    token: String,
    events: Bus,
    _dir: tempfile::TempDir,
}

impl Running {
    fn start() -> Self {
        Self::start_with_log(None)
    }

    /// With `log`, a server that keeps a log, and has these lines in it already.
    fn start_with_log(log: Option<&str>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        if let Some(lines) = log {
            std::fs::create_dir(dir.path().join("logs")).unwrap();
            std::fs::write(dir.path().join("logs").join("server.jsonl"), lines).unwrap();
        }
        let db = SqliteDb::open(&dir.path().join("goldman.db")).unwrap();
        let events = Bus::new();
        let server = RunningServer::start(&ServerOptions {
            data_dir: dir.path().to_path_buf(),
            bind: IpAddr::V4(Ipv4Addr::LOCALHOST),
            port: 0,
            database: db.path().to_path_buf(),
            databases: Vec::new(),
            clock: Arc::new(FixedClock::new(t0(), TimeZone::UTC)),
            week_start: Weekday::Monday,
            schedule: goldman::server::schedule::Schedule::default(),
            jobs: None,
            poll: Duration::from_secs(1),
            events: events.clone(),
            listen: None,
            ops: None,
            config_text: Some("# served\n".to_owned()),
            schedule_file: None,
            schedule_table: toml::Table::new(),
            keep: log.map(|_| Arc::new(goldman::system::OsFs) as Arc<dyn goldman::system::Fs>),
        })
        .unwrap();
        let token = DeviceStore::new(dir.path()).add("laptop").unwrap();
        Self {
            server,
            token,
            events,
            _dir: dir,
        }
    }

    fn url(&self) -> String {
        format!("https://{}", self.server.addr())
    }

    fn client(&self, pin: &str) -> Client {
        Client::new(
            Box::new(PinnedTransport::new(&self.url(), pin).unwrap()),
            self.token.clone(),
        )
    }
}

#[test]
fn probe_reads_the_fingerprint_the_server_printed() {
    let server = Running::start();

    assert_eq!(probe(&server.url()).unwrap(), server.server.fingerprint());
}

#[test]
fn the_pinned_certificate_is_trusted_whatever_its_name() {
    let server = Running::start();
    // The certificate names 127.0.0.1, not this alias; the pin is all that counts.
    let url = format!("https://localhost:{}", server.server.addr().port());
    let client = Client::new(
        Box::new(PinnedTransport::new(&url, server.server.fingerprint()).unwrap()),
        server.token.clone(),
    );

    let about: Value = client.get("/about").unwrap();

    assert_eq!(about["device"], "laptop");
    assert_eq!(client.take_notice(), None);
}

#[test]
fn another_certificate_is_refused_before_anything_is_sent() {
    let server = Running::start();
    let wrong = "00".repeat(32);

    let err = server.client(&wrong).get::<Value>("/about").unwrap_err();

    assert_eq!(
        err.to_string(),
        format!(
            "The server at {} presented a certificate that does not match the one this \
             machine trusts. If the server was reinstalled, run goldman connect again.",
            server.url()
        )
    );
}

#[test]
fn nothing_listening_is_a_connection_error() {
    let server = Running::start();
    let url = server.url();
    let pin = server.server.fingerprint().to_owned();
    drop(server);

    let err = Client::new(
        Box::new(PinnedTransport::new(&url, &pin).unwrap()),
        "t".to_owned(),
    )
    .get::<Value>("/about")
    .unwrap_err();

    assert_eq!(
        err.to_string(),
        format!("Cannot reach the server at {url}: cannot connect")
    );
}

#[test]
fn a_device_deletes_its_own_token_over_the_pinned_connection() {
    let server = Running::start();
    let client = server.client(server.server.fingerprint());

    client.delete_own_token().unwrap();

    let err = client.get::<Value>("/about").unwrap_err();
    assert_eq!(err.to_string(), "A valid device token is required");
    // Asked again, the refusal of the token means it is gone already.
    client.delete_own_token().unwrap();
}

#[test]
fn the_event_stream_follows_the_server() {
    let server = Running::start();
    let mut events = server
        .client(server.server.fingerprint())
        .events(std::time::Duration::from_secs(90))
        .unwrap();

    assert_eq!(events.next().unwrap().unwrap().name, "hello");
    server.events.send(Event::BudgetChanged);
    let next = events.next().unwrap().unwrap();

    assert_eq!(next.name, "budget_changed");
    assert_eq!(next.data, r#"{"type":"budget_changed"}"#);
}

#[test]
fn the_log_stream_starts_with_what_the_server_kept() {
    let line = r#"{"time":"2026-12-16T07:00:00Z","level":"ERROR","message":"disk full"}"#;
    let server = Running::start_with_log(Some(&format!("{line}\n")));
    let client = server.client(server.server.fingerprint());

    let start = client
        .follow_logs("ERROR", 10)
        .unwrap()
        .next()
        .unwrap()
        .unwrap();

    assert_eq!(start.name, "start");
    let data: Value = serde_json::from_str(&start.data).unwrap();
    assert_eq!(data["entries"][0]["message"], "disk full");
    // Reading the log is not being connected: only `/events` is.
    let clients: Value = client.get("/clients").unwrap();
    assert!(clients["clients"][0]["connected_since"].is_null());
}

#[test]
fn a_server_that_keeps_no_log_has_none_to_follow() {
    let server = Running::start();
    let followed = server
        .client(server.server.fingerprint())
        .follow_logs("INFO", 10);

    assert!(followed.err().unwrap().to_string().contains("keeps no log"));
}

#[test]
fn the_server_knows_who_is_connected_from_where_and_with_what() {
    let server = Running::start();
    let client = server.client(server.server.fingerprint());
    let mut events = client.events(std::time::Duration::from_secs(90)).unwrap();
    events.next().unwrap().unwrap();

    let answer: Value = client.get("/clients").unwrap();

    let me = &answer["clients"][0];
    assert_eq!(me["device"], "laptop");
    assert_eq!(me["address"], "127.0.0.1");
    assert_eq!(me["program"], "cli");
    assert_eq!(me["version"], env!("CARGO_PKG_VERSION"));
    assert!(me["connected_since"].is_string());
    assert_eq!(me["connected_since_known"], true);
    let facts: Value = client.get("/server").unwrap();
    assert_eq!(
        facts["address"].as_str().unwrap(),
        server.server.addr().to_string()
    );
    assert!(facts["database"]["bytes"].as_u64().unwrap() > 0);
}

#[test]
fn the_server_config_comes_through() {
    let server = Running::start();

    let answer: Value = server
        .client(server.server.fingerprint())
        .get("/config")
        .unwrap();

    assert_eq!(answer["text"], "# served\n");
}

/// Advertises a server and finds it again. Multicast needs a network interface that
/// isn't loopback; where there is none (some containers), the test says so and passes.
#[test]
fn a_server_advertised_on_the_lan_is_found() {
    let has_lan = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .iter()
        .any(|i| !i.is_loopback());
    if !has_lan {
        eprintln!("skipped: no network interface for multicast");
        return;
    }
    let name = format!("goldman-test-{}", std::process::id());
    let _advertised = goldman::mdns::Advertisement::start(&name, 24999).unwrap();

    let found = goldman::mdns::browse(Duration::from_secs(5)).unwrap();

    let ours = found
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("{name} not among {found:?}"));
    assert!(ours.url.starts_with("https://"), "{ours:?}");
    assert!(ours.url.ends_with(":24999"), "{ours:?}");
    assert_eq!(ours.version.as_deref(), Some(env!("CARGO_PKG_VERSION")));
}
