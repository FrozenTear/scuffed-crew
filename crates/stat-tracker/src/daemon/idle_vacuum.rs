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

/// Why an idle compact must not start, or must stop if it is already running.
/// Shutdown saves an open session and applies a capture in flight. A swap
/// that has closed the live engine would make those writes wait past the
/// shutdown deadline.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct CompactBusy {
    pub session_open: bool,
    pub capture_in_flight: bool,
}

impl CompactBusy {
    pub(crate) fn blocks_compact(self) -> bool {
        self.session_open || self.capture_in_flight
    }
}

/// Abort a running compact as soon as a session is open or a capture starts.
pub(crate) fn abort_compact_if_busy(store: &storage::LocalStore, busy: CompactBusy) {
    if store.compact_task_running() && busy.blocks_compact() {
        store.compact_abort().store(true, Ordering::Release);
    }
}

pub(crate) struct IdleVacuum {
    retry_after: Option<Instant>,
    pub(crate) last_due_check: Option<Instant>,
    pub(crate) last_outcome_failed: Arc<AtomicBool>,
}

impl IdleVacuum {
    pub(crate) fn new() -> Self {
        Self {
            retry_after: None,
            last_due_check: None,
            last_outcome_failed: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Called from the command tick. Starts a compact when the store is due,
    /// Overwatch is confirmed stopped, and there is no open session or
    /// capture in flight. Either of those aborts a compact that is already
    /// running.
    pub(crate) async fn tick(
        &mut self,
        store: &storage::LocalStore,
        data_dir: &std::path::Path,
        gate: &mut detect::game_running::GameProcessGate,
        busy: CompactBusy,
    ) {
        self.tick_at(store, data_dir, gate, busy, Instant::now())
            .await;
    }

    pub(crate) async fn tick_at(
        &mut self,
        store: &storage::LocalStore,
        data_dir: &std::path::Path,
        gate: &mut detect::game_running::GameProcessGate,
        busy: CompactBusy,
        now: Instant,
    ) {
        if store.reap_compact_task() && self.last_outcome_failed.swap(false, Ordering::AcqRel) {
            self.retry_after = Some(now + RETRY_BACKOFF);
        }
        if store.compact_task_running() {
            if busy.blocks_compact() || !gate.confirmed_stopped().await {
                store.compact_abort().store(true, Ordering::Release);
            }
            return;
        }
        if busy.blocks_compact() {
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
        if !gate.confirmed_stopped().await {
            return;
        }
        if !storage::idle_vacuum::idle_compact_due(
            data_dir,
            storage::idle_vacuum::GameIdle::Stopped,
        ) {
            return;
        }
        let abort = store.compact_abort();
        abort.store(false, Ordering::Release);
        let store_task = store.clone();
        let data_dir = data_dir.to_path_buf();
        let failed = self.last_outcome_failed.clone();
        tracing::info!(
            target: "scuffed_stat_tracker",
            "auto-vacuum: Overwatch is not running and the store is due: compacting"
        );
        let handle = tokio::spawn(async move {
            match storage::idle_vacuum::compact_open_store(&store_task, &abort, || async {}).await {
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
            restart_if_store_lost(
                &store_task,
                stat_tracker::replace::shutdown_requested(),
                || restart_tracker(&data_dir),
            );
        });
        store.set_compact_task(handle);
    }
}

/// Call `restart` when the compact that just ended left no open store: every
/// read and write waits from then on. Not while the tracker is stopping.
pub(crate) fn restart_if_store_lost(
    store: &storage::LocalStore,
    stopping: bool,
    restart: impl FnOnce(),
) {
    if store.swap_in_progress() && !stopping {
        tracing::error!(
            target: "scuffed_stat_tracker",
            "the stored games could not be opened again after the clean-up; restarting the tracker"
        );
        restart();
    }
}

/// Start the tracker on disk again, from the task that lost the store: the
/// daemon loop may be waiting on it. The saved open game is picked up as
/// after an update. Returns never.
fn restart_tracker(data_dir: &std::path::Path) {
    let path = stat_tracker::replace::replaced_binary_path()
        .map_or_else(std::env::current_exe, Ok)
        .unwrap_or_default();
    if let Err(e) = restart_after_close(data_dir, &path) {
        tracing::error!(target: "scuffed_stat_tracker", error = %e, "the tracker could not restart");
    }
    std::process::exit(1);
}
