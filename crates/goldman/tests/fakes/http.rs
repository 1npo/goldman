//! An HTTP transport that answers from memory: each request gets the next scripted
//! reply for its path and is recorded. It has the same shape as the loopback
//! `MockServer` in `tests/harness/`, which the integration tests use for real sockets.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use goldman::system::{HttpRequest, HttpResponse, HttpTransport, NetworkError};

/// One request as the fake received it. Header names are lowercased.
#[derive(Clone, Debug)]
pub struct Received {
    pub path: String,
    pub headers: BTreeMap<String, String>,
    pub body: String,
    pub timeout: Option<Duration>,
}

impl Received {
    pub fn json(&self) -> serde_json::Value {
        serde_json::from_str(&self.body).expect("request body is JSON")
    }
}

#[derive(Clone)]
pub struct Reply {
    pub status: u16,
    pub body: String,
    pub headers: Vec<(String, String)>,
}

impl Reply {
    pub fn json(value: &serde_json::Value) -> Self {
        Self::status(200, &value.to_string())
    }

    pub fn status(status: u16, body: &str) -> Self {
        Self {
            status,
            body: body.to_owned(),
            headers: Vec::new(),
        }
    }

    #[must_use]
    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_owned(), value.to_owned()));
        self
    }
}

#[derive(Default)]
struct State {
    replies: BTreeMap<String, VecDeque<Reply>>,
    received: Vec<Received>,
    failure: Option<NetworkError>,
}

/// Unscripted paths get a 404.
pub struct FakeHttp {
    /// The base URL to give the client under test.
    pub url: String,
    state: Mutex<State>,
}

impl FakeHttp {
    pub fn start() -> Arc<Self> {
        Arc::new(Self {
            url: "http://fake.test".to_owned(),
            state: Mutex::default(),
        })
    }

    /// Answers requests to `path` with `replies`, in order; the last one repeats.
    pub fn reply(&self, path: &str, replies: impl IntoIterator<Item = Reply>) {
        self.state
            .lock()
            .unwrap()
            .replies
            .insert(path.to_owned(), replies.into_iter().collect());
    }

    /// Every later request gets no answer.
    pub fn fail_with(&self, error: NetworkError) {
        self.state.lock().unwrap().failure = Some(error);
    }

    pub fn received(&self) -> Vec<Received> {
        self.state.lock().unwrap().received.clone()
    }

    /// The one request made to `path`.
    pub fn only(&self, path: &str) -> Received {
        let found: Vec<_> = self
            .received()
            .into_iter()
            .filter(|r| r.path == path)
            .collect();
        assert_eq!(found.len(), 1, "requests to {path}: {found:?}");
        found.into_iter().next().unwrap()
    }
}

impl HttpTransport for FakeHttp {
    fn post(&self, request: &HttpRequest) -> Result<HttpResponse, NetworkError> {
        let path = request
            .url
            .strip_prefix(&self.url)
            .unwrap_or(&request.url)
            .to_owned();
        let mut state = self.state.lock().unwrap();
        state.received.push(Received {
            path: path.clone(),
            headers: request
                .headers
                .iter()
                .map(|(n, v)| (n.to_lowercase(), v.clone()))
                .collect(),
            body: request.body.clone(),
            timeout: request.timeout,
        });
        if let Some(error) = state.failure {
            return Err(error);
        }
        let reply = match state.replies.get_mut(&path) {
            Some(queue) if queue.len() > 1 => queue.pop_front().unwrap(),
            Some(queue) if !queue.is_empty() => queue[0].clone(),
            _ => Reply::status(404, "not scripted"),
        };
        Ok(HttpResponse {
            status: reply.status,
            headers: reply.headers,
            body: reply.body,
        })
    }
}
