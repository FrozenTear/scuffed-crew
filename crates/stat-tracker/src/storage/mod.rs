use std::path::{Path, PathBuf};
use std::sync::Arc;

mod bans_picks;
mod commands;
mod edits;
mod enemy_heroes;
mod export;
mod files;
pub mod idle_vacuum;
pub mod maintain;
mod match_times;
#[cfg(target_os = "linux")]
mod mouse;
#[cfg(not(target_os = "linux"))]
mod mouse {
    use std::path::Path;
    #[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
    pub struct MouseStatus {
        pub state: String,
        pub device: Option<String>,
        pub message: Option<String>,
    }
    pub const SUMMARIES_DIR: &str = "mouse-summaries";
    pub const STATUS_FILE: &str = "mouse_status.json";
    pub fn save_mouse_summary<T: serde::Serialize>(
        _data_dir: &Path,
        _session_id: &str,
        _summary: &T,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        Ok(())
    }
    pub fn load_mouse_summary<T: serde::de::DeserializeOwned>(
        _data_dir: &Path,
        _session_id: &str,
    ) -> Option<T> {
        None
    }
    pub fn list_mouse_summary_ids(_data_dir: &Path) -> Vec<String> {
        Vec::new()
    }
    pub fn mouse_summaries_dir_mtime(_data_dir: &Path) -> Option<std::time::SystemTime> {
        None
    }
    pub fn delete_mouse_summary(_data_dir: &Path, _session_id: &str) {}
    pub fn clear_mouse_summaries(_data_dir: &Path) {}
    pub fn save_mouse_status(_data_dir: &Path, _status: &MouseStatus) {}
    pub fn load_mouse_status(_data_dir: &Path) -> Option<MouseStatus> {
        None
    }
    pub fn clear_mouse_status(_data_dir: &Path) {}
    impl MouseStatus {
        pub fn off() -> Self {
            Self {
                state: "off".into(),
                device: None,
                message: None,
            }
        }
    }
}
mod migrate;
mod migrate_timeline;
mod queue_title;
mod rank_update;
mod raw_copy;
mod rows;
mod rules;
mod snapshot_cache;
mod snapshot_dirty;
mod teammate_heroes;
#[cfg(test)]
mod tests_vacuum_faults;
mod timeline;
mod tombstones;
mod unreadable;
mod upload_newest;
mod upload_queue;
mod write;

use serde::{Deserialize, Serialize};
use surrealdb::Surreal;
use surrealdb::engine::local::SurrealKv;
use surrealdb_types::Datetime as SurrealDatetime;
use surrealdb_types::SurrealValue;

pub use crate::model::{
    HeroSegment, PersonalMatch, SEGMENT_CLEAR, SEGMENT_CONFIRM, SEGMENT_DISMISS, SegmentResolution,
    primary_hero_role,
};

pub use commands::{StoreCommand, queue_command, read_commands, remove_command_file};
pub use files::{
    Snapshot, SnapshotReadError, clear_match_log, force_clear_data_dir, read_snapshot,
};
pub use rules::{
    MatchEdit, apply_segment_action, collect_segment_resolutions, derive_hero_segments,
    latest_per_game, majority_hero, majority_map, resolve_upload_account,
};
pub use snapshot_cache::{FULL_REBUILD_AFTER as FULL_SNAPSHOT_REBUILD_AFTER, SnapshotBuild};

pub use migrate_timeline::{
    PRE_TIMELINE_BACKUP_PREFIX, TimelineBackup, prepare_timeline_migration,
    remove_pre_timeline_backups,
};
pub use mouse::{
    MouseStatus, STATUS_FILE as MOUSE_STATUS_FILE, SUMMARIES_DIR as MOUSE_SUMMARIES_DIR,
    clear_mouse_status, clear_mouse_summaries, delete_mouse_summary, list_mouse_summary_ids,
    load_mouse_status, load_mouse_summary, mouse_summaries_dir_mtime, save_mouse_status,
    save_mouse_summary,
};
pub use upload_newest::UploadGame;
pub use upload_queue::{SyncClaim, UPLOAD_REJECTED_BY_SERVER, format_upload_rejection};

