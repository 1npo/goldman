//! The API client: what the CLI (and later the UI) uses to reach the server.
//!
//! [`Client`] speaks JSON under `/api/v1` with the device token, checks the server's
//! versions on every answer, and turns the API's error shape into [`Error::Api`]. It
//! sends through a [`Transport`]: [`PinnedTransport`] over TLS in production, a fake
//! that calls the router in-process in unit tests.

mod sse;
mod tls;

use std::io::Read;
use std::sync::Mutex;
use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;

pub use sse::{EventStream, ServerEvent};
pub use tls::{PinnedTransport, probe};

use crate::API_VERSION;
use crate::error::{Error, Result};

/// An HTTP method the API uses.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Method {
    Get,
    Post,
    Put,
    Delete,
}

impl Method {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Delete => "DELETE",
        }
    }
}

/// One call to the API. `path` follows `/api/v1` and may carry a query string.
pub struct Request {
    pub method: Method,
    pub path: String,
    /// The device token, sent as a bearer token. `Debug` leaves it out.
    pub token: String,
    /// The content type and the bytes.
    pub body: Option<(&'static str, Vec<u8>)>,
    /// How long the whole call may take; `None` for a stream that stays open.
    pub timeout: Option<Duration>,
}

impl std::fmt::Debug for Request {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Request")
            .field("method", &self.method)
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

/// What the server answered, whatever the status. The body is read as it arrives, so
/// an event stream can be followed.
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Box<dyn Read + Send>,
}

impl Response {
    /// The first header called `name`, ignoring case.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// Carries requests to the server. Any answer is `Ok`; only a missing one (no
/// connection, a certificate that doesn't match the pin, a timeout) is an error,
/// worded for the user, as [`Error::Client`].
pub trait Transport: Send + Sync {
    fn send(&self, request: Request) -> Result<Response>;
}

/// How long an ordinary call may take. A sync of every Item is the slowest.
pub const CALL_TIMEOUT: Duration = Duration::from_mins(15);

/// The API from the client's side.
pub struct Client {
    transport: Box<dyn Transport>,
    token: String,
    /// The first difference in app versions seen, said once.
    /// Notes for the user from the answers so far: a version difference, a server
    /// warning. Each is kept once.
    notice: Mutex<Vec<String>>,
}

impl Client {
    #[must_use]
    pub fn new(transport: Box<dyn Transport>, token: String) -> Self {
        Self {
            transport,
            token,
            notice: Mutex::new(Vec::new()),
        }
    }

    /// `GET path` and its JSON.
    pub fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        self.json(Method::Get, path, None)
    }

    /// `POST path` with a JSON body, and the JSON answer.
    pub fn post<T: DeserializeOwned>(&self, path: &str, body: &impl Serialize) -> Result<T> {
        self.json(Method::Post, path, Some(json_body(body)))
    }

    /// `PUT path` with a JSON body, and the JSON answer.
    pub fn put<T: DeserializeOwned>(&self, path: &str, body: &impl Serialize) -> Result<T> {
        self.json(Method::Put, path, Some(json_body(body)))
    }

    /// `DELETE path`, and the JSON answer.
    pub fn delete<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        self.json(Method::Delete, path, None)
    }

    /// `POST path` with raw bytes (an uploaded file), and the JSON answer.
    pub fn upload<T: DeserializeOwned>(&self, path: &str, bytes: Vec<u8>) -> Result<T> {
        self.json(
            Method::Post,
            path,
            Some(("application/octet-stream", bytes)),
        )
    }

    /// `GET path` and the raw bytes of the answer (a file).
    pub fn download(&self, path: &str) -> Result<Vec<u8>> {
        let response = self.call(Method::Get, path, None, Some(CALL_TIMEOUT))?;
        read_all(response.body)
    }

    /// The server's event stream, open until dropped, for a client that has been connected
    /// for `connected_for` over earlier streams.
    pub fn events(&self, connected_for: Duration) -> Result<EventStream> {
        let path = format!("/events?connected_for={}", connected_for.as_secs());
        let response = self.call(Method::Get, &path, None, None)?;
        Ok(EventStream::new(response.body))
    }

    /// The server's log as it is written: the newest `limit` entries at `level` or worse in
    /// a `start` event, then new ones in `lines` events. Open until dropped.
    pub fn follow_logs(&self, level: &str, limit: usize) -> Result<EventStream> {
        let path = format!("/logs/stream?level={level}&limit={limit}");
        let response = self.call(Method::Get, &path, None, None)?;
        Ok(EventStream::new(response.body))
    }

