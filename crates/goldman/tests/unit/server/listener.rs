//! The webhook loop: debouncing, holding messages until the sync commits, retrying,
//! extending deadlines, and stopping.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

use goldman::domain::Clock;
use goldman::domain::FixedClock;
use goldman::domain::ItemStatus;
use goldman::domain::webhooks::{Action, Webhook};
use goldman::server::listener::{
    ListenHandler, Listener, PULL_MAX_MESSAGES, PULL_TIMEOUT, StopFlag, SyncAttempt, Timing,
};
use goldman::services::pubsub::{InboundMessage, MessageSource, SourceError};
use goldman::sync::SyncResult;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use serde_json::json;

fn t0() -> Timestamp {
    "2026-11-22T12:00:00Z".parse().unwrap()
}

fn clock() -> FixedClock {
    FixedClock::new(t0(), TimeZone::UTC)
}

fn secs(n: i64) -> SignedDuration {
    SignedDuration::from_secs(n)
}

fn elapsed(clock: &FixedClock) -> SignedDuration {
    clock.now().timestamp().duration_since(t0())
}

fn message(
    item_id: Option<&str>,
    code: &str,
    kind: &str,
    environment: Option<&str>,
) -> InboundMessage {
    thread_local!(static NEXT: Cell<u32> = const { Cell::new(1) });
    let n = NEXT.with(|n| n.replace(n.get() + 1));
    let mut body = json!({"webhook_type": kind, "webhook_code": code});
    let mut attributes = BTreeMap::from([
        ("webhook_type".to_owned(), kind.to_owned()),
        ("webhook_code".to_owned(), code.to_owned()),
    ]);
    if let Some(item) = item_id {
        body["item_id"] = json!(item);
        attributes.insert("item_id".to_owned(), item.to_owned());
    }
    if let Some(environment) = environment {
        body["environment"] = json!(environment);
        attributes.insert("environment".to_owned(), environment.to_owned());
    }
    InboundMessage {
        ack_id: format!("ack-{n}"),
        data: body.to_string().into_bytes(),
        attributes,
        message_id: None,
        delivery_attempt: None,
    }
}

fn tx(item: &str) -> InboundMessage {
    message(
        Some(item),
        "SYNC_UPDATES_AVAILABLE",
        "TRANSACTIONS",
        Some("sandbox"),
    )
}

fn transient(text: &str) -> SourceError {
    SourceError {
        message: text.to_owned(),
        transient: true,
    }
}

/// Serves scripted batches, one per pull, and records acks and extensions. A pull
/// that returns nothing advances the clock by its timeout, as a real one blocks.
struct FakeSource<'a> {
    clock: &'a FixedClock,
    batches: RefCell<VecDeque<Result<Vec<InboundMessage>, SourceError>>>,
    pulls: RefCell<Vec<(u32, Duration)>>,
    acked: RefCell<Vec<String>>,
    extended: RefCell<Vec<(Vec<String>, u32)>>,
    when_empty: RefCell<Option<Box<dyn Fn()>>>,
    fail_extend: Cell<bool>,
}

impl<'a> FakeSource<'a> {
    fn new(clock: &'a FixedClock) -> Self {
        Self {
            clock,
            batches: RefCell::default(),
            pulls: RefCell::default(),
            acked: RefCell::default(),
            extended: RefCell::default(),
            when_empty: RefCell::default(),
            fail_extend: Cell::new(false),
        }
    }

    fn script(&self, batch: Vec<InboundMessage>) {
        self.batches.borrow_mut().push_back(Ok(batch));
    }

    fn script_error(&self, error: SourceError) {
        self.batches.borrow_mut().push_back(Err(error));
    }

    fn acked(&self) -> Vec<String> {
        self.acked.borrow().clone()
    }

    fn released(&self) -> Vec<String> {
        self.extended
            .borrow()
            .iter()
            .filter(|(_, seconds)| *seconds == 0)
            .flat_map(|(ids, _)| ids.clone())
            .collect()
    }
}

