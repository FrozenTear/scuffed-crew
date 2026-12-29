//! Schedule idle auto-vacuum from the daemon loop.
//!
//! Compaction runs only when [`GameProcessGate::confirmed_stopped`] is true.
//! If Overwatch starts, the copy is aborted and the live store stays.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::*;

pub(crate) struct IdleVacuum {
    abort: Arc<AtomicBool>,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl IdleVacuum {
    pub(crate) fn new() -> Self {
        Self {
            abort: Arc::new(AtomicBool::new(false)),
            task: None,
        }
    }

    /// Called from the command tick. Starts a compact when the store is due
    /// and Overwatch is confirmed stopped. Any other game state aborts a
    /// compact that is already running.
    pub(crate) fn tick(
        &mut self,
        store: &storage::LocalStore,
        data_dir: &std::path::Path,
        gate: &mut detect::game_running::GameProcessGate,
    ) {
        if self.task.as_ref().is_some_and(|t| t.is_finished()) {
            self.task = None;
        }
        if !gate.confirmed_stopped() {
            self.request_abort();
            return;
        }
        if self.task.is_some() {
            return;
        }
        if !storage::idle_vacuum::idle_compact_due(
            data_dir,
            storage::idle_vacuum::GameIdle::Stopped,
        ) {
            return;
        }
        self.abort.store(false, Ordering::Release);
        let store = store.clone();
        let abort = self.abort.clone();
        tracing::info!(
            target: "scuffed_stat_tracker",
            "auto-vacuum: Overwatch is not running and the store is due: compacting"
        );
        self.task = Some(tokio::spawn(async move {
            match storage::idle_vacuum::compact_open_store(&store, &abort, || async {}).await {
                Ok(storage::idle_vacuum::CompactOutcome::Swapped {
                    matches,
                    sessions,
                    tombstones,
                }) => tracing::info!(
                    target: "scuffed_stat_tracker",
                    matches,
                    sessions,
                    tombstones,
                    "auto-vacuum complete"
                ),
                Ok(storage::idle_vacuum::CompactOutcome::Stopped(reason)) => tracing::info!(
                    target: "scuffed_stat_tracker",
                    ?reason,
                    "auto-vacuum stopped; live store kept"
                ),
                Err(e) => tracing::warn!(
                    target: "scuffed_stat_tracker",
                    error = %e,
                    "auto-vacuum failed; live store kept"
                ),
            }
        }));
    }

    pub(crate) fn request_abort(&self) {
        self.abort.store(true, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_compact_does_not_start_when_the_game_state_is_unknown() {
        assert!(!storage::idle_vacuum::auto_compact_wanted(
            storage::maintain::AUTO_VACUUM_THRESHOLD_BYTES + 1,
            None,
            storage::idle_vacuum::GameIdle::Unknown,
        ));
        let mut gate = detect::game_running::GameProcessGate::new(&[]);
        assert!(!gate.confirmed_stopped());
    }
}