use files::{drop_game_from_match_log, snapshot_path};
pub(crate) use rules::apply_match_edit;
use rules::{name_recognizer_absent, outcome_is_decided};

/// A command the store will never apply, such as one keyed by an empty
/// session id. The daemon drops its file instead of retrying it forever.
#[derive(Debug)]
pub struct Refused(pub String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

/// Writers that key a game by session id must not run with an empty id.
/// Imported games all share the empty value, so `WHERE session_id = $sid`
/// would change every one of them at once.
pub(super) fn require_session_id(
    session_id: &str,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    if session_id.is_empty() {
        return Err(Box::new(Refused(
            "refused: the session id is empty, and it would match every imported game".into(),
        )));
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct MatchSession {
    pub session_id: String,
    pub hero: String,
    pub map_name: String,
    pub role: String,
    pub started_at: SurrealDatetime,
    pub last_capture_at: SurrealDatetime,
    pub capture_count: u32,
    pub final_outcome: String,
    /// Read behind [`Self::final_outcome`]. `None` on sessions stored before
    /// the field existed; those still load with the outcome they have.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[surreal(default)]
    pub outcome_source: Option<String>,
}

/// Open SurrealKV handle plus the directory flock taken before it.
pub(super) struct Engine {
    db: Surreal<surrealdb::engine::local::Db>,
    writer_lock: Arc<StoreDirLock>,
}

/// Read guard that lets store methods keep writing `self.db().await.query`.
pub(super) struct DbGuard<'a> {
    guard: tokio::sync::RwLockReadGuard<'a, Option<Engine>>,
}

impl std::ops::Deref for DbGuard<'_> {
    type Target = Surreal<surrealdb::engine::local::Db>;
    fn deref(&self) -> &Self::Target {
        &self
            .guard
            .as_ref()
            .expect("local store engine is closed")
            .db
    }
}

#[derive(Clone)]
pub struct LocalStore {
    /// Shared so idle vacuum can close, swap, and reopen while clones live.
    engine: Arc<tokio::sync::RwLock<Option<Engine>>>,
    /// Copy of the current directory lock for [`Self::hold_writer_lock_until_exit`].
    writer_lock: Arc<std::sync::Mutex<Arc<StoreDirLock>>>,
    /// Home of the files beside the store (mouse summaries, an old
    /// `matches.jsonl`) that a delete must clean up too.
    data_dir: PathBuf,
    /// Sessions [`LocalStore::delete_session`] removed in this process. A
    /// Tab capture still in flight for one of them must not bring it back.
    /// Not the `deleted_session` table: a pending tombstone there can also
    /// name a game that stays local. A capture cannot outlive its process,
    /// so this does not need to survive a restart.
    deleted_here: Arc<std::sync::Mutex<std::collections::HashSet<String>>>,
    /// The store holds one hero timeline per game (`hero_timeline`, marker
    /// `store_meta:schema`), so new rows are written without their own copy.
    /// Read at open; set by [`LocalStore::migrate_timeline_if_needed`].
    timeline_migrated: Arc<std::sync::atomic::AtomicBool>,
    /// Held by a new row and by a member's edit, from reading the game's rows
    /// to writing them: an edit in between would miss the new row.
    edit_lock: Arc<tokio::sync::Mutex<()>>,
    /// Stored-data revision ([`LocalStore::rev`]): moves on every write.
    rev: Arc<std::sync::atomic::AtomicU64>,
    /// Sessions changed since the last snapshot export, or Full.
    snapshot_dirty: Arc<snapshot_dirty::SnapshotDirty>,
    /// Rows the last read of them had to skip (`unreadable.rs`).
    skipped_rows: Arc<std::sync::Mutex<unreadable::SkippedRows>>,
    /// Games whose upload waits because of a skipped row.
    held_uploads: Arc<std::sync::Mutex<std::collections::BTreeSet<String>>>,
    /// Last compact snapshot, never persisted.
    snapshot_cache: Arc<snapshot_cache::SnapshotCache>,
    /// Writes that have started and not yet finished. A swap waits until
    /// this is zero while holding the engine write lock.
    writes_in_progress: Arc<std::sync::atomic::AtomicU32>,
    /// Exclusive lock on `stats.owner`, taken before recovery so only the
    /// store owner may repair an interrupted swap. Held for the store's life.
    #[allow(dead_code)]
    owner_lock: Arc<StoreDirLock>,
    /// Set by [`Self::hold_writer_lock_until_exit`]; a swap then leaks a dup
    /// of the new directory lock too.
    hold_lock_until_exit: Arc<std::sync::atomic::AtomicBool>,
    /// Abort flag for an idle compact started by the daemon.
    compact_abort: Arc<std::sync::atomic::AtomicBool>,
    /// Join handle of that compact, owned by this store.
    compact_task: Arc<std::sync::Mutex<Option<tokio::task::JoinHandle<()>>>>,
    /// Set while a swap has closed the live engine and not yet reopened. It
    /// stays set when no store opens again ([`Self::swap_in_progress`]).
    swap_in_progress: Arc<std::sync::atomic::AtomicBool>,
    /// Test hold: a swap waits here after the live engine is closed. Not
    /// `cfg(test)`: the daemon's own tests use it through the built library.
    swap_hold: Arc<std::sync::Mutex<Option<Arc<tokio::sync::Notify>>>>,
    /// Test hold: a writer waits here after it marks dirty, before it commits.
    #[cfg(test)]
    write_hold: Arc<std::sync::Mutex<Option<Arc<tokio::sync::Notify>>>>,
    /// Test hold: an export waits here after it reads, before it clears dirty.
    #[cfg(test)]
    export_clear_hold: Arc<std::sync::Mutex<Option<Arc<tokio::sync::Notify>>>>,
    /// Test count of reads of whole rows ([`LocalStore::hydrate_rows`]).
    #[cfg(test)]
    row_reads: Arc<std::sync::atomic::AtomicUsize>,
}

/// Stable lock file: unlike `stats.surrealkv`, this path is never renamed.
pub const STORE_OWNER_LOCK: &str = "stats.owner";

/// Advisory exclusive lock on the store directory inode.
///
/// SurrealKV is single-writer. The pid file is not a lock. `flock` does not
/// block creating files inside the directory; it only conflicts with another
/// `flock` on this inode, which is what a second `LocalStore::open` takes.
pub(super) struct StoreDirLock(std::fs::File);

/// `LocalStore::open` refused because another process (or an earlier open in
/// this one) still holds the store-directory flock.
#[derive(Debug)]
pub struct StoreBusy {
    path: PathBuf,
}

impl std::fmt::Display for StoreBusy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "stat store is already open in another process ({})",
            self.path.display()
        )
    }
}

