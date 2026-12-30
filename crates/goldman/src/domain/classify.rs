//! Rules, the classification pipeline, and the review queue.
//!
//! Everything here chooses a transaction category; the budget category it belongs to
//! is looked up only when spend is counted. For one transaction: the first enabled
//! rule that matches wins; otherwise the classifier's answer is kept. Only a
//! classifier error queues it for review (a classification with no category). A
//! transaction with a current manual classification is never touched.

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use jiff::Timestamp;
use jiff::civil::Date;

use super::matching::{Matcher, place};
pub use super::matching::{
    Sample, SampleOutcome, SampleVerdict, rule_matches, test_sample, validate_rule,
};
use super::{
    Account, Classification, ClassificationSource, Clock, Condition, Rule, RuleField, RuleOrigin,
    TextOp, Transaction, TransactionCategory,
};
use crate::error::{Error, Result, quote};
use crate::storage::{Database, TransactionFilter, Tx};

/// The priority of rules made by hand or from a correction. Seeded PFC rules come
/// later ([`PfcSeed`]).
pub const DEFAULT_RULE_PRIORITY: i64 = 100;

// --- The classifier ------------------------------------------------------------------

/// The classifier's pick: a transaction category id, how sure it is (0 to 1), and the
/// model.
#[derive(Clone, PartialEq, Debug)]
pub struct ClassifierAnswer {
    pub transaction_category_id: i64,
    pub confidence: f64,
    pub model: Option<String>,
}

/// The classifier returned no usable answer. `transient` is true when asking again
/// later may succeed.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
#[error("{message}")]
pub struct ClassifierError {
    pub message: String,
    pub transient: bool,
}

/// Picks a transaction category for a transaction (Jev, or a fake).
pub trait Classifier: Sync {
    /// How many transactions may be asked about at once.
    fn concurrency(&self) -> usize {
        1
    }

    /// Why requests are being held back right now, if they are.
    fn notice(&self) -> Option<String> {
        None
    }

    /// The answer's category is one of `categories`.
    fn classify(
        &self,
        txn: &Transaction,
        categories: &[TransactionCategory],
        account: &Account,
    ) -> Result<ClassifierAnswer, ClassifierError>;
}

// --- Rules -------------------------------------------------------------------------

/// Validates and stores `rule`.
pub fn add_rule(tx: &mut impl Tx, rule: &Rule) -> Result<Rule> {
    validate_rule(rule)?;
    tx.insert_rule(rule)
}

/// Validates `rule` and replaces the stored rule with its id. Where it came from
/// (`created_from`) stays as it was.
pub fn update_rule(tx: &mut impl Tx, rule: &Rule) -> Result<Rule> {
    validate_rule(rule)?;
    tx.update_rule(rule)
}

/// Deletes a rule. The classifications it made stay (as with disabling it); they
/// stop naming it.
pub fn delete_rule(tx: &mut impl Tx, id: i64) -> Result<()> {
    tx.delete_rule(id)
}

/// The rule a manual correction suggests: this merchant (or name) belongs to
/// `transaction_category_id`.
#[must_use]
pub fn rule_for_correction(txn: &Transaction, transaction_category_id: i64) -> Rule {
    let (field, value) = match txn.merchant_name.as_deref().filter(|m| !m.is_empty()) {
        Some(merchant) => (RuleField::Merchant, merchant),
        None => (RuleField::Name, txn.name.as_str()),
    };
    Rule {
        id: 0,
        priority: DEFAULT_RULE_PRIORITY,
        when: Condition::text(field, TextOp::Exact, value).into(),
        transaction_category_id,
        created_from: RuleOrigin::ManualCorrection,
        enabled: true,
    }
}

// --- Previewing and applying a rule --------------------------------------------------

/// What a rule would do to a transaction its conditions match.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PreviewOutcome {
    /// It would move to the rule's category.
    Change,
    /// The user chose its category (by hand, or inherited from its pending
    /// transaction): never changed.
    Manual,
    /// It is in the rule's category already.
    Already,
    /// A rule tried earlier matches it too, and decides it.
    Earlier,
}

/// One transaction a rule matches, as a preview shows it.
#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct PreviewItem {
    pub transaction: Transaction,
    pub account_name: String,
    /// Its transaction category now.
    pub transaction_category_id: Option<i64>,
    pub source: Option<ClassificationSource>,
    pub outcome: PreviewOutcome,
}

/// What a rule would match, counted by outcome, and the newest matches.
#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct RulePreview {
    pub matches: usize,
    pub change: usize,
    pub manual: usize,
    pub already: usize,
    pub earlier: usize,
    pub recent: Vec<PreviewItem>,
}

