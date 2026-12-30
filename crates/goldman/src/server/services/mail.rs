//! Email: budget alerts, Item status emails and their retries, and test emails.

use jiff::Timestamp;

use super::{AlertReport, Backend, Services};
use crate::domain::alerts::{Alert, ThresholdAlert, evaluate_alerts, unsent};
use crate::domain::notify::{Notification, force_send, send_once};
use crate::domain::{Budget, Category, Currency, ItemStatus, Money, Period, PeriodKind};
use crate::error::{Error, Result};
use crate::services::email::{render_alert, render_item_status};
use crate::storage::Database;
use crate::sync::{AlertCheck, check_alerts};

/// An email to send again: what it says, and when to try next.
pub(super) struct MailRetry {
    notification: Notification,
    /// For the log: "that First Platypus Bank is `login_required`".
    what: String,
    /// Sends tried so far, the first included.
    attempts: u32,
    next_at: Timestamp,
}

/// How many times an Item status email is sent before goldman gives up: the first
/// try, then retries after 1, 2, 4, 8, 16, and 32 minutes (about an hour in all).
pub const MAIL_ATTEMPTS: u32 = 7;
const MAIL_RETRY_FIRST: jiff::SignedDuration = jiff::SignedDuration::from_mins(1);

impl<B: Backend, D: Database> Services<B, D> {
    /// Sends again the Item status emails whose time has come. Each failure doubles
    /// the wait; after [`MAIL_ATTEMPTS`] sends in all, the email is dropped, logged.
    pub fn retry_mail(&self) {
        let now = self.now();
        let due: Vec<MailRetry> = {
            let mut queue = self
                .mail_retries
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let (due, later) = queue.drain(..).partition(|r| r.next_at <= now);
            *queue = later;
            due
        };
        for mut retry in due {
            let sent = self.backend.notifier().and_then(|n| {
                force_send(&self.db, &*n, &retry.notification, &*self.clock)
                    .map_err(|e| e.to_string())
            });
            retry.attempts += 1;
            match sent {
                Ok(()) => tracing::info!(
                    "Emailed {} (try {} of {MAIL_ATTEMPTS})",
                    retry.what,
                    retry.attempts
                ),
                Err(e) if retry.attempts >= MAIL_ATTEMPTS => tracing::error!(
                    "Giving up emailing {} after {MAIL_ATTEMPTS} tries: {e}",
                    retry.what
                ),
                Err(e) => {
                    let wait = MAIL_RETRY_FIRST * (1 << (retry.attempts - 1));
                    tracing::warn!(
                        "Emailing {} failed again (try {} of {MAIL_ATTEMPTS}): {e}; trying \
                         again in {} min",
                        retry.what,
                        retry.attempts,
                        wait.as_mins()
                    );
                    retry.next_at = self.now() + wait;
                    self.queue_mail(retry);
                }
            }
        }
    }

    fn queue_mail(&self, retry: MailRetry) {
        self.mail_retries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(retry);
    }

    /// How many emails wait to be sent again.
    #[must_use]
    pub fn mail_waiting(&self) -> usize {
        self.mail_retries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
    }

    /// Sends the alerts that came due, logging what happens.
    pub(super) fn alerts_after(&self) {
        let notifier = self.backend.notifier();
        let sent = check_alerts(
            &self.db,
            &self.settings.alerts,
            || notifier.as_deref().map_err(Clone::clone),
            render_alert,
            &*self.clock,
        );
        match sent {
            Ok(AlertCheck::Quiet) => {}
            Ok(AlertCheck::NotSent { due, why }) => {
                tracing::warn!("{} alert(s) are due but not sent: {why}", due.len());
            }
            Ok(AlertCheck::Sent(run)) => {
                tracing::info!("Sent {} alert(s)", run.sent.len());
                if let Some(e) = run.error {
                    tracing::error!("Sending alerts stopped: {e}");
                }
            }
            Err(e) => tracing::error!("Checking alerts failed: {e}"),
        }
    }

