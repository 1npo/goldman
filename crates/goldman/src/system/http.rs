//! HTTP as an injected dependency. The clients of Plaid, Jev, and Pub/Sub build an
//! [`HttpRequest`] and read an [`HttpResponse`]; they never see `reqwest`, so unit
//! tests answer them from memory and only the transport itself needs a socket.

use std::fmt;
use std::time::Duration;

use serde_json::Value;

/// A JSON `POST`. The transport adds `Content-Type: application/json`.
#[derive(Clone)]
pub struct HttpRequest {
    pub url: String,
    /// Header names and values. Values can be secrets, so `Debug` leaves them out.
    pub headers: Vec<(String, String)>,
    pub body: String,
    /// Replaces the transport's own timeout for this request.
    pub timeout: Option<Duration>,
}

impl HttpRequest {
    #[must_use]
    pub fn post_json(url: String, body: &Value) -> Self {
        Self {
            url,
            headers: Vec::new(),
            body: body.to_string(),
            timeout: None,
        }
    }

    #[must_use]
    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_owned(), value.to_owned()));
        self
    }

    #[must_use]
    pub fn bearer(self, token: &str) -> Self {
        self.header("Authorization", &format!("Bearer {token}"))
    }

    #[must_use]
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }
}

impl fmt::Debug for HttpRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<&str> = self.headers.iter().map(|(n, _)| n.as_str()).collect();
        f.debug_struct("HttpRequest")
            .field("url", &self.url)
            .field("headers", &names)
            .finish_non_exhaustive()
    }
}

/// What the server answered, whatever the status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl HttpResponse {
    #[must_use]
    pub fn new(status: u16, body: &str) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: body.to_owned(),
        }
    }

    #[must_use]
    pub fn with_header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_owned(), value.to_owned()));
        self
    }

    /// The first header called `name`, ignoring case.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    #[must_use]
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

/// No answer came. A timeout and a failed connection are told apart because callers
/// word them differently (and Pub/Sub treats a timed-out long poll as normal).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NetworkError {
    pub timed_out: bool,
    pub connect: bool,
}

/// Sends requests and brings back the answers.
pub trait HttpTransport: Send + Sync {
    /// Any status is an `Ok` answer; only a missing answer is an error.
    fn post(&self, request: &HttpRequest) -> Result<HttpResponse, NetworkError>;
}

/// The real transport: blocking `reqwest` with rustls.
pub struct ReqwestTransport {
    client: reqwest::blocking::Client,
}

impl ReqwestTransport {
    /// `timeout` is the default for a whole request; a request can carry its own.
    #[must_use]
    pub fn new(timeout: Option<Duration>) -> Self {
        let mut builder = reqwest::blocking::Client::builder()
            .user_agent(concat!("goldman/", env!("CARGO_PKG_VERSION")));
        if let Some(timeout) = timeout {
            builder = builder.timeout(timeout);
        }
        Self {
            client: builder
                .build()
                .expect("the HTTP client's settings are valid"),
        }
    }
}

fn failed(error: &reqwest::Error) -> NetworkError {
    NetworkError {
        timed_out: error.is_timeout(),
        connect: error.is_connect(),
    }
}

impl HttpTransport for ReqwestTransport {
    fn post(&self, request: &HttpRequest) -> Result<HttpResponse, NetworkError> {
        let mut sending = self
            .client
            .post(&request.url)
            .header("Content-Type", "application/json")
            .body(request.body.clone());
        for (name, value) in &request.headers {
            sending = sending.header(name, value);
        }
        if let Some(timeout) = request.timeout {
            sending = sending.timeout(timeout);
        }
        let response = sending.send().map_err(|e| failed(&e))?;
        let status = response.status().as_u16();
        let headers = response
            .headers()
            .iter()
            .filter_map(|(name, value)| {
                Some((name.as_str().to_owned(), value.to_str().ok()?.to_owned()))
            })
            .collect();
        let body = response.text().map_err(|e| failed(&e))?;
        Ok(HttpResponse {
            status,
            headers,
            body,
        })
    }
}

/// The standard reason for a status, such as "Too Many Requests" for 429.
#[must_use]
pub fn reason(status: u16) -> Option<&'static str> {
    reqwest::StatusCode::from_u16(status)
        .ok()?
        .canonical_reason()
}