impl MessageSource for FakeSource<'_> {
    fn describe(&self) -> &'static str {
        "projects/fake/subscriptions/goldman-plaid"
    }

    fn check(&self) -> Result<(), SourceError> {
        Ok(())
    }

    fn pull(&self, max: u32, timeout: Duration) -> Result<Vec<InboundMessage>, SourceError> {
        self.pulls.borrow_mut().push((max, timeout));
        if self.batches.borrow().is_empty()
            && let Some(hook) = &*self.when_empty.borrow()
        {
            hook();
        }
        let batch = self
            .batches
            .borrow_mut()
            .pop_front()
            .unwrap_or(Ok(Vec::new()))?;
        if batch.is_empty() {
            self.clock
                .advance(SignedDuration::try_from(timeout).unwrap());
        }
        Ok(batch)
    }

    fn ack(&self, ack_ids: &[&str]) -> Result<(), SourceError> {
        self.acked
            .borrow_mut()
            .extend(ack_ids.iter().map(|s| (*s).to_owned()));
        Ok(())
    }

    fn extend(&self, ack_ids: &[&str], seconds: u32) -> Result<(), SourceError> {
        if self.fail_extend.get() {
            return Err(transient("down"));
        }
        self.extended
            .borrow_mut()
            .push((ack_ids.iter().map(|s| (*s).to_owned()).collect(), seconds));
        Ok(())
    }
}

/// Syncs succeed unless `outcomes` says otherwise (served in order, the last one
/// repeating).
struct FakeHandler<'a> {
    source: &'a FakeSource<'a>,
    clock: &'a FixedClock,
    items: RefCell<Option<Vec<String>>>,
    outcomes: RefCell<BTreeMap<String, Vec<Outcome>>>,
    synced: RefCell<Vec<String>>,
    sync_times: RefCell<Vec<SignedDuration>>,
    acked_at_sync: RefCell<Vec<Vec<String>>>,
    after: RefCell<Vec<Vec<String>>>,
    statuses: RefCell<Vec<(Webhook, Action)>>,
    status_result: Cell<bool>,
    on_sync: RefCell<Option<Box<dyn Fn()>>>,
}

#[derive(Clone, Copy)]
enum Outcome {
    Synced,
    Skipped,
    Failed,
}

impl<'a> FakeHandler<'a> {
    fn new(source: &'a FakeSource<'a>, clock: &'a FixedClock) -> Self {
        Self {
            source,
            clock,
            items: RefCell::new(Some(vec!["item-1".to_owned(), "item-2".to_owned()])),
            outcomes: RefCell::default(),
            synced: RefCell::default(),
            sync_times: RefCell::default(),
            acked_at_sync: RefCell::default(),
            after: RefCell::default(),
            statuses: RefCell::default(),
            status_result: Cell::new(true),
            on_sync: RefCell::default(),
        }
    }

    fn synced(&self) -> Vec<String> {
        self.synced.borrow().clone()
    }
}

impl ListenHandler for FakeHandler<'_> {
    fn sync(&self, item_id: &str) -> SyncAttempt {
        self.synced.borrow_mut().push(item_id.to_owned());
        self.sync_times.borrow_mut().push(elapsed(self.clock));
        self.acked_at_sync.borrow_mut().push(self.source.acked());
        if let Some(hook) = &*self.on_sync.borrow() {
            hook();
        }
        let mut outcomes = self.outcomes.borrow_mut();
        let queue = outcomes
            .entry(item_id.to_owned())
            .or_insert_with(|| vec![Outcome::Synced]);
        let outcome = if queue.len() > 1 {
            queue.remove(0)
        } else {
            queue[0]
        };
        match outcome {
            Outcome::Synced => SyncAttempt::Synced(SyncResult {
                item_id: item_id.to_owned(),
                added: 1,
                ..SyncResult::default()
            }),
            Outcome::Skipped => SyncAttempt::Skipped,
            Outcome::Failed => SyncAttempt::Failed,
        }
    }

    fn after_sync(&self, results: &[SyncResult]) {
        self.after
            .borrow_mut()
            .push(results.iter().map(|r| r.item_id.clone()).collect());
    }

    fn set_item_status(&self, webhook: &Webhook, action: &Action) -> bool {
        self.statuses
            .borrow_mut()
            .push((webhook.clone(), action.clone()));
        self.status_result.get()
    }

    fn linked_items(&self) -> Option<Vec<String>> {
        self.items.borrow().clone()
    }
}

