//! Sending a notification at most once per sent-log key.

use crate::backends::backend_cases;
use crate::support::*;
use goldman::Error;
use goldman::domain::notify::{
    CLAIM_TTL, Notification, NotifierError, SendOutcome, force_send, send_once,
};
use goldman::domain::{FixedClock, SentLogKey, SentStatus};
use goldman::storage::{Database, Tx};
use jiff::SignedDuration;
use jiff::tz::TimeZone;

fn key() -> SentLogKey {
    SentLogKey {
        period_start: Some(day(2026, 11, 21)),
        ..SentLogKey::new("report-daily")
    }
}

fn threshold(t: f64) -> SentLogKey {
    SentLogKey {
        period_start: Some(day(2026, 11, 1)),
        category_id: Some(1),
        threshold: Some(t),
        ..SentLogKey::new("budget_threshold")
    }
}

fn notification(covers: Vec<SentLogKey>) -> Notification {
    Notification {
        subject: "Subject".to_owned(),
        text: "text".to_owned(),
        html: "<p>html</p>".to_owned(),
        key: key(),
        covers,
    }
}

fn clock() -> FixedClock {
    FixedClock::new(t0(), TimeZone::UTC)
}

fn status(db: &impl Database, key: &SentLogKey) -> Option<SentStatus> {
    db.begin()
        .unwrap()
        .sent_log_entry(key)
        .unwrap()
        .map(|e| e.status)
}

fn claim(db: &impl Database, key: &SentLogKey) {
    let mut tx = db.begin().unwrap();
    assert!(tx.claim(key, t0()).unwrap());
    tx.commit().unwrap();
}

fn notifier_error(result: goldman::Result<SendOutcome>) -> String {
    match result {
        Err(Error::Notifier(NotifierError(message))) => message,
        other => panic!("expected a notifier error, got {other:?}"),
    }
}

backend_cases! {
    fn first_send_delivers_and_marks_sent(db) {
        let notifier = FakeNotifier::default();
        let outcome = send_once(&db, &notifier, &notification(vec![]), &clock()).unwrap();
        assert_eq!(outcome, SendOutcome::Sent);
        assert_eq!(notifier.sent(), [notification(vec![])]);
        assert_eq!(status(&db, &key()), Some(SentStatus::Sent));
    }

    /// DOMAIN-B005.
    fn second_send_is_skipped(db) {
        let notifier = FakeNotifier::default();
        send_once(&db, &notifier, &notification(vec![]), &clock()).unwrap();
        let outcome = send_once(&db, &notifier, &notification(vec![]), &clock()).unwrap();
        assert_eq!(outcome, SendOutcome::AlreadySent);
        assert_eq!(notifier.sent().len(), 1);
    }

    /// DOMAIN-B005.
    fn failed_send_leaves_the_key_claimed(db) {
        let result = send_once(&db, &FakeNotifier::failing("bridge down"), &notification(vec![]), &clock());
        assert_eq!(notifier_error(result), "bridge down");
        assert_eq!(status(&db, &key()), Some(SentStatus::Claimed));
    }

    /// DOMAIN-B005.
    fn fresh_claim_is_left_alone(db) {
        claim(&db, &key());
        let clock = clock();
        clock.advance(CLAIM_TTL - SignedDuration::from_secs(1));
        let notifier = FakeNotifier::default();
        let outcome = send_once(&db, &notifier, &notification(vec![]), &clock).unwrap();
        assert_eq!(outcome, SendOutcome::InProgress);
        assert!(notifier.sent().is_empty());
    }

    /// DOMAIN-B005.
    fn a_claim_never_marked_sent_is_retried_after_the_ttl(db) {
        claim(&db, &key());
        let clock = clock();
        clock.advance(CLAIM_TTL + SignedDuration::from_secs(1));
        let notifier = FakeNotifier::default();
        let outcome = send_once(&db, &notifier, &notification(vec![]), &clock).unwrap();
        assert_eq!(outcome, SendOutcome::Sent);
        assert_eq!(notifier.sent().len(), 1);
        assert_eq!(status(&db, &key()), Some(SentStatus::Sent));
    }

    /// DOMAIN-B005.
    fn a_failed_send_succeeds_once_its_claim_is_stale(db) {
        let clock = clock();
        let failed = send_once(&db, &FakeNotifier::failing("down"), &notification(vec![]), &clock);
        assert!(failed.is_err());
        clock.advance(CLAIM_TTL + SignedDuration::from_mins(1));
        let outcome = send_once(&db, &FakeNotifier::default(), &notification(vec![]), &clock).unwrap();
        assert_eq!(outcome, SendOutcome::Sent);
    }

    fn covered_keys_are_marked_sent(db) {
        let n = notification(vec![threshold(0.5), threshold(0.8)]);
        send_once(&db, &FakeNotifier::default(), &n, &clock()).unwrap();
        for k in [key(), threshold(0.5), threshold(0.8)] {
            assert_eq!(status(&db, &k), Some(SentStatus::Sent), "{k}");
        }
    }

    fn a_covered_key_already_sent_keeps_its_sent_time(db) {
        let mut tx = db.begin().unwrap();
        tx.claim(&threshold(0.5), t0()).unwrap();
        tx.mark_sent(&threshold(0.5), t0()).unwrap();
        tx.commit().unwrap();
        let clock = clock();
        clock.advance(SignedDuration::from_hours(1));
        send_once(&db, &FakeNotifier::default(), &notification(vec![threshold(0.5)]), &clock).unwrap();
        let entry = db.begin().unwrap().sent_log_entry(&threshold(0.5)).unwrap().unwrap();
        assert_eq!(entry.sent_at, Some(t0()));
    }

    fn a_failed_send_leaves_covered_keys_unlogged(db) {
        let n = notification(vec![threshold(0.5)]);
        assert!(send_once(&db, &FakeNotifier::failing("down"), &n, &clock()).is_err());
        assert_eq!(status(&db, &threshold(0.5)), None);
    }

    fn force_send_sends_even_when_already_sent(db) {
        let notifier = FakeNotifier::default();
        send_once(&db, &notifier, &notification(vec![]), &clock()).unwrap();
        force_send(&db, &notifier, &notification(vec![]), &clock()).unwrap();
        assert_eq!(notifier.sent().len(), 2);
        assert_eq!(status(&db, &key()), Some(SentStatus::Sent));
    }

    fn force_send_marks_a_claimed_key_and_its_covers_sent(db) {
        claim(&db, &key());
        let n = notification(vec![threshold(0.5)]);
        force_send(&db, &FakeNotifier::default(), &n, &clock()).unwrap();
        assert_eq!(status(&db, &key()), Some(SentStatus::Sent));
        assert_eq!(status(&db, &threshold(0.5)), Some(SentStatus::Sent));
    }

    fn force_send_that_fails_logs_nothing(db) {
        let result = force_send(&db, &FakeNotifier::failing("down"), &notification(vec![]), &clock());
        assert!(matches!(result, Err(Error::Notifier(_))), "{result:?}");
        assert_eq!(status(&db, &key()), None);
    }
}
