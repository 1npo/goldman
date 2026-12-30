//! The records goldman stores, as plain data.
//!
//! Timestamps are [`Timestamp`]s (instants); calendar days are [`Date`]s; amounts are
//! [`Money`]. Records with a local id (categories, budgets, rules, classifications)
//! carry it in `id`: storage assigns it on insert and ignores the one given, so build
//! new records with `id: 0`.

use std::fmt;
use std::str::FromStr;

use jiff::Timestamp;
use jiff::civil::Date;

use crate::domain::{Money, PeriodKind};
use crate::error::{Error, Result};

/// An enum stored as its lowercase text value.
macro_rules! text_enum {
    ($(#[$meta:meta])* $name:ident { $($(#[$vmeta:meta])* $variant:ident = $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
        pub enum $name { $($(#[$vmeta])* $variant),+ }

        impl $name {
            pub const ALL: &[Self] = &[$(Self::$variant),+];

            #[must_use]
            pub const fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $text),+ }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
                s.serialize_str(self.as_str())
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
                let text = <std::borrow::Cow<str>>::deserialize(d)?;
                text.parse().map_err(serde::de::Error::custom)
            }
        }

        impl FromStr for $name {
            type Err = Error;

            fn from_str(s: &str) -> Result<Self> {
                match s {
                    $($text => Ok(Self::$variant),)+
                    _ => Err(Error::Storage(format!(
                        concat!("Unknown ", stringify!($name), " {}"),
                        crate::error::quote(s)
                    ))),
                }
            }
        }
    };
}

text_enum!(ItemStatus {
    Ok = "ok",
    LoginRequired = "login_required",
    PendingDisconnect = "pending_disconnect",
    Removed = "removed",
});

text_enum!(
    /// Where an Item's data comes from.
    ItemSource {
        Plaid = "plaid",
        /// An Amazon order-history export, imported by `goldman import amazon`.
        Amazon = "amazon",
    }
);

text_enum!(LinkMethod {
    Auto = "auto",
    Manual = "manual",
});

text_enum!(ClassificationSource {
    Rule = "rule",
    Jev = "jev",
    Manual = "manual",
    Inherited = "inherited",
});

text_enum!(RuleField {
    Merchant = "merchant",
    Name = "name",
    PlaidPfc = "plaid_pfc",
    Account = "account",
});

text_enum!(
    /// How a text condition compares. Each `Not…` is exactly the opposite of its pair.
    TextOp {
        Contains = "contains",
        NotContains = "not_contains",
        Exact = "exact",
        NotExact = "not_exact",
        Regex = "regex",
    }
);

text_enum!(RuleOrigin {
    ManualCorrection = "manual_correction",
    User = "user",
});

text_enum!(SentStatus {
    Claimed = "claimed",
    Sent = "sent",
});

pub const AMAZON_ITEM_ID: &str = "amazon";
pub const AMAZON_ACCOUNT_ID: &str = "amazon-orders";

/// Plaid account types whose balance is money owed.
pub const LIABILITY_TYPES: [&str; 2] = ["credit", "loan"];

#[must_use]
pub fn is_liability(account_type: &str) -> bool {
    LIABILITY_TYPES.contains(&account_type)
}

// --- Plaid-side records ------------------------------------------------------------

/// The non-secret state of one Item. A Plaid Item's access token stays in the token
/// store; an Item from another source has none.
#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub struct Item {
    pub item_id: String,
    pub institution_id: Option<String>,
    pub institution_name: Option<String>,
    pub status: ItemStatus,
    pub error_code: Option<String>,
    pub updated_at: Timestamp,
    pub source: ItemSource,
}

#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub struct Account {
    pub account_id: String,
    pub item_id: String,
    pub name: String,
    pub official_name: Option<String>,
    pub mask: Option<String>,
    pub kind: String,
    pub subtype: Option<String>,
    pub retired_at: Option<Timestamp>,
}