fn timing() -> Timing {
    Timing::new(15, 60)
}

macro_rules! rig {
    ($clock:ident, $source:ident, $handler:ident, $sleeps:ident, $sleep:ident) => {
        let $clock = clock();
        let $source = FakeSource::new(&$clock);
        let $handler = FakeHandler::new(&$source, &$clock);
        let $sleeps = RefCell::new(Vec::<Duration>::new());
        let $sleep = |d: Duration| {
            $sleeps.borrow_mut().push(d);
            $clock.advance(SignedDuration::try_from(d).unwrap());
        };
    };
}

fn listener<'a>(
    source: &'a FakeSource<'a>,
    handler: &'a FakeHandler<'a>,
    clock: &'a FixedClock,
    timing: Timing,
    sleep: &'a dyn Fn(Duration),
    stop: StopFlag,
) -> Listener<'a, FakeSource<'a>, FakeHandler<'a>> {
    Listener::new(source, handler, clock, "sandbox", timing, sleep, stop)
}

fn steps(l: &mut Listener<'_, FakeSource<'_>, FakeHandler<'_>>, n: usize) {
    for _ in 0..n {
        l.step().unwrap();
    }
}

#[test]
fn a_burst_for_one_item_syncs_once_and_acks_all_after() {
    rig!(clock, source, handler, sleeps, sleep);
    let burst: Vec<_> = (0..5).map(|_| tx("item-1")).collect();
    let ids: Vec<_> = burst.iter().map(|m| m.ack_id.clone()).collect();
    source.script(burst);
    let mut l = listener(
        &source,
        &handler,
        &clock,
        timing(),
        &sleep,
        StopFlag::default(),
    );

    steps(&mut l, 3);

    assert_eq!(handler.synced(), ["item-1"]);
    assert_eq!(*handler.acked_at_sync.borrow(), [Vec::<String>::new()]);
    assert_eq!(source.acked(), ids);
}

#[test]
fn it_waits_for_quiet_before_syncing() {
    rig!(clock, source, handler, sleeps, sleep);
    source.script(vec![tx("item-1")]);
    let mut l = listener(
        &source,
        &handler,
        &clock,
        timing(),
        &sleep,
        StopFlag::default(),
    );

    steps(&mut l, 2);

    assert_eq!(elapsed(&clock), secs(10));
    assert!(handler.synced().is_empty());
    assert!(source.acked().is_empty());
}

#[test]
fn a_pull_waits_no_longer_than_until_the_next_sync() {
    rig!(clock, source, handler, sleeps, sleep);
    source.script(vec![tx("item-1")]);
    let mut l = listener(
        &source,
        &handler,
        &clock,
        timing(),
        &sleep,
        StopFlag::default(),
    );

    steps(&mut l, 3);

    let waits: Vec<_> = source.pulls.borrow().iter().map(|(_, d)| *d).collect();
    assert_eq!(source.pulls.borrow()[0].0, PULL_MAX_MESSAGES);
    assert_eq!(
        waits,
        [
            PULL_TIMEOUT,
            Duration::from_secs(10),
            Duration::from_secs(5)
        ]
    );
}

#[test]
fn steady_messages_sync_after_the_longest_wait() {
    rig!(clock, source, handler, sleeps, sleep);
    source.script(vec![tx("item-1")]);
    let mut l = listener(
        &source,
        &handler,
        &clock,
        timing(),
        &sleep,
        StopFlag::default(),
    );
    l.step().unwrap();
    for _ in 0..6 {
        clock.advance(secs(10));
        source.script(vec![tx("item-1")]);
        l.step().unwrap();
    }

    assert_eq!(elapsed(&clock), secs(60));
    assert_eq!(handler.synced(), ["item-1"]);
    assert_eq!(source.acked().len(), 7);
}

