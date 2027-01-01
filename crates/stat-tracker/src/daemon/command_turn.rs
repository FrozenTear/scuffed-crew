//! The command timer's turn in the run loop.
//!
//! The loop's `select!` is biased and asks the poll timer first. A poll that
//! takes as long as its interval leaves the next poll tick ready at once, so
//! the commands (the app's edits), the quiet close and the sync checks never
//! ran while polls went on like that. When the command tick is due the poll
//! arm stands back for one turn.

use std::time::Duration;
use tokio::time::Instant;

/// How often the command arm runs.
pub(crate) const COMMAND_EVERY: Duration = Duration::from_secs(3);

/// When the command arm last finished.
pub(crate) struct CommandTurn(Instant);

impl CommandTurn {
    /// Make it after the command timer: the timer's tick is then ready
    /// whenever [`Self::due`] is true, so standing back never waits for it.
    pub(crate) fn new() -> Self {
        Self(Instant::now())
    }

    /// The command arm is done. Counted from its end: a pass of
    /// [`COMMAND_EVERY`] or longer would be due again at once, and the polls
    /// would never run.
    pub(crate) fn taken(&mut self) {
        self.0 = Instant::now();
    }

    pub(crate) fn due(&self) -> bool {
        self.0.elapsed() >= COMMAND_EVERY
    }
}
