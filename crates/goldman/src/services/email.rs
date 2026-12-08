//! Email: the reports and alerts rendered from the templates, and [`SmtpNotifier`],
//! which sends them through an SMTP server (Proton Bridge) with STARTTLS.
//!
//! Bridge serves a self-signed certificate, so `email.ca_file` names the one exported
//! from the Bridge app; when it is set, only that certificate is trusted.

use std::time::Duration;

use jiff::civil::Date;
use lettre::message::{Mailbox, MultiPart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::client::{Certificate, CertificateStore, Tls, TlsParameters};
use lettre::{Message, SmtpTransport, Transport};
use minijinja::syntax::SyntaxConfig;
use minijinja::value::Serde;
use minijinja::{AutoEscape, Environment, Output, State, UndefinedBehavior, Value};
use serde::{Deserialize, Serialize};

use crate::config::EmailConfig;
use crate::domain::alerts::{Alert, ChargeAlert, ThresholdAlert};
use crate::domain::notify::{Notification, Notifier, NotifierError};
use crate::domain::reports::{REPORT_KINDS, ReportData};
use crate::domain::{Currency, ItemStatus, Money, PeriodKind, SentLogKey, Transaction};
use crate::secrets::{Secret, redact};

const SMTP_TIMEOUT: Duration = Duration::from_secs(30);
const ITEM_STATUS_KIND: &str = "item_status";
const FIX_LOGIN: &str =
    "Run goldman link, open the page it prints, and choose Fix login for this bank.";

const TEMPLATES: [(&str, &str); 5] = [
    (
        "base.html.j2",
        include_str!("../../templates/email/base.html.j2"),
    ),
    (
        "alert.html.j2",
        include_str!("../../templates/email/alert.html.j2"),
    ),
    (
        "alert.txt.j2",
        include_str!("../../templates/email/alert.txt.j2"),
    ),
    (
        "report.html.j2",
        include_str!("../../templates/email/report.html.j2"),
    ),
    (
        "report.txt.j2",
        include_str!("../../templates/email/report.txt.j2"),
    ),
];

// --- What the templates see --------------------------------------------------------

/// [`Money`] as the `money` filters read it.
#[derive(Serialize, Deserialize, Clone)]
struct Amount {
    cents: i64,
    currency: String,
}

impl From<Money> for Amount {
    fn from(money: Money) -> Self {
        Self {
            cents: money.cents(),
            currency: money.currency().as_str().to_owned(),
        }
    }
}

impl Amount {
    fn money(&self) -> Money {
        let currency = Currency::new(&self.currency).expect("it came from a Money");
        Money::new(self.cents, currency)
    }
}

#[derive(Serialize)]
struct Budget {
    cap: Amount,
    remaining: Amount,
    fraction: f64,
}

#[derive(Serialize)]
struct Category<'a> {
    name: &'a str,
    spend: Amount,
    budget: Option<Budget>,
}

#[derive(Serialize)]
struct Merchant<'a> {
    name: &'a str,
    spend: Amount,
    count: u64,
}

#[derive(Serialize)]
struct Line<'a> {
    date: String,
    name: &'a str,
    category: &'a str,
    spend: Amount,
}

#[derive(Serialize)]
struct Report<'a> {
    name: &'a str,
    money_in: Amount,
    spend: Amount,
    spend_change: Amount,
    categories: Vec<Category<'a>>,
    merchants: Vec<Merchant<'a>>,
    largest: Vec<Line<'a>>,
    review_count: usize,
    attention: &'a [String],
}

#[derive(Serialize)]
struct ReportPage<'a> {
    report: Report<'a>,
    title: String,
    period_text: String,
    budget_note: String,
}

/// An alert or Item-status email: a headline, labelled rows, and a closing note.
#[derive(Serialize)]
struct Page {
    title: String,
    headline: String,
    rows: Vec<(&'static str, String)>,
    note: &'static str,
}

// --- Rendering ---------------------------------------------------------------------

/// Escapes HTML exactly as the Python build's templates did.
fn formatter(out: &mut Output, state: &mut State, value: &Value) -> Result<(), minijinja::Error> {
    if *state.auto_escape() != AutoEscape::Html || value.is_safe() {
        return minijinja::escape_formatter(out, state, value);
    }
    let text = value.to_string();
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&#34;"),
            '\'' => escaped.push_str("&#39;"),
            other => escaped.push(other),
        }
    }
    out.write_str(&escaped).map_err(minijinja::Error::from)
}