impl std::error::Error for StoreBusy {}

pub fn is_store_busy(err: &(dyn std::error::Error + Send + Sync + 'static)) -> bool {
    err.is::<StoreBusy>()
}

pub(super) fn lock_owner_file(
    data_dir: &Path,
) -> Result<StoreDirLock, Box<dyn std::error::Error + Send + Sync>> {
    std::fs::create_dir_all(data_dir)?;
    let path = data_dir.join(STORE_OWNER_LOCK);
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&path)?;
    crate::fs_mode::tighten_private_file(&path);
    match file.try_lock() {
        Ok(()) => Ok(StoreDirLock(file)),
        Err(std::fs::TryLockError::WouldBlock) => Err(StoreBusy {
            path: data_dir.join("stats.surrealkv"),
        }
        .into()),
        Err(std::fs::TryLockError::Error(err)) => Err(err.into()),
    }
}

pub(super) fn lock_store_dir(
    db_path: &Path,
) -> Result<StoreDirLock, Box<dyn std::error::Error + Send + Sync>> {
    let file = std::fs::File::open(db_path)?;
    match file.try_lock() {
        Ok(()) => Ok(StoreDirLock(file)),
        Err(std::fs::TryLockError::WouldBlock) => {
            tracing::warn!(
                path = %db_path.display(),
                "stat store is already open in another process"
            );
            Err(StoreBusy {
                path: db_path.to_path_buf(),
            }
            .into())
        }
        Err(std::fs::TryLockError::Error(err)) => Err(err.into()),
    }
}

