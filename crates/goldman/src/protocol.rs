//! What the server and its clients both have to know: the API's headers, the default
//! port, how a client names itself, and the answers the desktop app reads by type.

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

/// The port `[server] port` defaults to: not a well-known one, and below the range
/// the operating system hands out to outgoing connections.
pub const DEFAULT_PORT: u16 = 24443;
/// The app version, sent as `X-Goldman-Version` on every response.
pub const VERSION_HEADER: &str = "x-goldman-version";
/// The API version, sent as `X-Goldman-Api-Version` on every response.
pub const API_VERSION_HEADER: &str = "x-goldman-api-version";
/// Sent on every response while something on the server needs the user's attention.
pub const WARNING_HEADER: &str = "x-goldman-warning";

/// The `User-Agent` a goldman client sends: `goldman/0.36.0 (app; linux x86_64)`.
#[must_use]
pub fn agent(program: &str) -> String {
    format!(
        "goldman/{} ({program}; {} {})",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    )
}

/// A linked Item as clients see it: everything but the access token.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct LinkedView {
    pub item_id: String,
    pub environment: String,
    pub institution_id: Option<String>,
    pub institution_name: Option<String>,
    pub accounts: Vec<LinkedAccount>,
    /// The day it was linked, in the server's time zone.
    pub linked: Option<Date>,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct LinkedAccount {
    pub account_id: String,
    pub name: Option<String>,
    pub official_name: Option<String>,
    pub mask: Option<String>,
    /// Plaid's account `subtype` (`checking`) and `type` (`depository`), as Link
    /// reported them. Absent in answers from servers before they were sent.
    #[serde(default)]
    pub subtype: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
}

/// What linking an Item did.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct LinkResult {
    pub item_id: String,
    pub institution_name: Option<String>,
    pub accounts: Vec<String>,
    /// Things that went wrong after the link was saved.
    pub warnings: Vec<String>,
}
