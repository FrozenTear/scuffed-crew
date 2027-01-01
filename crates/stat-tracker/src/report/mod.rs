//! Issue report bundles (`crates/stat-tracker/docs/report-bundle.md`,
//! revision 4).
//!
//! This module covers log-only reports (`crash`, `performance`, `other`):
//! the crash marker ([`marker`]), the log scrub ([`scrub`]), and the zip
//! with its manifest ([`bundle`]). Game reports add the name blanking
//! ([`blank`]) and the per-session report kit the daemon keeps ([`kit`]).
//!
//! The desktop app calls [`bundle::LogReportInput::from_config`] and
//! [`bundle::build_log_report`] for the preview, then uploads or saves the
//! returned bytes unchanged.

pub mod blank;
pub mod bundle;
pub mod fit;
mod hash;
mod input;
pub mod kit;
pub mod marker;
pub mod rank_privacy;
pub mod scrub;
mod scrub_window;
pub mod training_labels;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_alt_names;
#[cfg(test)]
mod tests_drop_order;
#[cfg(test)]
mod tests_enemy_heroes;
#[cfg(test)]
mod tests_rank_crops;
#[cfg(test)]
mod tests_rank_privacy;
#[cfg(test)]
mod tests_scrub_window;
#[cfg(test)]
mod tests_training_labels;

pub use bundle::{
    GameCategory, GameReportInput, LogOnlyCategory, LogReportInput, ReportError, ReportFile,
    ReportImage, ReportZip, Resolution, SessionType, SystemInfo, build_game_report,
    build_log_report,
};
pub use fit::{LeftOut, LeftOutReason};
pub use marker::{LastExit, MarkerHeartbeat, RunMarker};
pub use scrub::{LogWindow, ScrubContext};
pub use training_labels::{MisreadLabel, misread_labels};

/// True when `daemon.pid` names a live tracker (`system.daemon_running`).
/// Read-only: a stale pid file is left for the GUI's own check to remove.
pub fn daemon_running(data_dir: &std::path::Path) -> bool {
    std::fs::read_to_string(data_dir.join("daemon.pid"))
        .ok()
        .and_then(|t| crate::proc_id::parse_pid_record(&t))
        .is_some_and(|r| crate::proc_id::pid_is_live_tracker_started(r.pid, r.start_ticks))
}
