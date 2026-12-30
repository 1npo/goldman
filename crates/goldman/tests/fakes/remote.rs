//! The server as the client sees it, without a network: transports that answer from
//! a script or from the router in-process, and a `Remote` for the CLI.

use std::collections::VecDeque;
use std::io::Cursor;
use std::sync::{Arc, Mutex};

use goldman::Error;
use goldman::client::Remote;
use goldman::client::{Method, Request, Response, Transport};
use goldman::mdns::Found;

use super::api::Api;

/// What a request looked like, for assertions (the token included).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sent {
    pub method: Method,
    pub path: String,
    pub token: String,
    pub body: Option<(String, Vec<u8>)>,
    pub timeout: Option<std::time::Duration>,
}

/// An answer to give: a status, headers, and a body.
pub struct Answer {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Answer {
    /// A JSON answer with this build's version headers.
    pub fn json(status: u16, body: &str) -> Self {
        Self::versions(
            status,
            body,
            env!("CARGO_PKG_VERSION"),
            &goldman::API_VERSION.to_string(),
        )
    }

    /// An answer from a server of another app or API version.
    pub fn versions(status: u16, body: &str, app: &str, api: &str) -> Self {
        Self {
            status,
            headers: vec![
                ("x-goldman-version".to_owned(), app.to_owned()),
                ("x-goldman-api-version".to_owned(), api.to_owned()),
            ],
            body: body.as_bytes().to_vec(),
        }
    }

    /// An answer with no version headers at all (something that isn't goldman).
    pub fn bare(status: u16, body: &str) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: body.as_bytes().to_vec(),
        }
    }
}

/// Answers each request with the next scripted answer, or a network error when the
/// script holds an `Err`; records every request.
#[derive(Clone, Default)]
pub struct ScriptedTransport {
    answers: Arc<Mutex<VecDeque<Result<Answer, String>>>>,
    pub sent: Arc<Mutex<Vec<Sent>>>,
}

impl ScriptedTransport {
    pub fn answer(&self, answer: Answer) -> &Self {
        self.answers.lock().unwrap().push_back(Ok(answer));
        self
    }

    pub fn fail(&self, message: &str) -> &Self {
        self.answers
            .lock()
            .unwrap()
            .push_back(Err(message.to_owned()));
        self
    }

    pub fn sent(&self) -> Vec<Sent> {
        self.sent.lock().unwrap().clone()
    }
}

fn record(request: &Request) -> Sent {
    Sent {
        method: request.method,
        path: request.path.clone(),
        token: request.token.clone(),
        body: request
            .body
            .as_ref()
            .map(|(t, b)| ((*t).to_owned(), b.clone())),
        timeout: request.timeout,
    }
}

impl Transport for ScriptedTransport {
    fn send(&self, request: Request) -> goldman::Result<Response> {
        self.sent.lock().unwrap().push(record(&request));
        let answer = self
            .answers
            .lock()
            .unwrap()
            .pop_front()
            .expect("a scripted answer for every request")
            .map_err(Error::Client)?;
        Ok(Response {
            status: answer.status,
            headers: answer.headers,
            body: Box::new(Cursor::new(answer.body)),
        })
    }
}

/// Hands each request to the real router over `MemoryDb`. With the wrong pin, every
/// request fails as a pinned TLS connection to the wrong certificate would.
pub struct RouterTransport {
    api: Arc<Api>,
    pinned: bool,
    pub sent: Arc<Mutex<Vec<Sent>>>,
}

impl Transport for RouterTransport {
    fn send(&self, request: Request) -> goldman::Result<Response> {
        self.sent.lock().unwrap().push(record(&request));
        if !self.pinned {
            return Err(Error::Client(
                "The server presented a certificate that does not match".to_owned(),
            ));
        }
        let (status, headers, body) = self.api.send(
            request.method.as_str(),
            &request.path,
            &request.token,
            request.body,
        );
        Ok(Response {
            status,
            headers,
            body: Box::new(Cursor::new(body)),
        })
    }
}

