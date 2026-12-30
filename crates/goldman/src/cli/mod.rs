//! The command line. Each command prints its result to stdout; failures print
//! `error: <message>` to stderr and exit with status 1; usage errors exit with 2.
//!
//! Every command but `server` works through the server's API, as a client. The CLI
//! reaches the outside world only through [`System`] and [`Console`], so unit tests
//! run it in-process against the real router with nothing on disk.

mod admin;
mod conditions;
mod connect;
mod host;
mod link;
mod output;
mod read;
mod review;
mod server_info;
mod write;

#[cfg(feature = "ui")]
pub(crate) use connect::retire;
pub use link::page_router;

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use clap::{CommandFactory, Parser, Subcommand, ValueEnum};

use crate::client::{Client, PinnedTransport, Transport};
use crate::config::{self, Config, Env, Paths, PlaidEnvironment};
use jiff::civil::Date;

use crate::domain::{AMOUNT_FIELD, AMOUNT_OP, Account, Condition, Item, Money, PeriodKind};
use crate::error::{Error, Result};
use crate::mdns::Found;
use crate::server::{self, DeviceStore, ServerOptions};
use crate::system::{Fs, OsFs};

const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), " (api v", "2", ")");
const _: () = assert!(crate::API_VERSION == 2, "update VERSION's api number");

#[derive(Parser)]
#[command(
    name = "goldman",
    about = "Personal finance: Plaid transactions, budgets, alerts, and reports.",
    version = VERSION,
)]
struct Cli {
    /// Config file (default: ~/.config/goldman/config.toml).
    #[arg(
        long = "config",
        value_name = "PATH",
        env = "GOLDMAN_CONFIG",
        global = true
    )]
    config: Option<PathBuf>,

    /// Log verbosity on stderr [default: INFO for goldman server, WARNING otherwise].
    #[arg(
        long,
        value_enum,
        ignore_case = true,
        env = "GOLDMAN_LOG_LEVEL",
        global = true
    )]
    log_level: Option<LogLevel>,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Clone, Copy, ValueEnum)]
#[value(rename_all = "UPPER")]
enum LogLevel {
    Debug,
    Info,
    Warning,
    Error,
}

impl LogLevel {
    /// The name the API takes: `DEBUG`, `INFO`, `WARNING`, `ERROR`.
    const fn name(self) -> &'static str {
        match self {
            Self::Debug => "DEBUG",
            Self::Info => "INFO",
            Self::Warning => "WARNING",
            Self::Error => "ERROR",
        }
    }
}

impl From<LogLevel> for tracing::Level {
    fn from(level: LogLevel) -> Self {
        match level {
            LogLevel::Debug => Self::DEBUG,
            LogLevel::Info => Self::INFO,
            LogLevel::Warning => Self::WARN,
            LogLevel::Error => Self::ERROR,
        }
    }
}