    /// Evaluates alerts and sends the due ones (or, `dry_run`, lists them).
    pub(super) fn alert_report(&self, dry_run: bool) -> Result<AlertReport> {
        let subjects = |alerts: &[Alert]| -> Vec<String> {
            alerts.iter().map(|a| render_alert(a).subject).collect()
        };
        if dry_run {
            let alerts = evaluate_alerts(&self.db, self.clock.today(), &self.settings.alerts)?;
            let due = unsent(&self.db, alerts, self.now())?;
            return Ok(AlertReport {
                dry_run: true,
                subjects: subjects(&due),
                ..AlertReport::default()
            });
        }
        let notifier = self.backend.notifier();
        let check = check_alerts(
            &self.db,
            &self.settings.alerts,
            || notifier.as_deref().map_err(Clone::clone),
            render_alert,
            &*self.clock,
        )?;
        Ok(match check {
            AlertCheck::Quiet => AlertReport::default(),
            AlertCheck::NotSent { due, why } => AlertReport {
                not_sent: due.len(),
                not_configured: Some(why),
                ..AlertReport::default()
            },
            AlertCheck::Sent(run) => AlertReport {
                subjects: subjects(&run.sent),
                not_sent: run.not_sent,
                error: run.error.map(|e| e.to_string()),
                ..AlertReport::default()
            },
        })
    }

    /// The alerts a change caused, logging a failure instead of returning it: the
    /// change itself has been made.
    pub fn alerts_after_change(&self) -> Option<AlertReport> {
        self.alert_report(false)
            .inspect_err(|e| tracing::error!("Checking alerts failed: {e}"))
            .ok()
    }

    fn sample_alert(&self) -> Alert {
        let today = self.clock.today();
        let period = Period::containing(PeriodKind::Month, today, self.settings.week_start);
        Alert::Threshold(ThresholdAlert {
            category: Category {
                id: 0,
                name: "groceries (sample)".to_owned(),
                counts_toward_spend: true,
                is_contribution: false,
                archived_at: None,
            },
            budget: Budget {
                id: 0,
                category_id: 0,
                period_kind: PeriodKind::Month,
                cap: Some(Money::new(60_000, Currency::USD)),
                effective_from: period.start(),
                thresholds: None,
            },
            period,
            spent: Money::new(49_200, Currency::USD),
            crossed: vec![0.5, 0.8],
            transaction: None,
        })
    }

    /// Emails a status change. A failed send is queued to be sent again (see
    /// [`Self::retry_mail`]), so the status is still recorded; `false` never happens
    /// now, but callers keep honouring it.
    pub(super) fn email_status(
        &self,
        item_id: &str,
        label: &str,
        status: ItemStatus,
        error_code: Option<&str>,
    ) -> bool {
        let Some(notification) =
            render_item_status(label, item_id, status, error_code, self.clock.today())
        else {
            return true;
        };
        let notifier = match self.backend.notifier() {
            Ok(n) => n,
            Err(why) => {
                tracing::warn!("Not emailing that {label} is {status}: {why}");
                return true;
            }
        };
        match send_once(&self.db, &*notifier, &notification, &*self.clock) {
            Ok(_) => true,
            Err(e) => {
                let wait = MAIL_RETRY_FIRST;
                tracing::error!(
                    "Emailing that {label} is {status} failed (try 1 of {MAIL_ATTEMPTS}): {e}; \
                     trying again in {} min",
                    wait.as_mins()
                );
                self.queue_mail(MailRetry {
                    notification,
                    what: format!("that {label} is {status}"),
                    attempts: 1,
                    next_at: self.now() + wait,
                });
                true
            }
        }
    }

    pub(super) fn email_test(&self) -> Result<Vec<String>> {
        let notifier = self.backend.notifier().map_err(Error::Config)?;
        let text = "This is a test email from goldman. Email is working.";
        notifier.send(&Notification {
            subject: "Goldman test email".to_owned(),
            text: text.to_owned(),
            html: format!("<p>{text}</p>"),
            key: crate::domain::SentLogKey {
                period_start: Some(self.clock.today()),
                ..crate::domain::SentLogKey::new("email-test")
            },
            covers: Vec::new(),
        })?;
        Ok(self.settings.email_to.clone())
    }

    pub(super) fn alerts_test(&self) -> Result<Vec<String>> {
        let notifier = self.backend.notifier().map_err(Error::Config)?;
        let mut mail = render_alert(&self.sample_alert());
        mail.subject = format!("{} [test]", mail.subject);
        mail.key = crate::domain::SentLogKey {
            period_start: Some(self.clock.today()),
            ..crate::domain::SentLogKey::new("alert-test")
        };
        mail.covers = Vec::new();
        notifier.send(&mail)?;
        Ok(self.settings.email_to.clone())
    }
}