/// One transaction. `amount` is positive for money in.
///
/// `lineage_id` is the id of the first (usually pending) transaction in the chain
/// pending → posted, or the transaction's own id. `removed_at` marks a soft delete.
#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub struct Transaction {
    pub transaction_id: String,
    pub account_id: String,
    pub lineage_id: String,
    pub pending_transaction_id: Option<String>,
    pub amount: Money,
    pub date: Date,
    pub authorized_date: Option<Date>,
    pub name: String,
    pub merchant_name: Option<String>,
    pub pfc_primary: Option<String>,
    pub pfc_detailed: Option<String>,
    pub pending: bool,
    #[serde(skip)]
    pub raw_json: String,
    pub first_seen_at: Timestamp,
    pub updated_at: Timestamp,
    pub removed_at: Option<Timestamp>,
}

impl Transaction {
    /// The day that decides which period the transaction belongs to.
    #[must_use]
    pub fn period_date(&self) -> Date {
        self.authorized_date.unwrap_or(self.date)
    }

    /// The outflow as a positive amount (a refund is negative spend).
    #[must_use]
    pub fn spend(&self) -> Money {
        -self.amount
    }

    /// Whether this is money that contributions earned (interest, a dividend), given
    /// its budget category.
    #[must_use]
    pub fn is_earned(&self, category: Option<&Category>) -> bool {
        category.is_some_and(|c| c.is_contribution) && self.pfc_primary.as_deref() == Some("INCOME")
    }

    /// What it adds to `category`'s spend: [`Self::spend`], except that what
    /// contributions earned counts as contributed.
    #[must_use]
    pub fn spend_in(&self, category: Option<&Category>) -> Money {
        if self.is_earned(category) {
            self.amount
        } else {
            self.spend()
        }
    }

    /// The merchant, or the name when there is none.
    #[must_use]
    pub fn merchant_or_name(&self) -> &str {
        self.merchant_name
            .as_deref()
            .filter(|m| !m.is_empty())
            .unwrap_or(&self.name)
    }
}

/// `detail_id` (an Amazon order line, say) is explained by `settlement_id` (the card
/// or bank charge that paid for it). A detail has at most one settlement; a
/// settlement may have many details. A settlement with a live detail is superseded:
/// it is left out of listings and totals unless asked for.
#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct TransactionLink {
    pub detail_id: String,
    pub settlement_id: String,
    pub method: LinkMethod,
    pub created_at: Timestamp,
    pub confidence: Option<f64>,
}

impl TransactionLink {
    pub fn validate(&self) -> Result<()> {
        if self.detail_id == self.settlement_id {
            return Err(Error::Invalid(
                "A transaction cannot be linked to itself".to_owned(),
            ));
        }
        Ok(())
    }
}

/// A refund and the purchase it gives money back for. Both stay listed; the refund
/// counts under the purchase's category, on the purchase's day, so it lowers what that
/// purchase added to a budget. A purchase may have several refunds. A link whose
/// purchase was removed does nothing.
#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct RefundLink {
    pub refund_id: String,
    pub purchase_id: String,
    pub method: LinkMethod,
    pub created_at: Timestamp,
}

impl RefundLink {
    pub fn validate(&self) -> Result<()> {
        if self.refund_id == self.purchase_id {
            return Err(Error::Invalid(
                "A transaction cannot refund itself".to_owned(),
            ));
        }
        Ok(())
    }
}

/// An account's balances as Plaid reported them at `taken_at`, unchanged: on a credit
/// or loan account `current` is the amount owed, as a positive number. Any balance
/// may be missing when the institution does not report it.
#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct BalanceSnapshot {
    pub account_id: String,
    pub taken_at: Timestamp,
    pub current: Option<Money>,
    pub available: Option<Money>,
    pub limit: Option<Money>,
}

impl BalanceSnapshot {
    /// The currency of the first balance given, else USD.
    #[must_use]
    pub fn currency(&self) -> crate::domain::Currency {
        [self.current, self.available, self.limit]
            .into_iter()
            .flatten()
            .next()
            .map_or(crate::domain::Currency::USD, |m| m.currency())
    }
}

#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct SyncCursor {
    pub item_id: String,
    pub cursor: String,
    pub last_synced_at: Timestamp,
}

// --- goldman-side records ----------------------------------------------------------

