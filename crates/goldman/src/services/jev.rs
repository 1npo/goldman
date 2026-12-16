//! Jev, `TypeSafe`'s classifier, behind the [`Classifier`] trait.
//!
//! One choice question per transaction: the options are the transaction category
//! names, with their descriptions when set. Only transaction fields are sent
//! (merchant, name, direction, amount in whole dollars, Plaid's category, account
//! type), never ids, account numbers, or dates.

use std::sync::Arc;
use std::time::Duration;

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

/// [`Classifier`] over HTTPS. Blocking.
pub struct JevClient {
    http: Arc<dyn HttpTransport>,
    clock: Arc<dyn Clock>,
    sleeper: Arc<dyn Sleeper>,
    base_url: String,
    api_key: Secret,
    backoff: Duration,
}

/// One failed attempt: the error, and whether (and when) to try again.
struct Failure {
    error: ClassifierError,
    retry: bool,
    retry_after: Option<Duration>,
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

    /// The response body, after retrying what may succeed on a second attempt.
    fn ask(&self, body: &Value) -> Result<String, ClassifierError> {
        let started = self.clock.now().timestamp();
        let mut backoff = self.backoff;
        let mut retries = 0;
        loop {
            let failure = match self.attempt(body) {
                Ok(text) => return Ok(text),
                Err(failure) => failure,
            };
            let wait = failure.retry_after.unwrap_or(backoff);
            let elapsed = self
                .clock
                .now()
                .timestamp()
                .duration_since(started)
                .unsigned_abs();
            if !failure.retry
                || retries == MAX_RETRIES
                || elapsed.saturating_add(wait) >= RETRY_BUDGET
            {
                return Err(failure.error);
            }
            self.sleeper.sleep(wait);
            backoff *= 2;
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
                error: transient(format!("Jev request failed: network error ({kind})")),
                retry: true,
                retry_after: None,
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
            permanent("The TypeSafe API key was rejected".to_owned())
        } else {
            ClassifierError {
                message: redact(&format!(
                    "Jev request failed (HTTP {status}): {}",
                    detail(&text)
                )),
                transient: retry,
            }
        };
        Err(Failure {
            error,
            retry,
            retry_after,
        })
    }
}

impl Classifier for JevClient {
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
        let response: Response = serde_json::from_str(&text)
            .map_err(|_| transient("Jev's response was not what goldman expects".to_owned()))?;
        let answer = response.answers.category;
        let category = categories
            .iter()
            .find(|c| c.name == answer.choice)
            .ok_or_else(|| {
                permanent(format!(
                    "Jev returned an unknown category {:?}",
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
    let number = |name: &str| response.header(name)?.trim().parse::<u64>().ok();
    number("retry-after-ms")
        .map(Duration::from_millis)
        .or_else(|| number("retry-after").map(Duration::from_secs))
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
