//! The scheduled jobs: refresh, reports, and backup, and running any of them.

use std::time::Duration;

use jiff::civil::Date;

use super::{Backend, ReportOutcome, Services};
use crate::domain::notify::{SendOutcome, force_send, send_once};
use crate::domain::reports::{build_report, due_report};
use crate::domain::{Period, PeriodKind};
use crate::error::{Error, Result};
use crate::server::schedule::{Job, JobResult, JobRunner, ReportKind};
use crate::services::email::render_report;
use crate::services::plaid::Plaid;
use crate::storage::Database;

/// How long a refresh job waits for Plaid before it syncs.
const REFRESH_WAIT: Duration = Duration::from_mins(2);
/// Copies of the database a backup keeps.
const BACKUPS_KEPT: usize = 14;

impl<B: Backend, D: Database> Services<B, D> {
    fn refresh(&self) -> Result<JobResult> {
        if !self.settings.refresh_enabled {
            return Ok(JobResult::Done(
                "Refresh is off ([plaid] refresh_enabled)".to_owned(),
            ));
        }
        let plaid = self.backend.plaid()?;
        let items = self.backend.linked()?;
        for item in &items {
            if let Err(e) = plaid.refresh_transactions(&item.access_token) {
                tracing::warn!("Refreshing {} failed: {e}", item.label());
            }
        }
        self.backend.pause(REFRESH_WAIT);
        self.sync_all()
    }

    fn report(&self, kind: ReportKind) -> Result<JobResult> {
        self.send_report_for(kind, None, false).map(JobResult::Done)
    }

    fn send_report_for(
        &self,
        kind: ReportKind,
        period_of: Option<Date>,
        force: bool,
    ) -> Result<String> {
        let (outcome, subject, _) = self.deliver_report(kind, period_of, force)?;
        Ok(match outcome {
            ReportOutcome::Sent => format!("Sent: {subject}"),
            ReportOutcome::AlreadySent => format!("Already sent: {subject}"),
            ReportOutcome::InProgress => format!("Being sent: {subject}"),
        })
    }

    /// Sends a report once per period (`force`: again); its outcome, subject, and
    /// period label.
    pub(super) fn deliver_report(
        &self,
        kind: ReportKind,
        period_of: Option<Date>,
        force: bool,
    ) -> Result<(ReportOutcome, String, String)> {
        let kind = match kind {
            ReportKind::Daily => PeriodKind::Day,
            ReportKind::Weekly => PeriodKind::Week,
            ReportKind::Monthly => PeriodKind::Month,
            ReportKind::Quarterly => PeriodKind::Quarter,
            ReportKind::Annual => PeriodKind::Year,
        };
        let week_start = self.settings.week_start;
        let period = match period_of {
            Some(day) => Period::containing(kind, day, week_start),
            None => due_report(kind, self.clock.today(), week_start),
        };
        let notification = render_report(&build_report(&self.db.begin()?, period)?);
        let notifier = self.backend.notifier().map_err(Error::Config)?;
        let outcome = if force {
            force_send(&self.db, &*notifier, &notification, &*self.clock)?;
            ReportOutcome::Sent
        } else {
            match send_once(&self.db, &*notifier, &notification, &*self.clock)? {
                SendOutcome::Sent => ReportOutcome::Sent,
                SendOutcome::AlreadySent => ReportOutcome::AlreadySent,
                SendOutcome::InProgress => ReportOutcome::InProgress,
            }
        };
        Ok((outcome, notification.subject, period.label()))
    }

    fn backup(&self) -> Result<JobResult> {
        let stamp = self.clock.now().strftime("%Y%m%d-%H%M%S").to_string();
        Ok(JobResult::Done(
            self.backend.backup_database(&stamp, BACKUPS_KEPT)?,
        ))
    }

    /// Runs `job`. A locked password store or token store is a retry; any other
    /// error is a failure.
    pub fn run_job(&self, job: Job) -> JobResult {
        let result = match job {
            Job::Sync => self.sync_all(),
            Job::Refresh => self.refresh(),
            Job::Report(kind) => self.report(kind),
            Job::Backup => self.backup(),
        };
        result.unwrap_or_else(|e| match e {
            Error::Secret(_) | Error::TokenStore(_) => JobResult::Retry(e.to_string()),
            e => JobResult::Failed(e.to_string()),
        })
    }
}

impl<B: Backend, D: Database + Send + Sync> JobRunner for Services<B, D> {
    fn run(&self, job: Job) -> JobResult {
        if matches!(job, Job::Sync | Job::Refresh) {
            *self
                .last_sync_detail
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        }
        self.run_job(job)
    }

    fn detail(&self, job: Job) -> Option<Vec<crate::sync::ItemResult>> {
        // A refresh ends in a sync, so it has the same numbers.
        if !matches!(job, Job::Sync | Job::Refresh) {
            return None;
        }
        self.last_sync_detail
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
    }

    fn poll(&self) {
        self.retry_mail();
    }
}