/// A budget category: what budgets and spend reports group by. `counts_toward_spend`
/// is false for transfers and income. Transactions reach it through their
/// [`TransactionCategory`].
#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub struct Category {
    pub id: i64,
    pub name: String,
    pub counts_toward_spend: bool,
    /// Its budget is a target to reach, not a limit: going past it is good. False from
    /// a server that doesn't say.
    #[serde(default)]
    pub is_contribution: bool,
    pub archived_at: Option<Timestamp>,
}

impl Category {
    /// A new, unarchived category that counts toward spend.
    #[must_use]
    pub fn new(name: &str) -> Self {
        Self {
            id: 0,
            name: name.to_owned(),
            counts_toward_spend: true,
            is_contribution: false,
            archived_at: None,
        }
    }

    pub fn validate(&self) -> Result<()> {
        if self.name.trim().is_empty() {
            return Err(Error::Invalid("Category name must not be empty".to_owned()));
        }
        if self.is_contribution && !self.counts_toward_spend {
            return Err(Error::Invalid(
                "A contribution category must count toward spending".to_owned(),
            ));
        }
        Ok(())
    }
}

/// What a transaction is, as finely as the user wants (`utility-electric`,
/// `utility-gas`). The classifier and the rules choose these; each belongs to one
/// budget category, which is where its spend is counted.
#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub struct TransactionCategory {
    pub id: i64,
    pub name: String,
    pub budget_category_id: i64,
    /// A short hint for the classifier about what belongs here.
    pub description: Option<String>,
    pub archived_at: Option<Timestamp>,
}

impl TransactionCategory {
    #[must_use]
    pub fn new(name: &str, budget_category_id: i64) -> Self {
        Self {
            id: 0,
            name: name.to_owned(),
            budget_category_id,
            description: None,
            archived_at: None,
        }
    }

    pub fn validate(&self) -> Result<()> {
        if self.name.trim().is_empty() {
            return Err(Error::Invalid(
                "Transaction category name must not be empty".to_owned(),
            ));
        }
        Ok(())
    }
}

/// One version of a category's budget, in effect from `effective_from`.
///
/// `cap: None` ends the budget. `thresholds: None` uses the configured default.
#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub struct Budget {
    pub id: i64,
    pub category_id: i64,
    pub period_kind: PeriodKind,
    pub cap: Option<Money>,
    pub effective_from: Date,
    pub thresholds: Option<Vec<f64>>,
}

impl Budget {
    pub fn validate(&self) -> Result<()> {
        if self.cap.is_some_and(|c| c.cents() <= 0) {
            return Err(Error::Invalid(
                "A budget cap must be positive (use None to end it)".to_owned(),
            ));
        }
        if let Some(ts) = &self.thresholds
            && !ts.iter().all(|t| *t > 0.0)
        {
            return Err(Error::Invalid(
                "Budget thresholds must be positive fractions".to_owned(),
            ));
        }
        Ok(())
    }
}

/// A transaction category decision for a transaction. `transaction_category_id:
/// None` means review it: the classifier failed.
#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct Classification {
    pub id: i64,
    pub transaction_id: String,
    pub transaction_category_id: Option<i64>,
    pub source: ClassificationSource,
    pub created_at: Timestamp,
    pub confidence: Option<f64>,
    pub rule_id: Option<i64>,
    pub model: Option<String>,
    pub is_current: bool,
}

impl Classification {
    /// A new decision with no confidence, rule, or model.
    #[must_use]
    pub fn new(
        transaction_id: &str,
        transaction_category_id: Option<i64>,
        source: ClassificationSource,
        created_at: Timestamp,
    ) -> Self {
        Self {
            id: 0,
            transaction_id: transaction_id.to_owned(),
            transaction_category_id,
            source,
            created_at,
            confidence: None,
            rule_id: None,
            model: None,
            is_current: true,
        }
    }
}

/// Maps the transactions its conditions match to a transaction category. Lower
/// `priority` is tried first.
#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub struct Rule {
    pub id: i64,
    pub priority: i64,
    pub when: Conditions,
    pub transaction_category_id: i64,
    pub created_from: RuleOrigin,
    pub enabled: bool,
}

/// A rule's conditions: it matches when every condition of any one group holds. With no
/// group, or an empty one, that is never.
#[derive(Clone, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Conditions {
    pub any: Vec<AllOf>,
}

/// Conditions that must all hold.
#[derive(Clone, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AllOf {
    pub all: Vec<Condition>,
}

