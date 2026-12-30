//! The API driven in-process: the real router over `MemoryDb`, called without a socket,
//! TLS, or a thread of its own. Requests are built here and answered by the router; the
//! device token is checked against an in-memory device file.

use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::http::{Request, header};
use goldman::domain::FixedClock;
use goldman::logging::{LogBook, LogStore};
use goldman::server::runtime::{Runtime as ServerRuntime, ScheduleControl};
use goldman::server::services::Operations;
use goldman::server::{AppState, BackedUp, Bus, DeviceStore, Maintenance, Migrated, router};
use goldman::storage::{MemoryDb, QueryRows};
use hyper::service::Service as _;
use hyper_util::service::TowerToHyperService;
use jiff::civil::Weekday;
use jiff::tz::TimeZone;
use serde_json::Value;
use tokio::runtime::Runtime;
use tokio_stream::{Stream, StreamExt as _};

use super::{MemFs, MemLocks, SeqRandom};
use crate::support::t0;

/// Stands in for the database's file: reports a path and records the backups asked
/// for. A query answers [`query_rows`], or SQLite's words for a syntax error when it
/// contains `nonsense`; a snapshot is [`SNAPSHOT`].
pub struct FakeMaintenance {
    pub path: PathBuf,
    pub backups: Mutex<Vec<(String, usize)>>,
    pub queries: Mutex<Vec<String>>,
}

/// What the fake database file holds.
pub const SNAPSHOT: &[u8] = b"SQLite format 3\0(a fake database)";

/// What every query on the fake database answers.
pub fn query_rows() -> QueryRows {
    QueryRows {
        columns: vec!["id".to_owned(), "name".to_owned()],
        rows: vec![
            vec![serde_json::json!(1), serde_json::json!("groceries")],
            vec![serde_json::json!(22), Value::Null],
        ],
        truncated: false,
    }
}

impl Maintenance for FakeMaintenance {
    fn path(&self) -> PathBuf {
        self.path.clone()
    }

    fn migrate(&self) -> goldman::Result<Vec<Migrated>> {
        Ok(vec![Migrated {
            environment: "production".to_owned(),
            path: self.path.clone(),
            before: 9,
            after: 9,
        }])
    }

    fn backup(
        &self,
        stamp: &str,
        keep: usize,
        to: Option<&std::path::Path>,
    ) -> goldman::Result<Vec<BackedUp>> {
        self.backups.lock().unwrap().push((stamp.to_owned(), keep));
        let folder = to.map_or_else(|| self.path.with_file_name("backups"), Into::into);
        Ok(vec![BackedUp {
            path: self.path.clone(),
            copy: folder.join(format!("goldman-{stamp}.db")),
            deleted: Vec::new(),
        }])
    }

    fn query(&self, sql: &str, _limit: usize) -> goldman::Result<QueryRows> {
        self.queries.lock().unwrap().push(sql.to_owned());
        if sql.contains("nonsense") {
            return Err(goldman::Error::Invalid(
                "near \"nonsense\": syntax error".to_owned(),
            ));
        }
        Ok(query_rows())
    }

    fn snapshot(&self) -> goldman::Result<Vec<u8>> {
        Ok(SNAPSHOT.to_vec())
    }
}

/// The router, an in-memory database, and a device token that it accepts.
pub struct Api {
    service: TowerToHyperService<axum::Router>,
    runtime: Arc<Runtime>,
    pub token: String,
    /// Who holds a token; `token` is the device `test`'s.
    pub devices: DeviceStore,
    pub db: Arc<MemoryDb>,
    pub clock: Arc<FixedClock>,
    pub events: Bus,
    pub maintenance: Arc<FakeMaintenance>,
    /// The job history, log, schedule, and webhook health the router serves.
    pub server: ServerRuntime,
    /// Holds the server's `config.toml` at [`CONFIG_FILE`], which schedule changes edit.
    pub fs: Arc<MemFs>,
    /// The lines the server's log book holds.
    pub log: Arc<MemLog>,
}

/// Where the fake server's configuration file is.
pub const CONFIG_FILE: &str = "/home/me/.config/goldman/config.toml";

/// A log book's lines, in memory.
#[derive(Default)]
pub struct MemLog(pub Mutex<Vec<String>>);

impl LogStore for MemLog {
    fn append(&self, line: &str) {
        self.0.lock().unwrap().push(line.to_owned());
    }

    fn lines(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }
}

/// So `LogBook` can own a handle while the test keeps another.
struct SharedLog(Arc<MemLog>);