/// Every current transaction `rule`'s conditions match, newest first, with what the
/// rule would do to it. A disabled rule is judged as if it were on. A rule not yet
/// stored (id 0) is placed where it would go: after those of its priority.
fn rule_effect(tx: &impl Tx, rule: &Rule) -> Result<Vec<PreviewItem>> {
    validate_rule(rule)?;
    let on = Rule {
        enabled: true,
        ..rule.clone()
    };
    let matcher = Matcher::new(&on)?;
    let earlier_rules: Vec<Rule> = tx
        .rules(false)?
        .into_iter()
        .filter(|r| r.id != rule.id && place(r) < place(rule))
        .collect();
    let earlier: Vec<Matcher> = earlier_rules
        .iter()
        .filter_map(|r| Matcher::new(r).ok())
        .collect();
    let accounts: BTreeMap<_, _> = tx
        .accounts(None, true)?
        .into_iter()
        .map(|a| (a.account_id, a.name))
        .collect();
    let mut found = Vec::new();
    for txn in tx.transactions(&TransactionFilter::default())? {
        let account_name = accounts
            .get(&txn.account_id)
            .cloned()
            .unwrap_or_else(|| txn.account_id.clone());
        if !matcher.matches(&txn, &account_name) {
            continue;
        }
        let current = tx.current_classification(&txn.transaction_id)?;
        let source = current.as_ref().map(|c| c.source);
        let category = current.as_ref().and_then(|c| c.transaction_category_id);
        let outcome = if matches!(
            source,
            Some(ClassificationSource::Manual | ClassificationSource::Inherited)
        ) {
            PreviewOutcome::Manual
        } else if category == Some(rule.transaction_category_id) {
            PreviewOutcome::Already
        } else if earlier.iter().any(|m| m.matches(&txn, &account_name)) {
            PreviewOutcome::Earlier
        } else {
            PreviewOutcome::Change
        };
        found.push(PreviewItem {
            transaction: txn,
            account_name,
            transaction_category_id: category,
            source,
            outcome,
        });
    }
    Ok(found)
}

/// What `rule` would do if it were stored (or, stored, applied): counts by outcome,
/// and the newest `limit` matches.
pub fn preview_rule(tx: &impl Tx, rule: &Rule, limit: usize) -> Result<RulePreview> {
    let found = rule_effect(tx, rule)?;
    let count = |o: PreviewOutcome| found.iter().filter(|p| p.outcome == o).count();
    Ok(RulePreview {
        matches: found.len(),
        change: count(PreviewOutcome::Change),
        manual: count(PreviewOutcome::Manual),
        already: count(PreviewOutcome::Already),
        earlier: count(PreviewOutcome::Earlier),
        recent: found.into_iter().take(limit).collect(),
    })
}

/// A transaction applying a rule moved, and the category it had.
#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub struct Applied {
    pub transaction_id: String,
    pub name: String,
    pub date: jiff::civil::Date,
    pub amount: super::Money,
    pub from: Option<i64>,
}

/// Runs the stored, enabled rule `id` over the transactions it would change (see
/// [`preview_rule`]): they get the rule's category, with source `rule`. Manual and
/// inherited choices, and those an earlier rule decides, stay. Returns what moved,
/// newest first.
pub fn apply_rule<D: Database>(db: &D, id: i64, clock: &dyn Clock) -> Result<Vec<Applied>> {
    let todo: Vec<PreviewItem> = {
        let tx = db.begin()?;
        let rule = tx
            .rule(id)?
            .ok_or_else(|| Error::NotFound(format!("No rule {id}")))?;
        if !rule.enabled {
            return Err(Error::Invalid(format!(
                "Rule {id} is disabled: enable it first"
            )));
        }
        rule_effect(&tx, &rule)?
            .into_iter()
            .filter(|p| p.outcome == PreviewOutcome::Change)
            .collect()
    };
    let ids: Vec<&str> = todo
        .iter()
        .map(|p| p.transaction.transaction_id.as_str())
        .collect();
    classify_transactions(
        db,
        &ids,
        None,
        clock,
        &[ClassificationSource::Rule, ClassificationSource::Jev],
    )?;
    let tx = db.begin()?;
    let mut moved = Vec::new();
    for p in todo {
        let now = tx.current_classification(&p.transaction.transaction_id)?;
        if now.is_some_and(|c| c.rule_id == Some(id)) {
            moved.push(Applied {
                transaction_id: p.transaction.transaction_id,
                name: p.transaction.name,
                date: p.transaction.date,
                amount: p.transaction.amount,
                from: p.transaction_category_id,
            });
        }
    }
    Ok(moved)
}

// --- Seeded rules from Plaid's categories ------------------------------------------

/// Maps one Plaid personal-finance category name (primary or detailed) to a
/// transaction category by name. Detailed names get a lower priority number than
/// primaries, so they are tried first.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PfcSeed {
    pub pfc: &'static str,
    pub category: &'static str,
    pub priority: i64,
}

pub const DETAILED_PRIORITY: i64 = 900;
pub const PRIMARY_PRIORITY: i64 = 1000;

const fn detailed(pfc: &'static str, category: &'static str) -> PfcSeed {
    PfcSeed {
        pfc,
        category,
        priority: DETAILED_PRIORITY,
    }
}