/// This build's version, as `--version` prints it.
const TRACKER_VERSION: &str = match option_env!("SST_RELEASE_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

/// The store schema, run on every open. Idempotent (`IF NOT EXISTS`).
const STORE_SCHEMA: &str = "
            DEFINE TABLE IF NOT EXISTS personal_match SCHEMALESS;
            DEFINE INDEX IF NOT EXISTS idx_synced ON personal_match FIELDS synced;
            DEFINE INDEX IF NOT EXISTS idx_played_at ON personal_match FIELDS played_at;
            DEFINE INDEX IF NOT EXISTS idx_session_id ON personal_match FIELDS session_id;
            DEFINE TABLE IF NOT EXISTS match_session SCHEMALESS;
            DEFINE INDEX IF NOT EXISTS idx_session_id ON match_session FIELDS session_id;
            DEFINE INDEX IF NOT EXISTS idx_last_capture ON match_session FIELDS last_capture_at;
            DEFINE TABLE IF NOT EXISTS deleted_session SCHEMALESS;
            DEFINE INDEX IF NOT EXISTS idx_deleted_sid ON deleted_session FIELDS session_id;
            DEFINE FIELD IF NOT EXISTS recognizer ON personal_match TYPE string DEFAULT 'ocr-v1';
            DEFINE FIELD IF NOT EXISTS suspect_fields ON personal_match TYPE array<string> DEFAULT [];
            DEFINE FIELD IF NOT EXISTS name_recognizer ON personal_match TYPE option<string>;
            DEFINE FIELD IF NOT EXISTS bans_picks ON personal_match TYPE option<string>;
            DEFINE FIELD IF NOT EXISTS outcome_source ON personal_match TYPE option<string>;
            DEFINE FIELD IF NOT EXISTS outcome_source ON match_session TYPE option<string>;
            DEFINE FIELD IF NOT EXISTS account ON personal_match TYPE option<string>;
            DEFINE TABLE IF NOT EXISTS hero_timeline SCHEMALESS;
            DEFINE INDEX IF NOT EXISTS idx_timeline_session ON hero_timeline FIELDS session_id UNIQUE;
            DEFINE TABLE IF NOT EXISTS store_meta SCHEMALESS;
";

/// Run a schema query and fail on the first statement error. Without
/// `.check()` a failing statement only sits in the response, so a schema
/// error went unnoticed and the store opened half defined.
async fn apply_store_schema(
    db: &Surreal<surrealdb::engine::local::Db>,
    schema: &str,
) -> Result<(), surrealdb::Error> {
    db.query(schema).await?.check()?;
    Ok(())
}

/// Stack size for any thread that runs the embedded SurrealDB engine: 10 MiB.
/// SurrealDB 4.x recurses on the native stack (it dropped `reblessive`), and
/// its docs ask embedding programs for `thread_stack_size(10 * 1024 * 1024)`.
/// The daemon's runtime, the `dumpdb` example and the GUI's store jobs use
/// it; tests get the same size from `RUST_MIN_STACK` in `.cargo/config.toml`.
pub const ENGINE_STACK_SIZE: usize = 10 * 1024 * 1024;

impl LocalStore {
    pub async fn open(data_dir: &Path) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        Self::open_inner(data_dir, true).await
    }

    /// [`Self::open`]; `pack_keys` false skips the pack-key pass (a quick
    /// look at the migration marker before the daemon's real open).
    async fn open_inner(
        data_dir: &Path,
        pack_keys: bool,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        // Only the owner may recover or clean vacuum leftovers. The owner
        // lock is on a path the swap never renames.
        let owner_lock = Arc::new(lock_owner_file(data_dir)?);
        Self::open_with_owner(data_dir, pack_keys, owner_lock).await
    }

    /// Open while the caller already holds the owner lock (manual vacuum).
    pub(super) async fn open_with_owner(
        data_dir: &Path,
        pack_keys: bool,
        owner_lock: Arc<StoreDirLock>,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        idle_vacuum::recover_interrupted_swap(data_dir)?;
        if data_dir.join(idle_vacuum::SWAP_MARKER_FILE).exists()
            && !data_dir.join("stats.surrealkv").exists()
        {
            return Err(
                "vacuum swap marker is present but the live store is missing; not creating an empty store"
                    .into(),
            );
        }
        let engine = open_engine(data_dir).await?;
        let db_path = data_dir.join("stats.surrealkv");
        tracing::info!(path = %db_path.display(), "local store opened");
        let writer_lock = engine.writer_lock.clone();
        let store = Self {
            engine: Arc::new(tokio::sync::RwLock::new(Some(engine))),
            writer_lock: Arc::new(std::sync::Mutex::new(writer_lock)),
            data_dir: data_dir.to_path_buf(),
            deleted_here: Arc::default(),
            timeline_migrated: Arc::default(),
            edit_lock: Arc::default(),
            rev: Arc::new(std::sync::atomic::AtomicU64::new(start_rev())),
            snapshot_dirty: Arc::new(snapshot_dirty::SnapshotDirty::new()),
            skipped_rows: Arc::default(),
            held_uploads: Arc::default(),
            snapshot_cache: Arc::new(snapshot_cache::SnapshotCache::new()),
            writes_in_progress: Arc::new(std::sync::atomic::AtomicU32::new(0)),
            owner_lock,
            hold_lock_until_exit: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            compact_abort: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            compact_task: Arc::new(std::sync::Mutex::new(None)),
            swap_in_progress: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            swap_hold: Arc::new(std::sync::Mutex::new(None)),
            #[cfg(test)]
            write_hold: Arc::new(std::sync::Mutex::new(None)),
            #[cfg(test)]
            export_clear_hold: Arc::new(std::sync::Mutex::new(None)),
            #[cfg(test)]
            row_reads: Arc::default(),
        };
        // Read only: `open` never migrates (vacuum, the GUI's clear and the
        // tools open stores too). The daemon calls migrate_timeline_if_needed.
        let migrated = store.timeline_marker().await?;
        store
            .timeline_migrated
            .store(migrated, std::sync::atomic::Ordering::Relaxed);
        if pack_keys {
            // First: the rows it renames must take an UPDATE.
            store.fill_row_defaults().await;
            store
                .migrate_pack_key_heroes_once_per_version(TRACKER_VERSION)
                .await?;
        }
        Ok(store)
    }

    /// The stored-data revision: starts at the open time in unix ms (a new
    /// process never repeats one) and moves when a method that writes starts
    /// and again when it returns ([`RevGuard`]), on every path. A reader that
    /// caches by revision and raced a write cached it under the first bump;
    /// the second bump, after the write, makes it read again.
    pub fn rev(&self) -> u64 {
        self.rev.load(std::sync::atomic::Ordering::Acquire)
    }

    pub(super) fn writes_in_progress(&self) -> u32 {
        self.writes_in_progress
            .load(std::sync::atomic::Ordering::Acquire)
    }

    /// Keep the store-directory flock until this process exits.
    ///
    /// Dropping [`LocalStore`] closes its fd before SurrealKV's detached
    /// memtable flush finishes. `File::try_clone` is a `CLOEXEC` dup: it stays
    /// open across that window and is not inherited across `exec`. The daemon
    /// calls this once after the store that must outlive shutdown is open.
    /// Same-process reopen (vacuum, tests) does not, so it can lock again
    /// after the handle drops.
    pub fn hold_writer_lock_until_exit(&self) {
        self.hold_lock_until_exit
            .store(true, std::sync::atomic::Ordering::Release);
        let lock = self
            .writer_lock
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        match lock.0.try_clone() {
            Ok(dup) => std::mem::forget(dup),
            Err(e) => tracing::warn!(
                error = %e,
                "could not dup store lock; flock ends when the store handle drops"
            ),
        }
    }

    /// Ask a running idle compact to stop. Does not wait.
    pub fn abort_idle_compact(&self) {
        self.compact_abort
            .store(true, std::sync::atomic::Ordering::Release);
    }

    /// Wait up to `budget` for the compact task. Never hard-aborts: a task
    /// that may be mid-swap is detached, and process exit plus `vacuum.swap`
    /// recovery finish it.
    pub async fn wait_idle_compact(&self, budget: std::time::Duration) {
        let task = self
            .compact_task
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(task) = task {
            // Dropping the JoinHandle on timeout detaches the task.
            let _ = tokio::time::timeout(budget, task).await;
        }
    }

    pub fn compact_abort(&self) -> Arc<std::sync::atomic::AtomicBool> {
        self.compact_abort.clone()
    }

    pub fn set_compact_task(&self, task: tokio::task::JoinHandle<()>) {
        *self.compact_task.lock().unwrap_or_else(|e| e.into_inner()) = Some(task);
    }

    pub fn compact_task_running(&self) -> bool {
        self.compact_task
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|t| !t.is_finished())
    }

    pub fn reap_compact_task(&self) -> bool {
        let mut slot = self.compact_task.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_some_and(|t| t.is_finished()) {
            *slot = None;
            true
        } else {
            false
        }
    }

    /// True while a swap has closed the live engine and not yet reopened it.
    /// Still true after the clean-up ended: neither the new store nor the old
    /// one opened, and only a restart of the process can go on.
    pub fn swap_in_progress(&self) -> bool {
        self.swap_in_progress
            .load(std::sync::atomic::Ordering::Acquire)
    }

    /// Hold the next swap after the live engine closes, until the returned
    /// notify is signalled. Production never arms this.
    #[doc(hidden)]
    pub fn hold_swap_for_test(&self) -> Arc<tokio::sync::Notify> {
        let notify = Arc::new(tokio::sync::Notify::new());
        *self.swap_hold.lock().unwrap_or_else(|e| e.into_inner()) = Some(notify.clone());
        notify
    }

    pub(super) async fn wait_if_swap_held(&self) {
        let hold = self
            .swap_hold
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(notify) = hold {
            let notified = notify.notified();
            notified.await;
        }
    }

    /// Hold the next writer after it marks dirty, until the returned notify
    /// is signalled.
    #[cfg(test)]
    pub(super) fn hold_write_for_test(&self) -> Arc<tokio::sync::Notify> {
        let notify = Arc::new(tokio::sync::Notify::new());
        *self.write_hold.lock().unwrap_or_else(|e| e.into_inner()) = Some(notify.clone());
        notify
    }

    /// Does nothing outside tests.
    pub(super) async fn wait_if_write_held(&self) {
        #[cfg(test)]
        wait_if_held(&self.write_hold).await;
    }

    /// Hold the next export after it reads, before it clears dirty.
    #[cfg(test)]
    pub(super) fn hold_export_clear_for_test(&self) -> Arc<tokio::sync::Notify> {
        let notify = Arc::new(tokio::sync::Notify::new());
        *self
            .export_clear_hold
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(notify.clone());
        notify
    }

    /// Does nothing outside tests.
    pub(super) async fn wait_if_export_clear_held(&self) {
        #[cfg(test)]
        wait_if_held(&self.export_clear_hold).await;
    }

    /// Borrow the open Surreal handle. The guard is a read lock: idle vacuum
    /// takes the write lock only for the short close-and-swap.
    ///
    /// Waits forever when that swap could not open a store again: the daemon
    /// is restarting then, and a panic here would lose the capture it is in.
    pub(super) async fn db(&self) -> DbGuard<'_> {
        let guard = self.engine.read().await;
        if guard.is_none() {
            drop(guard);
            return std::future::pending().await;
        }
        DbGuard { guard }
    }
}