impl LogStore for SharedLog {
    fn append(&self, line: &str) {
        self.0.append(line);
    }

    fn lines(&self) -> Vec<String> {
        self.0.lines()
    }
}

/// What came back.
pub struct Reply {
    pub status: u16,
    pub content_type: Option<String>,
    pub body: Bytes,
}

impl Reply {
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|e| panic!("not JSON ({e}): {}", String::from_utf8_lossy(&self.body)))
    }
}

impl Api {
    #[must_use]
    pub fn start() -> Self {
        Self::start_with(None)
    }

    /// With `ops`, the calls that need secrets and the outside world.
    #[must_use]
    pub fn start_with(ops: Option<Arc<dyn Operations>>) -> Self {
        let runtime = Arc::new(
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap(),
        );
        let clock = Arc::new(FixedClock::new(t0(), TimeZone::UTC));
        let fs = Arc::new(MemFs::new());
        let devices = DeviceStore::with_system(
            std::path::Path::new("/data"),
            fs,
            Arc::new(MemLocks::new()),
            clock.clone(),
            Arc::new(SeqRandom::new()),
        );
        let token = devices.add("test").unwrap();
        let db = Arc::new(MemoryDb::new());
        let maintenance = Arc::new(FakeMaintenance {
            path: PathBuf::from("/data/goldman.db"),
            backups: Mutex::default(),
            queries: Mutex::default(),
        });
        let events = Bus::new();
        let fs = Arc::new(MemFs::new());
        let log = Arc::new(MemLog::default());
        let server = ServerRuntime {
            history: goldman::server::schedule::History::default(),
            health: goldman::server::runtime::Health::default(),
            schedule: ScheduleControl::new(
                toml::Table::new(),
                TimeZone::UTC,
                Some((fs.clone(), PathBuf::from(CONFIG_FILE))),
            ),
            log: Some(Arc::new(LogBook::new(Box::new(SharedLog(log.clone()))))),
            clients: goldman::server::clients::Clients::default(),
            facts: Arc::default(),
        };
        let app = router(AppState {
            devices: devices.clone(),
            db: db.clone(),
            maintenance: maintenance.clone(),
            clock: clock.clone(),
            week_start: Weekday::Monday,
            events: events.clone(),
            runtime: server.clone(),
            ops,
            config_text: Some(Arc::from("# the server's config\n")),
        });
        Self {
            service: TowerToHyperService::new(app),
            runtime,
            token,
            devices,
            db,
            clock,
            events,
            maintenance,
            server,
            fs,
            log,
        }
    }

    fn call(&self, request: Request<Body>) -> axum::http::Response<Body> {
        self.runtime
            .block_on(self.service.call(request))
            .expect("the router never fails")
    }

