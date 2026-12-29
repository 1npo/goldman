//! Which transactions a rule's conditions match, and what the rules would make of a
//! sample of which only some fields are known.
//!
//! Both go through [`Matcher::holds`], so a sample is judged exactly as a transaction
//! is. It is three-valued: a condition on a field the subject lacks is unknown
//! (`None`), and stays so unless the others settle the answer.

use regex::{Regex, RegexBuilder};

use super::{
    AMAZON_ACCOUNT_ID, AMOUNT_FIELD, Condition, Conditions, Money, Rule, RuleField, TextOp,
    Transaction, TransactionCategory,
};
use crate::error::{Error, Result, quote};
use crate::storage::Tx;

fn compile(pattern: &str) -> Result<Regex> {
    RegexBuilder::new(pattern)
        .case_insensitive(true)
        .build()
        .map_err(|e| {
            Error::Rule(format!(
                "{} is not a valid regular expression: {e}",
                quote(pattern)
            ))
        })
}

/// Refuses a rule with no condition or an empty group, a blank value, a regex that
/// doesn't compile, and an amount range with no end or with ends that disagree.
pub fn validate_rule(rule: &Rule) -> Result<()> {
    let refuse = |message: &str| Err(Error::Rule(message.to_owned()));
    let groups = &rule.when.any;
    if groups.is_empty() || groups.iter().any(|g| g.all.is_empty()) {
        return refuse("A rule needs a condition, and so does each \"or\" part of it");
    }
    for condition in groups.iter().flat_map(|g| &g.all) {
        match condition {
            Condition::Text { op, value, .. } => {
                if value.trim().is_empty() {
                    return refuse("A condition needs a value");
                }
                if *op == TextOp::Regex {
                    compile(value)?;
                }
            }
            Condition::Amount {
                min: None,
                max: None,
            } => return refuse("An amount condition needs a minimum or a maximum"),
            Condition::Amount {
                min: Some(low),
                max: Some(high),
            } => {
                if low.currency() != high.currency() {
                    return refuse("A minimum and maximum amount must use one currency");
                }
                if low > high {
                    return refuse("A minimum amount is above its maximum");
                }
            }
            Condition::Amount { .. } => {}
        }
    }
    Ok(())
}

/// What conditions are tried against. `None` is not known.
struct Subject<'a> {
    merchant: &'a str,
    name: &'a str,
    /// Its Plaid categories: none, one, or two (primary and detailed).
    plaid: Option<Vec<&'a str>>,
    account: Option<&'a str>,
    spend: Option<Money>,
}

impl<'a> Subject<'a> {
    fn of(txn: &'a Transaction, account_name: &'a str) -> Self {
        Self {
            // Every order line has the merchant "Amazon"; the product name is what
            // tells them apart, so a merchant rule must not swallow them all.
            merchant: if txn.account_id == AMAZON_ACCOUNT_ID {
                &txn.name
            } else {
                txn.merchant_or_name()
            },
            name: &txn.name,
            plaid: Some(
                [&txn.pfc_primary, &txn.pfc_detailed]
                    .into_iter()
                    .flatten()
                    .map(String::as_str)
                    .filter(|p| !p.is_empty())
                    .collect(),
            ),
            account: Some(account_name),
            spend: Some(txn.spend()),
        }
    }
}

/// How a text condition finds its value, with the value ready to compare.
enum Find {
    Contains(String),
    Exact(String),
    Regex(Regex),
}

/// A condition ready to try: its regex compiled once.
enum Check {
    Text {
        field: RuleField,
        find: Find,
        negated: bool,
    },
    Amount {
        min: Option<Money>,
        max: Option<Money>,
    },
}

impl Check {
    fn new(condition: &Condition) -> Result<Self> {
        Ok(match condition {
            Condition::Text { field, op, value } => Self::Text {
                field: *field,
                find: match op {
                    TextOp::Contains | TextOp::NotContains => Find::Contains(value.to_lowercase()),
                    TextOp::Exact | TextOp::NotExact => Find::Exact(value.to_lowercase()),
                    TextOp::Regex => Find::Regex(compile(value)?),
                },
                negated: matches!(op, TextOp::NotContains | TextOp::NotExact),
            },
            Condition::Amount { min, max } => Self::Amount {
                min: *min,
                max: *max,
            },
        })
    }