const fn primary(pfc: &'static str, category: &'static str) -> PfcSeed {
    PfcSeed {
        pfc,
        category,
        priority: PRIMARY_PRIORITY,
    }
}

/// The seeds `goldman rules init` turns into rules. Names come from Plaid's published
/// taxonomy. Primaries not listed (bank fees, general services, personal care, loan
/// payments other than cards, government) are left to the classifier.
pub const DEFAULT_PFC_SEEDS: [PfcSeed; 14] = [
    detailed("FOOD_AND_DRINK_GROCERIES", "groceries"),
    detailed("LOAN_PAYMENTS_CREDIT_CARD_PAYMENT", "credit-card-payments"),
    detailed("RENT_AND_UTILITIES_RENT", "housing"),
    primary("INCOME", "income"),
    primary("TRANSFER_IN", "transfers"),
    primary("TRANSFER_OUT", "transfers"),
    primary("FOOD_AND_DRINK", "dining"),
    primary("ENTERTAINMENT", "entertainment"),
    primary("GENERAL_MERCHANDISE", "shopping"),
    primary("HOME_IMPROVEMENT", "housing"),
    primary("MEDICAL", "health"),
    primary("RENT_AND_UTILITIES", "utilities"),
    primary("TRANSPORTATION", "transport"),
    primary("TRAVEL", "travel"),
];

/// Creates a rule per seed whose transaction category exists and that has no rule yet
/// (disabled ones count): one that asks only for its Plaid category, with or without an
/// amount range. A rule with other conditions doesn't count. Returns the new rules and the names of transaction
/// categories that don't exist, once each, in seed order.
pub fn init_rules(tx: &mut impl Tx, seeds: &[PfcSeed]) -> Result<(Vec<Rule>, Vec<String>)> {
    let mut existing: HashSet<_> = tx
        .rules(true)?
        .into_iter()
        .filter_map(|r| {
            let only = r.when.simple()?;
            Some((only.field, only.value.to_lowercase(), only.op))
        })
        .collect();
    let mut created = Vec::new();
    let mut missing: Vec<String> = Vec::new();
    for seed in seeds {
        let Some(category) = tx.transaction_category_by_name(seed.category)? else {
            if !missing.iter().any(|m| m == seed.category) {
                missing.push(seed.category.to_owned());
            }
            continue;
        };
        let key = (RuleField::PlaidPfc, seed.pfc.to_lowercase(), TextOp::Exact);
        if !existing.insert(key) {
            continue;
        }
        created.push(tx.insert_rule(&Rule {
            id: 0,
            priority: seed.priority,
            when: Condition::text(RuleField::PlaidPfc, TextOp::Exact, seed.pfc).into(),
            transaction_category_id: category.id,
            created_from: RuleOrigin::User,
            enabled: true,
        })?);
    }
    Ok((created, missing))
}

// --- Classifying -------------------------------------------------------------------

/// Decides `txn`'s classification, or None if no rule matched and there is no
/// classifier. `rules` must be in the order they are tried.
///
/// The classifier's answer is always kept, however unsure. A classifier error gives
/// a queued classification (no category), so the transaction isn't asked about again
/// on every sync.
pub fn classify(
    txn: &Transaction,
    account: &Account,
    rules: &[Rule],
    classifier: Option<&dyn Classifier>,
    categories: &[TransactionCategory],
    now: Timestamp,
) -> Result<Option<Classification>> {
    let matchers = rules.iter().map(Matcher::new).collect::<Result<Vec<_>>>()?;
    Ok(decide(txn, account, &matchers, classifier, categories, now).0)
}

fn decide(
    txn: &Transaction,
    account: &Account,
    rules: &[Matcher],
    classifier: Option<&dyn Classifier>,
    categories: &[TransactionCategory],
    now: Timestamp,
) -> (Option<Classification>, Option<String>) {
    let id = &txn.transaction_id;
    if let Some(m) = rules.iter().find(|m| m.matches(txn, &account.name)) {
        let by_rule = Classification {
            confidence: Some(1.0),
            rule_id: Some(m.rule.id),
            ..Classification::new(
                id,
                Some(m.rule.transaction_category_id),
                ClassificationSource::Rule,
                now,
            )
        };
        return (Some(by_rule), None);
    }
    let Some(classifier) = classifier else {
        return (None, None);
    };
    let answer = match classifier.classify(txn, categories, account) {
        Ok(answer) => answer,
        Err(e) => {
            tracing::warn!("Could not classify {id}: {e}");
            let queued = Classification::new(id, None, ClassificationSource::Jev, now);
            return (Some(queued), Some(e.to_string()));
        }
    };
    let answered = Classification {
        confidence: Some(answer.confidence),
        model: answer.model,
        ..Classification::new(
            id,
            Some(answer.transaction_category_id),
            ClassificationSource::Jev,
            now,
        )
    };
    (Some(answered), None)
}