    fn request(&self, method: &str, path: &str, token: Option<&str>, body: Body) -> Reply {
        let mut builder = Request::builder()
            .method(method)
            .uri(format!("/api/v2{path}"));
        if let Some(token) = token {
            builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        let response = self.call(builder.body(body).unwrap());
        let status = response.status().as_u16();
        let content_type = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let body = self
            .runtime
            .block_on(axum::body::to_bytes(response.into_body(), usize::MAX))
            .unwrap();
        Reply {
            status,
            content_type,
            body,
        }
    }

    fn json_request(&self, method: &str, path: &str, body: Option<&Value>) -> (u16, Value) {
        let body = body.map_or_else(Body::empty, |b| Body::from(b.to_string()));
        let mut builder = Request::builder()
            .method(method)
            .uri(format!("/api/v2{path}"))
            .header(header::AUTHORIZATION, format!("Bearer {}", self.token));
        if method != "GET" && method != "DELETE" {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
        }
        let response = self.call(builder.body(body).unwrap());
        let status = response.status().as_u16();
        let bytes = self
            .runtime
            .block_on(axum::body::to_bytes(response.into_body(), usize::MAX))
            .unwrap();
        (status, serde_json::from_slice(&bytes).unwrap())
    }

    /// Any request, as a client sends it: `path` follows `/api/v2` and may carry a
    /// query. Returns the status, the headers, and the whole body.
    pub fn send(
        &self,
        method: &str,
        path: &str,
        token: &str,
        body: Option<(&str, Vec<u8>)>,
    ) -> (u16, Vec<(String, String)>, Vec<u8>) {
        self.send_to(method, &format!("/api/v2{path}"), token, body)
    }

    /// As [`Api::send`], with the whole path: what a client of another API version
    /// sends.
    pub fn send_to(
        &self,
        method: &str,
        uri: &str,
        token: &str,
        body: Option<(&str, Vec<u8>)>,
    ) -> (u16, Vec<(String, String)>, Vec<u8>) {
        let mut builder = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {token}"));
        let body = match body {
            Some((content_type, bytes)) => {
                builder = builder.header(header::CONTENT_TYPE, content_type);
                Body::from(bytes)
            }
            None => Body::empty(),
        };
        let response = self.call(builder.body(body).unwrap());
        let status = response.status().as_u16();
        let headers = response
            .headers()
            .iter()
            .map(|(n, v)| (n.as_str().to_owned(), v.to_str().unwrap().to_owned()))
            .collect();
        let bytes = self
            .runtime
            .block_on(axum::body::to_bytes(response.into_body(), usize::MAX))
            .unwrap();
        (status, headers, bytes.to_vec())
    }

    pub fn get(&self, path: &str) -> (u16, Value) {
        self.json_request("GET", path, None)
    }

    pub fn put(&self, path: &str, body: &Value) -> (u16, Value) {
        self.json_request("PUT", path, Some(body))
    }

    pub fn post(&self, path: &str, body: &Value) -> (u16, Value) {
        self.json_request("POST", path, Some(body))
    }

    pub fn delete(&self, path: &str) -> (u16, Value) {
        self.json_request("DELETE", path, None)
    }

    /// A request with no token.
    pub fn get_without_token(&self, path: &str) -> Reply {
        self.request("GET", path, None, Body::empty())
    }

    /// A request with a token the server has never issued.
    pub fn get_with_token(&self, path: &str, token: &str) -> Reply {
        self.request("GET", path, Some(token), Body::empty())
    }

    /// POSTs raw bytes (an uploaded file).
    pub fn upload(&self, path: &str, bytes: Vec<u8>) -> (u16, Value) {
        let reply = self.request("POST", path, Some(&self.token), Body::from(bytes));
        let value = reply.json();
        (reply.status, value)
    }

    /// The server-sent events, one `(event, data)` pair at a time.
    pub fn events(&self) -> Events {
        self.stream("/events")
    }

    /// As [`Api::events`], for the stream at `path`.
    pub fn stream(&self, path: &str) -> Events {
        let response = self.call(
            Request::builder()
                .uri(format!("/api/v2{path}"))
                .header(header::AUTHORIZATION, format!("Bearer {}", self.token))
                .body(Body::empty())
                .unwrap(),
        );
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "text/event-stream"
        );
        Events {
            runtime: self.runtime.clone(),
            stream: Box::pin(response.into_body().into_data_stream()),
            text: String::new(),
        }
    }
}

pub struct Events {
    runtime: Arc<Runtime>,
    stream: Pin<Box<dyn Stream<Item = Result<Bytes, axum::Error>> + Send>>,
    text: String,
}

impl Events {
    /// Waits for the server to end the stream; panics if another event comes first.
    pub fn end(&mut self) {
        loop {
            let stream = &mut self.stream;
            let chunk = self
                .runtime
                .block_on(async {
                    tokio::time::timeout(Duration::from_secs(10), stream.next()).await
                })
                .expect("the stream to end within 10 seconds");
            let Some(chunk) = chunk else { break };
            self.text
                .push_str(&String::from_utf8_lossy(&chunk.unwrap()));
        }
        assert!(!self.text.contains("event:"), "{}", self.text);
    }

    pub fn next(&mut self) -> (String, Value) {
        loop {
            if let Some(end) = self.text.find("\n\n") {
                let frame: String = self.text.drain(..end + 2).collect();
                let (mut name, mut data) = (String::new(), String::new());
                for line in frame.lines() {
                    if let Some(v) = line.strip_prefix("event:") {
                        v.trim().clone_into(&mut name);
                    } else if let Some(v) = line.strip_prefix("data:") {
                        v.trim().clone_into(&mut data);
                    }
                }
                if !name.is_empty() {
                    return (name, serde_json::from_str(&data).unwrap());
                }
                continue;
            }
            let stream = &mut self.stream;
            let chunk = self
                .runtime
                .block_on(async {
                    tokio::time::timeout(Duration::from_secs(10), stream.next()).await
                })
                .expect("an event within 10 seconds")
                .expect("the stream ended")
                .unwrap();
            self.text.push_str(&String::from_utf8_lossy(&chunk));
        }
    }
}