/// `0.8251` as `83%`, ties to even.
fn percent(fraction: f64) -> String {
    format!("{}%", (fraction * 100.0).round_ties_even())
}

fn render(template: &str, context: &impl Serialize) -> String {
    let mut env = Environment::new();
    env.set_undefined_behavior(UndefinedBehavior::Strict);
    env.set_syntax(
        SyntaxConfig::builder()
            .trim_blocks(true)
            .lstrip_blocks(true)
            .keep_trailing_newline(true)
            .build()
            .expect("the default delimiters are valid"),
    );
    env.set_auto_escape_callback(|name| {
        if name.ends_with(".html.j2") {
            AutoEscape::Html
        } else {
            AutoEscape::None
        }
    });
    env.set_formatter(formatter);
    env.add_filter("money", |Serde(m): Serde<Amount>| m.money().to_string());
    env.add_filter("signed_money", |Serde(m): Serde<Amount>| {
        let sign = if m.cents > 0 { "+" } else { "" };
        format!("{sign}{}", m.money())
    });
    env.add_filter("percent", percent);
    env.add_filter("ljust", |text: String, width: usize| {
        format!("{text:<width$}")
    });
    env.add_filter("rjust", |text: String, width: usize| {
        format!("{text:>width$}")
    });
    for (name, source) in TEMPLATES {
        env.add_template(name, source)
            .expect("the built-in templates parse");
    }
    env.get_template(template)
        .and_then(|t| t.render(Serde(context)))
        .expect("the built-in templates render what goldman gives them")
}

fn notification(
    base: &str,
    subject: String,
    context: &impl Serialize,
    key: SentLogKey,
    covers: Vec<SentLogKey>,
) -> Notification {
    Notification {
        text: render(&format!("{base}.txt.j2"), context),
        html: render(&format!("{base}.html.j2"), context),
        subject,
        key,
        covers,
    }
}

fn period_text(report: &ReportData) -> String {
    let period = &report.period;
    let start = period.start();
    if period.days() == 1 {
        return format!(
            "{} {}, {}",
            start.strftime("%A, %B"),
            start.day(),
            start.year()
        );
    }
    let last = period.end().yesterday().expect("a period has a last day");
    format!("{}: {start} to {last}", period.label())
}

fn budget_note(report: &ReportData) -> String {
    match &report.budget_period {
        Some(budgets) if *budgets != report.period && report.period.days() < budgets.days() => {
            format!("Budgets are month to date ({}).", budgets.label())
        }
        _ => String::new(),
    }
}

/// The email for `report`: a plain-text part and an HTML part.
#[must_use]
pub fn render_report(report: &ReportData) -> Notification {
    let page = ReportPage {
        title: report.title(),
        period_text: period_text(report),
        budget_note: budget_note(report),
        report: Report {
            name: report.name,
            money_in: report.money_in.into(),
            spend: report.spend.into(),
            spend_change: report.spend_change().into(),
            categories: report
                .categories
                .iter()
                .map(|c| Category {
                    name: &c.name,
                    spend: c.spend.into(),
                    budget: c.budget.as_ref().map(|b| Budget {
                        cap: b.cap.into(),
                        remaining: b.remaining.into(),
                        fraction: b.fraction,
                    }),
                })
                .collect(),
            merchants: report
                .merchants
                .iter()
                .map(|m| Merchant {
                    name: &m.name,
                    spend: m.spend.into(),
                    count: m.count,
                })
                .collect(),
            largest: report
                .largest
                .iter()
                .map(|t| Line {
                    date: t.date.to_string(),
                    name: &t.name,
                    category: &t.category,
                    spend: t.spend.into(),
                })
                .collect(),
            review_count: report.review_count,
            attention: &report.attention,
        },
    };
    let key = SentLogKey {
        period_start: Some(report.period.start()),
        ..SentLogKey::new(&format!("report-{}", report.name))
    };
    notification("report", report.title(), &page, key, Vec::new())
}

