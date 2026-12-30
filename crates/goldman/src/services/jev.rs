//! Jev, `TypeSafe`'s classifier, behind the [`Classifier`] trait.
//!
//! One choice question per transaction: the options are the transaction category
//! names, with their descriptions when set. Only transaction fields are sent
//! (merchant, name, direction, amount in whole dollars, Plaid's category, account
//! type), never ids, account numbers, or dates.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::domain::classify::{Classifier, ClassifierAnswer, ClassifierError};
use crate::domain::{Account, Clock, SystemClock, Transaction, TransactionCategory};
use crate::secrets::{Secret, redact};
use crate::system::{
    HttpRequest, HttpResponse, HttpTransport, NetworkError, OsSleeper, ReqwestTransport, Sleeper,
};

const BASE_URL: &str = "https://api.typesafe.ai";
const MODEL: &str = "jev-latest";
const QUESTION: &str = "category";
const INSTRUCTIONS: &str = "Pick the transaction category that best fits this bank \
     transaction. Money going out is spending; money coming in is income or a refund.";
const TIMEOUT: Duration = Duration::from_secs(10);
const MAX_RETRIES: u32 = 2;
const FIRST_BACKOFF: Duration = Duration::from_millis(500);
/// No retry starts after this long has passed since the first attempt.
const RETRY_BUDGET: Duration = Duration::from_secs(30);

// TypeSafe limits requests and tokens per second for each organization
// (console.typesafe.ai shows them). goldman starts at most 4,000 requests a minute,
// which also stays under 5,000,000 tokens a minute while a request averages under
// 1,250 tokens, and slows down when told to. A throttled request (429, or 529 overloaded) is worth more
// patience than a failing one.
const CONCURRENCY: usize = 64;
/// The least time between the starts of two requests: 4,000 a minute.
const REQUEST_SPACING: Duration = Duration::from_millis(15);
const MAX_THROTTLE_RETRIES: u32 = 6;
const THROTTLE_BUDGET: Duration = Duration::from_mins(2);
/// The longest backoff goldman picks itself (the server may ask for more).
const MAX_BACKOFF: Duration = Duration::from_secs(10);
/// The space left between requests after a throttle: doubled by each one, up to the
/// most, and shrunk by every success.
const FIRST_SPACING: Duration = Duration::from_millis(250);
const MAX_SPACING: Duration = Duration::from_secs(4);
const MIN_SPACING: Duration = Duration::from_millis(50);

/// [`Classifier`] over HTTPS. Blocking.
pub struct JevClient {
    http: Arc<dyn HttpTransport>,
    clock: Arc<dyn Clock>,
    sleeper: Arc<dyn Sleeper>,
    base_url: String,
    api_key: Secret,
    backoff: Duration,
    spacing: Duration,
    throttle: Mutex<Throttle>,
}

/// What being throttled has taught, shared by every request.
#[derive(Default)]
struct Throttle {
    /// Nothing is sent before this.
    until: Option<Timestamp>,
    /// The space between the starts of requests; zero until throttled.
    spacing: Duration,
    /// The earliest the next request may start, while spaced.
    next: Option<Timestamp>,
}

/// One failed attempt: the error, and whether (and when) to try again.
struct Failure {
    error: ClassifierError,
    retry: bool,
    retry_after: Option<Duration>,
    throttled: bool,
}

impl JevClient {
    #[must_use]
    pub fn new(api_key: Secret) -> Self {
        Self::with_system(
            api_key,
            Arc::new(ReqwestTransport::new(Some(TIMEOUT))),
            Arc::new(SystemClock::new(TimeZone::UTC)),
            Arc::new(OsSleeper),
        )
        .with_spacing(REQUEST_SPACING)
    }

    /// Leaves at least `spacing` between the starts of requests.
    #[must_use]
    pub fn with_spacing(mut self, spacing: Duration) -> Self {
        self.spacing = spacing;
        self
    }

    /// A client that sends through `http`, tells the time by `clock`, and waits with
    /// `sleeper` (fakes, in unit tests).
    #[must_use]
    pub fn with_system(
        api_key: Secret,
        http: Arc<dyn HttpTransport>,
        clock: Arc<dyn Clock>,
        sleeper: Arc<dyn Sleeper>,
    ) -> Self {
        Self {
            http,
            clock,
            sleeper,
            base_url: BASE_URL.to_owned(),
            api_key,
            backoff: FIRST_BACKOFF,
            spacing: Duration::ZERO,
            throttle: Mutex::default(),
        }
    }

    /// Sends requests to `url` instead of `TypeSafe`'s host (for tests).
    #[must_use]
    pub fn with_base_url(mut self, url: &str) -> Self {
        url.trim_end_matches('/').clone_into(&mut self.base_url);
        self
    }