/// The URL and fingerprint the fake server answers to.
pub const URL: &str = "https://server.test:24443";
pub const FINGERPRINT: &str = "ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12";

/// The URL of a second server, for a machine that moves between two.
pub const OTHER_URL: &str = "https://other.test:24443";

/// The fingerprint of the certificate of the server at [`OTHER_URL`].
pub const OTHER_FINGERPRINT: &str =
    "cd34cd34cd34cd34cd34cd34cd34cd34cd34cd34cd34cd34cd34cd34cd34cd34";

/// The fingerprint of the server at `url`.
fn fingerprint_of(url: &str) -> &'static str {
    if url == OTHER_URL {
        OTHER_FINGERPRINT
    } else {
        FINGERPRINT
    }
}

/// One server, at [`URL`] with a certificate whose fingerprint is [`FINGERPRINT`], and
/// whatever `found` lists on the LAN. [`RouterRemote::add_other`] puts a second one, with
/// [`OTHER_FINGERPRINT`], at [`OTHER_URL`].
pub struct RouterRemote {
    pub api: Arc<Api>,
    other: Mutex<Option<Arc<Api>>>,
    pub found: Mutex<Vec<Found>>,
    /// The URLs `probe` was asked about.
    pub probed: Mutex<Vec<String>>,
    pub sent: Arc<Mutex<Vec<Sent>>>,
}

impl RouterRemote {
    pub fn new(api: Api) -> Self {
        Self {
            api: Arc::new(api),
            other: Mutex::default(),
            found: Mutex::default(),
            probed: Mutex::default(),
            sent: Arc::default(),
        }
    }

    pub fn sent(&self) -> Vec<Sent> {
        self.sent.lock().unwrap().clone()
    }

    /// Puts `api` at [`OTHER_URL`], and answers it.
    pub fn add_other(&self, api: Api) -> Arc<Api> {
        let api = Arc::new(api);
        *self.other.lock().unwrap() = Some(api.clone());
        api
    }

    fn at(&self, url: &str) -> Option<Arc<Api>> {
        match url {
            URL => Some(self.api.clone()),
            OTHER_URL => self.other.lock().unwrap().clone(),
            _ => None,
        }
    }
}

fn unreachable(url: &str) -> Error {
    Error::Client(format!("Cannot reach the server at {url}: cannot connect"))
}

impl Remote for RouterRemote {
    fn transport(&self, url: &str, pin: &str) -> goldman::Result<Box<dyn Transport>> {
        let Some(api) = self.at(url) else {
            return Err(unreachable(url));
        };
        Ok(Box::new(RouterTransport {
            api,
            pinned: pin == fingerprint_of(url),
            sent: self.sent.clone(),
        }))
    }

    fn probe(&self, url: &str) -> goldman::Result<String> {
        self.probed.lock().unwrap().push(url.to_owned());
        if self.at(url).is_some() {
            Ok(fingerprint_of(url).to_owned())
        } else {
            Err(unreachable(url))
        }
    }

    fn browse(&self) -> goldman::Result<Vec<Found>> {
        Ok(self.found.lock().unwrap().clone())
    }
}

/// A server that answers each request with the next of a [`ScriptedTransport`]'s answers,
/// whatever the address: for failures a real router doesn't produce on demand.
#[derive(Default)]
pub struct ScriptedRemote(pub ScriptedTransport);

impl Remote for ScriptedRemote {
    fn transport(&self, _url: &str, _pin: &str) -> goldman::Result<Box<dyn Transport>> {
        Ok(Box::new(self.0.clone()))
    }

    fn probe(&self, _url: &str) -> goldman::Result<String> {
        Ok(FINGERPRINT.to_owned())
    }

    fn browse(&self) -> goldman::Result<Vec<Found>> {
        Ok(Vec::new())
    }
}