    /// Whether it holds for `subject`; `None` when the subject lacks its field.
    fn holds(&self, subject: &Subject) -> Option<bool> {
        match self {
            Self::Text {
                field,
                find,
                negated,
            } => {
                let found = |text: &str| match find {
                    Find::Contains(value) => text.to_lowercase().contains(value),
                    Find::Exact(value) => text.to_lowercase() == *value,
                    Find::Regex(regex) => regex.is_match(text),
                };
                let any = match field {
                    RuleField::Merchant => found(subject.merchant),
                    RuleField::Name => found(subject.name),
                    RuleField::PlaidPfc => subject.plaid.as_ref()?.iter().any(|p| found(p)),
                    RuleField::Account => found(subject.account?),
                };
                Some(any != *negated)
            }
            Self::Amount { min, max } => {
                let spend = subject.spend?;
                let same_currency = [min, max]
                    .into_iter()
                    .flatten()
                    .all(|b| b.currency() == spend.currency());
                Some(
                    same_currency
                        && min.is_none_or(|low| spend >= low)
                        && max.is_none_or(|high| spend <= high),
                )
            }
        }
    }

    const fn field(&self) -> &'static str {
        match self {
            Self::Text { field, .. } => field.as_str(),
            Self::Amount { .. } => AMOUNT_FIELD,
        }
    }
}

/// Whether every one of `checks` holds: `None` when that turns on something unknown.
/// Never for an empty group.
fn all_hold(checks: &[Check], subject: &Subject) -> Option<bool> {
    let mut all = Some(!checks.is_empty());
    for check in checks {
        match check.holds(subject) {
            Some(true) => {}
            Some(false) => return Some(false),
            None => all = None,
        }
    }
    all
}

/// A rule ready to match.
pub(super) struct Matcher<'a> {
    pub(super) rule: &'a Rule,
    any: Vec<Vec<Check>>,
}

impl<'a> Matcher<'a> {
    /// Fails if any pattern doesn't compile: a rule missing a condition could match
    /// more than it should, so it isn't tried at all.
    pub(super) fn new(rule: &'a Rule) -> Result<Self> {
        let Conditions { any } = &rule.when;
        let any = any
            .iter()
            .map(|group| group.all.iter().map(Check::new).collect())
            .collect::<Result<_>>()?;
        Ok(Self { rule, any })
    }

    pub(super) fn matches(&self, txn: &Transaction, account_name: &str) -> bool {
        self.rule.enabled && self.holds(&Subject::of(txn, account_name)) == Some(true)
    }

    fn holds(&self, subject: &Subject) -> Option<bool> {
        let mut any = Some(false);
        for group in &self.any {
            match all_hold(group, subject) {
                Some(true) => return Some(true),
                Some(false) => {}
                None => any = None,
            }
        }
        any
    }

    /// The fields whose values would settle whether an undecided rule matches.
    fn undecided_by(&self, subject: &Subject) -> impl Iterator<Item = &'static str> {
        self.any
            .iter()
            .filter(|group| all_hold(group, subject).is_none())
            .flatten()
            .filter(|check| check.holds(subject).is_none())
            .map(Check::field)
    }
}

/// Whether an enabled `rule` applies to `txn`. Text matching ignores case; a regex may
/// match anywhere in the text; amounts are inclusive and need the transaction's
/// currency.
pub fn rule_matches(rule: &Rule, txn: &Transaction, account_name: &str) -> Result<bool> {
    Ok(Matcher::new(rule)?.matches(txn, account_name))
}

/// Where a rule comes in the order rules are tried. One not yet stored (id 0) goes
/// after those of its priority.
pub(super) const fn place(rule: &Rule) -> (i64, i64) {
    (rule.priority, if rule.id == 0 { i64::MAX } else { rule.id })
}

// --- Testing a sample ----------------------------------------------------------------

/// A made-up transaction to try the rules on. What is `None` is not known.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Sample {
    /// Stands for the merchant and the description.
    pub text: String,
    /// What it spends: positive for a purchase.
    pub amount: Option<Money>,
    /// The account's name.
    pub account: Option<String>,
    /// A Plaid category, primary or detailed. A detailed one has its primary too.
    pub plaid_category: Option<String>,
}