// The doc comments are the commands' help text, worded as the Python build's.
#[allow(clippy::doc_markdown)]
#[derive(Subcommand)]
enum Command {
    /// List accounts with their ids, institution, and last four digits.
    Accounts,
    /// Budget alerts and large-charge alerts.
    #[command(subcommand)]
    Alerts(AlertsCommand),
    /// Manage budget categories and budgets.
    #[command(subcommand)]
    Budget(BudgetCommand),
    /// Inspect the configuration.
    #[command(subcommand)]
    Config(ConfigCommand),
    /// Show or change when the server runs its jobs ([schedule] in its config.toml).
    /// With no subcommand, list each key, its value, and when its job runs next.
    Schedule {
        #[command(subcommand)]
        command: Option<ScheduleCommand>,
    },
    /// Connect this machine to a goldman server: confirm its certificate and give
    /// it a device token. The token it had before is deleted on its server.
    Connect {
        /// The server, as https://HOST:PORT (the port defaults to 24443). Without
        /// it, look for servers on the LAN.
        url: Option<String>,
    },
    /// Set the transaction category of one or more transactions by hand. The choice
    /// is never overwritten. Several ids change together, all or none.
    Categorize {
        /// Transaction ids (at most 500).
        #[arg(required = true, num_args = 1..)]
        transaction_ids: Vec<String>,
        /// Transaction category name.
        category: String,
        /// Also add a rule for this merchant (one transaction only).
        #[arg(long)]
        rule: bool,
    },
    /// Manage the SQLite database.
    #[command(subcommand)]
    Db(DbCommand),
    /// Check the server (config, secrets, the token store, the database, Items, SMTP,
    /// and Pub/Sub) and this machine's connection to it.
    ///
    /// Prints one line per check (OK, WARN, FAIL, or SKIP). Exits 1 if any check fails.
    Doctor,
    /// Check the email setup.
    #[command(subcommand)]
    Email(EmailCommand),
    /// Import data from files.
    #[command(subcommand)]
    Import(ImportCommand),
    /// Plaid Items: webhooks.
    #[command(subcommand)]
    Items(ItemsCommand),
    /// The newest runs of the server's scheduled jobs (sync, reports, backup), newest
    /// first.
    Jobs {
        /// Show at most this many runs.
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Link bank and card accounts through Plaid. With no subcommand, start the Link
    /// page on 127.0.0.1.
    Link(LinkArgs),
    /// The server's log, oldest first: jobs, syncs, webhooks, and what went wrong.
    Logs {
        /// Show at most this many entries, the newest.
        #[arg(long, default_value_t = 50)]
        limit: usize,
        /// Show this level and worse.
        #[arg(long, value_enum, ignore_case = true, default_value = "INFO")]
        level: LogLevel,
        /// Only entries from this instant on (RFC 3339, such as 2026-12-16T07:00:00Z).
        #[arg(long, value_name = "INSTANT")]
        since: Option<jiff::Timestamp>,
    },
    /// Run the rules and the decision model again over automatic classifications (useful after adding
    /// rules). Manual and inherited choices stay.
    Reclassify {
        /// From this day on.
        #[arg(long, value_name = "YYYY-MM-DD")]
        since: Option<Date>,
        /// Up to and including this day.
        #[arg(long, value_name = "YYYY-MM-DD")]
        until: Option<Date>,
        /// What to decide by.
        #[arg(long, value_enum, default_value = "both")]
        method: MethodArg,
        /// Only redo classifications from this source.
        #[arg(long, value_enum)]
        source: Option<RedoSourceArg>,
        /// Say what it would do; change nothing.
        #[arg(long)]
        dry_run: bool,
    },
    /// Link order lines to the card charges that paid for them, so each purchase
    /// counts once.
    Reconcile(ReconcileArgs),
    /// List repeating charges (subscriptions, bills) found by Plaid, largest first.
    Recurring {
        /// Show repeating deposits, not charges.
        #[arg(long)]
        inflows: bool,
        /// Include streams Plaid thinks have stopped.
        #[arg(long = "all")]
        include_ended: bool,
        /// Print JSON instead of a table.
        #[arg(long = "json")]
        json: bool,
    },
    /// Email the report for the period that just ended, once per period.
    Report {
        /// daily, weekly, monthly, quarterly, or annual.
        kind: String,
        /// Report the period containing DATE (YYYY-MM-DD) instead of the one that
        /// just ended.
        #[arg(long, value_name = "DATE")]
        period_of: Option<String>,
        /// Write the HTML report instead of sending it. Sends nothing.
        #[arg(long)]
        dry_run: bool,
        /// With --dry-run, write HTML to FILE.
        #[arg(long, value_name = "FILE")]
        out: Option<PathBuf>,
        /// Send even if this report was already sent.
        #[arg(long)]
        force: bool,
    },
    /// Give a transaction category to each transaction that has none, oldest first.
    Review {
        /// Walk the queue (the default on a terminal).
        #[arg(long, overrides_with = "list")]
        interactive: bool,
        /// Just print the queue.
        #[arg(long, overrides_with = "interactive")]
        list: bool,
    },
    /// Manage classification rules.
    #[command(subcommand)]
    Rules(RulesCommand),
    /// Run the server, or manage the devices that may call it.
    #[command(alias = "listen")]
    Server(ServerArgs),
    /// Fetch new, changed, and removed transactions for every linked Item.
    Sync {
        /// Sync only this Item.
        #[arg(long = "item", value_name = "ITEM_ID")]
        item: Option<String>,
        /// Ask Plaid to fetch new data first (paid add-on; needs
        /// plaid.refresh_enabled).
        #[arg(long)]
        refresh: bool,
    },
    /// List stored transactions, newest first. Purchases are negative.
    Transactions {
        /// From this day on.
        #[arg(long, value_name = "YYYY-MM-DD")]
        since: Option<Date>,
        /// Account name or id.
        #[arg(long, value_name = "NAME")]
        account: Option<String>,
        /// Show at most this many.
        #[arg(long, default_value_t = 20, value_parser = clap::value_parser!(u32).range(1..))]
        limit: u32,
    },
    /// Open the desktop app.
    Ui,
    /// Manage transaction categories.
    #[command(subcommand)]
    TxnCategory(TxnCategoryCommand),
}

#[derive(Subcommand)]
enum AlertsCommand {
    /// Send any budget or large-charge alert that is due and not sent yet.
    Check {
        /// List the alerts that would be sent; send none.
        #[arg(long)]
        dry_run: bool,
    },
    /// Send a sample budget alert, to see how alerts look. Not logged.
    Test,
    /// List alerts goldman has sent (or is sending), oldest first.
    List {
        /// Only alerts from this day.
        #[arg(long, value_name = "YYYY-MM-DD")]
        since: Option<Date>,
    },
}

#[derive(Subcommand)]
enum BudgetCommand {
    /// List, add, rename, and archive budget categories.
    #[command(subcommand)]
    Category(BudgetCategoryCommand),
    /// End a category's budget. By default it ends with the current period.
    End {
        /// Category name.
        category: String,
        /// First day without the budget.
        #[arg(long, value_name = "YYYY-MM-DD")]
        effective: Option<Date>,
    },
    /// Show every version of a category's budget.
    History {
        /// Category name.
        category: String,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Create the default budget categories (safe to run again).
    Init {
        /// Also give each budget category a transaction category of its name.
        #[arg(long)]
        with_txn_categories: bool,
    },
    /// List the budgets in effect today.
    List {
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Set a category's budget. By default it starts with the next period.
    Set {
        /// Category name.
        category: String,
        /// Amount per period, e.g. 600 or 49.99.
        #[arg(value_parser = parse_amount)]
        amount: Money,
        /// Budget period.
        #[arg(long, value_enum, default_value = "month")]
        period: BudgetPeriod,
        /// First day the cap applies.
        #[arg(long, value_name = "YYYY-MM-DD")]
        effective: Option<Date>,
        /// Apply from the start of the current period.
        #[arg(long, conflicts_with = "effective")]
        now: bool,
        /// Alert fractions, e.g. 0.5,0.8,1 (default: from config).
        #[arg(long, value_parser = parse_thresholds)]
        thresholds: Option<Thresholds>,
    },
    /// Show cap, spend, and what's left for each budget in a period.
    Status {
        /// Budget period.
        #[arg(long, value_enum, default_value = "month")]
        period: BudgetPeriod,
        /// Any day in the period (default: today).
        #[arg(long = "date", value_name = "YYYY-MM-DD")]
        on: Option<Date>,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum BudgetCategoryCommand {
    /// Add a budget category.
    Add {
        /// Category name.
        name: String,
        /// Don't count it toward spending (e.g. Income).
        #[arg(long)]
        no_spend: bool,
        /// Also add a transaction category of the same name under it.
        #[arg(long)]
        with_txn_category: bool,
    },
    /// Archive a category (refused while it has a budget, unless --force).
    Archive {
        /// Category name.
        name: String,
        /// End its budget first, then archive.
        #[arg(long)]
        force: bool,
    },
    /// Make a category's budget a target to reach (savings), not a limit.
    Contribution {
        /// Category name.
        name: String,
        /// Make it a limit again.
        #[arg(long)]
        off: bool,
    },
    /// Restore an archived category. A budget that archiving ended stays ended.
    Restore {
        /// Category name.
        name: String,
    },
    /// List budget categories.
    List {
        /// Include archived categories.
        #[arg(long = "all")]
        all: bool,
    },
    /// Rename a category.
    Rename {
        /// Current name.
        old: String,
        /// New name.
        new: String,
    },
}

/// Alert fractions, as `--thresholds` gives them.
#[derive(Clone)]
struct Thresholds(Vec<f64>);

fn parse_amount(text: &str) -> std::result::Result<Money, String> {
    Money::parse(text).map_err(|e| e.to_string())
}

fn parse_thresholds(text: &str) -> std::result::Result<Thresholds, String> {
    let values: Option<Vec<f64>> = text.split(',').map(|p| p.trim().parse().ok()).collect();
    match values {
        Some(v) if !v.is_empty() && v.iter().all(|f| *f > 0.0) => Ok(Thresholds(v)),
        _ => Err(format!(
            "{} is not a list of positive fractions such as 0.5,0.8,1",
            crate::error::quote(text)
        )),
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum MethodArg {
    /// Rules first, then the decision model for what they leave.
    Both,
    /// The decision model about every one; no rule is tried.
    Model,
    /// Rules only; what none matches is left alone.
    Rules,
}

#[derive(Clone, Copy, ValueEnum)]
enum RedoSourceArg {
    Rule,
    /// The decision model (`jev` is the old name).
    #[value(name = "model", alias = "jev")]
    Jev,
}

#[derive(Clone, Copy, ValueEnum)]
enum BudgetPeriod {
    Week,
    Month,
    Quarter,
    Year,
}

impl BudgetPeriod {
    const fn kind(self) -> PeriodKind {
        match self {
            Self::Week => PeriodKind::Week,
            Self::Month => PeriodKind::Month,
            Self::Quarter => PeriodKind::Quarter,
            Self::Year => PeriodKind::Year,
        }
    }
}

#[derive(Subcommand)]
enum RulesCommand {
    /// Add a rule: transactions whose FIELD matches PATTERN go to the transaction
    /// category CATEGORY. Give it more conditions with --and and --or.
    Add {
        /// What the pattern is matched against.
        #[arg(value_parser = conditions::FIELDS)]
        field: String,
        /// Text to match, ignoring case; for amount, a range MIN..MAX (either may be left
        /// out).
        #[arg(allow_hyphen_values = true)]
        pattern: String,
        /// Transaction category name.
        category: String,
        /// How to match [default: exact; amount is always between]
        #[arg(long, value_parser = conditions::KINDS)]
        kind: Option<String>,
        /// Lower is tried first.
        #[arg(long, default_value_t = crate::domain::classify::DEFAULT_RULE_PRIORITY)]
        priority: i64,
        /// Only spend of at least this (joined to the first condition).
        #[arg(long = "min", value_name = "AMOUNT", value_parser = parse_amount, allow_hyphen_values = true)]
        min: Option<Money>,
        /// Only spend of at most this (joined to the first condition).
        #[arg(long = "max", value_name = "AMOUNT", value_parser = parse_amount, allow_hyphen_values = true)]
        max: Option<Money>,
        #[command(flatten)]
        more: conditions::More,
    },
    /// Change a rule: only what is given changes. --field, --pattern, --kind, --min and
    /// --max work on a rule with one text condition; --when replaces any rule's
    /// conditions.
    #[command(group = clap::ArgGroup::new("change").required(true).multiple(true))]
    Edit {
        rule_id: i64,
        /// Replace all the conditions with this one, and the --and and --or that follow.
        #[arg(
            long,
            value_name = "FIELD KIND VALUE",
            value_parser = conditions::parse,
            group = "change",
            conflicts_with_all = ["field", "pattern", "kind", "min", "no_min", "max", "no_max"],
        )]
        when: Option<Condition>,
        #[command(flatten)]
        more: conditions::More,
        /// What the pattern is matched against.
        #[arg(long, value_parser = conditions::TEXT_FIELDS, group = "change")]
        field: Option<String>,
        /// Text to match, ignoring case.
        #[arg(long, group = "change")]
        pattern: Option<String>,
        /// Transaction category name.
        #[arg(long, group = "change")]
        category: Option<String>,
        /// How to match.
        #[arg(long, value_parser = conditions::TEXT_KINDS, group = "change")]
        kind: Option<String>,
        /// Lower is tried first.
        #[arg(long, group = "change")]
        priority: Option<i64>,
        /// Only spend of at least this.
        #[arg(long = "min", value_name = "AMOUNT", value_parser = parse_amount, group = "change", conflicts_with = "no_min", allow_hyphen_values = true)]
        min: Option<Money>,
        /// Drop the minimum.
        #[arg(long, group = "change")]
        no_min: bool,
        /// Only spend of at most this.
        #[arg(long = "max", value_name = "AMOUNT", value_parser = parse_amount, group = "change", conflicts_with = "no_max", allow_hyphen_values = true)]
        max: Option<Money>,
        /// Drop the maximum.
        #[arg(long, group = "change")]
        no_max: bool,
    },
    /// Delete a rule. Transactions it categorized keep their category.
    Delete { rule_id: i64 },
    /// Run a rule over the transactions it matches now. Manual choices, and those a
    /// rule tried earlier decides, stay.
    Apply { rule_id: i64 },
    /// Stop using a rule. Existing classifications stay.
    Disable { rule_id: i64 },
    /// Use a disabled rule again.
    Enable { rule_id: i64 },
    /// Create a rule for each Plaid category that maps to a default transaction
    /// category.
    Init,
    /// List rules in the order they are tried.
    List {
        /// Include disabled rules.
        #[arg(long = "all")]
        all: bool,
    },
    /// Show which rule would decide a transaction, or what that depends on.
    Test {
        /// Its merchant and description.
        text: String,
        /// What it spends (negative for money in).
        #[arg(long, value_name = "AMOUNT", value_parser = parse_amount, allow_hyphen_values = true)]
        amount: Option<Money>,
        /// Its account's name.
        #[arg(long, value_name = "NAME")]
        account: Option<String>,
        /// Its Plaid category, primary or detailed.
        #[arg(long, value_name = "CATEGORY")]
        pfc: Option<String>,
    },
}

#[derive(Subcommand)]
enum TxnCategoryCommand {
    /// Add a transaction category, e.g. `utility-electric utilities`.
    Add {
        /// Transaction category name.
        name: String,
        /// Budget category its spend counts toward.
        budget: String,
        /// What belongs here; the classifier reads it.
        #[arg(long)]
        description: Option<String>,
    },
    /// Archive a transaction category: no new transactions go to it. Refused while a
    /// rule uses it.
    Archive {
        /// Transaction category name.
        name: String,
    },
    /// Restore an archived transaction category. Refused while its budget category is
    /// archived.
    Restore {
        /// Transaction category name.
        name: String,
    },
    /// Move a transaction category to another budget category. Its past transactions
    /// move with it.
    Assign {
        /// Transaction category name.
        name: String,
        /// Budget category to move it to.
        budget: String,
    },
    /// Set the hint the classifier reads for a transaction category.
    Describe {
        /// Transaction category name.
        name: String,
        /// What belongs here (empty to clear).
        #[arg(default_value = "")]
        description: String,
    },
    /// List transaction categories with their budget category.
    List {
        /// Include archived transaction categories.
        #[arg(long = "all")]
        all: bool,
    },
    /// Rename a transaction category.
    Rename {
        /// Current name.
        old: String,
        /// New name.
        new: String,
    },
}

#[derive(Subcommand)]
enum EmailCommand {
    /// Send a one-line test email to the configured address.
    Test,
}

#[derive(Subcommand)]
enum ImportCommand {
    /// Import an Amazon order-history export, one transaction per order line. Safe to
    /// run on every new export: unchanged lines are left alone and orders that have
    /// since shipped are updated.
    Amazon {
        /// The "Your Orders.zip" Amazon export.
        #[arg(value_name = "ZIP")]
        export: PathBuf,
        /// Skip orders before this day (default: the oldest transaction goldman has
        /// from anywhere else).
        #[arg(long, value_name = "YYYY-MM-DD")]
        since: Option<Date>,
        /// Import every order, however old.
        #[arg(long = "all")]
        all: bool,
        /// Report what would change; write nothing.
        #[arg(long)]
        dry_run: bool,
    },
}

#[allow(clippy::doc_markdown)]
#[derive(Subcommand)]
enum ItemsCommand {
    /// Sandbox only: make Plaid send an Item a TRANSACTIONS webhook.
    FireWebhook {
        /// A sandbox Item.
        item_id: String,
        /// The TRANSACTIONS webhook code (SYNC_UPDATES_AVAILABLE, DEFAULT_UPDATE).
        #[arg(long, default_value = "SYNC_UPDATES_AVAILABLE")]
        code: String,
    },
    /// Send Items' webhooks to plaid.webhook_url (the relay).
    SetWebhook {
        /// An Item to update (repeatable).
        #[arg(long = "item")]
        item: Vec<String>,
        /// Update every Item in the configured environment.
        #[arg(long = "all")]
        all: bool,
    },
}

#[derive(clap::Args)]
struct ReconcileArgs {
    #[command(subcommand)]
    command: Option<ReconcileCommand>,
    /// Report what would link; write nothing.
    #[arg(long)]
    dry_run: bool,
    /// Only order dates from here.
    #[arg(long, value_name = "YYYY-MM-DD")]
    since: Option<Date>,
    /// List the ambiguous and unmatched rows.
    #[arg(long)]
    verbose: bool,
}

#[derive(Subcommand)]
enum ReconcileCommand {
    /// Say by hand that a charge paid for an order line. The charge stops counting.
    Link {
        /// The order line or refund id.
        detail_id: String,
        /// The card or bank charge id.
        settlement_id: String,
    },
    /// Undo a link. The charge counts again. An automatic link that you undo is
    /// remembered, and reconcile never makes that pair again; linking it by hand
    /// forgets that.
    Unlink {
        /// The order line or refund id.
        detail_id: String,
    },
}

#[derive(clap::Args)]
#[command(args_conflicts_with_subcommands = true)]
struct LinkArgs {
    #[command(subcommand)]
    command: Option<LinkCommand>,
    /// Open the page in a browser on this machine.
    #[arg(long = "open")]
    open: bool,
}

#[allow(clippy::doc_markdown)]
#[derive(Subcommand)]
enum LinkCommand {
    /// Import Items from a Plaid Quickstart tokens.json, so they need no relinking.
    Import {
        /// A Plaid Quickstart tokens.json file.
        path: PathBuf,
        /// Do not ask to confirm.
        #[arg(long, short = 'y')]
        yes: bool,
    },
    /// List linked Items for the server's Plaid environment (never tokens).
    List,
    /// Remove an Item at Plaid and delete it from the token store.
    Remove {
        /// The Item to remove (see goldman link list).
        item_id: String,
        /// Do not ask to confirm.
        #[arg(long, short = 'y')]
        yes: bool,
    },
    /// Sandbox only: force an Item to need a new login, to try Fix login.
    ResetLogin {
        /// A sandbox Item.
        item_id: String,
    },
}

#[derive(clap::Args)]
struct ServerArgs {
    #[command(subcommand)]
    command: Option<ServerCommand>,
}

#[derive(Subcommand)]
enum ServerCommand {
    /// Print the SHA-256 fingerprint of the server's certificate, the one a client
    /// confirms when it connects. Start the server once first, so it has a certificate.
    Fingerprint,
    /// Manage the device tokens that let a client call the server.
    #[command(subcommand)]
    Token(TokenCommand),
}

#[derive(Subcommand)]
enum TokenCommand {
    /// Make a token for a device and print it. It is shown only this once.
    Add {
        /// A name for the device, such as `laptop`.
        device: String,
    },
    /// List the devices that have a token.
    List,
    /// End a device's token.
    Revoke {
        /// The device's name.
        device: String,
    },
}

#[derive(Subcommand)]
enum ScheduleCommand {
    /// Set a key, such as `report-weekly "sun 07:05"` or `backup off`. The server
    /// saves it in its config.toml and uses it at once.
    Set {
        /// A [schedule] key (see goldman schedule).
        key: String,
        /// "HH:MM", "off", a whole number for sync-every-hours and sync-minute, or for
        /// report-weekly a day and a time ("sun 07:05").
        value: String,
    },
    /// Put a key back to its default.
    Reset {
        /// A [schedule] key (see goldman schedule).
        key: String,
    },
}

#[derive(Subcommand)]
enum ConfigCommand {
    /// Print the effective configuration as TOML. Secrets show as *** or unset.
    Show,
}

#[derive(Subcommand)]
enum DbCommand {
    /// Copy each existing database to a timestamped file, then delete older copies.
    /// Safe while goldman is running. Backups are named
    /// `<database>-YYYYMMDD-HHMMSS.db`.
    Backup {
        /// Folder for the copies, on the server (default: backups/ beside the
        /// database).
        #[arg(long, value_name = "DIR")]
        to: Option<PathBuf>,
        /// Copies to keep per database.
        #[arg(long, default_value_t = 14, value_parser = clap::value_parser!(u32).range(1..))]
        keep: u32,
        /// Also copy the server's database to FILE on this machine.
        #[arg(long, value_name = "FILE")]
        download: Option<PathBuf>,
    },
    /// Create the production and sandbox databases if needed and apply any pending
    /// migrations.
    Migrate,
    /// Print the database path for the configured Plaid environment.
    Path,
    /// On the server machine, open the database in the sqlite3 shell (migrating the
    /// databases first). From a client, run read-only SQL on the server's database.
    Shell,
}

/// The terminal: where input comes from and output goes.
pub struct Console<'a> {
    /// Whether stdin is a terminal a person types at.
    pub interactive: bool,
    pub stdin: &'a mut dyn BufRead,
    pub stdout: &'a mut dyn Write,
    pub stderr: &'a mut dyn Write,
}

/// How the CLI reaches the server: in production over TLS and multicast DNS; in unit
/// tests, the router in-process.
pub trait Remote {
    /// A transport to the server at `url` that trusts only the certificate with the
    /// SHA-256 fingerprint `pin`.
    fn transport(&self, url: &str, pin: &str) -> Result<Box<dyn Transport>>;
    /// The SHA-256 fingerprint of the certificate the server at `url` presents.
    fn probe(&self, url: &str) -> Result<String>;
    /// The servers that answer on the LAN.
    fn browse(&self) -> Result<Vec<Found>>;
}

/// The real network, for the program named (`cli` or `app`).
pub struct NetworkRemote(pub &'static str);

/// How long `connect` listens for servers on the LAN.
const BROWSE_WAIT: Duration = Duration::from_secs(3);

impl Remote for NetworkRemote {
    fn transport(&self, url: &str, pin: &str) -> Result<Box<dyn Transport>> {
        Ok(Box::new(PinnedTransport::for_program(url, pin, self.0)?))
    }

    fn probe(&self, url: &str) -> Result<String> {
        crate::client::probe(url)
    }

    fn browse(&self) -> Result<Vec<Found>> {
        crate::mdns::browse(BROWSE_WAIT)
    }
}

/// What the CLI does on this machine besides reading and writing files.
pub trait Host {
    /// Whether `path` is a file here.
    fn is_file(&self, path: &Path) -> bool;
    /// Migrates `migrate` (creating them if needed), then opens `database` in the
    /// `sqlite3` shell on this terminal; answers its exit status.
    fn sqlite_shell(&self, database: &Path, migrate: &[PathBuf]) -> Result<u8>;
    /// This machine's name.
    fn hostname(&self) -> String;
    /// A new random key for a web page's session.
    fn session_key(&self) -> String;
    /// Serves `app` on `127.0.0.1:port` until Ctrl-C; calls `ready` once it listens.
    fn serve(&self, port: u16, app: axum::Router, ready: &mut dyn FnMut()) -> Result<()>;
    /// Opens `url` in a browser.
    fn open_browser(&self, url: &str) -> Result<()>;
    /// Reads a secret typed on this terminal, shown as `*` until Tab shows it (Tab
    /// again hides it). `None` when the user gives up (Ctrl-C, or Ctrl-D on an empty
    /// line).
    fn read_secret(&self, prompt: &str) -> Result<Option<String>>;
    /// Opens the desktop app with this configuration; returns when it closes. Only
    /// called in a build with the `ui` feature.
    fn open_ui(&self, config_path: Option<&Path>, env: &Env, system_zone: &str) -> Result<()>;
}

/// What the CLI uses besides the terminal.
pub struct System<'a> {
    pub fs: &'a dyn Fs,
    pub remote: &'a dyn Remote,
    pub host: &'a dyn Host,
    /// The time zone when the config file names none.
    pub system_zone: String,
}

/// Runs the command line in `args` and returns the process's exit code.
pub fn run(args: impl IntoIterator<Item = std::ffi::OsString>, env: &Env) -> ExitCode {
    let system = System {
        fs: &OsFs,
        remote: &NetworkRemote("cli"),
        host: &host::OsHost,
        system_zone: config::system_timezone(env, Path::new("/etc/localtime")),
    };
    // Unlocked handles: holding stderr's lock for the whole run would block every other
    // thread that logs, and `goldman server` waits for those threads to stop.
    let mut console = Console {
        interactive: std::io::IsTerminal::is_terminal(&std::io::stdin()),
        stdin: &mut std::io::BufReader::new(std::io::stdin()),
        stdout: &mut std::io::stdout(),
        stderr: &mut std::io::stderr(),
    };
    ExitCode::from(run_with(args, env, &system, &mut console))
}

/// [`run`] with the system and terminal given; returns the exit status.
pub fn run_with(
    args: impl IntoIterator<Item = std::ffi::OsString>,
    env: &Env,
    system: &System<'_>,
    console: &mut Console<'_>,
) -> u8 {
    let cli = match Cli::try_parse_from(args) {
        Ok(cli) => cli,
        Err(e) => {
            let text = e.render().to_string();
            let stream = if e.use_stderr() {
                &mut *console.stderr
            } else {
                &mut *console.stdout
            };
            let _ = stream.write_all(text.as_bytes());
            return u8::try_from(e.exit_code()).unwrap_or(2);
        }
    };
    let serving = matches!(
        &cli.command,
        Some(Command::Server(ServerArgs { command: None }))
    );
    // The app shows its own log on its System page.
    let app = matches!(&cli.command, None | Some(Command::Ui));
    let default_level = if serving || app {
        LogLevel::Info
    } else {
        LogLevel::Warning
    };
    crate::logging::init(cli.log_level.unwrap_or(default_level).into(), env);
    let mut ctx = Ctx {
        env,
        system,
        console,
        config_path: cli.config.as_deref(),
        failed: false,
    };
    let Some(command) = cli.command else {
        // Bare `goldman` opens the app where it can show one, and prints help elsewhere.
        if cfg!(feature = "ui") && has_display(env) {
            return match open_ui(&mut ctx) {
                Ok(()) => 0,
                Err(e) => {
                    let _ = writeln!(ctx.console.stderr, "error: {e}");
                    1
                }
            };
        }
        let help = Cli::command().render_help().to_string();
        let _ = ctx.console.stdout.write_all(help.as_bytes());
        return 0;
    };
    match dispatch(&command, &mut ctx) {
        Ok(()) => u8::from(ctx.failed),
        Err(e) => {
            let _ = writeln!(ctx.console.stderr, "error: {e}");
            1
        }
    }
}

/// What a command runs with.
struct Ctx<'a, 'b> {
    env: &'a Env,
    system: &'a System<'a>,
    console: &'a mut Console<'b>,
    config_path: Option<&'a Path>,
    /// Set by a command that has said why it failed and wants exit status 1.
    failed: bool,
}

impl Ctx<'_, '_> {
    fn config(&self) -> Result<Config> {
        let config = Config::load_with(
            self.config_path,
            self.env,
            &self.system.system_zone,
            self.system.fs,
        )?;
        for warning in &config.warnings {
            tracing::warn!("{warning}");
        }
        Ok(config)
    }

    /// Writes to stdout, ignoring a closed pipe (`goldman config show | head`).
    fn print(&mut self, text: &str) {
        let _ = self.console.stdout.write_all(text.as_bytes());
    }

    /// The device token in `client-token`, if there is one.
    fn token(&self, config: &Config) -> Result<Option<String>> {
        config::client::read_token(self.system.fs, config)
    }

    /// A client for the server this machine is connected to.
    fn client(&self, config: &Config) -> Result<Client> {
        let (Some(url), Some(pin)) = (&config.client.url, &config.client.fingerprint) else {
            return Err(not_connected());
        };
        let token = self.token(config)?.ok_or_else(not_connected)?;
        Ok(Client::new(self.system.remote.transport(url, pin)?, token))
    }

    /// Runs `work` with a client, then says what differs between the versions, if
    /// anything does.
    fn with_client<T>(
        &mut self,
        config: &Config,
        work: impl FnOnce(&mut Self, &Client) -> Result<T>,
    ) -> Result<T> {
        let client = self.client(config)?;
        let result = work(self, &client);
        if let Some(notice) = client.take_notice() {
            let _ = writeln!(self.console.stderr, "{notice}");
        }
        result
    }
}

/// Whether this session can show a window: always on Windows; on Linux and the other
/// Unixes, when there is an X or Wayland display.
fn has_display(env: &Env) -> bool {
    cfg!(windows)
        || ["DISPLAY", "WAYLAND_DISPLAY"]
            .iter()
            .any(|name| env.get(name).is_some_and(|v| !v.is_empty()))
}

/// `goldman ui`, and bare `goldman` with a display.
fn open_ui(ctx: &mut Ctx<'_, '_>) -> Result<()> {
    if !cfg!(feature = "ui") {
        return Err(Error::Client(
            "This build of goldman has no UI; install the goldman build with the UI \
             (the goldman package, not goldman-headless)."
                .to_owned(),
        ));
    }
    ctx.system
        .host
        .open_ui(ctx.config_path, ctx.env, &ctx.system.system_zone)
}

fn not_connected() -> Error {
    Error::Client(
        "This machine is not connected to a goldman server. Run goldman connect.".to_owned(),
    )
}

fn dispatch(command: &Command, ctx: &mut Ctx<'_, '_>) -> Result<()> {
    match command {
        Command::Accounts => accounts(ctx),
        Command::Jobs { limit } => server_info::jobs(ctx, *limit),
        Command::Logs {
            limit,
            level,
            since,
        } => server_info::logs(ctx, *limit, level.name(), *since),
        Command::Schedule { command } => server_info::schedule(ctx, command.as_ref()),
        Command::Alerts(alerts) => match alerts {
            AlertsCommand::Check { dry_run } => write::alerts_check(ctx, *dry_run),
            AlertsCommand::List { since } => read::alerts_list(ctx, *since),
            AlertsCommand::Test => write::alerts_test(ctx),
        },
        Command::Budget(budget) => budget_command(ctx, budget),
        Command::Categorize {
            transaction_ids,
            category,
            rule,
        } => match transaction_ids.as_slice() {
            [one] => write::categorize(ctx, one, category, *rule),
            many if *rule => Err(Error::Invalid(format!(
                "--rule takes one transaction, not {}",
                many.len()
            ))),
            many => write::categorize_many(ctx, many, category),
        },
        Command::Config(ConfigCommand::Show) => config_show(ctx),
        Command::Connect { url } => connect::run(ctx, url.as_deref()),
        Command::Db(db) => db_command(ctx, db),
        Command::Doctor => admin::doctor(ctx),
        Command::Email(EmailCommand::Test) => write::email_test(ctx),
        Command::Import(ImportCommand::Amazon {
            export,
            since,
            all,
            dry_run,
        }) => write::import_amazon(ctx, export, *since, *all, *dry_run),
        Command::Items(ItemsCommand::FireWebhook { item_id, code }) => {
            write::fire_webhook(ctx, item_id, code)
        }
        Command::Items(ItemsCommand::SetWebhook { item, all }) => {
            write::set_webhooks(ctx, item, *all)
        }
        Command::Link(args) => match &args.command {
            None => link::serve(ctx, args.open),
            Some(LinkCommand::Import { path, yes }) => link::import(ctx, path, *yes),
            Some(LinkCommand::List) => link::list(ctx),
            Some(LinkCommand::Remove { item_id, yes }) => link::remove(ctx, item_id, *yes),
            Some(LinkCommand::ResetLogin { item_id }) => link::reset_login(ctx, item_id),
        },
        Command::Reclassify {
            since,
            until,
            method,
            source,
            dry_run,
        } => {
            let range = (*since, *until);
            write::reclassify(ctx, range, *method, *source, *dry_run)
        }
        Command::Reconcile(args) => match &args.command {
            None => write::reconcile(ctx, args.dry_run, args.since, args.verbose),
            Some(ReconcileCommand::Link {
                detail_id,
                settlement_id,
            }) => write::reconcile_link(ctx, detail_id, settlement_id),
            Some(ReconcileCommand::Unlink { detail_id }) => write::reconcile_unlink(ctx, detail_id),
        },
        Command::Recurring {
            inflows,
            include_ended,
            json,
        } => read::recurring(ctx, *inflows, *include_ended, *json),
        Command::Report {
            kind,
            period_of,
            dry_run,
            out,
            force,
        } => report(
            ctx,
            kind,
            period_of.as_deref(),
            *dry_run,
            out.as_deref(),
            *force,
        ),
        Command::Review { interactive, list } => review::review(ctx, *interactive, *list),
        Command::Rules(rules) => rules_command(ctx, rules),
        Command::Ui => open_ui(ctx),
        Command::Server(args) => server_command(ctx, args),
        Command::Sync { item, refresh } => write::sync(ctx, item.as_deref(), *refresh),
        Command::Transactions {
            since,
            account,
            limit,
        } => read::transactions(ctx, *since, account.as_deref(), *limit as usize),
        Command::TxnCategory(command) => txn_category_command(ctx, command),
    }
}

fn server_command(ctx: &mut Ctx<'_, '_>, args: &ServerArgs) -> Result<()> {
    let config = ctx.config()?;
    let data_dir = Paths::from_env(ctx.env).data_dir;
    match &args.command {
        None => run_server(&config, ctx.env, data_dir),
        Some(ServerCommand::Fingerprint) => {
            let fingerprint = server::Identity::existing_fingerprint(&data_dir)?;
            ctx.print(&format!("{}\n", server::fingerprint_line(&fingerprint)));
            Ok(())
        }
        Some(ServerCommand::Token(token)) => {
            token_command(ctx, token, &DeviceStore::new(&data_dir))
        }
    }
}

fn db_command(ctx: &mut Ctx<'_, '_>, command: &DbCommand) -> Result<()> {
    match command {
        DbCommand::Backup { to, keep, download } => {
            write::db_backup(ctx, to.as_deref(), *keep, download.as_deref())
        }
        DbCommand::Shell => admin::db_shell(ctx),
        DbCommand::Migrate => write::db_migrate(ctx),
        DbCommand::Path => {
            let config = ctx.config()?;
            ctx.with_client(&config, |ctx, client| {
                let found: PathAnswer = client.get("/db/path")?;
                ctx.print(&format!("{}\n", found.path.display()));
                Ok(())
            })
        }
    }
}

fn budget_command(ctx: &mut Ctx<'_, '_>, command: &BudgetCommand) -> Result<()> {
    match command {
        BudgetCommand::Category(category) => match category {
            BudgetCategoryCommand::Add {
                name,
                no_spend,
                with_txn_category,
            } => write::category_add(ctx, name, *no_spend, *with_txn_category),
            BudgetCategoryCommand::Archive { name, force } => {
                write::category_archive(ctx, name, *force)
            }
            BudgetCategoryCommand::Contribution { name, off } => {
                write::category_contribution(ctx, name, !*off)
            }
            BudgetCategoryCommand::Restore { name } => write::category_restore(ctx, name),
            BudgetCategoryCommand::List { all } => read::category_list(ctx, *all),
            BudgetCategoryCommand::Rename { old, new } => write::category_rename(ctx, old, new),
        },
        BudgetCommand::End {
            category,
            effective,
        } => write::budget_end(ctx, category, *effective),
        BudgetCommand::History { category, json } => read::budget_history(ctx, category, *json),
        BudgetCommand::Init {
            with_txn_categories,
        } => write::budget_init(ctx, *with_txn_categories),
        BudgetCommand::List { json } => read::budget_list(ctx, *json),
        BudgetCommand::Set {
            category,
            amount,
            period,
            effective,
            now,
            thresholds,
        } => write::budget_set(
            ctx,
            &write::NewBudget {
                category,
                cap: *amount,
                period: *period,
                starting: match (effective, now) {
                    (Some(day), _) => write::Starting::On(*day),
                    (None, true) => write::Starting::Now,
                    (None, false) => write::Starting::Next,
                },
                thresholds: thresholds.as_ref().map(|t| t.0.clone()),
            },
        ),
        BudgetCommand::Status { period, on, json } => read::budget_status(ctx, *period, *on, *json),
    }
}

const fn bound_edit(given: Option<Money>, clear: bool) -> write::BoundEdit {
    match (given, clear) {
        (_, true) => write::BoundEdit::Clear,
        (Some(m), false) => write::BoundEdit::Set(m),
        (None, false) => write::BoundEdit::Keep,
    }
}

fn rules_command(ctx: &mut Ctx<'_, '_>, command: &RulesCommand) -> Result<()> {
    match command {
        RulesCommand::Add {
            field,
            pattern,
            category,
            kind,
            priority,
            min,
            max,
            more,
        } => {
            let usual = if field == AMOUNT_FIELD {
                AMOUNT_OP
            } else {
                "exact"
            };
            let kind = kind.as_deref().unwrap_or(usual);
            let mut first = vec![conditions::build(field, kind, pattern).map_err(Error::Invalid)?];
            if min.is_some() || max.is_some() {
                first.push(Condition::Amount {
                    min: *min,
                    max: *max,
                });
            }
            write::rules_add(ctx, &more.after(first), category, *priority)
        }
        RulesCommand::Edit {
            rule_id,
            when,
            more,
            field,
            pattern,
            category,
            kind,
            priority,
            min,
            no_min,
            max,
            no_max,
        } => {
            if when.is_none() && !more.is_empty() {
                return Err(Error::Invalid(
                    "--and and --or follow --when, which replaces the rule's conditions".to_owned(),
                ));
            }
            write::rules_edit(
                ctx,
                *rule_id,
                &write::RuleEdit {
                    when: when.as_ref().map(|first| more.after(vec![first.clone()])),
                    field: field.as_deref(),
                    kind: kind.as_deref(),
                    pattern: pattern.as_deref(),
                    category: category.as_deref(),
                    priority: *priority,
                    min: bound_edit(*min, *no_min),
                    max: bound_edit(*max, *no_max),
                },
            )
        }
        RulesCommand::Delete { rule_id } => write::rules_delete(ctx, *rule_id),
        RulesCommand::Apply { rule_id } => write::rules_apply(ctx, *rule_id),
        RulesCommand::Disable { rule_id } => write::rules_enable(ctx, *rule_id, false),
        RulesCommand::Enable { rule_id } => write::rules_enable(ctx, *rule_id, true),
        RulesCommand::Init => write::rules_init(ctx),
        RulesCommand::List { all } => read::rules_list(ctx, *all),
        RulesCommand::Test {
            text,
            amount,
            account,
            pfc,
        } => read::rules_test(ctx, text, *amount, account.as_deref(), pfc.as_deref()),
    }
}

fn txn_category_command(ctx: &mut Ctx<'_, '_>, command: &TxnCategoryCommand) -> Result<()> {
    match command {
        TxnCategoryCommand::Add {
            name,
            budget,
            description,
        } => write::txn_category_add(ctx, name, budget, description.as_deref()),
        TxnCategoryCommand::Archive { name } => write::txn_category_archive(ctx, name),
        TxnCategoryCommand::Restore { name } => write::txn_category_restore(ctx, name),
        TxnCategoryCommand::Assign { name, budget } => {
            write::txn_category_assign(ctx, name, budget)
        }
        TxnCategoryCommand::Describe { name, description } => {
            write::txn_category_describe(ctx, name, description)
        }
        TxnCategoryCommand::List { all } => read::txn_category_list(ctx, *all),
        TxnCategoryCommand::Rename { old, new } => write::txn_category_rename(ctx, old, new),
    }
}

/// `report KIND`: write the HTML with `--dry-run`, else send it.
fn report(
    ctx: &mut Ctx<'_, '_>,
    kind: &str,
    period_of: Option<&str>,
    dry_run: bool,
    out: Option<&Path>,
    force: bool,
) -> Result<()> {
    let kinds = crate::domain::reports::REPORT_KINDS;
    let Some((_, period_kind)) = kinds.iter().find(|(name, _)| *name == kind) else {
        let names: Vec<&str> = kinds.iter().map(|(name, _)| *name).collect();
        return Err(Error::Invalid(format!(
            "Unknown report \"{kind}\"; choose from {}",
            names.join(", ")
        )));
    };
    if out.is_some() && !dry_run {
        return Err(Error::Invalid("--out only works with --dry-run".to_owned()));
    }
    if dry_run && force {
        return Err(Error::Invalid(
            "--dry-run and --force cannot be used together".to_owned(),
        ));
    }
    let day = period_of
        .map(|text| {
            text.parse::<Date>().map_err(|_| {
                Error::Invalid(format!(
                    "--period-of needs a date like 2026-11-21, not \"{text}\""
                ))
            })
        })
        .transpose()?;
    if dry_run {
        read::report_preview(ctx, *period_kind, day, out)
    } else {
        write::report_send(ctx, kind, *period_kind, day, force)
    }
}

#[derive(serde::Deserialize)]
struct PathAnswer {
    path: PathBuf,
}

#[derive(serde::Deserialize)]
struct ConfigAnswer {
    text: String,
}

/// `config show`: the local file as the Python build printed it, or, once connected,
/// the server's configuration and then this client's.
fn config_show(ctx: &mut Ctx<'_, '_>) -> Result<()> {
    let config = ctx.config()?;
    let Some(url) = config.client.url.clone() else {
        let text = config.render(ctx.env);
        ctx.print(&text);
        return Ok(());
    };
    let server: ConfigAnswer = ctx.with_client(&config, |_, client| client.get("/config"))?;
    let token_found = ctx.token(&config)?.is_some();
    let text = format!(
        "# Server: {url}\n{}{}",
        server.text,
        config::client::render(&config, token_found)
    );
    ctx.print(&text);
    Ok(())
}

/// `accounts`: every stored account, with its Item's institution.
fn accounts(ctx: &mut Ctx<'_, '_>) -> Result<()> {
    let config = ctx.config()?;
    let (items, found) = ctx.with_client(&config, |_, client| {
        let items: Vec<Item> = client.get("/items")?;
        let accounts: Vec<Account> = client.get("/accounts")?;
        Ok((items, accounts))
    })?;
    if found.is_empty() {
        ctx.print("No accounts. Run goldman sync.\n");
        return Ok(());
    }
    let institution = |item_id: &str| {
        or_dash(
            items
                .iter()
                .find(|i| i.item_id == item_id)
                .and_then(|i| i.institution_name.as_deref()),
        )
    };
    let rows: Vec<Vec<String>> = found
        .iter()
        .map(|a| {
            vec![
                a.account_id.clone(),
                institution(&a.item_id),
                a.name.clone(),
                or_dash(a.mask.as_deref()),
                a.subtype
                    .clone()
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| a.kind.clone()),
                a.item_id.clone(),
            ]
        })
        .collect();
    let text = output::table(
        &["ACCOUNT ID", "INSTITUTION", "NAME", "MASK", "TYPE", "ITEM"],
        &rows,
        &[],
    );
    ctx.print(&text);
    Ok(())
}

/// `text`, or `-` when it is missing or empty (Python's `x or '-'`).
fn or_dash(text: Option<&str>) -> String {
    text.filter(|t| !t.is_empty()).unwrap_or("-").to_owned()
}

fn run_server(config: &Config, env: &Env, data_dir: PathBuf) -> Result<()> {
    use crate::server::listener::Timing;
    use crate::server::services::{LazyPubSub, Services, SystemBackend};
    let clock: std::sync::Arc<dyn crate::domain::Clock> =
        std::sync::Arc::new(crate::domain::SystemClock::new(config.zone()?));
    let events = server::Bus::new();
    let database = config.active_database();
    let services = std::sync::Arc::new(Services::new(
        SystemBackend::new(config.clone(), env.clone()),
        crate::storage::SqliteDb::open(&database)?,
        clock.clone(),
        server::services::Settings::from_config(config),
        events.clone(),
    ));
    let source = std::sync::Arc::new(LazyPubSub::new(config.clone(), env.clone()));
    server::run(&ServerOptions {
        data_dir,
        databases: [PlaidEnvironment::Production, PlaidEnvironment::Sandbox]
            .into_iter()
            .map(|e| (e.to_string(), config.database_for(e)))
            .collect(),
        database,
        clock,
        week_start: config.week_start,
        schedule: server::schedule::Schedule::from_table(&config.schedule)?,
        jobs: Some(services.clone()),
        ops: Some(services.clone()),
        poll: std::time::Duration::from_secs(5),
        events,
        listen: Some(server::Listen {
            source,
            handler: services,
            environment: config.plaid.environment.to_string(),
            timing: Timing::new(
                config.pubsub.debounce_seconds,
                config.pubsub.max_wait_seconds,
            ),
        }),
        bind: config.server.bind.unwrap_or(server::DEFAULT_BIND),
        port: config.server.port.unwrap_or(server::DEFAULT_PORT),
        config_text: Some(config.render(env)),
        schedule_file: Some((std::sync::Arc::new(OsFs), config.file.clone())),
        schedule_table: config.schedule.clone(),
        keep: Some(std::sync::Arc::new(OsFs)),
    })
}

fn token_command(
    ctx: &mut Ctx<'_, '_>,
    command: &TokenCommand,
    devices: &DeviceStore,
) -> Result<()> {
    match command {
        TokenCommand::Add { device } => {
            let token = devices.add(device)?;
            let _ = writeln!(
                ctx.console.stderr,
                "Token for '{}' (shown only once):",
                device.trim()
            );
            ctx.print(&format!("{token}\n"));
        }
        TokenCommand::List => {
            let list = devices.list()?;
            if list.is_empty() {
                ctx.print("No devices have a token\n");
            }
            let width = list.iter().map(|d| d.name.len()).max().unwrap_or(0);
            for device in list {
                ctx.print(&format!(
                    "{:<width$} {}\n",
                    device.name,
                    device.created_at.strftime("%Y-%m-%d %H:%M UTC")
                ));
            }
        }
        TokenCommand::Revoke { device } => {
            devices.revoke(device)?;
            ctx.print(&format!("Revoked '{device}'\n"));
        }
    }
    Ok(())
}
