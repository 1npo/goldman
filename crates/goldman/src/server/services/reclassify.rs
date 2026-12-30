//! Re-categorizing: one run at a time, its progress, and what it would change.

use jiff::Timestamp;

use super::{Backend, Reclassified, RedoSource, RedoState, Services};
use crate::domain::ClassificationSource;
use crate::domain::classify::{Method, Redo, RedoPreview, RedoProgress, RedoStage};
use crate::error::{Error, Result};
use crate::server::api::Event;
use crate::storage::Database;

/// The sources `reclassify` may replace.
fn redo_sources(source: Option<RedoSource>) -> &'static [ClassificationSource] {
    match source {
        Some(RedoSource::Rule) => &[ClassificationSource::Rule],
        Some(RedoSource::Jev) => &[ClassificationSource::Jev],
        None => &[ClassificationSource::Rule, ClassificationSource::Jev],
    }
}

/// The re-categorize running now, and what the last one ended with.
#[derive(Default)]
pub(super) struct RedoRuns {
    /// With when it started.
    running: Option<(Timestamp, RedoProgress)>,
    last: Option<RedoProgress>,
}

/// Clears the running re-categorize however it ends.
struct RedoRunning<'a>(&'a std::sync::Mutex<RedoRuns>);

impl Drop for RedoRunning<'_> {
    fn drop(&mut self) {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .running = None;
    }
}

impl<B: Backend, D: Database> Services<B, D> {
    fn redo_state(&self) -> std::sync::MutexGuard<'_, RedoRuns> {
        self.redo
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Records that a re-categorize started; refused while another runs.
    fn start_redo(&self) -> Result<RedoRunning<'_>> {
        let mut state = self.redo_state();
        if state.running.is_some() {
            return Err(Error::Invalid(
                "A re-categorize is already running".to_owned(),
            ));
        }
        *state = RedoRuns {
            running: Some((self.now(), RedoProgress::default())),
            last: None,
        };
        Ok(RedoRunning(&self.redo))
    }

    /// The running re-categorize as of now.
    fn running_redo(&self, (started, progress): &(Timestamp, RedoProgress)) -> RedoProgress {
        RedoProgress {
            elapsed: self.now().duration_since(*started).unsigned_abs().as_secs(),
            ..progress.clone()
        }
    }

    pub(super) fn reclassify(
        &self,
        which: &Redo,
        source: Option<RedoSource>,
        method: Method,
    ) -> Result<Reclassified> {
        let _running = self.start_redo()?;
        let watch = |progress: &RedoProgress| {
            if let Some((_, now)) = self.redo_state().running.as_mut() {
                now.clone_from(progress);
            }
        };
        let classifier = self.backend.classifier();
        let done = crate::domain::classify::redo_transactions(
            &self.db,
            which,
            classifier.as_deref(),
            &*self.clock,
            redo_sources(source),
            method,
            &watch,
        )?;
        self.events.send(Event::Categorized);
        let failed = self.redo_state().running.as_mut().map_or(0, |(_, now)| {
            now.stage = RedoStage::Alerts;
            now.failed
        });
        let alerts = self.alerts_after_change();
        // Kept before the run stops showing, so that whoever sees it gone finds this.
        let mut state = self.redo_state();
        state.last = state.running.as_ref().map(|run| self.running_redo(run));
        drop(state);
        Ok(Reclassified {
            summary: done.summary.to_string(),
            alerts,
            examined: done.examined,
            changed: done.changed,
            waiting: done.waiting,
            failed,
            moves: done.moves,
        })
    }

    pub(super) fn reclassify_progress(&self) -> RedoState {
        let state = self.redo_state();
        RedoState {
            progress: state.running.as_ref().map(|run| self.running_redo(run)),
            last: state.last.clone(),
        }
    }

    pub(super) fn preview_reclassify(
        &self,
        which: &Redo,
        source: Option<RedoSource>,
        method: Method,
    ) -> Result<RedoPreview> {
        let has_classifier = self.backend.classifier().is_some();
        crate::domain::classify::preview_redo(
            &self.db.begin()?,
            which,
            redo_sources(source),
            method,
            has_classifier,
            self.now(),
        )
    }
}
