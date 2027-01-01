//! What goes on after a step of the setup guide: a site sign-in that is not
//! approved yet when the guide closes, and new reader packs that a running
//! tracker takes only after a restart.

use std::path::PathBuf;

use iced::Task;

use super::{Config, GuideUi, SIGNED_IN, SetupDiskPatch, SyncConfig};
use crate::app::{Message, TrackerApp};
use crate::daemon::DaemonVerb;

/// Under the download's answer while a tracker runs.
pub const RESTART_FOR_PACKS: &str =
    "The tracker that is running uses the new reader packs after a restart.";
pub const FINISH_AND_RESTART: &str = "Finish and restart tracker";

/// What "Download reader pack" came to.
#[derive(Debug, Clone)]
pub struct PackDone {
    /// The line for the guide.
    pub message: Result<String, String>,
    /// At least one pack is new on disk.
    pub installed: bool,
}

pub async fn download_packs(sync: SyncConfig, data_dir: PathBuf) -> PackDone {
    use stat_tracker::packs;
    let report = packs::sync_reader_packs(
        &sync.server_url,
        &sync.token,
        &data_dir,
        packs::PACK_MAX_BYTES,
    )
    .await;
    PackDone {
        installed: report
            .packs
            .iter()
            .any(|pack| pack.outcome == packs::PackSync::Installed),
        message: report.guide_result(),
    }
}

impl GuideUi {
    /// The guide closes. A sign-in that waits for its approval goes on until
    /// it is approved, declined or expired: the site hands the token out
    /// once, so a token dropped here would be lost.
    pub(super) fn keep_sign_in(&mut self) {
        if !self.link.as_ref().is_some_and(|link| link.is_polling()) {
            self.link = None;
            self.poll_inflight = false;
            self.next_poll_at = None;
        }
    }

    /// Open the guide from its first step. A sign-in that is still waiting
    /// keeps its code and its website, and a token check that is still
    /// running keeps the pair it asks about.
    pub fn reopen(&mut self, config: &Config) {
        self.keep_sign_in();
        let mut fresh = Self::startup(true, config, Some(&self.app_version));
        fresh.checking = self.checking.take();
        if let Some(link) = self.link.take() {
            fresh.sync_url = link.server_url().to_string();
            fresh.link = Some(link);
            fresh.link_message = self.link_message.take();
            fresh.poll_inflight = self.poll_inflight;
            fresh.next_poll_at = self.next_poll_at;
        }
        *self = fresh;
    }

    /// Show the download's answer. `running` is whether a tracker runs now.
    pub fn download_ready(&mut self, done: PackDone, running: bool) {
        self.pack_busy = false;
        self.restart_offer = running && (done.installed || self.restart_offer);
        self.pack_message = Some(done.message.unwrap_or_else(|message| message));
    }
}

impl TrackerApp {
    /// Save the token of a sign-in or a check. With the guide closed by now,
    /// a toast says that it worked. A failed save puts its own there.
    pub(crate) fn save_sign_in(&mut self, patch: SetupDiskPatch) {
        if !self.setup.open {
            self.replace_toast(SIGNED_IN.to_string());
        }
        self.persist_setup_patch(patch);
    }

    /// Close the guide first: the question before a restart in a game, and
    /// the toast after it, show under the guide.
    pub(crate) fn finish_guide_and_restart(&mut self) -> Task<Message> {
        let Some(patch) = self.setup.continue_step() else {
            return Task::none();
        };
        self.persist_setup_patch(patch);
        crate::status_pill::request(self, DaemonVerb::Restart)
    }
}

#[cfg(test)]
#[path = "setup_guide_finish_tests.rs"]
mod tests;