/// Tell the test that armed `hold` the wait has begun, and wait for it.
#[cfg(test)]
async fn wait_if_held(hold: &std::sync::Mutex<Option<Arc<tokio::sync::Notify>>>) {
    let armed = hold.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(notify) = armed {
        notify.notify_waiters();
        notify.notified().await;
    }
}

/// Open SurrealKV in `data_dir/stats.surrealkv` and take the directory flock.
async fn open_engine(data_dir: &Path) -> Result<Engine, Box<dyn std::error::Error + Send + Sync>> {
    let db_path = data_dir.join("stats.surrealkv");
    if !db_path.exists() {
        if data_dir.join(idle_vacuum::SWAP_MARKER_FILE).exists() {
            return Err(
                "vacuum swap marker is present but the live store is missing; not creating an empty store"
                    .into(),
            );
        }
        std::fs::create_dir_all(&db_path)?;
    }
    crate::fs_mode::tighten_private_dir(&db_path);
    // Take the single-writer lock before SurrealKV opens the directory.
    let writer_lock = Arc::new(lock_store_dir(&db_path)?);
    open_engine_with_lock(data_dir, writer_lock).await
}

/// Reopen SurrealKV, reusing `writer_lock` when this process already holds it.
pub(super) async fn open_engine_with_lock(
    data_dir: &Path,
    writer_lock: Arc<StoreDirLock>,
) -> Result<Engine, Box<dyn std::error::Error + Send + Sync>> {
    let db_path = data_dir.join("stats.surrealkv");
    if !db_path.exists() {
        if data_dir.join(idle_vacuum::SWAP_MARKER_FILE).exists() {
            return Err(
                "vacuum swap marker is present but the live store is missing; not creating an empty store"
                    .into(),
            );
        }
        std::fs::create_dir_all(&db_path)?;
    }
    crate::fs_mode::tighten_private_dir(&db_path);
    let db = Surreal::new::<SurrealKv>(db_path.to_str().ok_or("data_dir path is not valid UTF-8")?)
        .await?;
    db.use_ns("stat_tracker").use_db("local").await?;
    // SurrealKV can create `wal` after the pre-open tighten, with a
    // group-readable mode. Match the owner-only store.
    crate::fs_mode::tighten_private_tree(&db_path);
    apply_store_schema(&db, STORE_SCHEMA).await?;
    Ok(Engine { db, writer_lock })
}

