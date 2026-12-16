//! Sending a notification at most once per sent-log key.
//!
//! The protocol is claim, send, mark sent, each step in its own committed
//! transaction (never one held across the network call). A crash after the claim
//! leaves it claimed; once it is older than [`CLAIM_TTL`] another run takes it over
//! and sends again. That is at-least-once: a rare duplicate beats a lost alert.

use jiff::{SignedDuration, Timestamp};

use crate::domain::{Clock, SentLogKey, SentStatus};
use crate::error::Result;
use crate::storage::{Database, Tx};

/// How long a claim blocks other runs before it is taken over.
pub const CLAIM_TTL: SignedDuration = SignedDuration::from_mins(30);

/// One message to the user. `key` is what the sent log dedupes on.
///
/// `covers` are further keys the message stands for: once it is sent they are logged
/// as sent too (an alert naming 100% also covers 50% and 80%).
#[derive(Clone, PartialEq, Debug)]
pub struct Notification {
    pub subject: String,
    pub text: String,
    pub html: String,
    pub key: SentLogKey,
    pub covers: Vec<SentLogKey>,
}

/// The notification could not be delivered (the mail server refused it or is down).
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
#[error("{0}")]
pub struct NotifierError(pub String);

/// Delivers notifications (email, or a fake).
pub trait Notifier {
    fn send(&self, notification: &Notification) -> Result<(), NotifierError>;
}

/// What [`send_once`] did.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SendOutcome {
    Sent,
    AlreadySent,
    /// Another run holds a claim younger than [`CLAIM_TTL`].
    InProgress,
}

impl SendOutcome {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sent => "sent",
            Self::AlreadySent => "already sent",
            Self::InProgress => "in progress",
        }
    }
}

/// Sends `notification` unless its key was already sent or is being sent.
///
/// A failed send is [`crate::Error::Notifier`] and leaves the key claimed, so a run
/// after [`CLAIM_TTL`] retries it.
pub fn send_once(
    db: &impl Database,
    notifier: &dyn Notifier,
    notification: &Notification,
    clock: &dyn Clock,
) -> Result<SendOutcome> {
    let key = &notification.key;
    let now = clock.now().timestamp();
    let mut tx = db.begin()?;
    if !tx.claim(key, now)? {
        if tx
            .sent_log_entry(key)?
            .is_some_and(|e| e.status == SentStatus::Sent)
        {
            return Ok(SendOutcome::AlreadySent);
        }
        if !tx.reclaim(key, now, now - CLAIM_TTL)? {
            return Ok(SendOutcome::InProgress);
        }
        tracing::warn!("Retrying {key}: an earlier claim was never marked sent");
    }
    tx.commit()?;

    notifier.send(notification)?;
    record_sent(db, notification, clock.now().timestamp())?;
    Ok(SendOutcome::Sent)
}

/// Sends `notification` whether or not its key was sent, then records it as sent.
pub fn force_send(
    db: &impl Database,
    notifier: &dyn Notifier,
    notification: &Notification,
    clock: &dyn Clock,
) -> Result<()> {
    notifier.send(notification)?;
    record_sent(db, notification, clock.now().timestamp())
}

/// Marks the key and every covered key sent (claiming first where needed), leaving
/// keys already sent as they are.
fn record_sent(db: &impl Database, notification: &Notification, at: Timestamp) -> Result<()> {
    let mut tx = db.begin()?;
    for key in std::iter::once(&notification.key).chain(&notification.covers) {
        match tx.sent_log_entry(key)? {
            Some(e) if e.status == SentStatus::Sent => continue,
            Some(_) => {}
            None => {
                tx.claim(key, at)?;
            }
        }
        tx.mark_sent(key, at)?;
    }
    tx.commit()
}
