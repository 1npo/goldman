//! Which function runs each command, and the checks on options that clap can't make.

use std::path::Path;

use jiff::civil::Date;

use super::admin::PathAnswer;
use super::args::{
    AlertsCommand, BudgetCategoryCommand, BudgetCommand, Command, ConfigCommand, DbCommand,
    EmailCommand, ImportCommand, ItemsCommand, LinkCommand, ReconcileCommand, RulesCommand,
    TxnCategoryCommand,
};
use super::serve::server_command;
use super::{Ctx, admin, conditions, connect, link, open_ui, read, review, server_info, write};
use crate::domain::{AMOUNT_FIELD, AMOUNT_OP, Condition, Money};
use crate::error::{Error, Result};

pub(super) fn dispatch(command: &Command, ctx: &mut Ctx<'_, '_>) -> Result<()> {
    match command {
        Command::Accounts => read::accounts(ctx),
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
        Command::Config(ConfigCommand::Show) => read::config_show(ctx),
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