#[test]
fn two_items_sync_independently() {
    rig!(clock, source, handler, sleeps, sleep);
    let (one, two) = (tx("item-1"), tx("item-2"));
    let (one_id, two_id) = (one.ack_id.clone(), two.ack_id.clone());
    source.script(vec![one]);
    source.script(vec![]);
    source.script(vec![two]);
    let mut l = listener(
        &source,
        &handler,
        &clock,
        timing(),
        &sleep,
        StopFlag::default(),
    );

    steps(&mut l, 4);
    assert_eq!(handler.synced(), ["item-1"]);
    assert_eq!(source.acked(), std::slice::from_ref(&one_id));

    steps(&mut l, 1);
    assert_eq!(handler.synced(), ["item-1", "item-2"]);
    assert_eq!(source.acked(), [one_id, two_id]);
}

#[test]
fn a_failed_sync_acks_nothing_and_retries_later() {
    rig!(clock, source, handler, sleeps, sleep);
    let m = tx("item-1");
    let id = m.ack_id.clone();
    handler
        .outcomes
        .borrow_mut()
        .insert("item-1".to_owned(), vec![Outcome::Failed, Outcome::Synced]);
    source.script(vec![m]);
    let mut l = listener(
        &source,
        &handler,
        &clock,
        timing(),
        &sleep,
        StopFlag::default(),
    );

    steps(&mut l, 3);
    assert_eq!(handler.synced(), ["item-1"]);
    assert!(source.acked().is_empty());

    steps(&mut l, 6);
    assert_eq!(elapsed(&clock), secs(75));
    assert_eq!(handler.synced(), ["item-1", "item-1"]);
    assert_eq!(source.acked(), [id]);
}

#[test]
fn a_failed_sync_backs_off_further_each_time() {
    rig!(clock, source, handler, sleeps, sleep);
    handler
        .outcomes
        .borrow_mut()
        .insert("item-1".to_owned(), vec![Outcome::Failed]);
    source.script(vec![tx("item-1")]);
    let mut l = listener(
        &source,
        &handler,
        &clock,
        timing(),
        &sleep,
        StopFlag::default(),
    );

    steps(&mut l, 30);

    assert_eq!(
        *handler.sync_times.borrow(),
        [secs(15), secs(75), secs(195)]
    );
}

#[test]
fn the_failure_of_one_item_does_not_hold_up_another() {
    rig!(clock, source, handler, sleeps, sleep);
    let (one, two) = (tx("item-1"), tx("item-2"));
    let two_id = two.ack_id.clone();
    handler
        .outcomes
        .borrow_mut()
        .insert("item-1".to_owned(), vec![Outcome::Failed]);
    source.script(vec![one, two]);
    let mut l = listener(
        &source,
        &handler,
        &clock,
        timing(),
        &sleep,
        StopFlag::default(),
    );

    steps(&mut l, 3);

    assert_eq!(handler.synced(), ["item-1", "item-2"]);
    assert_eq!(source.acked(), [two_id]);
}

#[test]
fn a_skipped_sync_acks_without_a_result() {
    rig!(clock, source, handler, sleeps, sleep);
    let m = tx("item-1");
    let id = m.ack_id.clone();
    handler
        .outcomes
        .borrow_mut()
        .insert("item-1".to_owned(), vec![Outcome::Skipped]);
    source.script(vec![m]);
    let mut l = listener(
        &source,
        &handler,
        &clock,
        timing(),
        &sleep,
        StopFlag::default(),
    );

    steps(&mut l, 3);

    assert_eq!(source.acked(), [id]);
    assert!(handler.after.borrow().is_empty());
}

