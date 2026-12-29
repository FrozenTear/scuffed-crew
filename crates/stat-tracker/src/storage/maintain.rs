//! Startup / maintenance helpers around the local SurrealKV store and logs.
//!
//! SurrealKV keeps historical versions; weeks of captures leave the store
//! dominated by dead data (see [`LocalStore::vacuum`] below). Manual
//! `--vacuum` already compacts, but nothing ran unless the user remembered.
//! These helpers run at daemon start (pid-guard held, store not yet open):
//! rotate `daemon.log` and prune old pre-vacuum backups. Swap recovery runs
//! when the store owner opens it. Auto-vacuum itself runs later, only while
//! Overwatch is not running (see [`super::idle_vacuum`]).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::LocalStore;

/// Live store directory name under `data_dir`.
pub const STORE_DIR_NAME: &str = "stats.surrealkv";

/// Prefix for vacuum backup directories: `stats.surrealkv.pre-vacuum-<stamp>`.
pub const PRE_VACUUM_BACKUP_PREFIX: &str = "stats.surrealkv.pre-vacuum-";

/// Auto-vacuum at startup when the live store is larger than this.
///
/// After a healthy vacuum, ~8k matches sat near ~8 MB; the bloat regime that
/// drove multi-hundred-MB RSS / swap was tens of MB and up. 32 MiB is well
/// above a compact store and well below the painful zone.
pub const AUTO_VACUUM_THRESHOLD_BYTES: u64 = 32 * 1024 * 1024;

/// File under `data_dir` holding the live store's size in bytes right after
/// the last vacuum (auto or `--vacuum`).
pub const LAST_VACUUM_SIZE_FILE: &str = "vacuum.last-size";

/// Floor for the growth the next auto-vacuum waits for after the last one.
/// A store whose live rows sit near [`AUTO_VACUUM_THRESHOLD_BYTES`] otherwise
/// crossed it again after a few writes (34.1 MB down to 33.2 MB).
pub const AUTO_VACUUM_REGROW_BYTES: u64 = 8 * 1024 * 1024;

/// Growth required after a vacuum that left `last_after` bytes: at least
/// [`AUTO_VACUUM_REGROW_BYTES`], and a quarter of that compacted size once
/// the store is large. A 72 MB store then waits for about 18 MB of growth
/// instead of 8 MB, so a multi-minute compact runs less often. Small stores
/// keep the 8 MB floor.
pub fn auto_vacuum_regrow_bytes(last_after: Option<u64>) -> u64 {
    match last_after {
        Some(after) => AUTO_VACUUM_REGROW_BYTES.max(after / 4),
        None => AUTO_VACUUM_REGROW_BYTES,
    }
}

/// Rotate `daemon.log` when it exceeds this size (GUI-spawned daemons append
/// here; systemd units use the journal instead).
pub const DAEMON_LOG_MAX_BYTES: u64 = 32 * 1024 * 1024;

/// Keep this many newest `pre-vacuum-*` backups; delete the rest.
pub const PRE_VACUUM_BACKUPS_KEEP: usize = 1;

/// Longest wait for each store's close in `vacuum`. A close takes well
/// under a second; the old fixed sleep was 2 s.
const VACUUM_CLOSE_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// Best-effort recursive size of a file or directory tree.
pub fn dir_size(path: &Path) -> u64 {
    let Ok(meta) = std::fs::metadata(path) else {
        return 0;
    };
    if meta.is_file() {
        return meta.len();
    }
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    entries.flatten().map(|e| dir_size(&e.path())).sum()
}

/// Backup directory for this vacuum. Milliseconds plus a counter keep two
/// runs in the same second from colliding on the same path.
pub fn next_pre_vacuum_backup_path(data_dir: &Path) -> PathBuf {
    let stamp = chrono::Utc::now().format("%Y%m%d_%H%M%S_%3f");
    let mut path = data_dir.join(format!("{PRE_VACUUM_BACKUP_PREFIX}{stamp}"));
    let mut n = 2u32;
    while path.exists() {
        path = data_dir.join(format!("{PRE_VACUUM_BACKUP_PREFIX}{stamp}_{n}"));
        n = n.saturating_add(1);
    }
    path
}

/// Path of the live store under `data_dir`.
pub fn store_live_path(data_dir: &Path) -> PathBuf {
    data_dir.join(STORE_DIR_NAME)
}

