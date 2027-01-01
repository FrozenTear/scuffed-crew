//! The result buttons and the hero swap buttons of a game: queue the change,
//! show it on the game at once, and say when a stopped tracker saves it.

use crate::app::TrackerApp;
use crate::commands::{self, SegmentStep};
use crate::model::Outcome;

/// Added to the toast while the tracker is stopped. A running one saves a
/// queued change within seconds.
pub(crate) const WHEN_IT_RUNS: &str = "The tracker saves it the next time it runs.";

pub(crate) fn set_outcome(app: &mut TrackerApp, session_id: &str, outcome: Outcome) {
    match commands::set_outcome(&app.data_dir, session_id, outcome) {
        Ok(()) => {
            let label = outcome.store_label();
            show_queued(app, session_id, &format!("Outcome set to {label}"));
            app.arm_training_toast(session_id, crate::report::GameCategory::WrongResult);
        }
        Err(e) => app.replace_toast(format!("Could not save outcome: {e}")),
    }
}

pub(crate) fn resolve_segment(
    app: &mut TrackerApp,
    session_id: &str,
    segment: u32,
    step: SegmentStep,
) {
    match commands::resolve_segment(&app.data_dir, session_id, segment, step) {
        Ok(()) => show_queued(app, session_id, step.toast()),
        Err(e) => app.replace_toast(format!("Could not update hero swap: {e}")),
    }
}

/// The game with its queued changes on it, and the toast.
fn show_queued(app: &mut TrackerApp, session_id: &str, done: &str) {
    app.refresh_game(session_id);
    app.replace_toast(if app.daemon.running() {
        done.to_string()
    } else {
        format!("{done}. {WHEN_IT_RUNS}")
    });
}

#[cfg(test)]
#[path = "queued_changes_tests.rs"]
mod tests;
