//! Idle auto-vacuum: compact the live store while Overwatch is not running.
//!
//! Startup no longer waits for this. The live store stays authoritative
//! until a compacted copy is complete and verified. A write after the
//! snapshot is copied again; if writes keep landing, the swap is cancelled.
//! A crash between the two directory renames is recovered at the next open.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::maintain::{
    PRE_VACUUM_BACKUPS_KEEP, auto_vacuum_due, last_vacuum_size, next_pre_vacuum_backup_path,
    prune_pre_vacuum_backups, store_live_path, store_size_bytes,
};
use super::{Engine, LocalStore, lock_released_within, lock_released_within_flag};

/// Compact copy lives here until the swap: `vacuum.tmp/stats.surrealkv`.
pub const VACUUM_TMP_DIR: &str = "vacuum.tmp";

/// Written before the live directory is renamed away, removed after the
/// compacted copy is in place. Startup uses it when `stats.surrealkv` is missing.
pub const SWAP_MARKER_FILE: &str = "vacuum.swap";

/// How many times a copy is rebuilt after a write landed during the snapshot.
const CARRY_OVER_TRIES: u32 = 3;

const CLOSE_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// Whether the game process check says the machine is idle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameIdle {
    /// `/proc` was read and no configured game process is running.
    Stopped,
    /// A configured game process is running.
    Running,
    /// The name list is empty, or `/proc` could not be read.
    Unknown,
}

/// Auto-vacuum may start only when the store is due and Overwatch is
/// confirmed stopped. Running or unknown both skip.
pub fn auto_compact_wanted(size: u64, last_after: Option<u64>, game: GameIdle) -> bool {
    game == GameIdle::Stopped && auto_vacuum_due(size, last_after)
}

/// Why an idle compact stopped without swapping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompactStop {
    Aborted,
    WritesKeptComing,
}

/// Outcome of [`compact_open_store`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompactOutcome {
    Swapped {
        matches: usize,
        sessions: usize,
        tombstones: usize,
    },
    Stopped(CompactStop),
}

/// Drop the swap marker and any `vacuum.tmp` copy. Clear paths call this
/// so a later open cannot resurrect deleted data.
pub fn clear_vacuum_leftovers(data_dir: &Path) {
    let _ = std::fs::remove_file(data_dir.join(SWAP_MARKER_FILE));
    let tmp = data_dir.join(VACUUM_TMP_DIR);
    if tmp.exists() {
        let _ = std::fs::remove_dir_all(&tmp);
    }
}

/// If a previous swap died between the two renames, put a usable store
/// back at `stats.surrealkv`. Runs only for the store owner, and only when
/// the swap marker is present. An unfinished `vacuum.tmp` is never promoted.
pub fn recover_interrupted_swap(
    data_dir: &Path,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let marker = data_dir.join(SWAP_MARKER_FILE);
    if !marker.exists() {
        return Ok(());
    }

    let live = store_live_path(data_dir);
    if live.exists() {
        clear_vacuum_leftovers(data_dir);
        return Ok(());
    }

    // Live directory is missing and a swap was in progress. Restore the
    // pre-vacuum backup named in the marker. Do not promote vacuum.tmp:
    // that copy may be unfinished.
    if let Some(backup) = marker_backup(data_dir) {
        std::fs::rename(&backup, &live)?;
        crate::fs_mode::tighten_private_tree(&live);
        sync_dir(data_dir)?;
        clear_vacuum_leftovers(data_dir);
        sync_dir(data_dir)?;
        tracing::warn!(
            path = %live.display(),
            from = %backup.display(),
            "restored the pre-vacuum store after an interrupted vacuum swap"
        );
        return Ok(());
    }

    Err("vacuum swap marker is present but the live store and its backup are missing".into())
}

/// The backup named in `vacuum.swap`, only when that name is a plain file
/// name that starts with [`PRE_VACUUM_BACKUP_PREFIX`].
pub(super) fn marker_backup(data_dir: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(data_dir.join(SWAP_MARKER_FILE)).ok()?;
    let name = text.trim();
    if !plain_pre_vacuum_backup_name(name) {
        return None;
    }
    let path = data_dir.join(name);
    path.is_dir().then_some(path)
}

fn plain_pre_vacuum_backup_name(name: &str) -> bool {
    use super::maintain::PRE_VACUUM_BACKUP_PREFIX;
    !name.is_empty()
        && !name.contains('/')
        && !name.contains('\\')
        && name.starts_with(PRE_VACUUM_BACKUP_PREFIX)
        && Path::new(name).file_name().and_then(|n| n.to_str()) == Some(name)
}

