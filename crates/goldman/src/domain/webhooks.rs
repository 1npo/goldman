//! Plaid webhooks as the server sees them: parse one, and decide what it asks for.
//!
//! A webhook names its type and code and, for Item webhooks, an Item. The relay
//! copies those (and the environment) into message attributes; the body is Plaid's
//! JSON. Webhooks carry no transaction data: a `TRANSACTIONS` webhook only means
//! "sync this Item".

use std::collections::BTreeMap;
use std::fmt;

use serde_json::Value;

use crate::domain::ItemStatus;

const LOGIN_REQUIRED: &str = "ITEM_LOGIN_REQUIRED";

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Webhook {
    pub webhook_type: String,
    pub webhook_code: String,
    pub item_id: Option<String>,
    pub environment: Option<String>,
    /// `error.error_code` of an `ITEM/ERROR` webhook.
    pub error_code: Option<String>,
}

/// `TYPE/CODE`.
impl fmt::Display for Webhook {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.webhook_type, self.webhook_code)
    }
}

/// What a webhook asks of the server.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Action {
    /// Sync the webhook's Item (after the debounce).
    SyncItem,
    /// Record a new status for the webhook's Item.
    SetItemStatus {
        status: ItemStatus,
        error_code: Option<String>,
    },
    /// Nothing to do but log `reason` (as a warning when `warn`) and acknowledge.
    Ignore { reason: String, warn: bool },
}

/// The webhook in one message: attributes first, the JSON body as a fallback. `None`
/// when neither gives a type and a code.
#[must_use]
pub fn parse_webhook(attributes: &BTreeMap<String, String>, data: &[u8]) -> Option<Webhook> {
    let body: Value = serde_json::from_slice(data).unwrap_or(Value::Null);
    let text = |name: &str| {
        attributes
            .get(name)
            .map(String::as_str)
            .into_iter()
            .chain(body.get(name).and_then(Value::as_str))
            .find(|value| !value.is_empty())
            .map(str::to_owned)
    };
    Some(Webhook {
        webhook_type: text("webhook_type")?,
        webhook_code: text("webhook_code")?,
        item_id: text("item_id"),
        environment: text("environment"),
        error_code: body
            .pointer("/error/error_code")
            .and_then(Value::as_str)
            .filter(|code| !code.is_empty())
            .map(str::to_owned),
    })
}

fn set(status: ItemStatus, error_code: Option<&str>) -> Action {
    Action::SetItemStatus {
        status,
        error_code: error_code.map(str::to_owned),
    }
}

fn warn(reason: impl Into<String>) -> Action {
    Action::Ignore {
        reason: reason.into(),
        warn: true,
    }
}

fn note(reason: impl Into<String>) -> Action {
    Action::Ignore {
        reason: reason.into(),
        warn: false,
    }
}

fn item_action(code: &str, error_code: Option<&str>) -> Action {
    match code {
        "ERROR" if error_code == Some(LOGIN_REQUIRED) => {
            set(ItemStatus::LoginRequired, Some(LOGIN_REQUIRED))
        }
        "ERROR" => warn(format!(
            "Plaid reported error {}",
            error_code.unwrap_or("(no code)")
        )),
        "PENDING_DISCONNECT" | "PENDING_EXPIRATION" => {
            set(ItemStatus::PendingDisconnect, Some(code))
        }
        "LOGIN_REPAIRED" => set(ItemStatus::Ok, None),
        "WEBHOOK_UPDATE_ACKNOWLEDGED" => note("Plaid confirmed the webhook URL"),
        "USER_PERMISSION_REVOKED" | "USER_ACCOUNT_REVOKED" => {
            warn("access was revoked at the bank or Plaid; run goldman link to link it again")
        }
        "NEW_ACCOUNTS_AVAILABLE" => {
            warn("the bank has new accounts; add them with goldman link (Fix login)")
        }
        _ => warn("goldman does not handle this Item webhook"),
    }
}

/// Every `TRANSACTIONS` webhook means new data may be ready, so it syncs; `ITEM`
/// webhooks may change the Item's status.
#[must_use]
pub fn action_for(webhook: &Webhook) -> Action {
    match webhook.webhook_type.as_str() {
        "TRANSACTIONS" => Action::SyncItem,
        "ITEM" => item_action(&webhook.webhook_code, webhook.error_code.as_deref()),
        other => note(format!("goldman does not use {other} webhooks")),
    }
}
