//! Idle auto-vacuum: compact the live store while Overwatch is not running.
//!
//! Startup no longer waits for this. The live store stays authoritative
//! until a compacted copy is complete and verified. A write after the
//! snapshot is copied again; if writes keep landing, the swap is cancelled.
//! A crash between the two directory renames is recovered at the next open.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use super::maintain::{
    PRE_VACUUM_BACKUPS_KEEP, auto_vacuum_due, last_vacuum_size, list_pre_vacuum_backups,
    next_pre_vacuum_backup_path, prune_pre_vacuum_backups, store_live_path, store_size_bytes,
};
use super::{Engine, LocalStore, lock_released_within, open_engine};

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

/// If a previous swap died between the two renames, put a usable store
/// back at `stats.surrealkv`. Safe to call when nothing is wrong.
pub fn recover_interrupted_swap(
    data_dir: &Path,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let live = store_live_path(data_dir);
    let tmp_store = data_dir.join(VACUUM_TMP_DIR).join("stats.surrealkv");
    let marker = data_dir.join(SWAP_MARKER_FILE);

    if live.exists() {
        if marker.exists() {
            let _ = std::fs::remove_file(&marker);
        }
        // A leftover compact copy is stale once the live store is present.
        let tmp = data_dir.join(VACUUM_TMP_DIR);
        if tmp.exists() {
            let _ = std::fs::remove_dir_all(&tmp);
        }
        return Ok(());
    }

    // Live directory is missing. Prefer a finished compact copy, then the
    // backup named in the marker, then the newest pre-vacuum backup.
    if tmp_store.is_dir() {
        std::fs::rename(&tmp_store, &live)?;
        crate::fs_mode::tighten_private_tree(&live);
        let _ = std::fs::remove_dir_all(data_dir.join(VACUUM_TMP_DIR));
        let _ = std::fs::remove_file(&marker);
        tracing::warn!(
            path = %live.display(),
            "restored the compacted store after an interrupted vacuum swap"
        );
        return Ok(());
    }

    let backup =
        marker_backup(data_dir).or_else(|| list_pre_vacuum_backups(data_dir).into_iter().next());
    if let Some(backup) = backup
        && backup.is_dir()
    {
        std::fs::rename(&backup, &live)?;
        crate::fs_mode::tighten_private_tree(&live);
        let _ = std::fs::remove_file(&marker);
        tracing::warn!(
            path = %live.display(),
            from = %backup.display(),
            "restored the pre-vacuum store after an interrupted vacuum swap"
        );
    }
    Ok(())
}

fn marker_backup(data_dir: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(data_dir.join(SWAP_MARKER_FILE)).ok()?;
    let name = text.trim();
    if name.is_empty() {
        return None;
    }
    let path = data_dir.join(name);
    path.is_dir().then_some(path)
}

/// Rename the live store to a pre-vacuum backup and put `vacuum.tmp`'s
/// store in its place. The marker makes a crash between the two renames
/// recoverable.
pub fn swap_compact_into_live(
    data_dir: &Path,
) -> Result<PathBuf, Box<dyn std::error::Error + Send + Sync>> {
    let live = store_live_path(data_dir);
    let fresh = data_dir.join(VACUUM_TMP_DIR).join("stats.surrealkv");
    if !fresh.is_dir() {
        return Err("compacted store is missing; nothing was swapped".into());
    }
    let backup = next_pre_vacuum_backup_path(data_dir);
    let backup_name = backup
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("backup path is not valid UTF-8")?;
    std::fs::write(data_dir.join(SWAP_MARKER_FILE), backup_name)?;
    std::fs::rename(&live, &backup)?;
    std::fs::rename(&fresh, &live)?;
    crate::fs_mode::tighten_private_tree(&live);
    let _ = std::fs::remove_dir_all(data_dir.join(VACUUM_TMP_DIR));
    let _ = std::fs::remove_file(data_dir.join(SWAP_MARKER_FILE));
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

async fn take_snapshot(
    store: &LocalStore,
) -> Result<Snapshot, Box<dyn std::error::Error + Send + Sync>> {
    Ok(Snapshot {
        matches: store.get_all_matches_raw().await?,
        sessions: store.get_all_sessions().await?,
        tombstones: store.get_pending_tombstones().await?,
        timelines: store.all_timelines().await?,
        migrated: store.timeline_migrated(),
        rev: store.rev(),
    })
}

async fn write_snapshot(
    fresh: &LocalStore,
    snap: &Snapshot,
    abort: &AtomicBool,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    for mut m in snap.matches.iter().cloned() {
        if abort.load(Ordering::Acquire) {
            return Err("aborted".into());
        }
        m.id = None;
        fresh.insert_match(m).await?;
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
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let check = LocalStore::open_inner_for_vacuum(fresh_dir).await?;
    let matches = check.get_all_matches_raw().await?.len();
    let sessions = check.get_all_sessions().await?.len();
    let tombstones = check.get_pending_tombstones().await?.len();
    let timelines = check.all_timelines().await?.len();
    drop(check);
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
    mut after_snapshot: F,
) -> Result<CompactOutcome, Box<dyn std::error::Error + Send + Sync>>
where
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
        let snap = take_snapshot(store).await?;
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
        wait_closed(&fresh_dir).await?;
        verify_copy(&fresh_dir, &snap).await?;
        wait_closed(&fresh_dir).await?;

        if abort.load(Ordering::Acquire) {
            clear_tmp(&data_dir);
            return Ok(CompactOutcome::Stopped(CompactStop::Aborted));
        }
        if store.rev() != snap.rev {
            // A GUI edit, sync mark, or other idle write landed. Copy again
            // so that write is in the compacted store.
            continue;
        }

        store.swap_with_compact().await?;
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

impl LocalStore {
    /// Open without pack-key migration, for vacuum copies and verify.
    pub(super) async fn open_inner_for_vacuum(
        data_dir: &Path,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        Self::open_inner(data_dir, false).await
    }

    /// Close the live engine, swap in the verified compact copy, reopen.
    /// Call only when the copy matches the live revision.
    pub(super) async fn swap_with_compact(
        &self,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let data_dir = self.data_dir.clone();
        let mut slot = self.engine.write().await;
        let old = slot.take().ok_or("local store engine is closed")?;
        drop(old.db);
        // The directory flock may still be held until exit; SurrealKV's own
        // LOCK is what says the close finished.
        wait_closed(&data_dir).await?;
        drop(old.writer_lock);

        swap_compact_into_live(&data_dir)?;

        let engine: Engine = open_engine(&data_dir).await?;
        *self.writer_lock.lock().unwrap_or_else(|e| e.into_inner()) = engine.writer_lock.clone();
        if self.hold_lock_until_exit.load(Ordering::Acquire)
            && let Ok(dup) = engine.writer_lock.0.try_clone()
        {
            std::mem::forget(dup);
        }
        *slot = Some(engine);
        drop(slot);
        if self.timeline_marker().await.unwrap_or(false) {
            self.set_timeline_migrated(true);
        }
        Ok(())
    }
}

/// Whether idle auto-vacuum should start for this data dir and game state.
pub fn idle_compact_due(data_dir: &Path, game: GameIdle) -> bool {
    let size = store_size_bytes(data_dir);
    auto_compact_wanted(size, last_vacuum_size(data_dir), game)
}