/// fsync a directory, so the entries made in it survive a power loss.
fn sync_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::File::open(dir)?.sync_all()
}

/// Sync every file and directory under `path`, files first.
pub fn sync_tree(path: &Path) -> std::io::Result<()> {
    if path.is_dir() {
        for entry in std::fs::read_dir(path)? {
            sync_tree(&entry?.path())?;
        }
        sync_dir(path)
    } else {
        std::fs::File::open(path)?.sync_all()
    }
}

/// Sync the compacted copy so a later rename cannot outrun its data.
pub fn sync_compacted_store(
    data_dir: &Path,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let fresh = data_dir.join(VACUUM_TMP_DIR).join("stats.surrealkv");
    if !fresh.is_dir() {
        return Err("compacted store is missing; nothing was swapped".into());
    }
    sync_tree(&fresh)?;
    sync_dir(&data_dir.join(VACUUM_TMP_DIR))?;
    sync_dir(data_dir)?;
    Ok(())
}

/// Rename the live store to a pre-vacuum backup and put `vacuum.tmp`'s
/// store in its place. The marker makes a crash between the two renames
/// recoverable. Files and directories are synced so a power loss cannot
/// keep the first rename without the marker.
pub fn swap_compact_into_live(
    data_dir: &Path,
) -> Result<PathBuf, Box<dyn std::error::Error + Send + Sync>> {
    swap_compact_into_live_with(data_dir, true)
}

/// `sync_compact` is true for manual `--vacuum`. The idle path syncs the
/// compacted store once before it takes the engine write lock.
pub(super) fn swap_compact_into_live_with(
    data_dir: &Path,
    sync_compact: bool,
) -> Result<PathBuf, Box<dyn std::error::Error + Send + Sync>> {
    let live = store_live_path(data_dir);
    let fresh = data_dir.join(VACUUM_TMP_DIR).join("stats.surrealkv");
    if !fresh.is_dir() {
        return Err("compacted store is missing; nothing was swapped".into());
    }
    if sync_compact {
        sync_compacted_store(data_dir)?;
    }
    let backup = next_pre_vacuum_backup_path(data_dir);
    let backup_name = backup
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("backup path is not valid UTF-8")?;
    let marker = data_dir.join(SWAP_MARKER_FILE);
    std::fs::write(&marker, backup_name)?;
    std::fs::File::open(&marker)?.sync_all()?;
    sync_dir(data_dir)?;
    std::fs::rename(&live, &backup)?;
    sync_dir(data_dir)?;
    std::fs::rename(&fresh, &live)?;
    sync_dir(data_dir)?;
    crate::fs_mode::tighten_private_tree(&live);
    let _ = std::fs::remove_dir_all(data_dir.join(VACUUM_TMP_DIR));
    sync_dir(data_dir)?;
    std::fs::remove_file(&marker)?;
    sync_dir(data_dir)?;
    Ok(backup)
}

struct Snapshot {
    matches: Vec<super::PersonalMatch>,
    sessions: Vec<super::MatchSession>,
    tombstones: Vec<String>,
    timelines: Vec<super::timeline::TimelineRecord>,
    migrated: bool,
    rev: u64,
}

async fn take_snapshot<F, Fut>(
    store: &LocalStore,
    abort: &AtomicBool,
    mut during_snapshot: F,
) -> Result<Snapshot, Box<dyn std::error::Error + Send + Sync>>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    for _ in 0..8 {
        if abort.load(Ordering::Acquire) {
            return Err("aborted".into());
        }
        let mut waited = 0u32;
        while store.writes_in_progress() > 0 {
            if abort.load(Ordering::Acquire) {
                return Err("aborted".into());
            }
            if waited >= 40 {
                return Err("a store write is still in progress".into());
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            waited += 1;
        }
        let rev = store.rev();
        tokio::select! {
            _ = during_snapshot() => {}
            _ = wait_until_abort(abort) => return Err("aborted".into()),
        }
        if abort.load(Ordering::Acquire) {
            return Err("aborted".into());
        }
        let matches = store.get_all_matches_raw().await?;
        if abort.load(Ordering::Acquire) {
            return Err("aborted".into());
        }
        let sessions = store.get_all_sessions().await?;
        let tombstones = store.get_pending_tombstones().await?;
        let timelines = store.all_timelines().await?;
        if store.writes_in_progress() == 0 && store.rev() == rev {
            return Ok(Snapshot {
                matches,
                sessions,
                tombstones,
                timelines,
                migrated: store.timeline_migrated(),
                rev,
            });
        }
    }
    Err("could not take a stable store snapshot".into())
}