/// Bumps the store revision again when dropped (see [`LocalStore::rev`]).
pub(super) struct RevGuard {
    rev: Arc<std::sync::atomic::AtomicU64>,
    writes: Arc<std::sync::atomic::AtomicU32>,
    dirty: Arc<snapshot_dirty::SnapshotDirty>,
}

impl Drop for RevGuard {
    fn drop(&mut self) {
        // Bump generation before the in-flight count drops, so an export
        // that recorded the mark generation cannot clear this write.
        self.dirty.bump_generation();
        self.rev.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        self.writes
            .fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
    }
}

fn start_rev() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(1)
}

/// Wait until SurrealKV has closed the store in `data_dir`, for at most
/// `within`. Call it after the last [`LocalStore`] handle is dropped.
///
/// SurrealKV takes an flock on `stats.surrealkv/LOCK` at open and releases
/// it as the last step of its close, after the memtable flush and the WAL
/// cleanup. flock is per open file, so this process can take it on a new fd
/// once the close is done. Our own writer lock is on the directory, not on
/// `LOCK`, and stays held until exit. Returns `false` when the close did not
/// finish in time.
///
/// Read against surrealkv 0.21.2 (`Tree::close` in lsm.rs releases the lock
/// after the flush, WAL close and cleanup). Recheck that order when
/// Cargo.lock moves surrealkv; the storage test
/// `wait_for_engine_close_sees_surrealkv_finish_its_close` fails if a close
/// that frees `LOCK` leaves WAL records to replay.
pub async fn wait_for_engine_close(data_dir: &Path, within: std::time::Duration) -> bool {
    match lock_released_within(data_dir, within).await {
        Ok(closed) => closed,
        Err(err) => {
            // Waiting cannot tell more. At exit, going on is right.
            tracing::warn!(error = %err, "cannot check the store's LOCK; not waiting for its close");
            true
        }
    }
}

