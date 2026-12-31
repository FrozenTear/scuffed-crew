//! One background writer for `live_snapshot.json`.
//!
//! Callers on the event loop, the capture task and the board hero thread
//! only mark the snapshot dirty. This task is the only rewrite. Marks that
//! land during a rewrite become one follow-up, after [`super::snapshot_policy::DEBOUNCE`]
//! from the end of the last rewrite. A rewrite is skipped when the store
//! revision has not moved since the last successful write. The writer
//! stays off the store while a vacuum swap is in progress, and it does
//! not start a rewrite while idle compact is running.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::Notify;

use super::snapshot_policy::SnapshotPolicy;

/// Shared writer state. Production uses [`LIVE`]. Tests build their own.
pub(crate) struct SnapshotWriter {
    policy: Mutex<SnapshotPolicy>,
    last_rev: Mutex<Option<u64>>,
    notify: Notify,
    idle: Notify,
    started: AtomicBool,
    force: AtomicBool,
    failing: AtomicBool,
    writes: AtomicU64,
    store: Mutex<Option<stat_tracker::storage::LocalStore>>,
    data_dir: Mutex<PathBuf>,
    gui: Mutex<GuiFn>,
    write_lock: tokio::sync::Mutex<()>,
    retry_after: Mutex<Option<Instant>>,
    #[cfg(test)]
    hold: Mutex<Option<Arc<Notify>>>,
    #[cfg(test)]
    clock: Mutex<Option<Instant>>,
}

type GuiFn = Arc<dyn Fn() -> bool + Send + Sync>;

impl SnapshotWriter {
    pub(crate) fn new() -> Self {
        Self {
            policy: Mutex::new(SnapshotPolicy::new()),
            last_rev: Mutex::new(None),
            notify: Notify::new(),
            idle: Notify::new(),
            started: AtomicBool::new(false),
            force: AtomicBool::new(false),
            failing: AtomicBool::new(false),
            writes: AtomicU64::new(0),
            store: Mutex::new(None),
            data_dir: Mutex::new(PathBuf::new()),
            gui: Mutex::new(Arc::new(|| false)),
            write_lock: tokio::sync::Mutex::new(()),
            retry_after: Mutex::new(None),
            #[cfg(test)]
            hold: Mutex::new(None),
            #[cfg(test)]
            clock: Mutex::new(None),
        }
    }

    fn now(&self) -> Instant {
        #[cfg(test)]
        if let Some(now) = *self.clock.lock().unwrap_or_else(|e| e.into_inner()) {
            return now;
        }
        Instant::now()
    }

    fn gui_present(&self) -> bool {
        (self.gui.lock().unwrap_or_else(|e| e.into_inner()))()
    }

    fn lock_policy(&self) -> std::sync::MutexGuard<'_, SnapshotPolicy> {
        self.policy.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn mark(&self, owed: bool) {
        self.lock_policy().mark(self.now(), owed);
        self.notify.notify_waiters();
    }

    pub(crate) fn dirty(&self) -> bool {
        self.lock_policy().dirty()
    }

    #[cfg(test)]
    pub(crate) fn writing(&self) -> bool {
        self.lock_policy().writing()
    }

    #[cfg(test)]
    pub(crate) fn writes(&self) -> u64 {
        self.writes.load(Ordering::Acquire)
    }

    /// Record that startup already wrote the file, so a later mark with an
    /// unchanged store can skip. Call only after a successful export.
    pub(crate) fn note_startup_write(&self, store: &stat_tracker::storage::LocalStore) {
        *self.last_rev.lock().unwrap_or_else(|e| e.into_inner()) = Some(store.rev());
        let generation = self.lock_policy().generation();
        self.lock_policy().wrote(self.now(), generation);
    }

    pub(crate) fn bind(
        &self,
        store: stat_tracker::storage::LocalStore,
        data_dir: PathBuf,
        gui: GuiFn,
    ) {
        *self.store.lock().unwrap_or_else(|e| e.into_inner()) = Some(store);
        *self.data_dir.lock().unwrap_or_else(|e| e.into_inner()) = data_dir;
        *self.gui.lock().unwrap_or_else(|e| e.into_inner()) = gui;
    }