async fn write_snapshot(
    fresh: &LocalStore,
    snap: &Snapshot,
    abort: &AtomicBool,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    for m in snap.matches.iter().cloned() {
        if abort.load(Ordering::Acquire) {
            return Err("aborted".into());
        }
        fresh.copy_match_kept(m).await?;
    }
    for s in &snap.sessions {
        if abort.load(Ordering::Acquire) {
            return Err("aborted".into());
        }
        fresh.create_session_kept(s).await?;
    }
    for t in &snap.tombstones {
        fresh.insert_tombstone(t).await?;
    }
    for t in &snap.timelines {
        fresh.put_timeline(t).await?;
    }
    if snap.migrated {
        fresh.write_timeline_marker().await?;
    }
    Ok(())
}

async fn verify_copy(
    fresh_dir: &Path,
    snap: &Snapshot,
    abort: &AtomicBool,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    if abort.load(Ordering::Acquire) {
        return Err("aborted".into());
    }
    let check = LocalStore::open_inner_for_vacuum(fresh_dir).await?;
    if abort.load(Ordering::Acquire) {
        drop(check);
        return Err("aborted".into());
    }
    let matches = check.get_all_matches_raw().await?.len();
    let sessions = check.get_all_sessions().await?.len();
    let tombstones = check.get_pending_tombstones().await?.len();
    let timelines = check.all_timelines().await?.len();
    drop(check);
    if abort.load(Ordering::Acquire) {
        return Err("aborted".into());
    }
    if matches != snap.matches.len()
        || sessions != snap.sessions.len()
        || tombstones != snap.tombstones.len()
        || timelines != snap.timelines.len()
    {
        return Err(format!(
            "compacted copy did not verify: matches {matches}/{}, sessions {sessions}/{}, tombstones {tombstones}/{}, timelines {timelines}/{}",
            snap.matches.len(),
            snap.sessions.len(),
            snap.tombstones.len(),
            snap.timelines.len()
        )
        .into());
    }
    Ok(())
}

fn clear_tmp(data_dir: &Path) {
    let tmp = data_dir.join(VACUUM_TMP_DIR);
    if tmp.exists() {
        let _ = std::fs::remove_dir_all(&tmp);
    }
}

/// Compact `store` in place while it stays open. `abort` is checked between
/// rows: when it is set, the live store is left as it is.
///
/// `after_snapshot` is a test hook: it runs after the snapshot and before
/// the copy, so a test can write or abort in that window.
pub async fn compact_open_store<F, Fut>(
    store: &LocalStore,
    abort: &AtomicBool,
    after_snapshot: F,
) -> Result<CompactOutcome, Box<dyn std::error::Error + Send + Sync>>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    compact_open_store_with(store, abort, || async {}, after_snapshot).await
}

