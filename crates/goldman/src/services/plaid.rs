//! Plaid: the [`Plaid`] trait goldman calls, and [`PlaidClient`], its implementation
//! over Plaid's JSON API.
//!
//! Every failure is a [`PlaidError`] whose message names the call and never holds a
//! secret: Plaid's own explanation is passed through [`redact`].

use std::fmt;
use std::time::Duration;

use jiff::civil::Date;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::config::PlaidEnvironment;
use crate::domain::recurring::RecurringStream;
use crate::domain::{Currency, Money};
use crate::secrets::{Secret, redact};

/// Plaid's error code when the user must log in again through Link update mode.
pub const LOGIN_REQUIRED: &str = "ITEM_LOGIN_REQUIRED";
/// Plaid's error code when an Item's data changed while sync was paging through it.
pub const MUTATION_DURING_PAGINATION: &str = "TRANSACTIONS_SYNC_MUTATION_DURING_PAGINATION";
/// Error types worth retrying later.
const TRANSIENT_ERROR_TYPES: [&str; 3] = ["RATE_LIMIT_EXCEEDED", "API_ERROR", "INSTITUTION_ERROR"];
/// Transactions per `/transactions/sync` page (Plaid's maximum).
pub const SYNC_PAGE_SIZE: u32 = 500;
/// The API version goldman's requests and parsing follow.
const PLAID_VERSION: &str = "2020-09-14";
const CLIENT_NAME: &str = "goldman";
const TIMEOUT: Duration = Duration::from_mins(1);

/// A failed Plaid call. `code` is Plaid's `error_code` when known; `transient` is
/// true when the same call may succeed later (rate limits, outages, network errors).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaidError {
    pub message: String,
    pub code: Option<String>,
    pub transient: bool,
}

impl PlaidError {
    /// A permanent error with no code.
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            code: None,
            transient: false,
        }
    }

    #[must_use]
    pub fn with_code(mut self, code: &str) -> Self {
        self.code = Some(code.to_owned());
        self
    }

    #[must_use]
    pub fn transient(mut self) -> Self {
        self.transient = true;
        self
    }

    /// The Item needs the user to log in again.
    #[must_use]
    pub fn is_login_required(&self) -> bool {
        self.code.as_deref() == Some(LOGIN_REQUIRED)
    }
}

impl fmt::Display for PlaidError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for PlaidError {}

pub type PlaidResult<T> = Result<T, PlaidError>;

/// Non-secret state of one Item, from `/item/get`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemInfo {
    pub item_id: String,
    pub institution_id: Option<String>,
    pub error_code: Option<String>,
}

/// One account on an Item. Balances are as Plaid reports them, not in goldman's
/// money-in sign: on a credit or loan account the current balance is what is owed.
#[derive(Clone, Debug, PartialEq)]
pub struct AccountInfo {
    pub account_id: String,
    pub name: String,
    pub official_name: Option<String>,
    pub mask: Option<String>,
    /// Plaid's account `type` (`depository`, `credit`, …).
    pub kind: String,
    pub subtype: Option<String>,
    pub current_balance: Option<Money>,
    pub available_balance: Option<Money>,
    pub credit_limit: Option<Money>,
}

/// One transaction as `/transactions/sync` reports it, in goldman's sign (`amount`
/// positive is money in). `raw_json` is Plaid's whole record, written as the Python
/// build wrote it (`json.dumps(record, sort_keys=True)`).
#[derive(Clone, Debug, PartialEq)]
pub struct PlaidTransaction {
    pub transaction_id: String,
    pub account_id: String,
    pub pending_transaction_id: Option<String>,
    pub amount: Money,
    pub date: Date,
    pub authorized_date: Option<Date>,
    pub name: String,
    pub merchant_name: Option<String>,
    pub pfc_primary: Option<String>,
    pub pfc_detailed: Option<String>,
    pub pending: bool,
    pub raw_json: String,
}

