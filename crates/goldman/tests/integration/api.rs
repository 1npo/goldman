//! The API over a real socket: TLS, bearer tokens, the event stream, the scheduler, and
//! the endpoints that touch the database file. The endpoints' behaviour is tested in
//! `tests/unit/server/api.rs` without a socket.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;

use goldman::domain::FixedClock;
use goldman::server::{DeviceStore, RunningServer, ServerOptions};
use goldman::storage::SqliteDb;
use jiff::civil::Weekday;
use jiff::tz::TimeZone;
use reqwest::blocking::Client;
use serde_json::{Value, json};

use crate::fakes::amazon::{export_bytes, order};
use crate::support::*;

/// A server on a fresh database, a client that trusts it, and a device token.
struct Api {
    server: RunningServer,
    client: Client,
    token: String,
    db: SqliteDb,
    clock: Arc<FixedClock>,
    _dir: tempfile::TempDir,
}

impl Api {
    fn start() -> Self {
        Self::start_with(None)
    }

    fn start_with(jobs: Option<Arc<dyn goldman::server::schedule::JobRunner>>) -> Self {
        Self::start_full(jobs, None)
    }

    fn start_full(
        jobs: Option<Arc<dyn goldman::server::schedule::JobRunner>>,
        ops: Option<Arc<dyn goldman::server::services::Operations>>,
    ) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = SqliteDb::open(&dir.path().join("goldman.db")).unwrap();
        let clock = Arc::new(FixedClock::new(t0(), TimeZone::UTC));
        let server = RunningServer::start(&ServerOptions {
            data_dir: dir.path().to_path_buf(),
            bind: IpAddr::V4(Ipv4Addr::LOCALHOST),
            port: 0,
            database: db.path().to_path_buf(),
            databases: Vec::new(),
            clock: clock.clone(),
            week_start: Weekday::Monday,
            schedule: goldman::server::schedule::Schedule::default(),
            jobs,
            poll: std::time::Duration::from_millis(100),
            events: goldman::server::Bus::new(),
            listen: None,
            ops,
            config_text: None,
            schedule_file: None,
            schedule_table: toml::Table::new(),
            keep: None,
        })
        .unwrap();
        let token = DeviceStore::new(dir.path()).add("test").unwrap();
        let pem = std::fs::read(dir.path().join("server-cert.pem")).unwrap();
        let client = Client::builder()
            .tls_certs_only([reqwest::Certificate::from_pem(&pem).unwrap()])
            .build()
            .unwrap();
        Self {
            server,
            client,
            token,
            db,
            clock,
            _dir: dir,
        }
    }

    fn url(&self, path: &str) -> String {
        format!("https://{}/api/v2{path}", self.server.addr())
    }

    fn get(&self, path: &str) -> (u16, Value) {
        let response = self
            .client
            .get(self.url(path))
            .bearer_auth(&self.token)
            .send()
            .unwrap();
        (response.status().as_u16(), response.json().unwrap())
    }

    /// The server-sent events, one `(event, data)` pair at a time.
    fn events(&self) -> Events {
        let response = self
            .client
            .get(self.url("/events"))
            .bearer_auth(&self.token)
            .timeout(std::time::Duration::from_secs(10))
            .send()
            .unwrap();
        assert_eq!(response.headers()["content-type"], "text/event-stream");
        Events(std::io::BufReader::new(response))
    }
}

struct Events(std::io::BufReader<reqwest::blocking::Response>);

impl Events {
    fn next(&mut self) -> (String, Value) {
        use std::io::BufRead;
        let (mut name, mut data) = (String::new(), String::new());
        loop {
            let mut line = String::new();
            assert!(self.0.read_line(&mut line).unwrap() > 0, "the stream ended");
            let line = line.trim_end();
            if let Some(v) = line.strip_prefix("event:") {
                v.trim().clone_into(&mut name);
            } else if let Some(v) = line.strip_prefix("data:") {
                v.trim().clone_into(&mut data);
            } else if line.is_empty() && !name.is_empty() {
                return (name, serde_json::from_str(&data).unwrap());
            }
        }
    }
}