/// How many transactions each stage classified.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct ClassifySummary {
    pub rule: usize,
    pub jev: usize,
    pub queued: usize,
    /// Left alone: no rule matched and no classifier was there to ask.
    pub unclassified: usize,
    /// The method asked for no classifier, so none was missing.
    pub rules_only: bool,
}

impl ClassifySummary {
    /// Transactions that received a classification (`unclassified` excluded).
    #[must_use]
    pub fn total(&self) -> usize {
        self.rule + self.jev + self.queued
    }
}

impl fmt::Display for ClassifySummary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Categorized {}: {} rule, {} decision model, {} need a category",
            self.total(),
            self.rule,
            self.jev,
            self.queued
        )?;
        if self.unclassified > 0 {
            let why = if self.rules_only {
                "with no matching rule"
            } else {
                "for lack of a classifier"
            };
            write!(f, ", {} left {why}", self.unclassified)?;
        }
        Ok(())
    }
}

fn describe_txn(txn: &Transaction) -> String {
    format!(
        "{} {} {}",
        txn.period_date(),
        txn.merchant_or_name(),
        txn.amount
    )
}

/// What classifying makes of the transactions it was given.
#[derive(Default)]
struct Eligible {
    /// Those it decides, with their accounts.
    todo: Vec<(Transaction, Account)>,
    /// Current ones it leaves because their category was chosen by hand.
    by_hand: usize,
    /// Current ones it leaves because their category was inherited.
    inherited: usize,
}

/// Which of `ids` classifying would decide: those still current, and either unclassified
/// or classified by a source in `redo` (never manual).
fn eligible(tx: &impl Tx, ids: &[&str], redo: &[ClassificationSource]) -> Result<Eligible> {
    let mut accounts: BTreeMap<String, Option<Account>> = BTreeMap::new();
    let mut seen = HashSet::new();
    let mut out = Eligible::default();
    for &id in ids {
        if !seen.insert(id) {
            continue;
        }
        let Some(txn) = tx.transaction(id)?.filter(|t| t.removed_at.is_none()) else {
            continue;
        };
        // A superseded settlement's details carry the spend; don't ask about it.
        if tx.is_superseded(id)? {
            continue;
        }
        if let Some(c) = tx.current_classification(id)?
            && (c.source == ClassificationSource::Manual || !redo.contains(&c.source))
        {
            match c.source {
                ClassificationSource::Manual => out.by_hand += 1,
                ClassificationSource::Inherited => out.inherited += 1,
                _ => {}
            }
            continue;
        }
        if !accounts.contains_key(&txn.account_id) {
            accounts.insert(txn.account_id.clone(), tx.account(&txn.account_id)?);
        }
        if let Some(account) = accounts[&txn.account_id].clone() {
            out.todo.push((txn, account));
        }
    }
    Ok(out)
}

/// Where a run is.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RedoStage {
    /// Finding the transactions to look at.
    #[default]
    Collecting,
    /// Deciding them, one at a time.
    Classifying,
    /// Writing what was decided.
    Saving,
    /// Sending the budget alerts the changes caused.
    Alerts,
}

/// How far a run has got.
#[derive(Clone, PartialEq, Eq, Debug, Default, serde::Serialize)]
pub struct RedoProgress {
    pub stage: RedoStage,
    /// Transactions to decide, and how many are done.
    pub total: usize,
    pub done: usize,
    /// Of those done: decided by a rule, by the classifier, and the ones it failed on.
    pub rule: usize,
    pub jev: usize,
    pub failed: usize,
    /// The transaction the classifier has been asked about longest: date, name, and
    /// amount.
    pub current: Option<String>,
    /// How many the classifier is being asked about now.
    pub in_flight: usize,
    /// Why requests are being held back ([`Classifier::notice`]).
    pub notice: Option<String>,
    /// Why the classifier last failed.
    pub last_error: Option<String>,
    /// Seconds since the run started (filled in by whoever times it).
    pub elapsed: u64,
}

/// What [`decide`] answers: the classification, and why the classifier failed.
type Decision = (Option<Classification>, Option<String>);

/// What [`ask_all`] tells its caller, on the caller's thread.
enum Asking {
    /// The only question in flight is this one.
    Started(usize),
    /// What is in flight, or why requests are held back, changed.
    Waiting {
        oldest: Option<usize>,
        in_flight: usize,
        notice: Option<String>,
    },
    Answered(usize, Decision),
}

/// How often a wait is looked at, to report a change in why it is waiting.
const NOTICE_EVERY: Duration = Duration::from_millis(500);