#[test]
fn after_sync_gets_every_result_of_the_step() {
    rig!(clock, source, handler, sleeps, sleep);
    source.script(vec![tx("item-1"), tx("item-2")]);
    let mut l = listener(
        &source,
        &handler,
        &clock,
        timing(),
        &sleep,
        StopFlag::default(),
    );

    steps(&mut l, 3);

    assert_eq!(*handler.after.borrow(), [["item-1", "item-2"]]);
}

#[test]
fn held_messages_are_extended_before_they_expire() {
    rig!(clock, source, handler, sleeps, sleep);
    let m = tx("item-1");
    let id = m.ack_id.clone();
    source.script(vec![m]);
    let slow = Timing::new(50, 100);
    let mut l = listener(&source, &handler, &clock, slow, &sleep, StopFlag::default());

    steps(&mut l, 5);

    assert_eq!(elapsed(&clock), secs(40));
    assert_eq!(*source.extended.borrow(), [(vec![id], 60)]);
}

#[test]
fn held_messages_are_leased_for_the_length_of_a_sync() {
    rig!(clock, source, handler, sleeps, sleep);
    let (one, two) = (tx("item-1"), tx("item-2"));
    let ids = vec![one.ack_id.clone(), two.ack_id.clone()];
    source.script(vec![one, two]);
    let mut l = listener(
        &source,
        &handler,
        &clock,
        timing(),
        &sleep,
        StopFlag::default(),
    );

    steps(&mut l, 3);

    assert_eq!(handler.synced(), ["item-1", "item-2"]);
    assert_eq!(*source.extended.borrow(), [(ids, 300)]);
}

#[test]
fn an_extend_failure_does_not_stop_the_loop() {
    rig!(clock, source, handler, sleeps, sleep);
    source.fail_extend.set(true);
    source.script(vec![tx("item-1")]);
    let slow = Timing::new(50, 100);
    let mut l = listener(&source, &handler, &clock, slow, &sleep, StopFlag::default());

    steps(&mut l, 5);

    assert!(source.extended.borrow().is_empty());
}

#[test]
fn an_ack_failure_drops_the_item_and_does_not_stop_the_loop() {
    rig!(clock, source, handler, sleeps, sleep);
    source.script(vec![tx("item-1")]);
    let mut l = listener(
        &source,
        &handler,
        &clock,
        timing(),
        &sleep,
        StopFlag::default(),
    );

    steps(&mut l, 6);

    assert_eq!(handler.synced(), ["item-1"]);
    assert!(l.held_items().is_empty());
}

#[test]
fn messages_with_nothing_to_sync_are_acked_at_once() {
    let cases = [
        InboundMessage {
            ack_id: "bad".to_owned(),
            data: b"not json".to_vec(),
            attributes: BTreeMap::new(),
            message_id: None,
            delivery_attempt: None,
        },
        message(
            Some("item-1"),
            "WEBHOOK_UPDATE_ACKNOWLEDGED",
            "ITEM",
            Some("sandbox"),
        ),
        message(
            Some("item-1"),
            "DEFAULT_UPDATE",
            "HOLDINGS",
            Some("sandbox"),
        ),
        message(
            Some("item-1"),
            "SYNC_UPDATES_AVAILABLE",
            "TRANSACTIONS",
            Some("production"),
        ),
        message(
            None,
            "SYNC_UPDATES_AVAILABLE",
            "TRANSACTIONS",
            Some("sandbox"),
        ),
    ];
    for case in cases {
        rig!(clock, source, handler, sleeps, sleep);
        let id = case.ack_id.clone();
        source.script(vec![case]);
        let mut l = listener(
            &source,
            &handler,
            &clock,
            timing(),
            &sleep,
            StopFlag::default(),
        );

        steps(&mut l, 3);

        assert_eq!(source.acked(), std::slice::from_ref(&id), "{id}");
        assert!(handler.synced().is_empty());
    }
}