fn pending_mark(txn: &Transaction) -> &'static str {
    if txn.pending { " (pending)" } else { "" }
}

fn period_name(kind: PeriodKind) -> &'static str {
    REPORT_KINDS
        .iter()
        .find(|(_, k)| *k == kind)
        .map(|(name, _)| *name)
        .expect("every period kind has a name")
}

fn threshold_page(alert: &ThresholdAlert) -> Page {
    let name = &alert.category.name;
    let cap = alert.cap().to_string();
    // "$600" for a whole amount.
    let short_cap = cap.strip_suffix(".00").unwrap_or(&cap);
    let label = alert.period.label();
    let kind = period_name(alert.period.kind());
    let used = percent(alert.fraction());
    let crossed: Vec<String> = alert.crossed.iter().map(|t| percent(*t)).collect();
    let mut rows = vec![
        ("Spent", alert.spent.to_string()),
        ("Budget", format!("{cap} {kind} ({label})")),
        ("Remaining", alert.remaining().to_string()),
        ("Thresholds", format!("{} reached", crossed.join(", "))),
    ];
    if let Some(txn) = &alert.transaction {
        let line = format!(
            "{}  {}  {}{}",
            txn.period_date(),
            txn.merchant_or_name(),
            txn.spend(),
            pending_mark(txn)
        );
        rows.push(("Latest charge", line));
    }
    Page {
        title: format!("{name} at {used} of {short_cap} ({label})"),
        headline: format!("{name} has used {used} of its {kind} budget of {cap} for {label}."),
        rows,
        note: "Pending charges are included and can still change.",
    }
}

fn charge_page(alert: &ChargeAlert) -> Page {
    let txn = &alert.transaction;
    let merchant = txn.merchant_or_name();
    let spend = txn.spend();
    let pending = pending_mark(txn);
    let category = alert
        .category
        .as_ref()
        .map_or("Not categorized yet", |c| &c.name);
    Page {
        title: format!("Large charge: {spend} at {merchant}{pending}"),
        headline: format!(
            "A charge of {spend} at {merchant} is over your {} single-charge limit.",
            alert.limit
        ),
        rows: vec![
            ("Amount", format!("{spend}{pending}")),
            ("Merchant", merchant.to_owned()),
            ("Date", txn.period_date().to_string()),
            ("Account", alert.account_name.clone()),
            ("Category", category.to_owned()),
        ],
        note: "You get one alert per charge, even after a pending charge posts.",
    }
}

/// The email for one alert. Its key and covered keys come from the alert.
#[must_use]
pub fn render_alert(alert: &Alert) -> Notification {
    let page = match alert {
        Alert::Threshold(a) => threshold_page(a),
        Alert::Charge(a) => charge_page(a),
    };
    let subject = page.title.clone();
    notification("alert", subject, &page, alert.key(), alert.covers())
}

/// One email per Item, status, and day the status was reported.
#[must_use]
pub fn item_status_key(item_id: &str, status: ItemStatus, day: Date) -> SentLogKey {
    SentLogKey {
        period_start: Some(day),
        subject_id: Some(format!("{item_id}:{}", status.as_str())),
        ..SentLogKey::new(ITEM_STATUS_KIND)
    }
}

/// The email saying an Item needs attention (a new login, or renewed consent).
/// `None` for a status that needs none.
#[must_use]
pub fn render_item_status(
    label: &str,
    item_id: &str,
    status: ItemStatus,
    error_code: Option<&str>,
    day: Date,
) -> Option<Notification> {
    let (title, headline) = match status {
        ItemStatus::LoginRequired => (
            format!("{label} needs you to log in again"),
            format!(
                "Plaid can no longer reach {label}: the bank wants you to log in again. \
                 goldman gets no new transactions from it until you do."
            ),
        ),
        ItemStatus::PendingDisconnect => (
            format!("{label} will disconnect soon"),
            format!(
                "Plaid says the connection to {label} will stop working soon, usually \
                 because its consent expires. Renew it to keep transactions arriving."
            ),
        ),
        _ => return None,
    };
    let page = Page {
        title: title.clone(),
        headline,
        rows: vec![
            ("Bank", label.to_owned()),
            ("Item", item_id.to_owned()),
            ("Plaid code", error_code.unwrap_or_default().to_owned()),
        ],
        note: FIX_LOGIN,
    };
    let key = item_status_key(item_id, status, day);
    Some(notification("alert", title, &page, key, Vec::new()))
}