/// Calls `ask` for each of `todo`, [`Classifier::concurrency`] at a time, on threads
/// of their own, and tells `hear` as they go.
fn ask_all(
    classifier: &dyn Classifier,
    todo: &[usize],
    ask: &(dyn Fn(usize) -> Decision + Sync),
    mut hear: impl FnMut(Asking),
) {
    let next = AtomicUsize::new(0);
    let workers = classifier.concurrency().clamp(1, todo.len().max(1));
    std::thread::scope(|scope| {
        let (send, receive) = mpsc::channel();
        for _ in 0..workers {
            let send = send.clone();
            let next = &next;
            scope.spawn(move || {
                while let Some(&i) = todo.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if send.send((i, None)).is_err() || send.send((i, Some(ask(i)))).is_err() {
                        break;
                    }
                }
            });
        }
        drop(send);
        let mut flying: Vec<usize> = Vec::new();
        let mut notice = None;
        loop {
            match receive.recv_timeout(NOTICE_EVERY) {
                Ok((i, None)) => {
                    flying.push(i);
                    if workers == 1 {
                        hear(Asking::Started(i));
                        continue;
                    }
                }
                Ok((i, Some(made))) => {
                    flying.retain(|&f| f != i);
                    hear(Asking::Answered(i, made));
                    if workers == 1 {
                        continue;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    let now = classifier.notice();
                    if now == notice {
                        continue;
                    }
                    notice = now;
                }
                Err(RecvTimeoutError::Disconnected) => break,
            }
            hear(Asking::Waiting {
                oldest: flying.first().copied(),
                in_flight: flying.len(),
                notice: notice.clone(),
            });
        }
    });
}

/// Decides each of `todo` (rules first, then the classifier for what they leave),
/// keeping `progress` and telling `watch`. In the order of `todo`.
fn decide_all(
    todo: &[(Transaction, Account)],
    matchers: &[Matcher],
    classifier: Option<&dyn Classifier>,
    categories: &[TransactionCategory],
    clock: &dyn Clock,
    progress: &mut RedoProgress,
    watch: &dyn Fn(&RedoProgress),
) -> Vec<Classification> {
    let names: BTreeMap<_, _> = categories.iter().map(|c| (c.id, c.name.as_str())).collect();
    let mut decided: Vec<Option<Classification>> = vec![None; todo.len()];
    let mut record = |progress: &mut RedoProgress, i: usize, made: Decision| {
        let (txn, _) = &todo[i];
        let (decision, error) = made;
        match &decision {
            None => tracing::info!("{} (no rule matched, no classifier)", describe_txn(txn)),
            Some(c) => {
                tracing::info!("{} -> {}", describe_txn(txn), describe_outcome(c, &names));
                match c.source {
                    ClassificationSource::Rule => progress.rule += 1,
                    _ if error.is_none() => progress.jev += 1,
                    _ => progress.failed += 1,
                }
            }
        }
        decided[i] = decision;
        progress.done += 1;
        progress.last_error = error.or_else(|| progress.last_error.take());
    };
    // Rules first: they cost nothing. What they leave goes to the classifier.
    let mut unmatched = Vec::new();
    for (i, (txn, account)) in todo.iter().enumerate() {
        let now = clock.now().timestamp();
        let made = decide(txn, account, matchers, None, categories, now);
        if made.0.is_none() && classifier.is_some() {
            unmatched.push(i);
        } else {
            record(progress, i, made);
            watch(progress);
        }
    }
    if let Some(classifier) = classifier {
        let ask = |i: usize| {
            let (txn, account) = &todo[i];
            let now = clock.now().timestamp();
            decide(txn, account, &[], Some(classifier), categories, now)
        };
        ask_all(classifier, &unmatched, &ask, |event| {
            match event {
                Asking::Started(i) => progress.current = Some(describe_txn(&todo[i].0)),
                Asking::Waiting {
                    oldest,
                    in_flight,
                    notice,
                } => {
                    progress.current = oldest.map(|i| describe_txn(&todo[i].0));
                    progress.in_flight = in_flight;
                    progress.notice = notice;
                }
                Asking::Answered(i, made) => record(progress, i, made),
            }
            watch(progress);
        });
    }
    decided.into_iter().flatten().collect()
}

/// Classifies the given transactions that are still current and unclassified.
/// `redo` names sources whose classifications may be replaced (never manual).
///
/// Reads in one transaction, asks the classifier with none open, then writes in a
/// second one that re-checks for a manual classification made meanwhile.
pub fn classify_transactions<D: Database>(
    db: &D,
    transaction_ids: &[&str],
    classifier: Option<&dyn Classifier>,
    clock: &dyn Clock,
    redo: &[ClassificationSource],
) -> Result<ClassifySummary> {
    classify_watched(
        db,
        transaction_ids,
        classifier,
        clock,
        redo,
        Method::Both,
        &|_| {},
    )
}

