//! What [`Operations`](super::Operations) answers with.

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use crate::domain::classify::{Moved, RedoProgress};
use crate::protocol::LinkedView;

/// The Items linked in the active environment.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct LinkedItems {
    pub environment: String,
    /// Where the token store is, for messages.
    pub location: String,
    pub items: Vec<LinkedView>,
}

/// An Item's state at Plaid.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct ItemState {
    pub item_id: String,
    /// `ok`, or the Item's (or the lookup's) error code.
    pub status: String,
}

/// What importing a token document did, or would do.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct LinkImport {
    /// Where the token store is, for messages.
    pub location: String,
    /// Items in the document that the store already holds, left alone.
    pub skipped: usize,
    /// The Items imported (or, in a dry run, to import), in document order.
    pub new: Vec<LinkedView>,
    /// Why account details were not looked up for the imported Items, if they weren't.
    pub lookup_skipped: Option<String>,
    /// `item_id: problem`, one per problem looking up or saving account details.
    pub warnings: Vec<String>,
}

/// How the runs of `reclassify` stand.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize)]
pub struct RedoState {
    /// The one running now.
    pub progress: Option<RedoProgress>,
    /// The final counts of the last one that finished; `None` since another started.
    pub last: Option<RedoProgress>,
}

/// Which automatic classifications `reclassify` may replace.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RedoSource {
    Rule,
    Jev,
}

/// What pointing webhooks at the relay did.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct WebhookOutcome {
    pub url: String,
    /// The Plaid environment the Items are in.
    pub environment: String,
    /// One entry per Item, in order; none when no Item is linked.
    pub items: Vec<WebhookItem>,
}

/// One Item's webhook update: its name, and why it failed if it did.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct WebhookItem {
    /// `Institution (item id)`.
    pub name: String,
    pub error: Option<String>,
}

/// What checking alerts did. A check with nothing due has no subjects and no problem.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct AlertReport {
    /// Nothing was sent: `subjects` are what would have been.
    pub dry_run: bool,
    /// The subjects of the alerts sent.
    pub subjects: Vec<String>,
    /// Alerts due but left for a later run.
    pub not_sent: usize,
    /// Why nothing could be sent: email isn't set up.
    pub not_configured: Option<String>,
    /// Why sending stopped part way.
    pub error: Option<String>,
}

impl AlertReport {
    /// Everything due was sent (or listed).
    #[must_use]
    pub fn ok(&self) -> bool {
        self.not_configured.is_none() && self.error.is_none()
    }
}

/// What a requested sync did, for the CLI to print.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct SyncReport {
    pub environment: String,
    /// One line per Item synced (see [`ItemOutcome::summary`](crate::sync::ItemOutcome::summary));
    /// none when no Item is linked.
    pub items: Vec<String>,
    /// One line per Item whose refresh failed.
    pub refresh_errors: Vec<String>,
    /// The same Items as numbers, for a table.
    #[serde(default)]
    pub item_results: Vec<crate::sync::ItemResult>,
    /// What classifying did, when it classified anything.
    pub classified: Option<String>,
    /// What checking alerts did; `None` when it was not reached.
    pub alerts: Option<AlertReport>,
    /// Why the run stopped after syncing (classifying or checking alerts failed).
    pub error: Option<String>,
    /// Every Item synced, every refresh worked, and nothing failed after.
    pub ok: bool,
}

/// How sending a report went.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct ReportSent {
    pub outcome: ReportOutcome,
    /// The period's label (`2026-11`, `2026-W47`, ...).
    pub period: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportOutcome {
    Sent,
    AlreadySent,
    InProgress,
}

/// What `reclassify` did.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Reclassified {
    /// The classification summary.
    pub summary: String,
    /// The alerts it caused; `None` when checking them failed (logged).
    pub alerts: Option<AlertReport>,
    #[serde(default)]
    pub examined: usize,
    #[serde(default)]
    pub changed: usize,
    /// Of those examined, how many still have no category.
    #[serde(default)]
    pub waiting: usize,
    /// How many the classifier failed on.
    #[serde(default)]
    pub failed: usize,
    /// The first changes, by category name.
    #[serde(default)]
    pub moves: Vec<Moved>,
}

/// Why `sync --refresh` is refused while refreshing is off.
pub const REFRESH_REFUSED: &str = "--refresh calls Plaid /transactions/refresh, a separately \
     billed add-on. Set plaid.refresh_enabled = true in config.toml to allow it.";

/// One repeating stream, as the API shows it.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct RecurringView {
    pub name: String,
    pub account: String,
    pub frequency: String,
    pub average_amount: String,
    pub monthly_amount: Option<String>,
    pub last_amount: String,
    pub first_date: Date,
    pub last_date: Date,
    pub next_date: Option<Date>,
    pub active: bool,
    pub status: String,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct RecurringReport {
    pub streams: Vec<RecurringView>,
    /// What the streams cost (or pay) a month, as people read money.
    pub monthly_total: String,
    /// One line per Item Plaid could not answer for.
    pub errors: Vec<String>,
}
