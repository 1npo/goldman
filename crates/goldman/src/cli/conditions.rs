//! Rule conditions as the command line writes them: `FIELD KIND VALUE`, joined by `--and`
//! and `--or` in the order given.

use clap::{Arg, ArgAction, ArgMatches};

use crate::domain::{AMOUNT_FIELD, AMOUNT_OP, AllOf, Condition, Conditions, Money, TextOp};
use crate::error::quote;

/// The fields a text condition reads.
pub(super) const TEXT_FIELDS: [&str; 4] = ["merchant", "name", "plaid_pfc", "account"];
pub(super) const FIELDS: [&str; 5] = ["merchant", "name", "plaid_pfc", "account", AMOUNT_FIELD];
/// How a text condition compares.
pub(super) const TEXT_KINDS: [&str; 5] =
    ["contains", "not-contains", "exact", "not-exact", "regex"];
pub(super) const KINDS: [&str; 6] = [
    "contains",
    "not-contains",
    "exact",
    "not-exact",
    "regex",
    AMOUNT_OP,
];

type Parsed<T> = std::result::Result<T, String>;

/// Reads `FIELD KIND VALUE`. The value is everything after the kind, as typed.
pub(super) fn parse(text: &str) -> Parsed<Condition> {
    let word = |text: &str| -> Option<(String, String)> {
        let (word, rest) = text.trim_start().split_once(char::is_whitespace)?;
        Some((word.to_lowercase(), rest.trim_start().to_owned()))
    };
    let (field, rest) = word(text).ok_or(EXAMPLE)?;
    let (kind, value) = word(&rest).ok_or(EXAMPLE)?;
    build(&field, &kind, &value)
}

const EXAMPLE: &str = "a condition is FIELD KIND VALUE, such as \"name contains COFFEE\" or \
                       \"amount between 5..20\"";

/// The condition `field kind value`.
pub(super) fn build(field: &str, kind: &str, value: &str) -> Parsed<Condition> {
    if !FIELDS.contains(&field) {
        return Err(format!(
            "{} is not a field: use {}",
            quote(field),
            FIELDS.join(", ")
        ));
    }
    if !KINDS.contains(&kind) {
        return Err(format!(
            "{} is not a kind: use {}",
            quote(kind),
            KINDS.join(", ")
        ));
    }
    match (field == AMOUNT_FIELD, kind == AMOUNT_OP) {
        (true, true) => amount_range(value),
        (true, false) => Err(format!("amount goes with between, not {kind}")),
        (false, true) => Err(format!("between goes with amount, not {field}")),
        (false, false) => Ok(Condition::text(
            field.parse().map_err(|e: crate::Error| e.to_string())?,
            text_op(kind)?,
            value,
        )),
    }
}

pub(super) fn text_op(kind: &str) -> Parsed<TextOp> {
    kind.replace('-', "_")
        .parse()
        .map_err(|e: crate::Error| e.to_string())
}

fn amount_range(text: &str) -> Parsed<Condition> {
    let (low, high) = text.split_once("..").ok_or_else(|| {
        format!(
            "{} is not an amount range: write MIN..MAX, and leave either out for any",
            quote(text)
        )
    })?;
    let bound = |text: &str| {
        Some(text.trim())
            .filter(|t| !t.is_empty())
            .map(|t| Money::parse(t).map_err(|e| e.to_string()))
            .transpose()
    };
    Ok(Condition::Amount {
        min: bound(low)?,
        max: bound(high)?,
    })
}

/// `conditions` as `parse` reads them, joined by "and" and "or", with text quoted.
pub(super) fn describe(conditions: &Conditions) -> String {
    let groups: Vec<String> = conditions
        .any
        .iter()
        .map(|group| {
            let all: Vec<String> = group.all.iter().map(describe_one).collect();
            all.join(" and ")
        })
        .collect();
    groups.join(" or ")
}

fn describe_one(condition: &Condition) -> String {
    match condition {
        Condition::Text { field, op, value } => {
            format!("{field} {} {}", op.as_str().replace('_', "-"), quote(value))
        }
        Condition::Amount { min, max } => {
            let text = |m: &Option<Money>| m.map(|m| m.to_string()).unwrap_or_default();
            format!("{AMOUNT_FIELD} {AMOUNT_OP} {}..{}", text(min), text(max))
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Joiner {
    And,
    Or,
}

impl Joiner {
    const ALL: [Self; 2] = [Self::And, Self::Or];

    const fn name(self) -> &'static str {
        match self {
            Self::And => "and",
            Self::Or => "or",
        }
    }

    const fn help(self) -> &'static str {
        match self {
            Self::And => {
                "Add a condition that must hold too. Repeat it, and mix it with --or: they apply \
                 in the order given, and \"and\" binds first"
            }
            Self::Or => "Start another set of conditions: the rule matches when either set does",
        }
    }
}

/// The `--and` and `--or` conditions, in the order typed. clap's derive keeps no order
/// between two options, so this reads their positions itself.
#[derive(Clone, Default)]
pub(super) struct More(Vec<(Joiner, Condition)>);

impl More {
    pub(super) const fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The conditions of a rule that starts with `first` (all of them must hold).
    pub(super) fn after(&self, first: Vec<Condition>) -> Conditions {
        let mut any = vec![AllOf { all: first }];
        for (joiner, condition) in &self.0 {
            match (joiner, any.last_mut()) {
                (Joiner::And, Some(group)) => group.all.push(condition.clone()),
                _ => any.push(AllOf {
                    all: vec![condition.clone()],
                }),
            }
        }
        Conditions { any }
    }
}

impl clap::Args for More {
    fn augment_args(cmd: clap::Command) -> clap::Command {
        cmd.args(Joiner::ALL.map(|joiner| {
            Arg::new(joiner.name())
                .long(joiner.name())
                .value_name("FIELD KIND VALUE")
                .help(joiner.help())
                .action(ArgAction::Append)
                .value_parser(parse)
        }))
    }

    fn augment_args_for_update(cmd: clap::Command) -> clap::Command {
        Self::augment_args(cmd)
    }
}

impl clap::FromArgMatches for More {
    fn from_arg_matches(matches: &ArgMatches) -> std::result::Result<Self, clap::Error> {
        let mut found: Vec<(usize, Joiner, Condition)> = Vec::new();
        for joiner in Joiner::ALL {
            let places = matches.indices_of(joiner.name()).into_iter().flatten();
            let given = matches.get_many::<Condition>(joiner.name());
            found.extend(
                places
                    .zip(given.into_iter().flatten())
                    .map(|(at, condition)| (at, joiner, condition.clone())),
            );
        }
        found.sort_by_key(|(at, ..)| *at);
        Ok(Self(found.into_iter().map(|(_, j, c)| (j, c)).collect()))
    }

    fn update_from_arg_matches(
        &mut self,
        matches: &ArgMatches,
    ) -> std::result::Result<(), clap::Error> {
        *self = Self::from_arg_matches(matches)?;
        Ok(())
    }
}