/// [`classify_transactions`], telling `watch` how far it has got: before and after
/// each transaction, and before writing.
fn classify_watched<D: Database>(
    db: &D,
    transaction_ids: &[&str],
    classifier: Option<&dyn Classifier>,
    clock: &dyn Clock,
    redo: &[ClassificationSource],
    method: Method,
    watch: &dyn Fn(&RedoProgress),
) -> Result<ClassifySummary> {
    let classifier = classifier.filter(|_| method.asks_the_classifier());
    let (rules, categories, todo) = {
        let tx = db.begin()?;
        let rules = method.rules(&tx)?;
        let categories = tx.transaction_categories(false)?;
        let todo = eligible(&tx, transaction_ids, redo)?.todo;
        (rules, categories, todo)
    };
    tracing::debug!(
        "Classifying {} transactions with {} rules",
        todo.len(),
        rules.len()
    );
    // A stored rule whose regex doesn't compile here (the Python build's `re` allows
    // look-around and backreferences) is skipped, not allowed to stop every sync.
    let matchers: Vec<_> = rules
        .iter()
        .filter_map(|rule| {
            Matcher::new(rule)
                .inspect_err(|e| tracing::warn!("Skipping rule {}: {e}", rule.id))
                .ok()
        })
        .collect();
    let mut progress = RedoProgress {
        stage: RedoStage::Classifying,
        total: todo.len(),
        ..RedoProgress::default()
    };
    let decided = decide_all(
        &todo,
        &matchers,
        classifier,
        &categories,
        clock,
        &mut progress,
        watch,
    );
    progress.in_flight = 0;
    progress.notice = None;
    progress.current = None;
    progress.stage = RedoStage::Saving;
    watch(&progress);
    let mut summary = ClassifySummary {
        unclassified: todo.len() - decided.len(),
        rules_only: !method.asks_the_classifier(),
        ..ClassifySummary::default()
    };
    let mut tx = db.begin()?;
    for c in decided {
        let current = tx.current_classification(&c.transaction_id)?;
        if current
            .as_ref()
            .is_some_and(|c| c.source == ClassificationSource::Manual)
        {
            tracing::debug!("{}: manual classification made meanwhile", c.transaction_id);
            continue;
        }
        // The classifier failed on a transaction that has a category: keep it.
        if c.transaction_category_id.is_none()
            && current.is_some_and(|c| c.transaction_category_id.is_some())
        {
            continue;
        }
        tx.insert_classification(&c)?;
        match (c.transaction_category_id, c.source) {
            (None, _) => summary.queued += 1,
            (Some(_), ClassificationSource::Rule) => summary.rule += 1,
            (Some(_), _) => summary.jev += 1,
        }
    }
    tx.commit()?;
    Ok(summary)
}

fn describe_outcome(c: &Classification, names: &BTreeMap<i64, &str>) -> String {
    let source = c.source;
    let Some(id) = c.transaction_category_id else {
        return format!("needs a category ({source})");
    };
    let detail = match c.rule_id {
        Some(rule) => format!("rule {rule}"),
        None => format!("{:.2}", c.confidence.unwrap_or_default()),
    };
    let name = names
        .get(&id)
        .map_or_else(|| id.to_string(), ToString::to_string);
    format!("{name} ({source}, {detail})")
}

// --- Re-categorizing ---------------------------------------------------------------

/// The most changes a re-categorize lists.
pub const MOVES_LISTED: usize = 20;

/// Which transactions a re-categorize looks at.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Redo {
    /// Those whose day (authorized, else posted) is in the range, both ends included; a
    /// missing end leaves that side open.
    Between {
        since: Option<Date>,
        until: Option<Date>,
    },
    /// These ones.
    Ids(Vec<String>),
}

impl Redo {
    /// The ids of the transactions it means. A range takes current, unsuperseded ones,
    /// and is refused when it ends before it starts.
    pub fn ids(&self, tx: &impl Tx) -> Result<Vec<String>> {
        let (since, until) = match *self {
            Self::Ids(ref ids) => return Ok(ids.clone()),
            Self::Between { since, until } => (since, until),
        };
        if let (Some(since), Some(until)) = (since, until)
            && until < since
        {
            return Err(Error::Invalid(format!(
                "The end date {until} is before the start date {since}"
            )));
        }
        Ok(tx
            .transactions(&TransactionFilter {
                since,
                // The filter stops before its day, so the day after the last one.
                until: until.and_then(|day| day.tomorrow().ok()),
                ..TransactionFilter::default()
            })?
            .into_iter()
            .map(|t| t.transaction_id)
            .collect())
    }
}

/// What a re-categorize decides by.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    /// Rules first, then the classifier for what they leave.
    #[default]
    Both,
    /// The classifier about every one; no rule is tried.
    Model,
    /// Rules only: what none matches is left alone.
    Rules,
}

impl Method {
    /// The enabled rules it tries.
    fn rules(self, tx: &impl Tx) -> Result<Vec<Rule>> {
        match self {
            Self::Model => Ok(Vec::new()),
            Self::Both | Self::Rules => tx.rules(false),
        }
    }

    fn asks_the_classifier(self) -> bool {
        self != Self::Rules
    }
}

