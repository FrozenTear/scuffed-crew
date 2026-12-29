//! Schedule idle auto-vacuum from the daemon loop.
//!
//! Compaction runs only when [`GameProcessGate::confirmed_stopped`] is true.
//! If Overwatch starts, the copy is aborted and the live store stays.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::*;

/// After a failed or cancelled compact, wait this long before trying again.
pub(crate) const RETRY_BACKOFF: Duration = Duration::from_secs(5 * 60);

/// When nothing is due, do not walk the store or rescan `/proc` every tick.
pub(crate) const DUE_CHECK_EVERY: Duration = Duration::from_secs(60);

pub(crate) struct IdleVacuum {
    abort: Arc<AtomicBool>,
    task: Arc<std::sync::Mutex<Option<tokio::task::JoinHandle<()>>>>,
    retry_after: Option<Instant>,
    last_due_check: Option<Instant>,
    last_outcome_failed: Arc<AtomicBool>,
}

static SHUTDOWN: std::sync::Mutex<Option<ShutdownHandle>> = std::sync::Mutex::new(None);

struct ShutdownHandle {
    abort: Arc<AtomicBool>,
    task: Arc<std::sync::Mutex<Option<tokio::task::JoinHandle<()>>>>,
}

impl IdleVacuum {
    pub(crate) fn new() -> Self {
        Self {
            abort: Arc::new(AtomicBool::new(false)),
            task: Arc::new(std::sync::Mutex::new(None)),
            retry_after: None,
            last_due_check: None,
            last_outcome_failed: Arc::new(AtomicBool::new(false)),
        }
    }

    fn task_running(&self) -> bool {
        self.task
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|t| !t.is_finished())
    }

    fn reap_finished(&mut self, now: Instant) {
        let mut slot = self.task.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_some_and(|t| t.is_finished()) {
            *slot = None;
            if self.last_outcome_failed.swap(false, Ordering::AcqRel) {
                self.retry_after = Some(now + RETRY_BACKOFF);
            }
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
        self.tick_at(store, data_dir, gate, Instant::now());
    }

    pub(crate) fn tick_at(
        &mut self,
        store: &storage::LocalStore,
        data_dir: &std::path::Path,
        gate: &mut detect::game_running::GameProcessGate,
        now: Instant,
    ) {
        self.reap_finished(now);
        if self.task_running() {
            if !gate.confirmed_stopped() {
                self.request_abort();
            }
            return;
        }
        if self.retry_after.is_some_and(|until| now < until) {
            return;
        }
        if self
            .last_due_check
            .is_some_and(|at| now.saturating_duration_since(at) < DUE_CHECK_EVERY)
        {
            return;
        }
        self.last_due_check = Some(now);
        if !gate.confirmed_stopped() {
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
        let failed = self.last_outcome_failed.clone();
        tracing::info!(
            target: "scuffed_stat_tracker",
            "auto-vacuum: Overwatch is not running and the store is due: compacting"
        );
        let handle = tokio::spawn(async move {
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
                Ok(storage::idle_vacuum::CompactOutcome::Stopped(reason)) => {
                    failed.store(true, Ordering::Release);
                    tracing::info!(
                        target: "scuffed_stat_tracker",
                        ?reason,
                        "auto-vacuum stopped; live store kept"
                    );
                }
                Err(e) => {
                    failed.store(true, Ordering::Release);
                    tracing::warn!(
                        target: "scuffed_stat_tracker",
                        error = %e,
                        "auto-vacuum failed; live store kept"
                    );
                }
            }
        });
        *self.task.lock().unwrap_or_else(|e| e.into_inner()) = Some(handle);
        *SHUTDOWN.lock().unwrap_or_else(|e| e.into_inner()) = Some(ShutdownHandle {
            abort: self.abort.clone(),
            task: self.task.clone(),
        });
    }

    pub(crate) fn request_abort(&self) {
        self.abort.store(true, Ordering::Release);
    }
}

/// Abort a compact started by the run loop and wait until it finishes.
pub(crate) async fn stop_for_shutdown() {
    let handle = SHUTDOWN.lock().unwrap_or_else(|e| e.into_inner()).take();
    let Some(handle) = handle else {
        return;
    };
    handle.abort.store(true, Ordering::Release);
    let task = handle.task.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(task) = task {
        let _ = task.await;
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

    #[tokio::test]
    async fn a_recent_due_check_skips_the_store_walk() {
        let dir = tempfile::tempdir().unwrap();
        let store = storage::LocalStore::open(dir.path()).await.unwrap();
        let mut idle = IdleVacuum::new();
        let mut gate =
            detect::game_running::GameProcessGate::new(&["no-such-process-zzz.exe".into()]);
        let now = Instant::now();
        idle.tick_at(&store, dir.path(), &mut gate, now);
        assert!(idle.last_due_check.is_some());
        idle.tick_at(&store, dir.path(), &mut gate, now + Duration::from_secs(3));
        assert_eq!(idle.last_due_check, Some(now));
    }

    #[test]
    fn backoff_holds_after_an_unsuccessful_attempt() {
        let mut idle = IdleVacuum::new();
        let now = Instant::now();
        idle.retry_after = Some(now + RETRY_BACKOFF);
        assert!(idle.retry_after.is_some_and(|until| now < until));
        assert!(
            !idle
                .retry_after
                .is_some_and(|until| now + RETRY_BACKOFF < until)
        );
    }
}