/// Byte size of the live store (0 if missing).
pub fn store_size_bytes(data_dir: &Path) -> u64 {
    let p = store_live_path(data_dir);
    if p.exists() { dir_size(&p) } else { 0 }
}

/// List pre-vacuum backup paths, newest first (by stamp in the directory name).
pub fn list_pre_vacuum_backups(data_dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(data_dir) else {
        return Vec::new();
    };
    let mut backups: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(PRE_VACUUM_BACKUP_PREFIX))
        })
        .collect();
    // Stamp is sortable ISO-like `YYYYMMDD_HHMMSS` plus optional millis and
    // a collision suffix. Reverse name is newest first.
    backups.sort_by(|a, b| b.file_name().cmp(&a.file_name()));
    backups
}

/// Delete older pre-vacuum backups, keeping the `keep` newest. Returns how
/// many entries were removed.
pub fn prune_pre_vacuum_backups(data_dir: &Path, keep: usize) -> std::io::Result<usize> {
    let backups = list_pre_vacuum_backups(data_dir);
    if backups.len() <= keep {
        return Ok(0);
    }
    let mut removed = 0usize;
    for path in backups.into_iter().skip(keep) {
        let res = if path.is_dir() {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
        match res {
            Ok(()) => removed += 1,
            Err(e) => {
                tracing::warn!(
                    path = %path.display(),
                    error = %e,
                    "failed to remove old pre-vacuum backup"
                );
            }
        }
    }
    Ok(removed)
}

/// If `daemon.log` exceeds `max_bytes`, rename it to `daemon.log.1` (replacing
/// any previous `.1`). Returns `true` when a rotation happened.
pub fn rotate_daemon_log(data_dir: &Path, max_bytes: u64) -> std::io::Result<bool> {
    let log_path = data_dir.join("daemon.log");
    let meta = match std::fs::metadata(&log_path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    if meta.len() <= max_bytes {
        return Ok(false);
    }
    let rotated = data_dir.join("daemon.log.1");
    let _ = std::fs::remove_file(&rotated);
    std::fs::rename(&log_path, &rotated)?;
    Ok(true)
}

/// Whether a live store of `size` bytes is auto-vacuumed at start, given the
/// size the last vacuum left (`None` when not recorded): over the threshold,
/// and grown more than [`AUTO_VACUUM_REGROW_BYTES`] past that size. So a
/// vacuum that left the store near or over the threshold is not repeated at
/// the next start, only once dead versions have built up again. A recorded
/// size more than twice `size` is not trusted (a hand-edited value, or one
/// left by another store) and counts as `None`, so the threshold alone
/// decides. The headroom matters: a real store can sit a few KB under the
/// size its last vacuum recorded, and treating that as untrusted would
/// vacuum it again at every start.
pub fn auto_vacuum_due(size: u64, last_after: Option<u64>) -> bool {
    size > AUTO_VACUUM_THRESHOLD_BYTES
        && last_after
            .filter(|&after| after <= size.saturating_mul(2))
            .is_none_or(|after| size > after.saturating_add(auto_vacuum_regrow_bytes(Some(after))))
}

/// The size the last vacuum left, from [`LAST_VACUUM_SIZE_FILE`]; `None`
/// when the file is missing or does not hold a number.
pub fn last_vacuum_size(data_dir: &Path) -> Option<u64> {
    std::fs::read_to_string(data_dir.join(LAST_VACUUM_SIZE_FILE))
        .ok()?
        .trim()
        .parse()
        .ok()
}

/// Record the size a vacuum left. A failed write is a warn line: the next
/// start reads whatever file is there, an older size from an earlier vacuum
/// or none (then the threshold alone decides).
pub(super) fn record_vacuum_size(data_dir: &Path, after: u64) {
    if let Err(e) = std::fs::write(data_dir.join(LAST_VACUUM_SIZE_FILE), after.to_string()) {
        tracing::warn!(error = %e, "could not record the store size after vacuum");
    }
}

/// Drop the recorded post-vacuum size. Called by every clear path: the size
/// belongs to the cleared store, and left behind it held the next
/// auto-vacuum back until the new store grew past it plus
/// [`AUTO_VACUUM_REGROW_BYTES`]. A missing file is fine; a failed remove is
/// a warn line.
pub fn forget_last_vacuum_size(data_dir: &Path) {
    match std::fs::remove_file(data_dir.join(LAST_VACUUM_SIZE_FILE)) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => tracing::warn!(error = %e, "could not remove the recorded vacuum size"),
    }
}

/// Run maintenance under the pid guard, before the daemon opens the store:
/// rotate the log and prune backups. Auto-vacuum is not run here: a bloated
/// store used to hold tracking for minutes. Swap recovery runs at open,
/// after the owner lock is taken.
pub async fn startup_maintenance(
    data_dir: &Path,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    match rotate_daemon_log(data_dir, DAEMON_LOG_MAX_BYTES) {
        Ok(true) => tracing::info!(
            max_mb = DAEMON_LOG_MAX_BYTES / (1024 * 1024),
            "rotated daemon.log (exceeded max size; previous kept as daemon.log.1)"
        ),
        Ok(false) => {}
        Err(e) => tracing::warn!(error = %e, "daemon.log rotation failed"),
    }

    // An interrupted swap names its backup in vacuum.swap. If the clock went
    // backwards that name may not sort as newest, so pruning now could delete
    // the directory recovery needs. Open recovers first; the next start prunes.
    if data_dir.join(super::idle_vacuum::SWAP_MARKER_FILE).exists() {
        tracing::info!("skipping pre-vacuum backup prune while vacuum.swap is present");
    } else {
        match prune_pre_vacuum_backups(data_dir, PRE_VACUUM_BACKUPS_KEEP) {
            Ok(n) if n > 0 => tracing::info!(
                pruned = n,
                keep = PRE_VACUUM_BACKUPS_KEEP,
                "pruned old pre-vacuum backups"
            ),
            Ok(_) => {}
            Err(e) => tracing::warn!(error = %e, "pre-vacuum backup prune failed"),
        }
    }

    Ok(())
}

impl LocalStore {
    /// Rewrite all live rows into a brand-new store and swap it in, leaving
    /// the old directory as `stats.surrealkv.pre-vacuum-<stamp>`.
    ///
    /// SurrealKV keeps every historical version of every record; the tracker
    /// only ever needs latest state, so weeks of captures leave the store
    /// ~99% dead versions (observed 87 MB for ~1 MB of live rows). SurrealDB's
    /// periodic embedded housekeeping range-scans then spend entire cores
    /// skipping those versions — two threads at 100% around the clock on an
    /// idle daemon (2026-07-15). The daemon must NOT be running (single-
    /// writer: `open` flocks the store directory; the caller also checks the
    /// pid file).
    ///
    /// Returns (matches, sessions, tombstones) copied.
    pub async fn vacuum(
        data_dir: &Path,
    ) -> Result<(usize, usize, usize), Box<dyn std::error::Error + Send + Sync>> {
        // Hold the owner lock for the whole manual vacuum, including the
        // swap. Opening and dropping the store would release it too early.
        let owner = Arc::new(super::lock_owner_file(data_dir)?);
        super::idle_vacuum::recover_interrupted_swap(data_dir)?;
        let fresh_dir = data_dir.join("vacuum.tmp");
        if fresh_dir.exists() {
            std::fs::remove_dir_all(&fresh_dir)?;
        }

        // Rows as stored (with any per-row timeline copies they carry), plus
        // the one-per-game timeline records and the migration marker: an
        // older vacuum that copied only the rows lost them.
        let (matches, sessions, tombstones, timelines, migrated) = {
            let old = LocalStore::open_with_owner(data_dir, true, owner.clone()).await?;
            (
                old.get_all_matches_raw().await?,
                old.get_all_sessions().await?,
                old.get_pending_tombstones().await?,
                old.all_timelines().await?,
                old.timeline_migrated(),
            )
        };

        let fresh = LocalStore::open(&fresh_dir).await?;
        for m in matches.iter().cloned() {
            fresh.copy_match_kept(m).await?;
        }
        for s in &sessions {
            fresh.create_session_kept(s).await?;
        }
        for t in &tombstones {
            fresh.insert_tombstone(t).await?;
        }
        for t in &timelines {
            fresh.put_timeline(t).await?;
        }
        if migrated {
            fresh.write_timeline_marker().await?;
        }
        drop(fresh);
        // Dropping a handle only starts SurrealKV's close: the memtable flush
        // runs on the SDK's router task. Renaming a directory mid-flush makes
        // the flush ENOENT. Every commit is WAL-synced, so nothing is lost
        // either way, but waiting for both closes swaps the store in fully
        // flushed and error-free. `old` was dropped at the end of its block.
        // A LOCK that cannot be checked counts as not closed here.
        for dir in [fresh_dir.as_path(), data_dir] {
            match super::lock_released_within(dir, VACUUM_CLOSE_WAIT).await {
                Ok(true) => {}
                Ok(false) => {
                    return Err(format!(
                        "store in {} did not finish closing; nothing was swapped",
                        dir.display()
                    )
                    .into());
                }
                Err(err) => {
                    return Err(format!(
                        "cannot check that the store in {} closed ({err}); nothing was swapped",
                        dir.display()
                    )
                    .into());
                }
            }
        }

        let backup = super::idle_vacuum::swap_compact_into_live(data_dir)?;
        drop(owner);
        // What the next start's auto-vacuum compares against.
        record_vacuum_size(data_dir, store_size_bytes(data_dir));
        // Keep only the newest pre-vacuum backup (this one) so data_dir does
        // not accumulate multi-hundred-MB copies across repeated vacua.
        if let Ok(n) = prune_pre_vacuum_backups(data_dir, PRE_VACUUM_BACKUPS_KEEP)
            && n > 0
        {
            tracing::info!(
                pruned = n,
                keep = PRE_VACUUM_BACKUPS_KEEP,
                "pruned older pre-vacuum backups after vacuum"
            );
        }
        tracing::info!(
            matches = matches.len(),
            sessions = sessions.len(),
            tombstones = tombstones.len(),
            backup = %backup.display(),
            "store vacuumed"
        );
        Ok((matches.len(), sessions.len(), tombstones.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn two_backup_paths_in_the_same_stamp_do_not_collide() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        let first = next_pre_vacuum_backup_path(root);
        std::fs::create_dir_all(&first).unwrap();
        let second = next_pre_vacuum_backup_path(root);
        assert_ne!(first, second);
        assert!(!second.exists());
        let first_name = first.file_name().unwrap().to_str().unwrap();
        assert!(
            first_name.starts_with(PRE_VACUUM_BACKUP_PREFIX),
            "{first_name}"
        );
        let stamp = first_name.trim_start_matches(PRE_VACUUM_BACKUP_PREFIX);
        assert!(
            stamp.len() >= "YYYYMMDD_HHMMSS_mmm".len(),
            "stamp needs milliseconds: {stamp}"
        );
    }

    #[test]
    fn prune_keeps_newest_only() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        for stamp in ["20260101_000000", "20260811_120000", "20260301_000000"] {
            let p = root.join(format!("{PRE_VACUUM_BACKUP_PREFIX}{stamp}"));
            std::fs::create_dir_all(&p).unwrap();
            std::fs::write(p.join("marker"), stamp).unwrap();
        }
        // Unrelated path must survive.
        std::fs::create_dir_all(root.join("debug")).unwrap();

        let removed = prune_pre_vacuum_backups(root, 1).unwrap();
        assert_eq!(removed, 2);

        let left = list_pre_vacuum_backups(root);
        assert_eq!(left.len(), 1);
        assert!(
            left[0]
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .ends_with("20260811_120000"),
            "newest stamp must be kept: {:?}",
            left[0]
        );
        assert!(root.join("debug").is_dir());
    }

    #[test]
    fn prune_noop_when_at_or_under_keep() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        std::fs::create_dir_all(root.join(format!("{PRE_VACUUM_BACKUP_PREFIX}only"))).unwrap();
        assert_eq!(prune_pre_vacuum_backups(root, 1).unwrap(), 0);
        assert_eq!(list_pre_vacuum_backups(root).len(), 1);
    }

    #[test]
    fn rotate_log_when_over_max() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        let log = root.join("daemon.log");
        {
            let mut f = std::fs::File::create(&log).unwrap();
            f.write_all(&[b'x'; 100]).unwrap();
        }
        assert!(rotate_daemon_log(root, 50).unwrap());
        assert!(!log.exists());
        assert_eq!(
            std::fs::metadata(root.join("daemon.log.1")).unwrap().len(),
            100
        );
        // Second rotation replaces .1
        {
            let mut f = std::fs::File::create(&log).unwrap();
            f.write_all(&[b'y'; 80]).unwrap();
        }
        assert!(rotate_daemon_log(root, 50).unwrap());
        assert_eq!(
            std::fs::metadata(root.join("daemon.log.1")).unwrap().len(),
            80
        );
    }

    #[test]
    fn rotate_skips_small_or_missing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        assert!(!rotate_daemon_log(root, 100).unwrap());
        std::fs::write(root.join("daemon.log"), b"hi").unwrap();
        assert!(!rotate_daemon_log(root, 100).unwrap());
        assert!(root.join("daemon.log").exists());
    }

    #[test]
    fn auto_vacuum_does_not_repeat_until_the_store_really_grows() {
        let mb = |x: f64| (x * 1e6) as u64;
        // Under the threshold: never.
        assert!(!auto_vacuum_due(mb(30.0), None));
        // Over it with nothing recorded, or well past a compact vacuum.
        assert!(auto_vacuum_due(mb(34.1), None));
        assert!(auto_vacuum_due(mb(34.1), Some(mb(8.0))));
        // The field case: 34.1 MB vacuumed to 33.2 MB, then a few writes put
        // it back over the threshold. The next start is not another 2.5
        // minute vacuum.
        assert!(mb(34.1) > AUTO_VACUUM_THRESHOLD_BYTES);
        assert!(!auto_vacuum_due(mb(34.1), Some(mb(33.2))));
        // Nor is a vacuum that left the store over the threshold repeated.
        assert!(!auto_vacuum_due(mb(36.0), Some(mb(35.0))));
        let regrown = mb(33.2) + auto_vacuum_regrow_bytes(Some(mb(33.2)));
        assert!(!auto_vacuum_due(regrown, Some(mb(33.2))));
        // Real growth past the size it left: vacuumed again.
        assert!(auto_vacuum_due(regrown + 1, Some(mb(33.2))));
    }

    #[test]
    fn auto_vacuum_regrow_scales_with_a_large_compacted_store() {
        assert_eq!(auto_vacuum_regrow_bytes(None), AUTO_VACUUM_REGROW_BYTES);
        // A compact store near the old 8 MB floor still uses that floor.
        assert_eq!(
            auto_vacuum_regrow_bytes(Some(8 * 1024 * 1024)),
            AUTO_VACUUM_REGROW_BYTES
        );
        // 72 MB after vacuum: a quarter is 18 MB, so 8 MB of growth is not enough.
        let after = 72 * 1024 * 1024;
        assert_eq!(auto_vacuum_regrow_bytes(Some(after)), after / 4);
        assert!(!auto_vacuum_due(
            after + AUTO_VACUUM_REGROW_BYTES + 1,
            Some(after)
        ));
        assert!(auto_vacuum_due(after + after / 4 + 1, Some(after)));
    }

    #[test]
    fn a_recorded_size_over_the_live_size_is_not_trusted() {
        let mb = |x: f64| (x * 1e6) as u64;
        // A hand-edited u64::MAX would otherwise turn auto-vacuum off for
        // good: the threshold rule applies, as with nothing recorded.
        assert!(auto_vacuum_due(mb(34.1), Some(u64::MAX)));
        assert!(auto_vacuum_due(mb(34.1), Some(mb(34.1) * 2 + 1)));
        assert!(!auto_vacuum_due(mb(30.0), Some(u64::MAX)));
        // Equal to the live size is a store that did not grow: trusted.
        assert!(!auto_vacuum_due(mb(34.1), Some(mb(34.1))));
    }

    #[test]
    fn a_store_a_few_kb_under_its_recorded_size_is_not_vacuumed_again() {
        // A real store can sit a few KB under the size its last vacuum
        // recorded. That size is still trusted, so no vacuum runs.
        let after = AUTO_VACUUM_THRESHOLD_BYTES + 2_000_000;
        assert!(!auto_vacuum_due(after - 4_096, Some(after)));
        assert!(!auto_vacuum_due(after - 1, Some(after)));
        // Twice the live size is the edge of the trusted range.
        let size = AUTO_VACUUM_THRESHOLD_BYTES + 1;
        assert!(!auto_vacuum_due(size, Some(size * 2)));
        assert!(auto_vacuum_due(size, Some(size * 2 + 1)));
    }

    #[test]
    fn the_last_vacuum_size_reads_back_and_junk_is_none() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        assert_eq!(last_vacuum_size(root), None);
        record_vacuum_size(root, 33_200_000);
        assert_eq!(last_vacuum_size(root), Some(33_200_000));
        std::fs::write(root.join(LAST_VACUUM_SIZE_FILE), "not a size").unwrap();
        assert_eq!(last_vacuum_size(root), None);
        std::fs::write(root.join(LAST_VACUUM_SIZE_FILE), " 42\n").unwrap();
        assert_eq!(last_vacuum_size(root), Some(42));
    }

    #[tokio::test]
    async fn startup_skips_the_vacuum_a_store_over_the_threshold_already_had() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        // A live store of 34.1 MB (a sparse file: only its length counts).
        // It is no real store, so a vacuum would fail to open it.
        let live = store_live_path(root);
        std::fs::create_dir_all(&live).unwrap();
        std::fs::File::create(live.join("data"))
            .unwrap()
            .set_len(34_100_000)
            .unwrap();
        record_vacuum_size(root, 33_200_000);
        startup_maintenance(root)
            .await
            .expect("no vacuum runs, so nothing fails");
        assert_eq!(store_size_bytes(root), 34_100_000);
        assert!(list_pre_vacuum_backups(root).is_empty(), "no vacuum ran");
    }

    #[tokio::test]
    async fn startup_skips_backup_prune_while_the_swap_marker_is_present() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        let older = root.join(format!("{PRE_VACUUM_BACKUP_PREFIX}20260101_000000"));
        let newer = root.join(format!("{PRE_VACUUM_BACKUP_PREFIX}20261229_120000"));
        std::fs::create_dir_all(&older).unwrap();
        std::fs::create_dir_all(&newer).unwrap();
        std::fs::write(older.join("marker"), b"clock-went-back").unwrap();
        std::fs::write(newer.join("marker"), b"looks-newer").unwrap();
        // Clock went backwards: the backup named in the marker sorts older.
        std::fs::write(
            root.join(crate::storage::idle_vacuum::SWAP_MARKER_FILE),
            older.file_name().unwrap().to_str().unwrap(),
        )
        .unwrap();

        startup_maintenance(root).await.expect("startup");

        assert!(
            older.is_dir(),
            "the backup named in vacuum.swap must survive prune"
        );
        assert!(newer.is_dir());
        assert_eq!(list_pre_vacuum_backups(root).len(), 2);
    }

    #[tokio::test]
    async fn startup_does_not_vacuum_a_store_that_is_due() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        let live = store_live_path(root);
        std::fs::create_dir_all(&live).unwrap();
        std::fs::File::create(live.join("data"))
            .unwrap()
            .set_len(40_000_000)
            .unwrap();
        // A vacuum would fail to open this fake store. Startup must return
        // without trying, so the daemon can open tracking right away.
        startup_maintenance(root)
            .await
            .expect("startup must not compact");
        assert_eq!(store_size_bytes(root), 40_000_000);
        assert!(list_pre_vacuum_backups(root).is_empty(), "no vacuum ran");
    }

    #[tokio::test]
    async fn two_vacuums_in_the_same_second_both_succeed() {
        let dir = tempfile::tempdir().expect("tempdir");
        {
            let _store = LocalStore::open(dir.path()).await.expect("open");
        }
        assert!(
            crate::storage::wait_for_engine_close(dir.path(), std::time::Duration::from_secs(10))
                .await,
            "store closed"
        );
        LocalStore::vacuum(dir.path()).await.expect("first vacuum");
        LocalStore::vacuum(dir.path())
            .await
            .expect("second vacuum in the same second");
        assert!(
            !dir.path().join("vacuum.tmp").exists(),
            "vacuum.tmp must not be left behind"
        );
        let backups = list_pre_vacuum_backups(dir.path());
        assert_eq!(backups.len(), 1, "{backups:?}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let wal = dir.path().join("stats.surrealkv").join("wal");
            if wal.is_dir() {
                let mode = std::fs::metadata(&wal).unwrap().permissions().mode() & 0o777;
                assert_eq!(mode, 0o700, "wal after vacuum");
            }
        }
    }

    #[test]
    fn dir_size_sums_tree() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        std::fs::create_dir_all(root.join("a/b")).unwrap();
        std::fs::write(root.join("a/b/f"), [0u8; 10]).unwrap();
        std::fs::write(root.join("a/g"), [0u8; 5]).unwrap();
        assert_eq!(dir_size(&root.join("a")), 15);
    }
}