/// [`compact_open_store`] with a hook that runs after the revision is read
/// and before the rows, so a test can write in that window.
pub async fn compact_open_store_with<D, DFut, F, Fut>(
    store: &LocalStore,
    abort: &AtomicBool,
    mut during_snapshot: D,
    mut after_snapshot: F,
) -> Result<CompactOutcome, Box<dyn std::error::Error + Send + Sync>>
where
    D: FnMut() -> DFut,
    DFut: std::future::Future<Output = ()>,
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    let data_dir = store.data_dir.clone();
    recover_interrupted_swap(&data_dir)?;

    for _ in 0..CARRY_OVER_TRIES {
        if abort.load(Ordering::Acquire) {
            clear_tmp(&data_dir);
            return Ok(CompactOutcome::Stopped(CompactStop::Aborted));
        }
        clear_tmp(&data_dir);
        let snap = match take_snapshot(store, abort, &mut during_snapshot).await {
            Ok(snap) => snap,
            Err(_) if abort.load(Ordering::Acquire) => {
                clear_tmp(&data_dir);
                return Ok(CompactOutcome::Stopped(CompactStop::Aborted));
            }
            Err(e) => return Err(e),
        };
        after_snapshot().await;
        if abort.load(Ordering::Acquire) {
            clear_tmp(&data_dir);
            return Ok(CompactOutcome::Stopped(CompactStop::Aborted));
        }

        let fresh_dir = data_dir.join(VACUUM_TMP_DIR);
        let fresh = LocalStore::open_inner_for_vacuum(&fresh_dir).await?;
        match write_snapshot(&fresh, &snap, abort).await {
            Ok(()) => {}
            Err(_) if abort.load(Ordering::Acquire) => {
                drop(fresh);
                clear_tmp(&data_dir);
                return Ok(CompactOutcome::Stopped(CompactStop::Aborted));
            }
            Err(e) => {
                drop(fresh);
                clear_tmp(&data_dir);
                return Err(e);
            }
        }
        drop(fresh);
        match wait_closed_or_abort(&fresh_dir, abort).await {
            Ok(()) => {}
            Err(_) if abort.load(Ordering::Acquire) => {
                clear_tmp(&data_dir);
                return Ok(CompactOutcome::Stopped(CompactStop::Aborted));
            }
            Err(e) => {
                clear_tmp(&data_dir);
                return Err(e);
            }
        }
        match verify_copy(&fresh_dir, &snap, abort).await {
            Ok(()) => {}
            Err(_) if abort.load(Ordering::Acquire) => {
                clear_tmp(&data_dir);
                return Ok(CompactOutcome::Stopped(CompactStop::Aborted));
            }
            Err(e) => {
                clear_tmp(&data_dir);
                return Err(e);
            }
        }
        match wait_closed_or_abort(&fresh_dir, abort).await {
            Ok(()) => {}
            Err(_) if abort.load(Ordering::Acquire) => {
                clear_tmp(&data_dir);
                return Ok(CompactOutcome::Stopped(CompactStop::Aborted));
            }
            Err(e) => {
                clear_tmp(&data_dir);
                return Err(e);
            }
        }
        // Sync before the engine write lock so the swap itself stays short.
        if let Err(e) = sync_compacted_store(&data_dir) {
            clear_tmp(&data_dir);
            return Err(e);
        }

        match store.swap_with_compact(snap.rev, abort).await? {
            SwapAttempt::Swapped => {}
            SwapAttempt::Aborted => {
                clear_tmp(&data_dir);
                return Ok(CompactOutcome::Stopped(CompactStop::Aborted));
            }
            SwapAttempt::Stale => continue,
        }
        let after = store_size_bytes(&data_dir);
        super::maintain::record_vacuum_size(&data_dir, after);
        if let Ok(n) = prune_pre_vacuum_backups(&data_dir, PRE_VACUUM_BACKUPS_KEEP)
            && n > 0
        {
            tracing::info!(
                pruned = n,
                keep = PRE_VACUUM_BACKUPS_KEEP,
                "pruned older pre-vacuum backups after vacuum"
            );
        }
        tracing::info!(
            matches = snap.matches.len(),
            sessions = snap.sessions.len(),
            tombstones = snap.tombstones.len(),
            "store vacuumed while idle"
        );
        return Ok(CompactOutcome::Swapped {
            matches: snap.matches.len(),
            sessions: snap.sessions.len(),
            tombstones: snap.tombstones.len(),
        });
    }

    clear_tmp(&data_dir);
    Ok(CompactOutcome::Stopped(CompactStop::WritesKeptComing))
}

async fn wait_until_abort(abort: &AtomicBool) {
    while !abort.load(Ordering::Acquire) {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
}

async fn wait_closed(dir: &Path) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    match lock_released_within(dir, CLOSE_WAIT).await {
        Ok(true) => Ok(()),
        Ok(false) => Err(format!(
            "store in {} did not finish closing; nothing was swapped",
            dir.display()
        )
        .into()),
        Err(err) => Err(format!(
            "cannot check that the store in {} closed ({err}); nothing was swapped",
            dir.display()
        )
        .into()),
    }
}

/// Close wait on the compact copy. Gives up as soon as `abort` is set.
/// The live-store wait inside a swap still uses [`wait_closed`].
async fn wait_closed_or_abort(
    dir: &Path,
    abort: &AtomicBool,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    match lock_released_within_flag(dir, CLOSE_WAIT, Some(abort)).await {
        Ok(Some(true)) => Ok(()),
        Ok(None) => Err("aborted".into()),
        Ok(Some(false)) => Err(format!(
            "store in {} did not finish closing; nothing was swapped",
            dir.display()
        )
        .into()),
        Err(err) => Err(format!(
            "cannot check that the store in {} closed ({err}); nothing was swapped",
            dir.display()
        )
        .into()),
    }
}

impl LocalStore {
    /// Open without pack-key migration, for vacuum copies and verify.
    pub(super) async fn open_inner_for_vacuum(
        data_dir: &Path,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        Self::open_inner(data_dir, false).await
    }