/// One way a sample may be categorized.
#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct SampleOutcome {
    /// `None` when no rule decides it.
    pub category: Option<TransactionCategory>,
    pub rule: Option<Rule>,
    /// Whether `rule` is the draft.
    pub draft: bool,
}

/// What the rules make of a [`Sample`].
#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct SampleVerdict {
    /// The fields the sample lacks that the answer turns on, as conditions name them.
    /// Empty exactly when there is one outcome.
    pub depends_on: Vec<&'static str>,
    /// Every outcome possible, in the order the rules are tried. Each rule is judged on
    /// its own, so two that can't both be reached may both be listed.
    pub outcomes: Vec<SampleOutcome>,
    /// Whether the draft's conditions match, whichever rule decides; `None` when that
    /// isn't known, or there is no draft.
    pub draft_matches: Option<bool>,
}

/// Plaid's primary categories. A detailed one starts with its primary's name.
const PLAID_PRIMARIES: [&str; 18] = [
    "BANK_FEES",
    "ENTERTAINMENT",
    "FOOD_AND_DRINK",
    "GENERAL_MERCHANDISE",
    "GENERAL_SERVICES",
    "GOVERNMENT_AND_NON_PROFIT",
    "HOME_IMPROVEMENT",
    "INCOME",
    "LOAN_DISBURSEMENTS",
    "LOAN_PAYMENTS",
    "MEDICAL",
    "OTHER",
    "PERSONAL_CARE",
    "RENT_AND_UTILITIES",
    "TRANSFER_IN",
    "TRANSFER_OUT",
    "TRANSPORTATION",
    "TRAVEL",
];

/// `code`, and its primary when it is a detailed category.
fn plaid_categories(code: &str) -> Vec<&str> {
    let upper = code.to_uppercase();
    let primary = PLAID_PRIMARIES.into_iter().find(|p| {
        upper
            .strip_prefix(p)
            .is_some_and(|rest| rest.starts_with('_'))
    });
    std::iter::once(code).chain(primary).collect()
}

/// What the enabled rules would do with `sample` if `draft` were one of them: in place
/// of the stored rule with its id, or added when its id is 0. The draft is judged as if
/// it were on. A stored rule that doesn't compile is skipped, as when classifying.
pub fn test_sample(tx: &impl Tx, sample: &Sample, draft: Option<&Rule>) -> Result<SampleVerdict> {
    let mut rules = tx.rules(false)?;
    if let Some(draft) = draft {
        validate_rule(draft)?;
        rules.retain(|r| r.id != draft.id);
        rules.push(Rule {
            enabled: true,
            ..draft.clone()
        });
        rules.sort_by_key(place);
    }
    let is_draft = |rule: &Rule| draft.is_some_and(|d| d.id == rule.id);
    let subject = Subject {
        merchant: &sample.text,
        name: &sample.text,
        plaid: sample.plaid_category.as_deref().map(plaid_categories),
        account: sample.account.as_deref(),
        spend: sample.amount,
    };
    let mut verdict = SampleVerdict {
        depends_on: Vec::new(),
        outcomes: Vec::new(),
        draft_matches: None,
    };
    let mut settled = false;
    for matcher in rules.iter().filter_map(|r| Matcher::new(r).ok()) {
        let holds = matcher.holds(&subject);
        if is_draft(matcher.rule) {
            verdict.draft_matches = holds;
        }
        if settled || holds == Some(false) {
            continue;
        }
        settled = holds == Some(true);
        if !settled {
            for field in matcher.undecided_by(&subject) {
                if !verdict.depends_on.contains(&field) {
                    verdict.depends_on.push(field);
                }
            }
        }
        verdict.outcomes.push(SampleOutcome {
            category: tx.transaction_category(matcher.rule.transaction_category_id)?,
            rule: Some(matcher.rule.clone()),
            draft: is_draft(matcher.rule),
        });
    }
    if !settled {
        verdict.outcomes.push(SampleOutcome {
            category: None,
            rule: None,
            draft: false,
        });
    }
    Ok(verdict)
}