    /// Waits `first` before the first retry, doubling after that (for tests).
    #[must_use]
    pub fn with_backoff(mut self, first: Duration) -> Self {
        self.backoff = first;
        self
    }

    fn throttle(&self) -> MutexGuard<'_, Throttle> {
        self.throttle.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// How much of a pause the server asked for is left.
    fn paused(&self, throttle: &Throttle) -> Duration {
        let now = self.clock.now().timestamp();
        throttle
            .until
            .filter(|until| *until > now)
            .map_or(Duration::ZERO, |until| {
                until.duration_since(now).unsigned_abs()
            })
    }

    /// Waits for this request's turn: after any pause, and spaced from the others.
    fn wait_turn(&self) {
        let wait = {
            let mut throttle = self.throttle();
            let now = self.clock.now().timestamp();
            let start = [throttle.until, throttle.next]
                .into_iter()
                .flatten()
                .fold(now, Timestamp::max);
            let spacing = throttle.spacing.max(self.spacing);
            if !spacing.is_zero() {
                throttle.next = start.checked_add(spacing).ok();
            }
            start.duration_since(now).unsigned_abs()
        };
        if !wait.is_zero() {
            self.sleeper.sleep(wait);
        }
    }

    /// Holds every request back for `wait`, and spaces them out from then on. Several
    /// refusals during one pause count once.
    fn slow_down(&self, wait: Duration) {
        let mut throttle = self.throttle();
        if self.paused(&throttle).is_zero() {
            throttle.spacing = (throttle.spacing * 2).clamp(FIRST_SPACING, MAX_SPACING);
        }
        let until = self
            .clock
            .now()
            .timestamp()
            .checked_add(wait.min(THROTTLE_BUDGET))
            .ok();
        throttle.until = throttle.until.max(until);
    }

    fn speed_up(&self) {
        let mut throttle = self.throttle();
        throttle.spacing = throttle.spacing * 9 / 10;
        if throttle.spacing < MIN_SPACING {
            throttle.spacing = Duration::ZERO;
        }
    }

    /// Up to a quarter less than `backoff`, so that requests refused together don't
    /// all come back together.
    fn jittered(&self, backoff: Duration) -> Duration {
        // The clock's microseconds are random enough for this.
        let nanos = self
            .clock
            .now()
            .timestamp()
            .subsec_nanosecond()
            .unsigned_abs();
        let fraction = f64::from(nanos % 1_000_000) / 1e6;
        backoff.mul_f64(1.0 - fraction / 4.0)
    }

    /// The response body, after retrying what may succeed on a second attempt.
    fn ask(&self, body: &Value) -> Result<String, ClassifierError> {
        self.wait_turn();
        let started = self.clock.now().timestamp();
        let mut backoff = self.backoff;
        let mut retries = 0;
        loop {
            let failure = match self.attempt(body) {
                Ok(text) => {
                    self.speed_up();
                    return Ok(text);
                }
                Err(failure) => failure,
            };
            let wait = failure
                .retry_after
                .unwrap_or_else(|| self.jittered(backoff));
            let (most, budget) = if failure.throttled {
                self.slow_down(wait);
                (MAX_THROTTLE_RETRIES, THROTTLE_BUDGET)
            } else {
                (MAX_RETRIES, RETRY_BUDGET)
            };
            let elapsed = self
                .clock
                .now()
                .timestamp()
                .duration_since(started)
                .unsigned_abs();
            if !failure.retry || retries == most || elapsed.saturating_add(wait) >= budget {
                return Err(failure.error);
            }
            self.sleeper.sleep(wait);
            // Retries take turns too: another request may have been told to wait longer.
            self.wait_turn();
            backoff = (backoff * 2).min(MAX_BACKOFF.max(self.backoff));
            retries += 1;
        }
    }

    fn attempt(&self, body: &Value) -> Result<String, Failure> {
        let network = |e: NetworkError| {
            let kind = if e.timed_out {
                "timed out"
            } else if e.connect {
                "could not connect"
            } else {
                "the connection failed"
            };
            Failure {
                error: transient(format!(
                    "Request to decision model failed: network error ({kind})"
                )),
                retry: true,
                retry_after: None,
                throttled: false,
            }
        };
        let request = HttpRequest::post_json(format!("{}/v1/systemone", self.base_url), body)
            .bearer(self.api_key.expose());
        let response = self.http.post(&request).map_err(network)?;
        let status = response.status;
        let retry_after = retry_after(&response);
        let text = response.body;
        if (200..300).contains(&status) {
            return Ok(text);
        }
        let retry = matches!(status, 408 | 429 | 500..);
        let error = if matches!(status, 401 | 403) {
            permanent("The decision model rejected the typesafe-api-key secret".to_owned())
        } else {
            ClassifierError {
                message: redact(&format!(
                    "Request to decision model failed: HTTP {status}: {}",
                    detail(&text)
                )),
                transient: retry,
            }
        };
        Err(Failure {
            error,
            retry,
            retry_after,
            throttled: matches!(status, 429 | 529),
        })
    }
}

