//! Who has called the server since it started, and who is connected now. A client is
//! connected while it holds an event stream open (`GET /events`), as the app does the
//! whole time it runs; the CLI only calls and leaves.

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use jiff::Timestamp;
use serde::Serialize;

/// The most clients remembered; the one unseen the longest makes room for a new one.
const KEPT: usize = 100;
/// How much of a `User-Agent` is kept.
const AGENT_CHARS: usize = 200;

/// What tells one client from another: the token's device, where it calls from, and the
/// program that calls.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct ClientId {
    pub device: String,
    pub address: Option<IpAddr>,
    pub agent: String,
}

impl ClientId {
    #[must_use]
    pub fn new(device: String, address: Option<IpAddr>, agent: &str) -> Self {
        Self {
            device,
            // An IPv4 client of a server that listens on `::` is shown as IPv4.
            address: address.map(|a| a.to_canonical()),
            agent: agent.chars().take(AGENT_CHARS).collect(),
        }
    }
}

struct Record {
    first_seen: Timestamp,
    last_seen: Timestamp,
    requests: u64,
    /// Each open event stream, by its number.
    streams: BTreeMap<u64, Stream>,
    /// Whether it ever opened one, as only the app does.
    followed: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Stream {
    since: Timestamp,
    /// Whether the client said how long it had been connected already.
    told: bool,
}

/// A client as the API shows it.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct ClientInfo {
    pub device: String,
    pub address: Option<IpAddr>,
    /// `app` or `cli`, the version, and the platform, from the client's `User-Agent`.
    /// Clients from before 0.36 send only a version: whether one is the app is known from
    /// what it does, and its platform is absent. All are absent for other programs.
    pub program: Option<String>,
    pub version: Option<String>,
    pub platform: Option<String>,
    /// When it connected; absent when it is not connected.
    pub connected_since: Option<Timestamp>,
    /// Whether that is the client's word, which holds across restarts of the server. If
    /// not, it is when its event stream opened: it may have been connected before.
    pub connected_since_known: bool,
    pub first_seen: Timestamp,
    pub last_seen: Timestamp,
    pub requests: u64,
}

#[derive(Default)]
struct Inner {
    clients: BTreeMap<ClientId, Record>,
    next_stream: u64,
}

/// The clients seen since the server started.
#[derive(Clone, Default)]
pub struct Clients(Arc<Mutex<Inner>>);

impl Clients {
    /// Counts a request from `who`.
    pub fn seen(&self, who: &ClientId, now: Timestamp) {
        self.with(|inner| {
            if !inner.clients.contains_key(who) && inner.clients.len() >= KEPT {
                let oldest = inner
                    .clients
                    .iter()
                    .filter(|(_, r)| r.streams.is_empty())
                    .min_by_key(|(_, r)| r.last_seen)
                    .map(|(id, _)| id.clone());
                if let Some(id) = oldest {
                    inner.clients.remove(&id);
                }
            }
            let record = inner.clients.entry(who.clone()).or_insert_with(|| Record {
                first_seen: now,
                last_seen: now,
                requests: 0,
                streams: BTreeMap::new(),
                followed: false,
            });
            record.last_seen = now;
            record.requests += 1;
        });
    }

    /// `who` opened an event stream, having been connected for `connected_for` over earlier
    /// ones, if it says; answers the stream's number, for [`Clients::closed`].
    #[must_use]
    pub fn opened(&self, who: &ClientId, connected_for: Option<Duration>, now: Timestamp) -> u64 {
        let since = connected_for.and_then(|d| now.checked_sub(d).ok());
        let stream = Stream {
            since: since.unwrap_or(now),
            told: since.is_some(),
        };
        self.with(|inner| {
            inner.next_stream += 1;
            let number = inner.next_stream;
            if let Some(record) = inner.clients.get_mut(who) {
                record.streams.insert(number, stream);
                record.followed = true;
            }
            number
        })
    }

    /// The stream `number` of `who` ended.
    pub fn closed(&self, who: &ClientId, number: u64, now: Timestamp) {
        self.with(|inner| {
            if let Some(record) = inner.clients.get_mut(who) {
                record.streams.remove(&number);
                record.last_seen = now;
            }
        });
    }

    /// Every client: the connected ones first, then by when it was last seen.
    #[must_use]
    pub fn list(&self) -> Vec<ClientInfo> {
        let mut list: Vec<ClientInfo> = self.with(|inner| {
            inner
                .clients
                .iter()
                .map(|(id, r)| {
                    let (program, version, platform) = parse_agent(&id.agent);
                    let does = if r.followed { "app" } else { "cli" };
                    let program = program.or_else(|| version.as_ref().map(|_| does.to_owned()));
                    let stream = r.streams.values().min();
                    ClientInfo {
                        device: id.device.clone(),
                        address: id.address,
                        program,
                        version,
                        platform,
                        connected_since: stream.map(|s| s.since),
                        connected_since_known: stream.is_some_and(|s| s.told),
                        first_seen: r.first_seen,
                        last_seen: r.last_seen,
                        requests: r.requests,
                    }
                })
                .collect()
        });
        list.sort_by_key(|c| (c.connected_since.is_none(), std::cmp::Reverse(c.last_seen)));
        list
    }

    fn with<T>(&self, work: impl FnOnce(&mut Inner) -> T) -> T {
        work(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// The `User-Agent` a goldman client sends: `goldman/0.36.0 (app; linux x86_64)`.
#[must_use]
pub fn agent(program: &str) -> String {
    format!(
        "goldman/{} ({program}; {} {})",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    )
}

/// The program, version, and platform in what [`agent`] writes; older clients send only
/// `goldman/VERSION`.
fn parse_agent(agent: &str) -> (Option<String>, Option<String>, Option<String>) {
    let Some(rest) = agent.strip_prefix("goldman/") else {
        return (None, None, None);
    };
    let (version, comment) = rest.split_once(' ').unwrap_or((rest, ""));
    let (program, platform) = comment
        .strip_prefix('(')
        .and_then(|c| c.strip_suffix(')'))
        .and_then(|c| c.split_once("; "))
        .unzip();
    (
        program.map(str::to_owned),
        Some(version.to_owned()),
        platform.map(str::to_owned),
    )
}