    /// Close the live engine, swap in the verified compact copy, reopen.
    /// Rechecks `expected_rev` and `abort` while holding the engine write
    /// lock, and rechecks `abort` again immediately before the first rename.
    /// A write that has started cannot straddle the swap.
    pub(super) async fn swap_with_compact(
        &self,
        expected_rev: u64,
        abort: &AtomicBool,
    ) -> Result<SwapAttempt, Box<dyn std::error::Error + Send + Sync>> {
        let data_dir = self.data_dir.clone();
        let mut slot = self.engine.write().await;
        if abort.load(Ordering::Acquire) {
            return Ok(SwapAttempt::Aborted);
        }
        if self.writes_in_progress() > 0 || self.rev() != expected_rev {
            return Ok(SwapAttempt::Stale);
        }
        let old = match slot.take() {
            Some(old) => old,
            None => return Err("local store engine is closed".into()),
        };
        // Engine closed: a later snapshot cannot trust session marks.
        self.mark_snapshot_full();
        self.swap_in_progress.store(true, Ordering::Release);
        drop(old.db);
        self.wait_if_swap_held().await;
        // The directory flock may still be held until exit; SurrealKV's own
        // LOCK is what says the close finished.
        if let Err(e) = wait_closed(&data_dir).await {
            let reopened = self.reopen_into_slot(&mut slot, &data_dir).await;
            self.swap_in_progress.store(false, Ordering::Release);
            reopened?;
            return Err(e);
        }
        drop(old.writer_lock);

        if abort.load(Ordering::Acquire) {
            let reopened = self.reopen_into_slot(&mut slot, &data_dir).await;
            self.swap_in_progress.store(false, Ordering::Release);
            reopened?;
            return Ok(SwapAttempt::Aborted);
        }

        #[cfg(test)]
        if self.fail_next_swap.swap(false, Ordering::AcqRel) {
            let reopened = self.reopen_into_slot(&mut slot, &data_dir).await;
            self.swap_in_progress.store(false, Ordering::Release);
            reopened?;
            return Err("injected swap failure".into());
        }
        if let Err(e) = swap_compact_into_live_with(&data_dir, false) {
            let _ = recover_interrupted_swap(&data_dir);
            let reopened = self.reopen_into_slot(&mut slot, &data_dir).await;
            self.swap_in_progress.store(false, Ordering::Release);
            reopened?;
            return Err(e);
        }

        if let Err(e) = self.reopen_into_slot(&mut slot, &data_dir).await {
            let _ = recover_interrupted_swap(&data_dir);
            let reopened = self.reopen_into_slot(&mut slot, &data_dir).await;
            self.swap_in_progress.store(false, Ordering::Release);
            reopened?;
            return Err(e);
        }
        drop(slot);
        self.swap_in_progress.store(false, Ordering::Release);
        self.mark_snapshot_full();
        if self.timeline_marker().await.unwrap_or(false) {
            self.set_timeline_migrated(true);
        }
        Ok(SwapAttempt::Swapped)
    }

    async fn reopen_into_slot(
        &self,
        slot: &mut Option<Engine>,
        data_dir: &Path,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        if data_dir.join(SWAP_MARKER_FILE).exists() && !store_live_path(data_dir).exists() {
            recover_interrupted_swap(data_dir)?;
        }
        if data_dir.join(SWAP_MARKER_FILE).exists() && !store_live_path(data_dir).exists() {
            return Err(
                "vacuum swap marker is present but the live store is missing; not creating an empty store"
                    .into(),
            );
        }
        let db_path = data_dir.join("stats.surrealkv");
        let writer_lock = match super::lock_store_dir(&db_path) {
            Ok(lock) => Arc::new(lock),
            Err(_) => self
                .writer_lock
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone(),
        };
        let engine: Engine = super::open_engine_with_lock(data_dir, writer_lock).await?;
        *self.writer_lock.lock().unwrap_or_else(|e| e.into_inner()) = engine.writer_lock.clone();
        if self.hold_lock_until_exit.load(Ordering::Acquire)
            && let Ok(dup) = engine.writer_lock.0.try_clone()
        {
            std::mem::forget(dup);
        }
        *slot = Some(engine);
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SwapAttempt {
    Swapped,
    Aborted,
    Stale,
}

/// Whether idle auto-vacuum should start for this data dir and game state.
pub fn idle_compact_due(data_dir: &Path, game: GameIdle) -> bool {
    let size = store_size_bytes(data_dir);
    auto_compact_wanted(size, last_vacuum_size(data_dir), game)
}