/// One page of `/transactions/sync`. `removed` holds transaction ids;
/// `next_cursor` is empty when Plaid has no data for the Item yet.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct SyncPage {
    pub added: Vec<PlaidTransaction>,
    pub modified: Vec<PlaidTransaction>,
    pub removed: Vec<String>,
    pub accounts: Vec<AccountInfo>,
    pub next_cursor: String,
    pub has_more: bool,
}

/// The Plaid calls goldman makes.
pub trait Plaid {
    /// A Link token: for a new Item, or for update mode when `access_token` is given.
    fn create_link_token(
        &self,
        user_id: &str,
        access_token: Option<&Secret>,
    ) -> PlaidResult<String>;
    /// The new Item's id and access token.
    fn exchange_public_token(&self, public_token: &str) -> PlaidResult<(String, Secret)>;
    fn get_item(&self, access_token: &Secret) -> PlaidResult<ItemInfo>;
    /// The Item's accounts with their balances (the bank's last refresh).
    fn get_accounts(&self, access_token: &Secret) -> PlaidResult<Vec<AccountInfo>>;
    fn institution_name(&self, institution_id: &str) -> PlaidResult<Option<String>>;
    fn remove_item(&self, access_token: &Secret) -> PlaidResult<()>;
    fn update_webhook(&self, access_token: &Secret, url: &str) -> PlaidResult<()>;
    /// The page after `cursor` (the first page when `None`).
    fn sync_transactions(
        &self,
        access_token: &Secret,
        cursor: Option<&str>,
    ) -> PlaidResult<SyncPage>;
    /// Asks Plaid to fetch new data now (a separately billed add-on).
    fn refresh_transactions(&self, access_token: &Secret) -> PlaidResult<()>;
    /// The streams on `account_ids`: outflows, then inflows.
    fn recurring_transactions(
        &self,
        access_token: &Secret,
        account_ids: &[String],
    ) -> PlaidResult<Vec<RecurringStream>>;
    /// Sandbox only: puts the Item into `ITEM_LOGIN_REQUIRED`.
    fn sandbox_reset_login(&self, access_token: &Secret) -> PlaidResult<()>;
    /// Sandbox only: makes Plaid send a `TRANSACTIONS` webhook with `webhook_code`.
    fn sandbox_fire_webhook(&self, access_token: &Secret, webhook_code: &str) -> PlaidResult<()>;
}

/// What a [`PlaidClient`] needs from `[plaid]` in `config.toml`.
#[derive(Clone, Debug)]
pub struct PlaidSettings {
    pub environment: PlaidEnvironment,
    pub country_codes: Vec<String>,
    pub days_requested: u16,
    /// Sent with new Link tokens when not empty.
    pub webhook_url: String,
}

impl From<&crate::config::PlaidConfig> for PlaidSettings {
    fn from(config: &crate::config::PlaidConfig) -> Self {
        Self {
            environment: config.environment,
            country_codes: config.country_codes.clone(),
            days_requested: config.days_requested,
            webhook_url: config.webhook_url.clone(),
        }
    }
}

/// Plaid's API host for `environment`.
#[must_use]
pub const fn host(environment: PlaidEnvironment) -> &'static str {
    match environment {
        PlaidEnvironment::Sandbox => "https://sandbox.plaid.com",
        PlaidEnvironment::Production => "https://production.plaid.com",
    }
}

/// [`Plaid`] over HTTPS. Blocking: async callers run it on a blocking thread.
pub struct PlaidClient {
    http: reqwest::blocking::Client,
    base_url: String,
    settings: PlaidSettings,
    client_id: Secret,
    secret: Secret,
}