impl Classifier for JevClient {
    fn concurrency(&self) -> usize {
        CONCURRENCY
    }

    fn notice(&self) -> Option<String> {
        let wait = self.paused(&self.throttle());
        (!wait.is_zero()).then(|| {
            format!(
                "The decision model is limiting requests; pausing for {} s",
                wait.as_millis().div_ceil(1000)
            )
        })
    }

    fn classify(
        &self,
        txn: &Transaction,
        categories: &[TransactionCategory],
        account: &Account,
    ) -> Result<ClassifierAnswer, ClassifierError> {
        #[derive(Deserialize)]
        struct Response {
            model: String,
            answers: Answers,
        }
        #[derive(Deserialize)]
        struct Answers {
            category: Choice,
        }
        #[derive(Deserialize)]
        struct Choice {
            choice: String,
            confidence: f64,
        }

        if categories.is_empty() {
            return Err(permanent(
                "There are no categories to choose from".to_owned(),
            ));
        }
        let criteria: Map<String, Value> = categories
            .iter()
            .map(|c| (c.name.clone(), json!(c.description)))
            .collect();
        let text = self.ask(&json!({
            "model": MODEL,
            "state": state(txn, account),
            "questions": {
                QUESTION: {"type": "choice", "instructions": INSTRUCTIONS, "criteria": criteria},
            },
        }))?;
        let response: Response = serde_json::from_str(&text).map_err(|_| {
            transient("The decision model's response was not what goldman expects".to_owned())
        })?;
        let answer = response.answers.category;
        let category = categories
            .iter()
            .find(|c| c.name == answer.choice)
            .ok_or_else(|| {
                permanent(format!(
                    "The decision model returned an unknown category {:?}",
                    answer.choice
                ))
            })?;
        Ok(ClassifierAnswer {
            transaction_category_id: category.id,
            confidence: answer.confidence,
            model: Some(response.model),
        })
    }
}

/// What Jev sees about `txn`. Fields Plaid left empty are omitted.
fn state(txn: &Transaction, account: &Account) -> Map<String, Value> {
    let mut state = Map::new();
    let mut set = |key: &str, value: String| {
        if !value.is_empty() {
            state.insert(key.to_owned(), Value::String(value));
        }
    };
    let joined = |parts: [Option<&str>; 2]| {
        parts
            .into_iter()
            .flatten()
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>()
            .join(" / ")
    };
    let cents = txn.amount.cents();
    let direction = if cents < 0 {
        "spend"
    } else {
        "income or refund"
    };
    set("merchant", txn.merchant_name.clone().unwrap_or_default());
    set("name", txn.name.clone());
    set("direction", direction.to_owned());
    set(
        "amount_usd",
        ((cents.unsigned_abs() + 50) / 100).to_string(),
    );
    set(
        "plaid_category",
        joined([txn.pfc_primary.as_deref(), txn.pfc_detailed.as_deref()]),
    );
    set(
        "account_type",
        joined([Some(&account.kind), account.subtype.as_deref()]),
    );
    state
}

/// The wait the server asked for, from `retry-after-ms` or `retry-after` (seconds).
fn retry_after(response: &HttpResponse) -> Option<Duration> {
    // A date in `retry-after` is not read: the backoff stands in for it.
    let number = |name: &str, unit: f64| {
        let value: f64 = response.header(name)?.trim().parse().ok()?;
        Duration::try_from_secs_f64(value * unit).ok()
    };
    number("retry-after-ms", 0.001).or_else(|| number("retry-after", 1.0))
}

/// The server's explanation of an error response.
fn detail(body: &str) -> String {
    let parsed: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    [
        "/error/message",
        "/error",
        "/message",
        "/detail/message",
        "/detail",
        "/detail/0/msg",
    ]
    .iter()
    .find_map(|path| parsed.pointer(path)?.as_str())
    .map_or_else(
        || body.chars().take(200).collect(),
        |text| text.chars().take(200).collect(),
    )
}

fn permanent(message: String) -> ClassifierError {
    ClassifierError {
        message,
        transient: false,
    }
}

fn transient(message: String) -> ClassifierError {
    ClassifierError {
        message,
        transient: true,
    }
}