impl Api {
    fn post(&self, path: &str, body: &Value) -> (u16, Value) {
        let response = self
            .client
            .post(self.url(path))
            .bearer_auth(&self.token)
            .json(body)
            .send()
            .unwrap();
        (response.status().as_u16(), response.json().unwrap())
    }
}

/// SERVER-B001.
#[test]
fn a_request_without_a_valid_token_is_refused() {
    let api = Api::start();

    let none = api.client.get(api.url("/jobs")).send().unwrap();
    let wrong = api
        .client
        .get(api.url("/jobs"))
        .bearer_auth("not-a-token")
        .send()
        .unwrap();

    assert_eq!(none.status().as_u16(), 401);
    assert_eq!(wrong.status().as_u16(), 401);
}

#[test]
fn the_event_stream_says_hello_then_reports_a_change_over_tls() {
    let api = Api::start();
    let mut events = api.events();
    assert_eq!(
        events.next(),
        ("hello".to_owned(), json!({"type": "hello"}))
    );

    api.post(
        "/categories",
        &json!({"name": "Dining", "counts_toward_spend": true}),
    );

    assert_eq!(events.next().0, "categories_changed");
}

struct Recorder(std::sync::Mutex<Vec<String>>);

impl goldman::server::schedule::JobRunner for Recorder {
    fn run(&self, job: goldman::server::schedule::Job) -> goldman::server::schedule::JobResult {
        self.0.lock().unwrap().push(job.name());
        goldman::server::schedule::JobResult::Done(format!("ran {}", job.name()))
    }
}

#[test]
fn a_scheduled_job_runs_is_listed_and_announced() {
    let runner = Arc::new(Recorder(std::sync::Mutex::default()));
    let api = Api::start_with(Some(runner.clone()));
    let mut events = api.events();
    assert_eq!(events.next().0, "hello");
    assert_eq!(api.get("/jobs").1["runs"].as_array().unwrap().len(), 0);

    // t0 is 2026-11-22 (UTC) at some time of day; move past the next backup time.
    api.clock.advance(jiff::SignedDuration::from_hours(25));

    assert_eq!(events.next().0, "job_finished");
    let (status, body) = api.get("/jobs");
    assert_eq!(status, 200);
    let runs = body["runs"].as_array().unwrap();
    assert!(!runs.is_empty());
    assert_eq!(runs[0]["status"], "ok");
    assert!(runs.iter().any(|r| r["job"] == "backup"));
    assert!(runner.0.lock().unwrap().contains(&"backup".to_owned()));
}

#[test]
fn the_database_path_is_reported_and_migrating_is_safe_to_repeat() {
    let api = Api::start();

    let (_, path) = api.get("/db/path");
    let (status, migrated) = api.post("/db/migrate", &json!({}));

    assert_eq!(path["path"], api.db.path().to_str().unwrap());
    assert_eq!(status, 200);
    assert!(migrated["databases"][0]["after"].as_u64().unwrap() >= 9);
}

#[test]
fn a_backup_is_a_timestamped_copy_beside_the_database() {
    let api = Api::start();

    let (status, body) = api.post("/db/backup", &json!({"keep": 3}));

    assert_eq!(status, 200);
    let copy = std::path::PathBuf::from(body["backups"][0]["copy"].as_str().unwrap());
    assert_eq!(
        copy.parent().unwrap(),
        api.db.path().parent().unwrap().join("backups")
    );
    assert_eq!(copy.file_name().unwrap(), "goldman-20261121-120000.db");
    assert!(copy.exists());
    assert_eq!(body["backups"][0]["deleted"], json!([]));
}

#[test]
fn an_uploaded_amazon_export_is_imported_into_the_database_file() {
    let api = Api::start();
    let export = export_bytes(&[order(&[])], &[]);

    let response = api
        .client
        .post(api.url("/import/amazon?all=true"))
        .bearer_auth(&api.token)
        .body(export)
        .send()
        .unwrap();

    assert_eq!(response.status().as_u16(), 200);
    let (_, rows) = api.get("/transactions");
    assert_eq!(rows[0]["transaction"]["account_id"], "amazon-orders");
}