/// [`wait_for_engine_close`] without its exit-time choice: `Err` when the
/// `LOCK` file cannot be opened (other than missing) or flock-tested. Vacuum
/// treats that as not closed, so it never swaps a store it could not check.
async fn lock_released_within(
    data_dir: &Path,
    within: std::time::Duration,
) -> std::io::Result<bool> {
    Ok(lock_released_within_flag(data_dir, within, None)
        .await?
        .unwrap_or(false))
}

/// Same as [`lock_released_within`], but returns `Ok(None)` when `abort` is
/// set so a pre-swap compact wait can give up without waiting out `within`.
pub(super) async fn lock_released_within_flag(
    data_dir: &Path,
    within: std::time::Duration,
    abort: Option<&std::sync::atomic::AtomicBool>,
) -> std::io::Result<Option<bool>> {
    let lock = data_dir.join("stats.surrealkv").join("LOCK");
    let until = tokio::time::Instant::now() + within;
    loop {
        if abort.is_some_and(|a| a.load(std::sync::atomic::Ordering::Acquire)) {
            return Ok(None);
        }
        // flock needs no write access.
        match std::fs::File::open(&lock) {
            // Locked and dropped at once: nothing opens the store after this.
            Ok(file) => match file.try_lock() {
                Ok(()) => return Ok(Some(true)),
                Err(std::fs::TryLockError::WouldBlock) => {}
                Err(std::fs::TryLockError::Error(err)) => return Err(err),
            },
            // No LOCK file: no engine to wait for.
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Some(true)),
            Err(err) => return Err(err),
        }
        if tokio::time::Instant::now() >= until {
            return Ok(Some(false));
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod tests_bans_picks;

#[cfg(test)]
mod tests_enemy_heroes;

#[cfg(test)]
mod tests_teammate_heroes;

#[cfg(test)]
mod tests_queue_title;

#[cfg(test)]
mod tests_team_size;

#[cfg(test)]
mod tests_rank_slot;

#[cfg(test)]
mod tests_rank_update;

#[cfg(test)]
mod tests_match_times;

#[cfg(test)]
mod tests_rows;

#[cfg(test)]
mod tests_upload_newest;

#[cfg(test)]
mod tests_upload_queue;

#[cfg(test)]
mod tests_tombstones;

#[cfg(test)]
mod tests_edits;

#[cfg(test)]
mod tests_carry_edits;

#[cfg(test)]
mod tests_empty_session;

#[cfg(test)]
mod tests_hero_timeline;

#[cfg(test)]
mod tests_rules;

#[cfg(test)]
mod tests_migrate;

#[cfg(test)]
mod tests_pack_key_marker;

#[cfg(test)]
mod tests_commands;

#[cfg(test)]
mod tests_unreadable;

#[cfg(test)]
mod tests_files;

#[cfg(test)]
mod tests_export;
#[cfg(test)]
mod tests_mouse;

#[cfg(test)]
mod tests_timeline;

#[cfg(test)]
mod tests_idle_vacuum;

#[cfg(test)]
mod tests_vacuum_safety;

#[cfg(test)]
mod tests_snapshot_dirty;

#[cfg(test)]
mod tests_snapshot_cache;

#[cfg(test)]
mod tests_snapshot_stop;

#[cfg(test)]
mod tests_schema;

#[cfg(test)]
mod tests_writes;

#[cfg(test)]
mod tests_failed_edits;