    fn store(&self) -> Option<stat_tracker::storage::LocalStore> {
        self.store.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn data_dir(&self) -> PathBuf {
        self.data_dir
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn store_blocked(store: &stat_tracker::storage::LocalStore) -> bool {
        store.swap_in_progress() || store.compact_task_running()
    }

    fn write_blocked(store: &stat_tracker::storage::LocalStore, shutdown: bool) -> bool {
        if shutdown {
            store.swap_in_progress()
        } else {
            Self::store_blocked(store)
        }
    }

    /// Write if the policy says so. Returns whether a rewrite ran.
    pub(crate) async fn write_if_due(&self, force: bool) -> bool {
        let Some(store) = self.store() else {
            return false;
        };
        let data_dir = self.data_dir();
        self.write_if_due_on(&store, &data_dir, force).await
    }

    pub(crate) async fn write_if_due_on(
        &self,
        store: &stat_tracker::storage::LocalStore,
        data_dir: &Path,
        force: bool,
    ) -> bool {
        self.write_snapshot(store, data_dir, force, false).await
    }

    async fn write_snapshot(
        &self,
        store: &stat_tracker::storage::LocalStore,
        data_dir: &Path,
        force: bool,
        shutdown: bool,
    ) -> bool {
        if Self::write_blocked(store, shutdown) {
            return false;
        }
        if !force
            && self
                .retry_after
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_some_and(|until| self.now() < until)
        {
            return false;
        }
        let _one = self.write_lock.lock().await;
        if Self::write_blocked(store, shutdown) {
            return false;
        }
        let generation = {
            let mut policy = self.lock_policy();
            let due = if force {
                policy.dirty() && !policy.writing()
            } else {
                policy.due(self.now(), self.gui_present())
            };
            if !due {
                return false;
            }
            policy.begin_write();
            policy.generation()
        };

        #[cfg(test)]
        {
            let hold = self.hold.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if let Some(hold) = hold {
                hold.notified().await;
            }
        }

        if Self::write_blocked(store, shutdown) {
            self.lock_policy().write_failed();
            self.idle.notify_waiters();
            return false;
        }

        let rev = store.rev();
        let file_present = data_dir.join("live_snapshot.json").exists();
        let unchanged = file_present
            && self
                .last_rev
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_some_and(|last| last == rev)
            && !store.snapshot_full_rebuild_due();
        if unchanged {
            self.lock_policy().wrote(self.now(), generation);
            self.idle.notify_waiters();
            self.notify.notify_waiters();
            return false;
        }

        let started = Instant::now();
        match store.export_snapshot(data_dir).await {
            Ok(()) => {
                // Record the revision the rewrite started from. A store
                // write that landed during the export leaves rev ahead, so
                // the follow-up is not skipped as unchanged.
                *self.last_rev.lock().unwrap_or_else(|e| e.into_inner()) = Some(rev);
                *self.retry_after.lock().unwrap_or_else(|e| e.into_inner()) = None;
                if store.rev() != rev {
                    self.lock_policy().mark(self.now(), false);
                }
                self.lock_policy().wrote(self.now(), generation);
                self.writes.fetch_add(1, Ordering::AcqRel);
                let ms = started.elapsed().as_millis() as u64;
                if ms > SLOW_SNAPSHOT_WRITE_MS {
                    tracing::info!(target: "scuffed_stat_tracker", ms, "live snapshot written (slow)");
                } else {
                    tracing::debug!(target: "scuffed_stat_tracker", ms, "live snapshot written");
                }
                if self.failing.swap(false, Ordering::Relaxed) {
                    tracing::info!(target: "scuffed_stat_tracker", "live snapshot writes work again");
                }
                self.idle.notify_waiters();
                self.notify.notify_waiters();
                true
            }
            Err(e) => {
                self.lock_policy().write_failed();
                *self.retry_after.lock().unwrap_or_else(|e| e.into_inner()) =
                    Some(self.now() + Duration::from_secs(1));
                if !self.failing.swap(true, Ordering::Relaxed) {
                    tracing::warn!(target: "scuffed_stat_tracker", error = %e, "live snapshot write failed");
                } else {
                    tracing::debug!(target: "scuffed_stat_tracker", error = %e, "live snapshot write failed again");
                }
                self.idle.notify_waiters();
                self.notify.notify_waiters();
                false
            }
        }
    }

    /// Wait until no rewrite is running.
    pub(crate) async fn wait_idle(&self) {
        loop {
            let notified = self.idle.notified();
            if !self.lock_policy().writing() {
                return;
            }
            notified.await;
        }
    }

    /// After a GUI command batch: wait out any rewrite that started before
    /// the batch, then write now, skipping the debounce. A failed write
    /// stays dirty for retry.
    pub(crate) async fn write_after_commands(&self) {
        self.mark(false);
        self.wait_idle().await;
        let _ = self.write_if_due(true).await;
        if self.dirty() {
            // The forced write did not land. Leave the mark for a retry.
            self.notify.notify_waiters();
        }
    }

    /// Shutdown: write a dirty snapshot whatever the GUI or the debounce.
    /// Skip only while a vacuum swap has the live engine closed. An aborted
    /// compact that is still copying is waited out within `budget`. The
    /// shutdown write is a full rebuild.
    pub(crate) async fn flush_dirty(&self, budget: Duration) {
        if let Some(store) = self.store() {
            store.force_snapshot_full_rebuild();
        }
        self.mark(false);
        self.wait_idle().await;
        if let Some(store) = self.store() {
            if store.compact_task_running() {
                store.wait_idle_compact(budget).await;
            }
            if store.swap_in_progress() {
                return;
            }
        }
        self.force.store(true, Ordering::Release);
        self.notify.notify_waiters();
        let _ = self.write_if_due_for_shutdown(true).await;
        self.force.store(false, Ordering::Release);
        self.wait_idle().await;
        // A mark during the flush still needs to land at shutdown.
        if self.dirty() {
            let _ = self.write_if_due_for_shutdown(true).await;
        }
    }

    /// Like [`Self::write_if_due`], but a compact that is not swapping does
    /// not block the shutdown write.
    async fn write_if_due_for_shutdown(&self, force: bool) -> bool {
        let Some(store) = self.store() else {
            return false;
        };
        if store.swap_in_progress() {
            return false;
        }
        let data_dir = self.data_dir();
        self.write_snapshot(&store, &data_dir, force, true).await
    }

    async fn run_loop(self: Arc<Self>) {
        loop {
            if self.gui_present()
                && self
                    .store()
                    .is_some_and(|store| store.snapshot_full_rebuild_due())
            {
                self.mark(false);
            }
            let force = self.force.load(Ordering::Acquire);
            let wrote = self.write_if_due(force).await;
            if wrote {
                continue;
            }
            let wait = {
                let policy = self.lock_policy();
                if policy.writing() {
                    None
                } else {
                    policy.wait_for(self.now(), self.gui_present())
                }
            };
            let blocked = self
                .store()
                .is_some_and(|store| Self::store_blocked(&store) && self.dirty());
            if blocked {
                tokio::select! {
                    _ = self.notify.notified() => {}
                    _ = tokio::time::sleep(Duration::from_millis(50)) => {}
                }
                continue;
            }
            let retry = *self.retry_after.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(until) = retry
                && self.now() < until
            {
                let delay = until.duration_since(self.now());
                tokio::select! {
                    _ = self.notify.notified() => {}
                    _ = tokio::time::sleep(delay) => {}
                }
                continue;
            }
            let full_wait = if self.gui_present() {
                Some(stat_tracker::storage::FULL_SNAPSHOT_REBUILD_AFTER)
            } else {
                None
            };
            match (wait, full_wait) {
                (Some(Duration::ZERO), _) => {
                    tokio::select! {
                        _ = self.notify.notified() => {}
                        _ = tokio::time::sleep(Duration::from_millis(50)) => {}
                    }
                }
                (Some(delay), Some(full)) => {
                    tokio::select! {
                        _ = self.notify.notified() => {}
                        _ = tokio::time::sleep(delay.min(full)) => {}
                    }
                }
                (Some(delay), None) => {
                    tokio::select! {
                        _ = self.notify.notified() => {}
                        _ = tokio::time::sleep(delay) => {}
                    }
                }
                (None, Some(full)) => {
                    tokio::select! {
                        _ = self.notify.notified() => {}
                        _ = tokio::time::sleep(full) => {}
                    }
                }
                (None, None) => {
                    self.notify.notified().await;
                }
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn hold_writes(&self) -> Arc<Notify> {
        let notify = Arc::new(Notify::new());
        *self.hold.lock().unwrap_or_else(|e| e.into_inner()) = Some(notify.clone());
        notify
    }

    #[cfg(test)]
    pub(crate) fn release_writes(&self) {
        *self.hold.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    #[cfg(test)]
    pub(crate) fn set_clock(&self, now: Instant) {
        *self.clock.lock().unwrap_or_else(|e| e.into_inner()) = Some(now);
    }
}

/// A snapshot write slower than this is logged at info.
const SLOW_SNAPSHOT_WRITE_MS: u64 = 1000;

/// Process-wide writer used by the daemon.
pub(crate) static LIVE: std::sync::LazyLock<Arc<SnapshotWriter>> =
    std::sync::LazyLock::new(|| Arc::new(SnapshotWriter::new()));

/// Start the background writer. Safe to call once per process.
pub(crate) fn start(store: stat_tracker::storage::LocalStore, data_dir: PathBuf) {
    let writer = Arc::clone(&LIVE);
    let gui_dir = data_dir.clone();
    writer.bind(
        store,
        data_dir,
        Arc::new(move || super::gui_presence::gui_present(&gui_dir)),
    );
    if writer
        .started
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
    {
        tokio::spawn(writer.run_loop());
    }
}

pub(crate) fn mark(owed: bool) {
    LIVE.mark(owed);
}

pub(crate) fn wake() {
    LIVE.notify.notify_waiters();
}

pub(crate) async fn flush_if_dirty() {
    let budget = stat_tracker::replace::shutdown_time_left();
    LIVE.flush_dirty(budget).await;
}

/// GUI commands only: write the snapshot now, after the batch, skipping
/// the debounce. An export that started before the batch does not count.
/// When the writer is not running, mark dirty the way a capture does.
pub(crate) async fn after_gui_commands(
    store: &stat_tracker::storage::LocalStore,
    data_dir: &std::path::Path,
) {
    if started() {
        LIVE.write_after_commands().await;
    } else {
        crate::refresh_snapshot(store, data_dir).await;
    }
}

pub(crate) fn started() -> bool {
    LIVE.started.load(Ordering::Acquire)
}

pub(crate) fn note_startup_write(store: &stat_tracker::storage::LocalStore) {
    LIVE.note_startup_write(store);
}