/// One condition. As JSON, `{"field": "name", "op": "contains", "value": "CREDIT"}` or
/// `{"field": "amount", "op": "between", "min": "50.00", "max": "75.00"}`.
#[derive(Clone, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "ConditionJson", into = "ConditionJson")]
pub enum Condition {
    Text {
        field: RuleField,
        op: TextOp,
        value: String,
    },
    /// Bounds on the spend ([`Transaction::spend`]), inclusive; a missing one is open.
    Amount {
        min: Option<Money>,
        max: Option<Money>,
    },
}

/// A rule's conditions when they are one text condition, with or without an amount
/// range: what a rule was before it could have several.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SimpleConditions<'a> {
    pub field: RuleField,
    pub op: TextOp,
    pub value: &'a str,
    pub min: Option<Money>,
    pub max: Option<Money>,
}

impl Conditions {
    /// These as one text condition with or without an amount range, if that is all
    /// they are.
    #[must_use]
    pub fn simple(&self) -> Option<SimpleConditions<'_>> {
        let [AllOf { all }] = self.any.as_slice() else {
            return None;
        };
        let (field, op, value, range) = match all.as_slice() {
            [Condition::Text { field, op, value }] => (field, op, value, (None, None)),
            [
                Condition::Text { field, op, value },
                Condition::Amount { min, max },
            ]
            | [
                Condition::Amount { min, max },
                Condition::Text { field, op, value },
            ] => (field, op, value, (*min, *max)),
            _ => return None,
        };
        Some(SimpleConditions {
            field: *field,
            op: *op,
            value,
            min: range.0,
            max: range.1,
        })
    }
}

impl From<SimpleConditions<'_>> for Conditions {
    fn from(s: SimpleConditions<'_>) -> Self {
        let mut all = vec![Condition::text(s.field, s.op, s.value)];
        if s.min.is_some() || s.max.is_some() {
            all.push(Condition::Amount {
                min: s.min,
                max: s.max,
            });
        }
        Self {
            any: vec![AllOf { all }],
        }
    }
}

impl From<Condition> for Conditions {
    fn from(condition: Condition) -> Self {
        Self {
            any: vec![AllOf {
                all: vec![condition],
            }],
        }
    }
}

impl Condition {
    pub fn text(field: RuleField, op: TextOp, value: impl Into<String>) -> Self {
        Self::Text {
            field,
            op,
            value: value.into(),
        }
    }
}

/// [`Condition`] as JSON has it. Amounts are US dollars, as everything a user types is.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ConditionJson {
    field: String,
    op: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    value: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    min: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max: Option<String>,
}

/// The `field` and `op` of an amount condition.
pub const AMOUNT_FIELD: &str = "amount";
pub const AMOUNT_OP: &str = "between";

impl From<Condition> for ConditionJson {
    fn from(condition: Condition) -> Self {
        match condition {
            Condition::Text { field, op, value } => Self {
                field: field.to_string(),
                op: op.to_string(),
                value: Some(value),
                min: None,
                max: None,
            },
            Condition::Amount { min, max } => Self {
                field: AMOUNT_FIELD.to_owned(),
                op: AMOUNT_OP.to_owned(),
                value: None,
                min: min.map(|m| m.decimal()),
                max: max.map(|m| m.decimal()),
            },
        }
    }
}

impl TryFrom<ConditionJson> for Condition {
    type Error = Error;

    fn try_from(json: ConditionJson) -> Result<Self> {
        if json.field == AMOUNT_FIELD {
            if json.op != AMOUNT_OP || json.value.is_some() {
                return Err(Error::Rule(
                    "An amount condition is \"between\", with a min, a max or both".to_owned(),
                ));
            }
            let bound = |text: Option<String>| {
                text.filter(|t| !t.trim().is_empty())
                    .map(|t| Money::parse(&t))
                    .transpose()
            };
            return Ok(Self::Amount {
                min: bound(json.min)?,
                max: bound(json.max)?,
            });
        }
        let (field, op) = (json.field.parse()?, json.op.parse()?);
        match json {
            ConditionJson {
                value: Some(value),
                min: None,
                max: None,
                ..
            } => Ok(Self::Text { field, op, value }),
            _ => Err(Error::Rule(format!(
                "A condition on {field} has a value, and no min or max"
            ))),
        }
    }
}