    /// What the user should know from the answers so far, once each: a difference in
    /// app versions, a warning from the server (`X-Goldman-Warning`).
    pub fn take_notice(&self) -> Option<String> {
        let notes = std::mem::take(&mut *self.notice.lock().ok()?);
        (!notes.is_empty()).then(|| notes.join("\n"))
    }

    fn json<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Option<(&'static str, Vec<u8>)>,
    ) -> Result<T> {
        let response = self.call(method, path, body, Some(CALL_TIMEOUT))?;
        let bytes = read_all(response.body)?;
        serde_json::from_slice(&bytes).map_err(|e| {
            Error::Client(format!(
                "The server's answer to {} {path} is not what this client expects: {e}",
                method.as_str()
            ))
        })
    }

    /// Sends, checks the versions, and turns an error status into [`Error::Api`].
    fn call(
        &self,
        method: Method,
        path: &str,
        body: Option<(&'static str, Vec<u8>)>,
        timeout: Option<Duration>,
    ) -> Result<Response> {
        let response = self.transport.send(Request {
            method,
            path: path.to_owned(),
            token: self.token.clone(),
            body,
            timeout,
        })?;
        self.check_versions(&response)?;
        if (200..300).contains(&response.status) {
            return Ok(response);
        }
        let status = response.status;
        Err(api_error(status, &read_all(response.body)?))
    }

    fn check_versions(&self, response: &Response) -> Result<()> {
        let api = response.header(crate::server::API_VERSION_HEADER);
        let Some(api) = api.and_then(|v| v.trim().parse::<u32>().ok()) else {
            return Err(Error::Client(
                "The server did not say which API version it speaks; is it a goldman server?"
                    .to_owned(),
            ));
        };
        if api != API_VERSION {
            let upgrade = if api > API_VERSION {
                "upgrade goldman on this machine"
            } else {
                "upgrade goldman on the server"
            };
            return Err(Error::Client(format!(
                "The server speaks API v{api} and this client speaks API v{API_VERSION}: {upgrade}"
            )));
        }
        let ours = env!("CARGO_PKG_VERSION");
        if let Some(theirs) = response.header(crate::server::VERSION_HEADER)
            && theirs != ours
        {
            self.note(format!(
                "note: the server runs goldman {theirs} and this client {ours}"
            ));
        }
        if let Some(warning) = response.header(crate::server::WARNING_HEADER) {
            self.note(format!("warning: {warning}"));
        }
        Ok(())
    }

    fn note(&self, text: String) {
        if let Ok(mut notes) = self.notice.lock()
            && !notes.contains(&text)
        {
            notes.push(text);
        }
    }
}

/// `https://host:port` from what the user typed (`HOST`, `HOST:PORT`, or a URL): the
/// scheme and the port are optional (the port defaults to goldman's), a trailing `/`
/// is dropped.
pub fn server_url(input: &str) -> Result<String> {
    let input = input.trim().trim_end_matches('/');
    let with_scheme = if input.contains("://") {
        input.to_owned()
    } else {
        format!("https://{input}")
    };
    let mut url = reqwest::Url::parse(&with_scheme)
        .ok()
        .filter(|u| u.scheme() == "https" && u.host_str().is_some() && u.path() == "/")
        .ok_or_else(|| {
            Error::Client(format!(
                "Not a server URL: {input} (expected https://HOST:PORT)"
            ))
        })?;
    // `Url` hides an explicit :443, the scheme's default; only add the default
    // goldman port when none was typed.
    if url.port().is_none() && !with_scheme.ends_with(":443") {
        let _ = url.set_port(Some(crate::server::DEFAULT_PORT));
    }
    Ok(url.as_str().trim_end_matches('/').to_owned())
}

fn json_body(body: &impl Serialize) -> (&'static str, Vec<u8>) {
    let bytes = serde_json::to_vec(body).expect("a request body is JSON");
    ("application/json", bytes)
}

fn read_all(mut body: Box<dyn Read + Send>) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    body.read_to_end(&mut bytes)
        .map_err(|e| Error::Client(format!("The server's answer was cut off: {e}")))?;
    Ok(bytes)
}

/// The API's `{"error": {"code", "message"}}`, or a plain description when the body
/// isn't that shape.
fn api_error(status: u16, body: &[u8]) -> Error {
    let parsed: Option<(String, String)> = serde_json::from_slice::<serde_json::Value>(body)
        .ok()
        .and_then(|v| {
            let e = v.get("error")?;
            Some((
                e.get("code")?.as_str()?.to_owned(),
                e.get("message")?.as_str()?.to_owned(),
            ))
        });
    let (code, message) = parsed.unwrap_or_else(|| {
        (
            "http".to_owned(),
            format!("The server answered with HTTP status {status}"),
        )
    });
    Error::Api {
        status,
        code,
        message,
    }
}
