//! `GET /api/v2/events`: a Server-Sent Events stream of small typed events. A client
//! that sees one refetches what it shows; the events carry no data.

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::Extension;
use axum::extract::State;
use axum::response::sse::{self, KeepAlive, Sse};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;
use tokio_stream::StreamExt as _;
use tokio_stream::wrappers::BroadcastStream;

use super::{AppState, Caller, Params, Store};
use crate::domain::Clock;
use crate::server::clients::{ClientId, Clients};

/// Something changed on the server. The stream names it by its tag, in `snake_case`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    /// The first event of every stream: the stream is open.
    Hello,
    /// A budget was set or ended, or the paydays changed.
    BudgetChanged,
    /// A link between a detail and a charge was made or undone.
    LinkChanged,
    /// A transaction was given a category by hand.
    Categorized,
    /// A budget category or a transaction category was added, changed, or archived.
    CategoriesChanged,
    /// A rule was added, enabled, or disabled.
    RulesChanged,
    /// A scheduled job finished (see `GET /jobs`); a sync's new data comes with it.
    JobFinished,
    /// `[schedule]` was changed (see `GET /schedule`).
    ScheduleChanged,
    /// A client's event stream opened or closed (see `GET /clients`).
    ClientsChanged,
}

/// Hands every event to every open stream. Events nobody listens to are dropped.
#[derive(Clone)]
pub struct Bus(broadcast::Sender<Event>);

/// How many events a slow stream may fall behind before it loses some.
const BACKLOG: usize = 64;

impl Bus {
    #[must_use]
    pub fn new() -> Self {
        Self(broadcast::channel(BACKLOG).0)
    }

    pub fn send(&self, event: Event) {
        let _ = self.0.send(event);
    }
}

impl Default for Bus {
    fn default() -> Self {
        Self::new()
    }
}

fn frame(event: Event) -> sse::Event {
    let name = match event {
        Event::Hello => "hello",
        Event::BudgetChanged => "budget_changed",
        Event::LinkChanged => "link_changed",
        Event::Categorized => "categorized",
        Event::CategoriesChanged => "categories_changed",
        Event::RulesChanged => "rules_changed",
        Event::JobFinished => "job_finished",
        Event::ScheduleChanged => "schedule_changed",
        Event::ClientsChanged => "clients_changed",
    };
    sse::Event::default()
        .event(name)
        .json_data(event)
        .expect("an event is JSON")
}

/// One client's open stream: while it lives, the client counts as connected. The others
/// hear when it opens and when it closes.
struct Open {
    clients: Clients,
    who: ClientId,
    number: u64,
    clock: Arc<dyn Clock>,
    events: Bus,
}

impl Open {
    fn new<D>(state: &AppState<D>, who: ClientId, connected_for: Option<Duration>) -> Self {
        let clients = state.runtime.clients.clone();
        let number = clients.opened(&who, connected_for, state.clock.now().timestamp());
        state.events.send(Event::ClientsChanged);
        Self {
            clients,
            who,
            number,
            clock: Arc::clone(&state.clock),
            events: state.events.clone(),
        }
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        self.clients
            .closed(&self.who, self.number, self.clock.now().timestamp());
        self.events.send(Event::ClientsChanged);
    }
}

#[derive(Deserialize)]
pub(super) struct Following {
    /// For how many seconds the client has been connected, over streams before this one.
    connected_for: Option<u64>,
}

pub(super) async fn stream<D: Store>(
    State(state): State<AppState<D>>,
    Extension(Caller(who)): Extension<Caller>,
    Params(query): Params<Following>,
) -> Sse<impl tokio_stream::Stream<Item = Result<sse::Event, Infallible>>> {
    // Before subscribing, so that the new stream isn't told of itself.
    let open = Open::new(&state, who, query.connected_for.map(Duration::from_secs));
    // A stream that fell too far behind skips ahead: clients refetch anyway.
    let changes = BroadcastStream::new(state.events.0.subscribe()).filter_map(Result::ok);
    let all = tokio_stream::once(Event::Hello).chain(changes);
    Sse::new(all.map(move |e| {
        let _open = &open; // lives, and ends, with the stream
        Ok(frame(e))
    }))
    .keep_alive(KeepAlive::default())
}