#[test]
fn a_message_without_an_environment_is_used() {
    rig!(clock, source, handler, sleeps, sleep);
    source.script(vec![message(
        Some("item-1"),
        "SYNC_UPDATES_AVAILABLE",
        "TRANSACTIONS",
        None,
    )]);
    let mut l = listener(
        &source,
        &handler,
        &clock,
        timing(),
        &sleep,
        StopFlag::default(),
    );

    steps(&mut l, 3);

    assert_eq!(handler.synced(), ["item-1"]);
}

#[test]
fn an_item_status_webhook_goes_to_the_handler_and_is_acked() {
    rig!(clock, source, handler, sleeps, sleep);
    let m = InboundMessage {
        data: json!({
            "webhook_type": "ITEM", "webhook_code": "ERROR",
            "item_id": "item-1", "environment": "sandbox",
            "error": {"error_code": "ITEM_LOGIN_REQUIRED"},
        })
        .to_string()
        .into_bytes(),
        ..message(Some("item-1"), "ERROR", "ITEM", Some("sandbox"))
    };
    let id = m.ack_id.clone();
    source.script(vec![m]);
    let mut l = listener(
        &source,
        &handler,
        &clock,
        timing(),
        &sleep,
        StopFlag::default(),
    );

    l.step().unwrap();

    let statuses = handler.statuses.borrow();
    assert_eq!(statuses.len(), 1);
    assert_eq!(statuses[0].0.item_id.as_deref(), Some("item-1"));
    assert_eq!(
        statuses[0].1,
        Action::SetItemStatus {
            status: ItemStatus::LoginRequired,
            error_code: Some("ITEM_LOGIN_REQUIRED".to_owned()),
        }
    );
    assert_eq!(source.acked(), [id]);
}

#[test]
fn a_status_the_handler_could_not_record_is_left_unacked() {
    rig!(clock, source, handler, sleeps, sleep);
    handler.status_result.set(false);
    source.script(vec![message(
        Some("item-1"),
        "PENDING_DISCONNECT",
        "ITEM",
        Some("sandbox"),
    )]);
    let mut l = listener(
        &source,
        &handler,
        &clock,
        timing(),
        &sleep,
        StopFlag::default(),
    );

    l.step().unwrap();

    assert!(source.acked().is_empty());
}

#[test]
fn a_status_webhook_without_an_item_is_acked() {
    rig!(clock, source, handler, sleeps, sleep);
    let m = message(None, "LOGIN_REPAIRED", "ITEM", Some("sandbox"));
    let id = m.ack_id.clone();
    source.script(vec![m]);
    let mut l = listener(
        &source,
        &handler,
        &clock,
        timing(),
        &sleep,
        StopFlag::default(),
    );

    l.step().unwrap();

    assert!(handler.statuses.borrow().is_empty());
    assert_eq!(source.acked(), [id]);
}

#[test]
fn a_transient_pull_error_backs_off_and_a_good_pull_resets_it() {
    rig!(clock, source, handler, sleeps, sleep);
    source.script_error(transient("unavailable"));
    source.script_error(transient("unavailable"));
    source.script(vec![]);
    source.script_error(transient("unavailable"));
    let mut l = listener(
        &source,
        &handler,
        &clock,
        timing(),
        &sleep,
        StopFlag::default(),
    );

    steps(&mut l, 4);

    assert_eq!(
        *sleeps.borrow(),
        [
            Duration::from_secs(5),
            Duration::from_secs(10),
            Duration::from_secs(5)
        ]
    );
}

#[test]
fn a_permanent_pull_error_ends_the_step() {
    rig!(clock, source, handler, sleeps, sleep);
    source.script_error(SourceError {
        message: "permission denied".to_owned(),
        transient: false,
    });
    let mut l = listener(
        &source,
        &handler,
        &clock,
        timing(),
        &sleep,
        StopFlag::default(),
    );

    let error = l.step().unwrap_err();

    assert_eq!(error.message, "permission denied");
}

