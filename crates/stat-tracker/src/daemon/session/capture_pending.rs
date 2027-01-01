//! Whether a Tab capture has yet to change the open game.

use crate::*;

/// A Tab capture is running, or its report waits to be applied. The game it
/// belongs to must not be closed by a timer then. The close could open
/// another game with the held board, the report would find its game gone,
/// and its stored board would stay as an extra game (Q40).
///
/// A capture task that ended with no report (a panic) is not pending.
pub(crate) fn capture_pending(
    task: Option<&tokio::task::JoinHandle<()>>,
    reports: &CaptureReports,
) -> bool {
    task.is_some_and(|task| !task.is_finished()) || !reports.is_empty()
}

#[cfg(test)]
#[path = "tests_capture_pending.rs"]
mod tests;