/// What running the pipeline again would do, without asking the classifier.
#[derive(Clone, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct RedoPreview {
    /// Transactions it would look at.
    pub examined: usize,
    /// Of those, a rule would move them to another category.
    pub rule_changes: usize,
    /// A rule decides them and they stay where they are.
    pub rule_same: usize,
    /// No rule matches: the classifier would be asked.
    pub classifier: usize,
    /// No rule matches and no classifier is asked: left alone.
    pub left: usize,
    /// Not looked at: a category chosen by hand.
    pub by_hand: usize,
    /// Not looked at: a category inherited, from a pending transaction or a purchase.
    pub inherited: usize,
}

/// A transaction whose category a re-categorize changed, by category name.
#[derive(Clone, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub struct Moved {
    pub name: String,
    pub date: jiff::civil::Date,
    pub from: Option<String>,
    pub to: Option<String>,
}

/// What a re-categorize did.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Redone {
    pub summary: ClassifySummary,
    pub examined: usize,
    /// Transactions now in another category.
    pub changed: usize,
    /// Of those examined, how many have no category afterwards.
    pub waiting: usize,
    /// The first [`MOVES_LISTED`] changes, in the order of the ids given.
    pub moves: Vec<Moved>,
}

/// What [`redo_transactions`] would do with the same `which`, `redo` and `method`.
pub fn preview_redo(
    tx: &impl Tx,
    which: &Redo,
    redo: &[ClassificationSource],
    method: Method,
    has_classifier: bool,
    now: Timestamp,
) -> Result<RedoPreview> {
    let ids = which.ids(tx)?;
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    let rules = method.rules(tx)?;
    let matchers: Vec<_> = rules.iter().filter_map(|r| Matcher::new(r).ok()).collect();
    let categories = tx.transaction_categories(false)?;
    let Eligible {
        todo,
        by_hand,
        inherited,
    } = eligible(tx, &ids, redo)?;
    let mut out = RedoPreview {
        examined: todo.len(),
        by_hand,
        inherited,
        ..RedoPreview::default()
    };
    for (txn, account) in &todo {
        let current = tx
            .current_classification(&txn.transaction_id)?
            .and_then(|c| c.transaction_category_id);
        match decide(txn, account, &matchers, None, &categories, now).0 {
            Some(c) if c.transaction_category_id == current => out.rule_same += 1,
            Some(_) => out.rule_changes += 1,
            None if has_classifier && method.asks_the_classifier() => out.classifier += 1,
            None => out.left += 1,
        }
    }
    Ok(out)
}

/// [`classify_transactions`] with `redo`, over the transactions `which` means, deciding
/// by `method`, and reporting what moved.
pub fn redo_transactions<D: Database>(
    db: &D,
    which: &Redo,
    classifier: Option<&dyn Classifier>,
    clock: &dyn Clock,
    redo: &[ClassificationSource],
    method: Method,
    watch: &dyn Fn(&RedoProgress),
) -> Result<Redone> {
    let ids = which.ids(&db.begin()?)?;
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    let category_of = |tx: &D::Tx<'_>, id: &str| -> Result<Option<i64>> {
        Ok(tx
            .current_classification(id)?
            .and_then(|c| c.transaction_category_id))
    };
    let before = {
        let tx = db.begin()?;
        let mut before = Vec::new();
        for (txn, _) in eligible(&tx, &ids, redo)?.todo {
            let category = category_of(&tx, &txn.transaction_id)?;
            before.push((txn, category));
        }
        before
    };
    let summary = classify_watched(db, &ids, classifier, clock, redo, method, watch)?;
    let tx = db.begin()?;
    // Archived ones too: a transaction may be leaving one.
    let names: BTreeMap<_, _> = tx
        .transaction_categories(true)?
        .into_iter()
        .map(|c| (c.id, c.name))
        .collect();
    let mut done = Redone {
        summary,
        examined: before.len(),
        ..Redone::default()
    };
    for (txn, from) in before {
        let to = category_of(&tx, &txn.transaction_id)?;
        done.waiting += usize::from(to.is_none());
        if from == to {
            continue;
        }
        done.changed += 1;
        if done.moves.len() < MOVES_LISTED {
            let name = |id: Option<i64>| id.and_then(|id| names.get(&id).cloned());
            done.moves.push(Moved {
                name: txn.merchant_or_name().to_string(),
                date: txn.date,
                from: name(from),
                to: name(to),
            });
        }
    }
    Ok(done)
}

/// Records the user's choice. It sticks: the pipeline never replaces it.
pub fn correct(
    tx: &mut impl Tx,
    transaction_id: &str,
    category: &TransactionCategory,
    now: Timestamp,
) -> Result<Classification> {
    if tx.transaction(transaction_id)?.is_none() {
        return Err(Error::NotFound(format!("No transaction {transaction_id}")));
    }
    tx.insert_classification(&Classification {
        confidence: Some(1.0),
        ..Classification::new(
            transaction_id,
            Some(category.id),
            ClassificationSource::Manual,
            now,
        )
    })
}

/// The most transactions one bulk change may set.
pub const BULK_LIMIT: usize = 500;