/// What makes a report or alert unique. `None` parts mean "not applicable"; an empty
/// `subject_id` is the same key as `None`.
#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub struct SentLogKey {
    pub kind: String,
    pub period_start: Option<Date>,
    pub category_id: Option<i64>,
    pub threshold: Option<f64>,
    pub subject_id: Option<String>,
}

impl SentLogKey {
    /// A key of `kind` with every other part not applicable.
    #[must_use]
    pub fn new(kind: &str) -> Self {
        Self {
            kind: kind.to_owned(),
            period_start: None,
            category_id: None,
            threshold: None,
            subject_id: None,
        }
    }

    pub fn validate(&self) -> Result<()> {
        if self.kind.is_empty() {
            return Err(Error::Invalid(
                "SentLogKey.kind must not be empty".to_owned(),
            ));
        }
        Ok(())
    }

    /// The key as the five text columns that store it, `""` for a part that doesn't
    /// apply. The threshold is written as Python's `repr(float)` writes it (`0.8`,
    /// `250.0`), so keys match those the Python build stored.
    #[must_use]
    pub fn columns(&self) -> [String; 5] {
        [
            self.kind.clone(),
            self.period_start.map(|d| d.to_string()).unwrap_or_default(),
            self.category_id.map(|c| c.to_string()).unwrap_or_default(),
            self.threshold.map(python_float).unwrap_or_default(),
            self.subject_id.clone().unwrap_or_default(),
        ]
    }

    /// The key stored as `columns`.
    pub fn from_columns(columns: [&str; 5]) -> Result<Self> {
        let [kind, period_start, category_id, threshold, subject_id] = columns;
        let bad = |what: &str, text: &str| {
            Error::Storage(format!("Bad sent-log {what} {}", crate::error::quote(text)))
        };
        let part = |text: &str| (!text.is_empty()).then(|| text.to_owned());
        Ok(Self {
            kind: kind.to_owned(),
            period_start: part(period_start)
                .map(|t| t.parse().map_err(|_| bad("period start", &t)))
                .transpose()?,
            category_id: part(category_id)
                .map(|t| t.parse().map_err(|_| bad("category id", &t)))
                .transpose()?,
            threshold: part(threshold)
                .map(|t| t.parse().map_err(|_| bad("threshold", &t)))
                .transpose()?,
            subject_id: part(subject_id),
        })
    }
}

impl fmt::Display for SentLogKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [kind, period, category, threshold, subject] = self.columns();
        write!(
            f,
            "{kind} (period {period:?}, category {category:?}, threshold {threshold:?}, \
             subject {subject:?})"
        )
    }
}

/// `value` as Python's `repr(float)` writes it: the shortest text that reads back as
/// the same number, with `.0` on whole numbers.
#[must_use]
pub fn python_float(value: f64) -> String {
    // Rust's `{:?}` is the shortest round-trip form and keeps `.0`, as Python does,
    // for every value between 1e-4 and 1e16 (where both switch to exponents).
    format!("{value:?}")
}

#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub struct SentLogEntry {
    pub key: SentLogKey,
    pub status: SentStatus,
    pub claimed_at: Timestamp,
    pub sent_at: Option<Timestamp>,
}

// --- Analytics results -------------------------------------------------------------

/// The `CategorySpend::name` for transactions with no category yet.
pub const UNCLASSIFIED: &str = "unclassified";

/// Spend in one category over a period. `category_id: None`: not yet classified.
#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct CategorySpend {
    pub category_id: Option<i64>,
    pub name: String,
    pub spend: Money,
    pub count: u64,
    /// Money paid out, counted once however many transactions record it: a charge and
    /// the purchases it paid for are one. Money coming in counts none. Only the month's
    /// plan sends it ([`crate::domain::plan::MonthPlan`]).
    #[serde(skip_serializing)]
    pub payments: u64,
}

#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub struct BudgetStatus {
    pub category: Category,
    pub budget: Budget,
    pub spent: Money,
    pub remaining: Money,
    pub fraction: f64,
}

#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct MonthSpend {
    pub month: crate::domain::Period,
    pub spend: Money,
}
