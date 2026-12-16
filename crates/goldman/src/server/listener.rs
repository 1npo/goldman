//! The webhook loop: pull Plaid webhooks, debounce per Item, sync, then ack.
//!
//! One thread does everything, in this order, on every [`Listener::step`]:
//!
//! 1. Pull up to [`PULL_MAX_MESSAGES`], waiting at most until the next thing is due.
//! 2. Handle each message. A `TRANSACTIONS` webhook is *held*: its ack id joins its
//!    Item's group. Item-status webhooks are handled at once. Anything else is logged
//!    and acked.
//! 3. Extend held messages whose ack deadline is near.
//! 4. Sync each Item that is due: quiet for the debounce, or held for the longest
//!    wait. Only after the sync has committed are its messages acked. A failed sync
//!    acks nothing; the Item is retried with backoff while its messages stay held, so
//!    a locked password store or a Plaid outage loses nothing.
//! 5. With no message for the idle period, sync every Item anyway.
//!
//! Stopping (the [`StopFlag`]) lets the current sync finish, starts no other, and
//! hands held messages back to the queue unacked.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use jiff::{SignedDuration, Timestamp};

use crate::domain::Clock;
use crate::domain::webhooks::{Action, Webhook, action_for, parse_webhook};
use crate::services::pubsub::{InboundMessage, MessageSource, SourceError};
use crate::sync::SyncResult;

pub const PULL_MAX_MESSAGES: u32 = 50;
/// Longest a pull waits for messages; also how often a quiet loop wakes.
pub const PULL_TIMEOUT: Duration = Duration::from_secs(10);
const MIN_PULL_TIMEOUT: Duration = Duration::from_millis(500);
/// The subscription's ack deadline, and how far each extension reaches.
const ACK_DEADLINE_SECONDS: u32 = 60;
/// Extend a held message once its deadline is this close.
const EXTEND_WITHIN: SignedDuration = SignedDuration::from_secs(20);
/// Before a sync, held messages are extended this far, so a slow sync (a first
/// download, or many transactions to classify) doesn't let them redeliver.
const SYNC_LEASE_SECONDS: u32 = 300;
const RETRY_FIRST: SignedDuration = SignedDuration::from_secs(60);
const RETRY_MAX: SignedDuration = SignedDuration::from_secs(30 * 60);
const PULL_BACKOFF_FIRST: Duration = Duration::from_secs(5);
const PULL_BACKOFF_MAX: Duration = Duration::from_mins(1);
/// With no webhook for this long, every Item is synced anyway.
pub const IDLE_SYNC_AFTER: SignedDuration = SignedDuration::from_secs(6 * 3600);

/// Waits between failed pulls. The server passes [`sleep_unless_stopped`]; tests record.
pub type Sleep<'a> = &'a dyn Fn(Duration);

/// Sleeps for `duration`, or until `stop` is set, whichever comes first, so a server
/// asked to stop doesn't wait out a pull backoff (up to a minute).
pub fn sleep_unless_stopped(stop: &StopFlag, duration: Duration) {
    const SLICE: Duration = Duration::from_millis(100);
    let end = std::time::Instant::now() + duration;
    while !stop.is_stopped() {
        let left = end.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return;
        }
        std::thread::sleep(left.min(SLICE));
    }
}

/// How one Item's sync ended.
#[derive(Clone, Debug, PartialEq)]
pub enum SyncAttempt {
    /// Committed; ack the Item's messages.
    Synced(SyncResult),
    /// Nothing a retry would fix (Item not linked here, needs a new login); ack.
    Skipped,
    /// Not committed; keep the messages and retry later.
    Failed,
}

/// The work behind the loop: syncing, and recording Item status.
pub trait ListenHandler {
    /// Syncs one Item and commits. Returns only after the commit (or the failure).
    fn sync(&self, item_id: &str) -> SyncAttempt;

    /// Classifies and alerts on what the syncs stored. Must not fail the loop.
    fn after_sync(&self, results: &[SyncResult]);