impl PlaidClient {
    #[must_use]
    pub fn new(settings: PlaidSettings, client_id: Secret, secret: Secret) -> Self {
        let http = reqwest::blocking::Client::builder()
            .timeout(TIMEOUT)
            .user_agent(concat!("goldman/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("the HTTP client's settings are valid");
        Self {
            http,
            base_url: host(settings.environment).to_owned(),
            settings,
            client_id,
            secret,
        }
    }

    /// Sends requests to `url` instead of Plaid's host (for tests).
    #[must_use]
    pub fn with_base_url(mut self, url: &str) -> Self {
        url.trim_end_matches('/').clone_into(&mut self.base_url);
        self
    }

    fn call(&self, path: &str, body: &Value) -> PlaidResult<Value> {
        let operation = path.trim_start_matches('/');
        let response = self
            .http
            .post(format!("{}{path}", self.base_url))
            .header("PLAID-CLIENT-ID", self.client_id.expose())
            .header("PLAID-SECRET", self.secret.expose())
            .header("Plaid-Version", PLAID_VERSION)
            .json(body)
            .send()
            .map_err(|e| network_error(operation, &e))?;
        let status = response.status();
        let text = response.text().map_err(|e| network_error(operation, &e))?;
        if !status.is_success() {
            return Err(api_error(operation, status, &text));
        }
        serde_json::from_str(&text).map_err(|_| unexpected(operation))
    }

    /// Calls `path` and reads the answer as `T`.
    fn read<T: for<'de> Deserialize<'de>>(&self, path: &str, body: &Value) -> PlaidResult<T> {
        let value = self.call(path, body)?;
        T::deserialize(&value).map_err(|_| unexpected(path.trim_start_matches('/')))
    }

    fn sandbox_only(&self, operation: &str) -> PlaidResult<()> {
        if self.settings.environment == PlaidEnvironment::Sandbox {
            Ok(())
        } else {
            Err(PlaidError::new(format!(
                "{operation} works only in the sandbox"
            )))
        }
    }
}

fn network_error(operation: &str, error: &reqwest::Error) -> PlaidError {
    let kind = if error.is_timeout() {
        "timed out"
    } else if error.is_connect() {
        "could not connect"
    } else {
        "the connection failed"
    };
    PlaidError::new(format!("Plaid {operation} failed: network error ({kind})")).transient()
}

fn unexpected(operation: &str) -> PlaidError {
    PlaidError::new(format!(
        "Plaid {operation} failed: the response was not what goldman expects"
    ))
}

fn api_error(operation: &str, status: reqwest::StatusCode, body: &str) -> PlaidError {
    // Plaid's own field names.
    #[allow(clippy::struct_field_names)]
    #[derive(Deserialize, Default)]
    struct Body {
        error_code: Option<String>,
        error_type: Option<String>,
        error_message: Option<String>,
    }
    let body: Body = serde_json::from_str(body).unwrap_or_default();
    let detail = body
        .error_message
        .filter(|m| !m.is_empty())
        .or_else(|| status.canonical_reason().map(str::to_owned))
        .unwrap_or_else(|| "no details".to_owned());
    let shown = body
        .error_code
        .clone()
        .unwrap_or_else(|| status.as_u16().to_string());
    let transient = status.as_u16() == 429
        || status.is_server_error()
        || body
            .error_type
            .as_deref()
            .is_some_and(|t| TRANSIENT_ERROR_TYPES.contains(&t));
    PlaidError {
        message: redact(&format!("Plaid {operation} failed ({shown}): {detail}")),
        transient: transient && body.error_code.as_deref() != Some(LOGIN_REQUIRED),
        code: body.error_code,
    }
}

impl Plaid for PlaidClient {
    fn create_link_token(
        &self,
        user_id: &str,
        access_token: Option<&Secret>,
    ) -> PlaidResult<String> {
        #[derive(Deserialize)]
        struct Answer {
            link_token: String,
        }
        let mut body = json!({
            "client_name": CLIENT_NAME,
            "language": "en",
            "country_codes": self.settings.country_codes,
            "user": {"client_user_id": user_id},
        });
        if let Some(token) = access_token {
            // Update mode: no products (Plaid's rule). Account selection lets the user
            // add accounts opened since the first link.
            body["access_token"] = json!(token.expose());
            body["update"] = json!({"account_selection_enabled": true});
        } else {
            body["products"] = json!(["transactions"]);
            body["transactions"] = json!({"days_requested": self.settings.days_requested});
        }
        if !self.settings.webhook_url.is_empty() {
            body["webhook"] = json!(self.settings.webhook_url);
        }
        let answer: Answer = self.read("/link/token/create", &body)?;
        Ok(answer.link_token)
    }

    fn exchange_public_token(&self, public_token: &str) -> PlaidResult<(String, Secret)> {
        #[derive(Deserialize)]
        struct Answer {
            item_id: String,
            access_token: String,
        }
        let answer: Answer = self.read(
            "/item/public_token/exchange",
            &json!({"public_token": public_token}),
        )?;
        Ok((answer.item_id, Secret::new(answer.access_token)))
    }

    fn get_item(&self, access_token: &Secret) -> PlaidResult<ItemInfo> {
        #[derive(Deserialize)]
        struct Answer {
            item: WireItem,
        }
        #[derive(Deserialize)]
        struct WireItem {
            item_id: String,
            institution_id: Option<String>,
            error: Option<WireItemError>,
        }
        #[derive(Deserialize)]
        struct WireItemError {
            error_code: Option<String>,
        }
        let answer: Answer = self.read("/item/get", &token_body(access_token))?;
        Ok(ItemInfo {
            item_id: answer.item.item_id,
            institution_id: answer.item.institution_id,
            error_code: answer.item.error.and_then(|e| e.error_code),
        })
    }

    fn get_accounts(&self, access_token: &Secret) -> PlaidResult<Vec<AccountInfo>> {
        #[derive(Deserialize)]
        struct Answer {
            accounts: Vec<WireAccount>,
        }
        let operation = "accounts/get";
        let answer: Answer = self.read("/accounts/get", &token_body(access_token))?;
        answer
            .accounts
            .into_iter()
            .map(|a| a.parse().ok_or_else(|| unexpected(operation)))
            .collect()
    }

    fn institution_name(&self, institution_id: &str) -> PlaidResult<Option<String>> {
        #[derive(Deserialize)]
        struct Answer {
            institution: Institution,
        }
        #[derive(Deserialize)]
        struct Institution {
            name: Option<String>,
        }
        let answer: Answer = self.read(
            "/institutions/get_by_id",
            &json!({
                "institution_id": institution_id,
                "country_codes": self.settings.country_codes,
            }),
        )?;
        Ok(answer.institution.name)
    }

    fn remove_item(&self, access_token: &Secret) -> PlaidResult<()> {
        self.call("/item/remove", &token_body(access_token))
            .map(drop)
    }

    fn update_webhook(&self, access_token: &Secret, url: &str) -> PlaidResult<()> {
        self.call(
            "/item/webhook/update",
            &json!({"access_token": access_token.expose(), "webhook": url}),
        )
        .map(drop)
    }

    fn sync_transactions(
        &self,
        access_token: &Secret,
        cursor: Option<&str>,
    ) -> PlaidResult<SyncPage> {
        let mut body = json!({"access_token": access_token.expose(), "count": SYNC_PAGE_SIZE});
        if let Some(cursor) = cursor.filter(|c| !c.is_empty()) {
            body["cursor"] = json!(cursor);
        }
        let answer = self.call("/transactions/sync", &body)?;
        sync_page(&answer).ok_or_else(|| unexpected("transactions/sync"))
    }

    fn refresh_transactions(&self, access_token: &Secret) -> PlaidResult<()> {
        self.call("/transactions/refresh", &token_body(access_token))
            .map(drop)
    }

    fn recurring_transactions(
        &self,
        access_token: &Secret,
        account_ids: &[String],
    ) -> PlaidResult<Vec<RecurringStream>> {
        let answer = self.call(
            "/transactions/recurring/get",
            &json!({"access_token": access_token.expose(), "account_ids": account_ids}),
        )?;
        recurring_streams(&answer).ok_or_else(|| unexpected("transactions/recurring/get"))
    }

    fn sandbox_reset_login(&self, access_token: &Secret) -> PlaidResult<()> {
        self.sandbox_only("sandbox/item/reset_login")?;
        self.call("/sandbox/item/reset_login", &token_body(access_token))
            .map(drop)
    }

    fn sandbox_fire_webhook(&self, access_token: &Secret, webhook_code: &str) -> PlaidResult<()> {
        self.sandbox_only("sandbox/item/fire_webhook")?;
        self.call(
            "/sandbox/item/fire_webhook",
            &json!({
                "access_token": access_token.expose(),
                "webhook_type": "TRANSACTIONS",
                "webhook_code": webhook_code,
            }),
        )
        .map(drop)
    }
}

fn token_body(access_token: &Secret) -> Value {
    json!({"access_token": access_token.expose()})
}

// --- Reading Plaid's answers ------------------------------------------------------

#[derive(Deserialize)]
struct WireAccount {
    account_id: String,
    name: String,
    official_name: Option<String>,
    mask: Option<String>,
    #[serde(rename = "type")]
    kind: String,
    subtype: Option<String>,
    balances: Option<WireBalances>,
}

#[derive(Deserialize)]
struct WireBalances {
    current: Option<serde_json::Number>,
    available: Option<serde_json::Number>,
    limit: Option<serde_json::Number>,
    iso_currency_code: Option<String>,
}

impl WireAccount {
    fn parse(self) -> Option<AccountInfo> {
        let (current, available, limit) = match self.balances {
            None => (None, None, None),
            Some(b) => {
                let currency = currency_or_usd(b.iso_currency_code.as_deref())?;
                // Balances keep Plaid's sign, which `Money::from_plaid` flips.
                let balance = |n: Option<serde_json::Number>| -> Option<Option<Money>> {
                    match n {
                        None => Some(None),
                        Some(n) => money(&n, currency).map(|m| Some(-m)),
                    }
                };
                (
                    balance(b.current)?,
                    balance(b.available)?,
                    balance(b.limit)?,
                )
            }
        };
        Some(AccountInfo {
            account_id: self.account_id,
            name: self.name,
            official_name: self.official_name,
            mask: self.mask,
            kind: self.kind,
            subtype: self.subtype,
            current_balance: current,
            available_balance: available,
            credit_limit: limit,
        })
    }
}

#[derive(Deserialize)]
struct WireTransaction {
    transaction_id: String,
    account_id: String,
    pending_transaction_id: Option<String>,
    amount: serde_json::Number,
    iso_currency_code: Option<String>,
    date: String,
    authorized_date: Option<String>,
    name: String,
    merchant_name: Option<String>,
    personal_finance_category: Option<WireCategory>,
    pending: bool,
}

#[derive(Deserialize)]
struct WireCategory {
    primary: Option<String>,
    detailed: Option<String>,
}

fn transaction(record: &Value) -> Option<PlaidTransaction> {
    let t = WireTransaction::deserialize(record).ok()?;
    let currency = if t.iso_currency_code.is_none() {
        tracing::warn!(
            "Transaction {} has no ISO currency code; assuming USD",
            t.transaction_id
        );
        Currency::USD
    } else {
        currency_or_usd(t.iso_currency_code.as_deref())?
    };
    let (pfc_primary, pfc_detailed) = t
        .personal_finance_category
        .map_or((None, None), |c| (c.primary, c.detailed));
    Some(PlaidTransaction {
        amount: money(&t.amount, currency)?,
        date: t.date.parse().ok()?,
        authorized_date: t.authorized_date.map(|d| d.parse()).transpose().ok()?,
        transaction_id: t.transaction_id,
        account_id: t.account_id,
        pending_transaction_id: t.pending_transaction_id,
        name: t.name,
        merchant_name: t.merchant_name,
        pfc_primary,
        pfc_detailed,
        pending: t.pending,
        raw_json: python_json(record),
    })
}

/// A [`SyncPage`] from a `/transactions/sync` answer; None if it isn't one.
#[must_use]
pub fn sync_page(answer: &Value) -> Option<SyncPage> {
    let list = |key: &str| -> &[Value] {
        answer
            .get(key)
            .and_then(Value::as_array)
            .map_or(&[], Vec::as_slice)
    };
    Some(SyncPage {
        added: list("added")
            .iter()
            .map(transaction)
            .collect::<Option<_>>()?,
        modified: list("modified")
            .iter()
            .map(transaction)
            .collect::<Option<_>>()?,
        removed: list("removed")
            .iter()
            .map(|r| Some(r.get("transaction_id")?.as_str()?.to_owned()))
            .collect::<Option<_>>()?,
        accounts: list("accounts")
            .iter()
            .map(|a| WireAccount::deserialize(a).ok()?.parse())
            .collect::<Option<_>>()?,
        next_cursor: answer
            .get("next_cursor")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        has_more: answer
            .get("has_more")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

#[derive(Deserialize)]
struct WireStream {
    stream_id: String,
    account_id: String,
    description: String,
    merchant_name: Option<String>,
    frequency: String,
    average_amount: WireAmount,
    last_amount: WireAmount,
    first_date: String,
    last_date: String,
    predicted_next_date: Option<String>,
    is_active: bool,
    status: Option<String>,
}

#[derive(Deserialize)]
struct WireAmount {
    amount: serde_json::Number,
    iso_currency_code: Option<String>,
}

impl WireAmount {
    fn money(&self) -> Option<Money> {
        money(
            &self.amount,
            currency_or_usd(self.iso_currency_code.as_deref())?,
        )
    }
}

fn stream(record: &Value, inflow: bool) -> Option<RecurringStream> {
    let s = WireStream::deserialize(record).ok()?;
    Some(RecurringStream {
        average_amount: s.average_amount.money()?,
        last_amount: s.last_amount.money()?,
        first_date: s.first_date.parse().ok()?,
        last_date: s.last_date.parse().ok()?,
        predicted_next_date: s.predicted_next_date.map(|d| d.parse()).transpose().ok()?,
        frequency: s.frequency.parse().unwrap_or_else(|e| match e {}),
        status: s
            .status
            .as_deref()
            .unwrap_or("UNKNOWN")
            .parse()
            .unwrap_or_else(|e| match e {}),
        stream_id: s.stream_id,
        account_id: s.account_id,
        description: s.description,
        merchant_name: s.merchant_name,
        is_active: s.is_active,
        inflow,
    })
}

/// The streams of a `/transactions/recurring/get` answer: outflows, then inflows.
fn recurring_streams(answer: &Value) -> Option<Vec<RecurringStream>> {
    let streams = |key: &str, inflow: bool| -> Option<Vec<RecurringStream>> {
        answer
            .get(key)
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice)
            .iter()
            .map(|s| stream(s, inflow))
            .collect()
    };
    let mut all = streams("outflow_streams", false)?;
    all.extend(streams("inflow_streams", true)?);
    Some(all)
}

fn currency_or_usd(code: Option<&str>) -> Option<Currency> {
    code.map_or(Some(Currency::USD), |c| Currency::new(c).ok())
}

/// A Plaid amount (positive is money out) in goldman's sign.
fn money(amount: &serde_json::Number, currency: Currency) -> Option<Money> {
    let text = match amount.as_f64() {
        Some(f) if !amount.is_i64() && !amount.is_u64() => crate::domain::python_float(f),
        _ => amount.to_string(),
    };
    Money::from_plaid(&text, currency).ok()
}

// --- Python's json.dumps ----------------------------------------------------------

/// `value` as Python's `json.dumps(value, sort_keys=True)` writes it: keys sorted,
/// `", "` and `": "` between items, non-ASCII escaped, floats as `repr` gives them.
#[must_use]
pub fn python_json(value: &Value) -> String {
    let mut out = String::new();
    write_python_json(value, &mut out);
    out
}

fn write_python_json(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => match n.as_f64() {
            Some(f) if !n.is_i64() && !n.is_u64() => out.push_str(&crate::domain::python_float(f)),
            _ => out.push_str(&n.to_string()),
        },
        Value::String(s) => write_python_string(s, out),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                write_python_json(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push('{');
            for (i, key) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                write_python_string(key, out);
                out.push_str(": ");
                write_python_json(&map[key], out);
            }
            out.push('}');
        }
    }
}

fn write_python_string(text: &str, out: &mut String) {
    use std::fmt::Write as _;
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            ' '..='~' => out.push(c),
            _ => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    let _ = write!(out, "\\u{unit:04x}");
                }
            }
        }
    }
    out.push('"');
}