// --- Sending -----------------------------------------------------------------------

/// Sends mail through an SMTP server with a login, over STARTTLS unless
/// `email.starttls` is off.
pub struct SmtpNotifier {
    config: EmailConfig,
    host: String,
    username: String,
    password: Secret,
    from: String,
}

impl SmtpNotifier {
    /// Refuses a configuration that is missing something needed to send.
    pub fn new(config: &EmailConfig, password: Secret) -> Result<Self, NotifierError> {
        let set = |value: &Option<String>| value.clone().filter(|v| !v.is_empty());
        let (host, username, from) = (set(&config.host), set(&config.username), set(&config.from));
        let missing: Vec<&str> = [
            ("host", host.is_none()),
            ("username", username.is_none()),
            ("from", from.is_none()),
            ("to", config.to.is_empty()),
        ]
        .into_iter()
        .filter_map(|(name, missing)| missing.then_some(name))
        .collect();
        match (host, username, from) {
            (Some(host), Some(username), Some(from)) if missing.is_empty() => Ok(Self {
                config: config.clone(),
                host,
                username,
                password,
                from,
            }),
            _ => Err(NotifierError(format!(
                "Email is not configured: set {} under [email] in config.toml",
                missing.join(", ")
            ))),
        }
    }

    /// Connects, starts TLS, and logs in without sending anything.
    pub fn check(&self) -> Result<(), NotifierError> {
        let failed = |why: String| self.error("Could not reach", &why);
        let transport = self.transport().map_err(failed)?;
        match transport.test_connection() {
            Ok(true) => Ok(()),
            Ok(false) => Err(failed("the server did not answer".to_owned())),
            Err(e) => Err(failed(describe(&e))),
        }
    }

    fn error(&self, what: &str, why: &str) -> NotifierError {
        NotifierError(redact(&format!("{what} {}: {why}", self.host)))
    }

    fn transport(&self) -> Result<SmtpTransport, String> {
        let tls = if self.config.starttls {
            let mut parameters = TlsParameters::builder(self.host.clone());
            if let Some(path) = &self.config.ca_file {
                let pem = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
                let certificate = Certificate::from_pem(&pem).map_err(|e| describe(&e))?;
                parameters = parameters
                    .certificate_store(CertificateStore::None)
                    .add_root_certificate(certificate);
            }
            Tls::Required(parameters.build().map_err(|e| describe(&e))?)
        } else {
            Tls::None
        };
        Ok(SmtpTransport::builder_dangerous(self.host.as_str())
            .port(self.config.port)
            .tls(tls)
            .credentials(Credentials::new(
                self.username.clone(),
                self.password.expose().to_owned(),
            ))
            .timeout(Some(SMTP_TIMEOUT))
            .build())
    }

    fn message(&self, notification: &Notification) -> Result<Message, String> {
        let mailbox = |address: &str| {
            address
                .parse::<Mailbox>()
                .map_err(|e| format!("{address:?} is not an email address: {e}"))
        };
        let mut message = Message::builder()
            .from(mailbox(&self.from)?)
            .subject(notification.subject.clone());
        for address in &self.config.to {
            message = message.to(mailbox(address)?);
        }
        message
            .multipart(MultiPart::alternative_plain_html(
                notification.text.clone(),
                notification.html.clone(),
            ))
            .map_err(|e| e.to_string())
    }
}

/// An error with its causes: lettre's own message often names only the stage.
fn describe(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        let cause_text = cause.to_string();
        if !text.contains(&cause_text) {
            text = format!("{text}: {cause_text}");
        }
        source = cause.source();
    }
    text
}

impl Notifier for SmtpNotifier {
    fn send(&self, notification: &Notification) -> Result<(), NotifierError> {
        let failed = |why: String| self.error("Could not send email via", &why);
        let message = self.message(notification).map_err(failed)?;
        let transport = self.transport().map_err(failed)?;
        transport
            .send(&message)
            .map(drop)
            .map_err(|e| failed(describe(&e)))
    }
}