/// A transaction a bulk change moved, with what it replaced, so the change can be
/// undone ([`undo_corrections`]).
#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct Corrected {
    pub transaction_id: String,
    /// The manual classification the change made.
    pub classification_id: i64,
    /// The classification it replaced; `None` when the transaction had none.
    pub previous: Option<Classification>,
}

/// What a bulk change did.
#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct BulkCorrection {
    pub changed: Vec<Corrected>,
    /// Already in that category by the user's choice: left as they were.
    pub skipped: Vec<String>,
}

/// Records the user's choice of `category` for every transaction of `ids`, all or
/// nothing: an empty list, more than [`BULK_LIMIT`], an archived category, or any
/// unknown id (all are named) changes none. A transaction already manually in that
/// category is skipped; one there by a rule or the classifier becomes manual.
pub fn correct_many(
    tx: &mut impl Tx,
    ids: &[String],
    category: &TransactionCategory,
    now: Timestamp,
) -> Result<BulkCorrection> {
    if ids.is_empty() {
        return Err(Error::Invalid("Give at least one transaction".to_owned()));
    }
    if ids.len() > BULK_LIMIT {
        return Err(Error::Invalid(format!(
            "At most {BULK_LIMIT} transactions at a time, not {}",
            ids.len()
        )));
    }
    if category.archived_at.is_some() {
        return Err(Error::Invalid(format!(
            "Transaction category {} is archived",
            quote(&category.name)
        )));
    }
    let mut seen = HashSet::new();
    let ids: Vec<&String> = ids.iter().filter(|id| seen.insert(*id)).collect();
    let mut unknown = Vec::new();
    for id in &ids {
        if tx.transaction(id)?.is_none() {
            unknown.push(id.as_str());
        }
    }
    if !unknown.is_empty() {
        return Err(Error::NotFound(format!(
            "No transaction {}",
            unknown.join(", ")
        )));
    }
    let mut done = BulkCorrection {
        changed: Vec::new(),
        skipped: Vec::new(),
    };
    for id in ids {
        let previous = tx.current_classification(id)?;
        if previous.as_ref().is_some_and(|c| {
            c.source == ClassificationSource::Manual
                && c.transaction_category_id == Some(category.id)
        }) {
            done.skipped.push(id.clone());
            continue;
        }
        let made = correct(tx, id, category, now)?;
        done.changed.push(Corrected {
            transaction_id: id.clone(),
            classification_id: made.id,
            previous,
        });
    }
    Ok(done)
}

/// One change of a bulk change to take back: the classification it made and the one
/// it replaced (`None`: none).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Undo {
    pub transaction_id: String,
    pub classification_id: i64,
    pub previous_id: Option<i64>,
}

/// Puts back what each change replaced. A transaction whose current classification
/// is no longer the one the change made (it was changed again since) is left alone,
/// and its id returned with those skipped. Returns how many were restored.
pub fn undo_corrections(tx: &mut impl Tx, changes: &[Undo]) -> Result<(usize, Vec<String>)> {
    if changes.len() > BULK_LIMIT {
        return Err(Error::Invalid(format!(
            "At most {BULK_LIMIT} transactions at a time, not {}",
            changes.len()
        )));
    }
    let mut restored = 0;
    let mut skipped = Vec::new();
    for change in changes {
        let current = tx.current_classification(&change.transaction_id)?;
        if current.is_none_or(|c| c.id != change.classification_id) {
            skipped.push(change.transaction_id.clone());
            continue;
        }
        tx.restore_classification(&change.transaction_id, change.previous_id)?;
        restored += 1;
    }
    Ok((restored, skipped))
}

// --- Review ------------------------------------------------------------------------

/// A transaction waiting for a transaction category.
#[derive(Clone, PartialEq, Debug)]
pub struct ReviewItem {
    pub transaction: Transaction,
    pub account_name: String,
    /// The current classification: a queued one, or None if never classified.
    pub classification: Option<Classification>,
}

/// Current (unremoved, unsuperseded) transactions with no transaction category,
/// oldest first.
pub fn review_queue(tx: &impl Tx) -> Result<Vec<ReviewItem>> {
    let accounts: BTreeMap<_, _> = tx
        .accounts(None, true)?
        .into_iter()
        .map(|a| (a.account_id, a.name))
        .collect();
    let mut queue = Vec::new();
    for txn in tx.transactions(&TransactionFilter::default())? {
        let current = tx.current_classification(&txn.transaction_id)?;
        if current
            .as_ref()
            .is_some_and(|c| c.transaction_category_id.is_some())
        {
            continue;
        }
        let account_name = accounts
            .get(&txn.account_id)
            .cloned()
            .unwrap_or_else(|| txn.account_id.clone());
        queue.push(ReviewItem {
            transaction: txn,
            account_name,
            classification: current,
        });
    }
    queue.sort_by(|a, b| {
        (a.transaction.period_date(), &a.transaction.transaction_id)
            .cmp(&(b.transaction.period_date(), &b.transaction.transaction_id))
    });
    Ok(queue)
}
