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
    pending_acks: Mutex<Vec<PathBuf>>,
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
            pending_acks: Mutex::new(Vec::new()),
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

    /// Remember a GUI command file until the snapshot that includes it lands.
    pub(crate) fn defer_ack(&self, path: PathBuf) {
        self.pending_acks
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(path);
    }

    pub(crate) fn ack_pending(&self, path: &Path) -> bool {
        self.pending_acks
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|p| p == path)
    }

    fn take_acks(&self) -> Vec<PathBuf> {
        std::mem::take(&mut *self.pending_acks.lock().unwrap_or_else(|e| e.into_inner()))
    }

    fn restore_acks(&self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        self.pending_acks
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .extend(paths);
    }

    fn drop_acks(paths: Vec<PathBuf>) {
        for path in paths {
            stat_tracker::storage::remove_command_file(&path);
        }
    }

    /// Record that startup already wrote the file, so a later mark with an
    /// unchanged store can skip.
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
        if Self::store_blocked(store) {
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
        if Self::store_blocked(store) {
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

        if Self::store_blocked(store) {
            self.lock_policy().write_failed();
            self.idle.notify_waiters();
            return false;
        }

        let rev = store.rev();
        let unchanged = self
            .last_rev
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some_and(|last| last == rev);
        if unchanged {
            self.lock_policy().wrote(self.now(), generation);
            Self::drop_acks(self.take_acks());
            self.idle.notify_waiters();
            self.notify.notify_waiters();
            return false;
        }

        let started = Instant::now();
        let acks = self.take_acks();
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
                Self::drop_acks(acks);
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
                self.restore_acks(acks);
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

    /// Shutdown: write a dirty snapshot whatever the GUI or the debounce.
    pub(crate) async fn flush_dirty(&self) {
        self.wait_idle().await;
        if let Some(store) = self.store()
            && Self::store_blocked(&store)
        {
            return;
        }
        self.force.store(true, Ordering::Release);
        self.notify.notify_waiters();
        let _ = self.write_if_due(true).await;
        self.force.store(false, Ordering::Release);
        self.wait_idle().await;
        // A mark during the flush still needs to land at shutdown.
        if self.dirty() {
            let _ = self.write_if_due(true).await;
        }
    }

    async fn run_loop(self: Arc<Self>) {
        loop {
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
            match wait {
                Some(Duration::ZERO) => {
                    tokio::select! {
                        _ = self.notify.notified() => {}
                        _ = tokio::time::sleep(Duration::from_millis(50)) => {}
                    }
                }
                Some(delay) => {
                    tokio::select! {
                        _ = self.notify.notified() => {}
                        _ = tokio::time::sleep(delay) => {}
                    }
                }
                None => {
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
    LIVE.flush_dirty().await;
}

pub(crate) fn defer_ack(path: PathBuf) {
    LIVE.defer_ack(path);
}

pub(crate) fn ack_pending(path: &Path) -> bool {
    LIVE.ack_pending(path)
}

/// Drop a command file now, or keep it until the snapshot write lands.
pub(crate) fn ack_applied_command(path: PathBuf) {
    if started() {
        defer_ack(path);
    } else {
        stat_tracker::storage::remove_command_file(&path);
    }
}

/// Queued GUI commands that are not already applied and waiting on a write.
pub(crate) fn queued_commands(
    data_dir: &Path,
) -> Vec<(PathBuf, stat_tracker::storage::StoreCommand)> {
    stat_tracker::storage::read_commands(data_dir)
        .into_iter()
        .filter(|(path, _)| !ack_pending(path))
        .collect()
}

pub(crate) fn started() -> bool {
    LIVE.started.load(Ordering::Acquire)
}

pub(crate) fn note_startup_write(store: &stat_tracker::storage::LocalStore) {
    LIVE.note_startup_write(store);
}