    /// Records (and emails) a status change. `false`: not done, don't ack.
    fn set_item_status(&self, webhook: &Webhook, action: &Action) -> bool;

    /// Every Item to sync when idle, or `None` when they can't be read now.
    fn linked_items(&self) -> Option<Vec<String>>;
}

/// Asks the loop to stop; cheap to clone and safe to set from any thread.
#[derive(Clone, Default)]
pub struct StopFlag(Arc<AtomicBool>);

impl StopFlag {
    pub fn stop(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    #[must_use]
    pub fn is_stopped(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Timing {
    pub debounce: SignedDuration,
    pub max_wait: SignedDuration,
    pub idle_sync_after: SignedDuration,
}

impl Timing {
    #[must_use]
    pub fn new(debounce_seconds: u32, max_wait_seconds: u32) -> Self {
        Self {
            debounce: SignedDuration::from_secs(i64::from(debounce_seconds)),
            max_wait: SignedDuration::from_secs(i64::from(max_wait_seconds)),
            idle_sync_after: IDLE_SYNC_AFTER,
        }
    }
}

struct Held {
    ack_ids: Vec<String>,
    first_seen: Timestamp,
    last_seen: Timestamp,
    deadline: Timestamp,
    failures: u32,
    retry_at: Option<Timestamp>,
}

fn plural(n: usize, word: &str) -> String {
    if n == 1 {
        format!("{n} {word}")
    } else {
        format!("{n} {word}s")
    }
}

pub struct Listener<'a, S: ?Sized, H: ?Sized> {
    source: &'a S,
    handler: &'a H,
    clock: &'a dyn Clock,
    environment: String,
    timing: Timing,
    sleep: Sleep<'a>,
    stop: StopFlag,
    held: BTreeMap<String, Held>,
    last_activity: Timestamp,
    pull_backoff: Duration,
    health: Option<super::runtime::Health>,
}

impl<'a, S: MessageSource + ?Sized, H: ListenHandler + ?Sized> Listener<'a, S, H> {
    pub fn new(
        source: &'a S,
        handler: &'a H,
        clock: &'a dyn Clock,
        environment: &str,
        timing: Timing,
        sleep: Sleep<'a>,
        stop: StopFlag,
    ) -> Self {
        Self {
            source,
            handler,
            clock,
            environment: environment.to_owned(),
            timing,
            sleep,
            stop,
            held: BTreeMap::new(),
            last_activity: clock.now().timestamp(),
            pull_backoff: Duration::ZERO,
            health: None,
        }
    }

    /// Reports each pull's outcome to `health`, for the API to show.
    #[must_use]
    pub fn with_health(mut self, health: super::runtime::Health) -> Self {
        self.health = Some(health);
        self
    }

    fn now(&self) -> Timestamp {
        self.clock.now().timestamp()
    }

    /// Steps until stopped, then releases held messages for redelivery. A source
    /// error that a retry will not fix ends the loop with that error.
    pub fn run(&mut self) -> Result<(), SourceError> {
        let mut outcome = Ok(());
        while !self.stop.is_stopped() {
            if let Err(e) = self.step() {
                outcome = Err(e);
                break;
            }
        }
        self.release_all();
        outcome
    }

    pub fn step(&mut self) -> Result<(), SourceError> {
        for message in self.pull()? {
            self.receive(&message);
        }
        self.extend_expiring();
        self.sync_due();
        self.idle_sync();
        Ok(())
    }

    /// The Items whose messages are held, for tests and status.
    #[must_use]
    pub fn held_items(&self) -> Vec<String> {
        self.held.keys().cloned().collect()
    }

    // --- Pulling and receiving ----------------------------------------------------

    fn pull_timeout(&self) -> Duration {
        let now = self.now();
        let mut timeout = PULL_TIMEOUT;
        for held in self.held.values() {
            for at in [self.due_at(held), held.deadline - EXTEND_WITHIN] {
                let wait = at.duration_since(now);
                let wait = Duration::try_from(wait).unwrap_or(Duration::ZERO);
                timeout = timeout.min(wait);
            }
        }
        timeout.max(MIN_PULL_TIMEOUT)
    }

    fn pull(&mut self) -> Result<Vec<InboundMessage>, SourceError> {
        match self.source.pull(PULL_MAX_MESSAGES, self.pull_timeout()) {
            Ok(messages) => {
                self.pull_backoff = Duration::ZERO;
                if let Some(health) = &self.health {
                    health.pulled(self.now());
                }
                if !messages.is_empty() {
                    self.last_activity = self.now();
                }
                Ok(messages)
            }
            Err(e) if e.transient => {
                let delay = if self.pull_backoff.is_zero() {
                    PULL_BACKOFF_FIRST
                } else {
                    (self.pull_backoff * 2).min(PULL_BACKOFF_MAX)
                };
                self.pull_backoff = delay;
                if let Some(health) = &self.health {
                    health.pull_failed(&e.to_string(), self.now());
                }
                tracing::warn!("{e}; pulling again in {} s", delay.as_secs());
                (self.sleep)(delay);
                Ok(Vec::new())
            }
            Err(e) => Err(e),
        }
    }

    fn ack(&self, ack_ids: &[&str]) -> bool {
        match self.source.ack(ack_ids) {
            Ok(()) => true,
            Err(e) => {
                tracing::error!("Acking {} failed: {e}", plural(ack_ids.len(), "message"));
                false
            }
        }
    }

    fn receive(&mut self, message: &InboundMessage) {
        let ack_id = message.ack_id.as_str();
        let Some(webhook) = parse_webhook(&message.attributes, &message.data) else {
            tracing::warn!(
                "Ignoring message {}: it is not a Plaid webhook",
                message.message_id.as_deref().unwrap_or("?")
            );
            self.ack(&[ack_id]);
            return;
        };
        tracing::info!(
            "received {webhook} item={}",
            webhook.item_id.as_deref().unwrap_or("-")
        );
        if let Some(environment) = &webhook.environment
            && *environment != self.environment
        {
            tracing::warn!(
                "Ignoring a {environment} webhook: goldman server uses {}",
                self.environment
            );
            self.ack(&[ack_id]);
            return;
        }
        let action = action_for(&webhook);
        if let Action::Ignore { reason, warn } = &action {
            if *warn {
                tracing::warn!("{reason}");
            } else {
                tracing::info!("{reason}");
            }
            self.ack(&[ack_id]);
            return;
        }
        let Some(item_id) = webhook.item_id.clone() else {
            tracing::warn!("Ignoring {webhook}: it names no Item");
            self.ack(&[ack_id]);
            return;
        };
        match action {
            Action::SyncItem => self.hold(&item_id, ack_id),
            _ => {
                if self.handler.set_item_status(&webhook, &action) {
                    self.ack(&[ack_id]);
                }
            }
        }
    }

    fn hold(&mut self, item_id: &str, ack_id: &str) {
        let now = self.now();
        let deadline = now + SignedDuration::from_secs(i64::from(ACK_DEADLINE_SECONDS));
        match self.held.get_mut(item_id) {
            Some(held) => {
                held.ack_ids.push(ack_id.to_owned());
                held.last_seen = now;
                held.deadline = held.deadline.min(deadline);
            }
            None => {
                self.held.insert(
                    item_id.to_owned(),
                    Held {
                        ack_ids: vec![ack_id.to_owned()],
                        first_seen: now,
                        last_seen: now,
                        deadline,
                        failures: 0,
                        retry_at: None,
                    },
                );
            }
        }
    }

    // --- Deadlines ----------------------------------------------------------------

    fn extend(&mut self, items: &[String], seconds: u32) {
        let ack_ids: Vec<&str> = items
            .iter()
            .filter_map(|item| self.held.get(item))
            .flat_map(|held| held.ack_ids.iter().map(String::as_str))
            .collect();
        if ack_ids.is_empty() {
            return;
        }
        if let Err(e) = self.source.extend(&ack_ids, seconds) {
            tracing::warn!("Extending {} failed: {e}", plural(ack_ids.len(), "message"));
            return;
        }
        let deadline = self.now() + SignedDuration::from_secs(i64::from(seconds));
        for item in items {
            if let Some(held) = self.held.get_mut(item) {
                held.deadline = deadline;
            }
        }
    }

    fn extend_expiring(&mut self) {
        let limit = self.now() + EXTEND_WITHIN;
        let expiring: Vec<String> = self
            .held
            .iter()
            .filter(|(_, h)| h.deadline <= limit)
            .map(|(item, _)| item.clone())
            .collect();
        self.extend(&expiring, ACK_DEADLINE_SECONDS);
    }

    fn lease_for_sync(&mut self) {
        let limit =
            self.now() + SignedDuration::from_secs(i64::from(SYNC_LEASE_SECONDS)) - EXTEND_WITHIN;
        let short: Vec<String> = self
            .held
            .iter()
            .filter(|(_, h)| h.deadline < limit)
            .map(|(item, _)| item.clone())
            .collect();
        self.extend(&short, SYNC_LEASE_SECONDS);
    }

    fn release_all(&mut self) {
        let items: Vec<String> = self.held.keys().cloned().collect();
        self.extend(&items, 0);
        self.held.clear();
    }

    // --- Syncing ------------------------------------------------------------------

    fn due_at(&self, held: &Held) -> Timestamp {
        let at =
            (held.last_seen + self.timing.debounce).min(held.first_seen + self.timing.max_wait);
        held.retry_at.map_or(at, |retry| at.max(retry))
    }

    fn sync_due(&mut self) {
        let now = self.now();
        let due: Vec<String> = self
            .held
            .iter()
            .filter(|(_, h)| self.due_at(h) <= now)
            .map(|(item, _)| item.clone())
            .collect();
        let mut results = Vec::new();
        for item_id in due {
            if self.stop.is_stopped() {
                break;
            }
            self.lease_for_sync();
            let attempt = self.handler.sync(&item_id);
            let failed_at = self.now();
            if attempt == SyncAttempt::Failed {
                let Some(held) = self.held.get_mut(&item_id) else {
                    continue;
                };
                held.failures += 1;
                let delay = RETRY_FIRST
                    .checked_mul(1 << (held.failures - 1).min(16))
                    .map_or(RETRY_MAX, |d| d.min(RETRY_MAX));
                held.retry_at = Some(failed_at + delay);
                tracing::warn!(
                    "Holding {} for {item_id}; next try in {} s",
                    plural(held.ack_ids.len(), "message"),
                    delay.as_secs()
                );
                continue;
            }
            let Some(held) = self.held.remove(&item_id) else {
                continue;
            };
            let ack_ids: Vec<&str> = held.ack_ids.iter().map(String::as_str).collect();
            if self.ack(&ack_ids) {
                tracing::info!("acked {}", ack_ids.len());
            }
            if let SyncAttempt::Synced(result) = attempt {
                results.push(result);
            }
        }
        if !results.is_empty() {
            self.handler.after_sync(&results);
        }
    }

    fn idle_sync(&mut self) {
        let now = self.now();
        if self.stop.is_stopped()
            || !self.held.is_empty()
            || now.duration_since(self.last_activity) < self.timing.idle_sync_after
        {
            return;
        }
        self.last_activity = now;
        let Some(items) = self.handler.linked_items() else {
            return;
        };
        tracing::info!(
            "No webhooks for {:?}; syncing every Item",
            self.timing.idle_sync_after
        );
        let mut results = Vec::new();
        for item_id in items {
            if self.stop.is_stopped() {
                break;
            }
            if let SyncAttempt::Synced(result) = self.handler.sync(&item_id) {
                results.push(result);
            }
        }
        if !results.is_empty() {
            self.handler.after_sync(&results);
        }
    }
}
