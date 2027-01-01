//! What the app runs now. An update, a clean-up of stored data, an
//! uninstall and Start, Stop or Restart stop the tracker or need it
//! stopped, so they never run at the same time.

use crate::app::TrackerApp;
use crate::update::{UpdateProgress, UpdateStep};

/// A clean-up of the local match store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreJob {
    Compact,
    Delete,
}

impl StoreJob {
    /// The line in Settings while it runs.
    pub fn label(self) -> &'static str {
        match self {
            Self::Compact => "Compacting…",
            Self::Delete => "Deleting…",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Work {
    /// Start, Stop, Restart or Start on login.
    Tracker,
    Update,
    Store,
    Uninstall,
}

impl Work {
    /// Why something else cannot start yet.
    pub fn wait_line(self) -> &'static str {
        match self {
            Self::Tracker => "The tracker is starting or stopping. Try again in a moment.",
            Self::Update => "An update is running. Try again when it is done.",
            Self::Store => "Stored data is being cleaned up. Try again when it is done.",
            Self::Uninstall => "Uninstalling. Try again when it is done.",
        }
    }
}

impl TrackerApp {
    pub(crate) fn work(&self) -> Option<Work> {
        if self.uninstall_busy {
            Some(Work::Uninstall)
        } else if matches!(self.update_progress, UpdateProgress::Running) {
            Some(Work::Update)
        } else if self.store_job.is_some() {
            Some(Work::Store)
        } else {
            self.daemon_busy.then_some(Work::Tracker)
        }
    }

    /// [`Self::work`] as Start, Stop and Restart see it: an update that
    /// still waits for the game or downloads leaves the tracker alone.
    pub(crate) fn work_on_tracker(&self) -> Option<Work> {
        match self.work() {
            Some(Work::Update) if self.update_gate.step() != UpdateStep::Installing => {
                self.daemon_busy.then_some(Work::Tracker)
            }
            work => work,
        }
    }

    /// True, and said in a toast, while `work` runs.
    pub(crate) fn must_wait(&mut self, work: Option<Work>) -> bool {
        if let Some(work) = work {
            self.replace_toast(work.wait_line());
        }
        work.is_some()
    }
}

#[cfg(test)]
#[path = "work_tests.rs"]
mod tests;