#[test]
fn idle_for_long_enough_syncs_every_item() {
    rig!(clock, source, handler, sleeps, sleep);
    let idle = Timing {
        idle_sync_after: secs(30),
        ..timing()
    };
    let mut l = listener(&source, &handler, &clock, idle, &sleep, StopFlag::default());

    steps(&mut l, 3);

    assert_eq!(handler.synced(), ["item-1", "item-2"]);
    assert_eq!(
        handler
            .after
            .borrow()
            .iter()
            .map(Vec::len)
            .collect::<Vec<_>>(),
        [2]
    );
    assert!(source.acked().is_empty());
}

#[test]
fn messages_postpone_the_idle_sync() {
    rig!(clock, source, handler, sleeps, sleep);
    let idle = Timing {
        idle_sync_after: secs(30),
        ..Timing::new(5, 5)
    };
    source.script(vec![]);
    source.script(vec![]);
    source.script(vec![message(
        Some("item-2"),
        "LOGIN_REPAIRED",
        "ITEM",
        Some("sandbox"),
    )]);
    let mut l = listener(&source, &handler, &clock, idle, &sleep, StopFlag::default());

    steps(&mut l, 5);

    assert_eq!(elapsed(&clock), secs(40));
    assert!(handler.synced().is_empty());
}

#[test]
fn an_idle_sync_without_readable_items_waits_another_period() {
    rig!(clock, source, handler, sleeps, sleep);
    *handler.items.borrow_mut() = None;
    let idle = Timing {
        idle_sync_after: secs(30),
        ..timing()
    };
    let mut l = listener(&source, &handler, &clock, idle, &sleep, StopFlag::default());

    steps(&mut l, 6);

    assert!(handler.synced().is_empty());
}

#[test]
fn stopping_while_waiting_leaves_messages_unacked_and_hands_them_back() {
    rig!(clock, source, handler, sleeps, sleep);
    let m = tx("item-1");
    let id = m.ack_id.clone();
    source.script(vec![m]);
    let stop = StopFlag::default();
    let flag = stop.clone();
    *source.when_empty.borrow_mut() = Some(Box::new(move || flag.stop()));
    let mut l = listener(&source, &handler, &clock, timing(), &sleep, stop);

    l.run().unwrap();

    assert!(handler.synced().is_empty());
    assert!(source.acked().is_empty());
    assert_eq!(source.released(), [id]);
}

#[test]
fn stopping_during_a_sync_finishes_it_and_starts_no_other() {
    rig!(clock, source, handler, sleeps, sleep);
    let (one, two) = (tx("item-1"), tx("item-2"));
    let (one_id, two_id) = (one.ack_id.clone(), two.ack_id.clone());
    source.script(vec![one, two]);
    let stop = StopFlag::default();
    let flag = stop.clone();
    *handler.on_sync.borrow_mut() = Some(Box::new(move || flag.stop()));
    let mut l = listener(&source, &handler, &clock, timing(), &sleep, stop);

    l.run().unwrap();

    assert_eq!(handler.synced(), ["item-1"]);
    assert_eq!(source.acked(), [one_id]);
    assert_eq!(source.released(), [two_id]);
    assert_eq!(handler.after.borrow().len(), 1);
}

// --- the server's sleep between failed pulls ---------------------------------------------

#[test]
fn a_stopped_server_does_not_sleep_through_a_pull_backoff() {
    use goldman::server::listener::sleep_unless_stopped;
    let stop = StopFlag::default();
    stop.stop();
    let started = std::time::Instant::now();

    sleep_unless_stopped(&stop, Duration::from_mins(1));

    assert!(started.elapsed() < Duration::from_secs(1));
}

#[test]
fn stopping_wakes_a_backoff_sleep_early() {
    use goldman::server::listener::sleep_unless_stopped;
    let stop = StopFlag::default();
    let stopper = {
        let stop = stop.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            stop.stop();
        })
    };
    let started = std::time::Instant::now();

    sleep_unless_stopped(&stop, Duration::from_mins(1));

    stopper.join().unwrap();
    assert!(started.elapsed() < Duration::from_secs(5));
}
