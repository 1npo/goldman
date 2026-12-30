//! The arguments: every command, subcommand, and option as clap reads them. Their doc
//! comments are the `--help` text.

use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};
use jiff::civil::Date;

use super::conditions;
use crate::domain::{Condition, Money, PeriodKind};

pub(super) const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), " (api v", "2", ")");
const _: () = assert!(crate::API_VERSION == 2, "update VERSION's api number");

#[derive(Parser)]
#[command(
    name = "goldman",
    about = "Personal finance: Plaid transactions, budgets, alerts, and reports.",
    version = VERSION,
)]
pub(super) struct Cli {
    /// Config file (default: ~/.config/goldman/config.toml).
    #[arg(
        long = "config",
        value_name = "PATH",
        env = "GOLDMAN_CONFIG",
        global = true
    )]
    pub(super) config: Option<PathBuf>,

    /// Log verbosity on stderr [default: INFO for goldman server, WARNING otherwise].
    #[arg(
        long,
        value_enum,
        ignore_case = true,
        env = "GOLDMAN_LOG_LEVEL",
        global = true
    )]
    pub(super) log_level: Option<LogLevel>,

    #[command(subcommand)]
    pub(super) command: Option<Command>,
}

#[derive(Clone, Copy, ValueEnum)]
#[value(rename_all = "UPPER")]
pub(super) enum LogLevel {
    Debug,
    Info,
    Warning,
    Error,
}

impl LogLevel {
    /// The name the API takes: `DEBUG`, `INFO`, `WARNING`, `ERROR`.
    pub(super) const fn name(self) -> &'static str {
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
pub(super) enum Command {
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
pub(super) enum AlertsCommand {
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
pub(super) enum BudgetCommand {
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
        /// First day the budget applies.
        #[arg(long, value_name = "YYYY-MM-DD")]
        effective: Option<Date>,
        /// Apply from the start of the current period.
        #[arg(long, conflicts_with = "effective")]
        now: bool,
        /// Alert fractions, e.g. 0.5,0.8,1 (default: from config).
        #[arg(long, value_parser = parse_thresholds)]
        thresholds: Option<Thresholds>,
    },
    /// Show each budget in a period, what was spent, and what's left.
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
pub(super) enum BudgetCategoryCommand {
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
pub(super) struct Thresholds(pub(super) Vec<f64>);

pub(super) fn parse_amount(text: &str) -> std::result::Result<Money, String> {
    Money::parse(text).map_err(|e| e.to_string())
}

pub(super) fn parse_thresholds(text: &str) -> std::result::Result<Thresholds, String> {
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
pub(super) enum MethodArg {
    /// Rules first, then the decision model for what they leave.
    Both,
    /// The decision model about every one; no rule is tried.
    Model,
    /// Rules only; what none matches is left alone.
    Rules,
}

#[derive(Clone, Copy, ValueEnum)]
pub(super) enum RedoSourceArg {
    Rule,
    /// The decision model (`jev` is the old name).
    #[value(name = "model", alias = "jev")]
    Jev,
}

#[derive(Clone, Copy, ValueEnum)]
pub(super) enum BudgetPeriod {
    Week,
    Month,
    Quarter,
    Year,
}

impl BudgetPeriod {
    pub(super) const fn kind(self) -> PeriodKind {
        match self {
            Self::Week => PeriodKind::Week,
            Self::Month => PeriodKind::Month,
            Self::Quarter => PeriodKind::Quarter,
            Self::Year => PeriodKind::Year,
        }
    }
}

#[derive(Subcommand)]
pub(super) enum RulesCommand {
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
pub(super) enum TxnCategoryCommand {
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
pub(super) enum EmailCommand {
    /// Send a one-line test email to the configured address.
    Test,
}

#[derive(Subcommand)]
pub(super) enum ImportCommand {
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
pub(super) enum ItemsCommand {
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
pub(super) struct ReconcileArgs {
    #[command(subcommand)]
    pub(super) command: Option<ReconcileCommand>,
    /// Report what would link; write nothing.
    #[arg(long)]
    pub(super) dry_run: bool,
    /// Only order dates from here.
    #[arg(long, value_name = "YYYY-MM-DD")]
    pub(super) since: Option<Date>,
    /// List the ambiguous and unmatched rows.
    #[arg(long)]
    pub(super) verbose: bool,
}

#[derive(Subcommand)]
pub(super) enum ReconcileCommand {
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
pub(super) struct LinkArgs {
    #[command(subcommand)]
    pub(super) command: Option<LinkCommand>,
    /// Open the page in a browser on this machine.
    #[arg(long = "open")]
    pub(super) open: bool,
}

#[allow(clippy::doc_markdown)]
#[derive(Subcommand)]
pub(super) enum LinkCommand {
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
pub(super) struct ServerArgs {
    #[command(subcommand)]
    pub(super) command: Option<ServerCommand>,
}

#[derive(Subcommand)]
pub(super) enum ServerCommand {
    /// Print the SHA-256 fingerprint of the server's certificate, the one a client
    /// confirms when it connects. Start the server once first, so it has a certificate.
    Fingerprint,
    /// Manage the device tokens that let a client call the server.
    #[command(subcommand)]
    Token(TokenCommand),
}

#[derive(Subcommand)]
pub(super) enum TokenCommand {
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
pub(super) enum ScheduleCommand {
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
pub(super) enum ConfigCommand {
    /// Print the effective configuration as TOML. Secrets show as *** or unset.
    Show,
}

#[derive(Subcommand)]
pub(super) enum DbCommand {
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
