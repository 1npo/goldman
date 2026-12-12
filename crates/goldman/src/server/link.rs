//! Reading what Plaid Link reports when a user finishes linking: the institution and
//! the accounts they chose. Pure functions over the JSON the browser sends.

use serde_json::Value;

use crate::services::plaid::AccountInfo;
use crate::services::tokens::TokenAccount;

/// The `user_id` goldman gives Plaid for its one user.
pub const USER_ID: &str = "goldman-local";

fn text(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// The accounts Link reported (those with a string `id`), in order.
#[must_use]
pub fn metadata_accounts(metadata: &Value) -> Vec<TokenAccount> {
    let Some(accounts) = metadata.get("accounts").and_then(Value::as_array) else {
        return Vec::new();
    };
    accounts
        .iter()
        .filter_map(|a| {
            Some(TokenAccount {
                account_id: a.get("id")?.as_str()?.to_owned(),
                name: text(a.get("name")),
                mask: text(a.get("mask")),
                kind: text(a.get("type")),
                subtype: text(a.get("subtype")),
                official_name: None,
            })
        })
        .collect()
}

/// The institution's id and name, each when Link gave one.
#[must_use]
pub fn metadata_institution(metadata: &Value) -> (Option<String>, Option<String>) {
    let Some(institution) = metadata.get("institution").filter(|i| i.is_object()) else {
        return (None, None);
    };
    (
        text(institution.get("institution_id")),
        text(institution.get("name")),
    )
}

/// What Plaid says about an Item's accounts, in the shape the token store keeps.
#[must_use]
pub fn token_accounts(accounts: &[AccountInfo]) -> Vec<TokenAccount> {
    accounts
        .iter()
        .map(|a| TokenAccount {
            account_id: a.account_id.clone(),
            name: Some(a.name.clone()),
            mask: a.mask.clone(),
            kind: Some(a.kind.clone()),
            subtype: a.subtype.clone(),
            official_name: a.official_name.clone(),
        })
        .collect()
}
