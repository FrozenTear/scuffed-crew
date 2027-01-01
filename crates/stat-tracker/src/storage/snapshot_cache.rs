//! In-memory compact snapshot, rebuilt from dirty sessions when that is
//! cheap and safe. Never written to disk. Dropped on swap, open, and when
//! tracking cannot name a small session set.
//!
//! A rewrite records the dirty generation it started from and publishes
//! the cache under that generation only when no write is in flight and
//! the generation is unchanged. A write that races the rewrite bumps the
//! generation when it marks and again when it commits, so the next
//! rewrite still sees the raced sessions.

use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::export::{EXPORT_PAGE, Keep};
use super::snapshot_dirty::{DirtySnapshot, DirtyState};
use super::{LocalStore, PersonalMatch, Snapshot};

/// More dirty sessions than this falls back to a full rebuild.
pub const DIRTY_SESSION_CAP: usize = 32;

/// While a GUI is open, force a full rebuild this often even if tracking
/// looks clean. Every start does one too. A stop does not: it has 5 s for
/// everything ([`LocalStore::stop_periodic_snapshot_rebuilds`]).
pub const FULL_REBUILD_AFTER: Duration = Duration::from_secs(10 * 60);

/// How the last [`LocalStore::compact_snapshot`] was built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapshotBuild {
    /// Returned the cached snapshot: nothing dirty and rev unchanged.
    CacheHit,
    /// Re-read this many dirty sessions and spliced them into the cache.
    Incremental { dirty: usize },
    /// Walked every stored row.
    Full { dirty: usize },
}

struct Cached {
    snapshot: Snapshot,
    rev: u64,
    generation: u64,
}

struct Inner {
    cached: Option<Cached>,
    last_full: Option<Instant>,
    force_full: bool,
    /// The tracker is stopping: the age of the last full rebuild no longer
    /// forces one.
    stopping: bool,
    last_build: SnapshotBuild,
}

/// Shared cache for one [`LocalStore`]. Clones of the store share it.
pub(super) struct SnapshotCache {
    build: tokio::sync::Mutex<()>,
    inner: Mutex<Inner>,
    #[cfg(test)]
    hold: Mutex<Option<std::sync::Arc<tokio::sync::Notify>>>,
}

impl SnapshotCache {
    pub(super) fn new() -> Self {
        Self {
            build: tokio::sync::Mutex::new(()),
            inner: Mutex::new(Inner {
                cached: None,
                last_full: None,
                force_full: false,
                stopping: false,
                last_build: SnapshotBuild::Full { dirty: 0 },
            }),
            #[cfg(test)]
            hold: Mutex::new(None),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn invalidate(&self) {
        let mut inner = self.lock();
        inner.cached = None;
        inner.force_full = true;
    }

    #[cfg(test)]
    pub(super) fn force_full(&self) {
        self.lock().force_full = true;
    }

    pub(super) fn full_due(&self) -> bool {
        let inner = self.lock();
        if inner.force_full || inner.cached.is_none() {
            return true;
        }
        if inner.stopping {
            return false;
        }
        inner
            .last_full
            .is_none_or(|at| at.elapsed() >= FULL_REBUILD_AFTER)
    }

    pub(super) fn last_build(&self) -> SnapshotBuild {
        self.lock().last_build
    }

    #[cfg(test)]
    pub(super) fn age_last_full(&self, by: Duration) {
        let mut inner = self.lock();
        if let Some(at) = inner.last_full.as_mut() {
            *at = at.checked_sub(by).unwrap_or(*at);
        }
    }

    #[cfg(test)]
    pub(super) fn hold_for_test(&self) -> std::sync::Arc<tokio::sync::Notify> {
        let notify = std::sync::Arc::new(tokio::sync::Notify::new());
        *self.hold.lock().unwrap_or_else(|e| e.into_inner()) = Some(notify.clone());
        notify
    }

    #[cfg(test)]
    async fn wait_if_held(&self) {
        let hold = self.hold.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(notify) = hold {
            notify.notify_waiters();
            notify.notified().await;
        }
    }
}

fn dirty_count(dirty: &DirtySnapshot) -> usize {
    match &dirty.state {
        DirtyState::Full => 0,
        DirtyState::Sessions(ids) => ids.len(),
    }
}

fn incremental_ids(dirty: &DirtySnapshot) -> Option<Vec<String>> {
    match &dirty.state {
        DirtyState::Full => None,
        DirtyState::Sessions(ids) => {
            if ids.is_empty() || ids.len() > DIRTY_SESSION_CAP {
                return None;
            }
            if ids.iter().any(|id| id.is_empty()) {
                return None;
            }
            Some(ids.iter().cloned().collect())
        }
    }
}

async fn kept_rows_for_session(
    store: &LocalStore,
    session_id: &str,
) -> Result<Vec<PersonalMatch>, Box<dyn std::error::Error + Send + Sync>> {
    let mut rows = store.get_session_snapshots(session_id).await?;
    rows.reverse();
    let mut keep = Keep::default();
    for m in rows {
        keep.push(m);
    }
    keep.resolve_accounts();
    Ok(keep.rows)
}

async fn incremental_snapshot(
    store: &LocalStore,
    mut snapshot: Snapshot,
    session_ids: &[String],
) -> Result<Snapshot, Box<dyn std::error::Error + Send + Sync>> {
    snapshot
        .matches
        .retain(|m| !session_ids.iter().any(|id| id == &m.session_id));
    for sid in session_ids {
        snapshot
            .matches
            .extend(kept_rows_for_session(store, sid).await?);
    }
    snapshot.sessions = store.get_all_sessions().await?;
    snapshot.pending_deletes = store.get_pending_tombstones().await?;
    super::export::sort_snapshot(&mut snapshot);
    Ok(snapshot)
}

impl LocalStore {
    /// The compact snapshot. Uses the in-memory cache when dirty is a small
    /// session set and the cache is valid; otherwise a full rebuild.
    pub async fn compact_snapshot(
        &self,
    ) -> Result<Snapshot, Box<dyn std::error::Error + Send + Sync>> {
        let _one = self.snapshot_cache.build.lock().await;
        let dirty = self.snapshot_dirty();
        let rev = self.rev();
        let count = dirty_count(&dirty);

        if let Some(hit) = self.cache_hit(&dirty, rev) {
            self.snapshot_cache.lock().last_build = SnapshotBuild::CacheHit;
            tracing::debug!(
                target: "scuffed_stat_tracker",
                incremental = false,
                cache_hit = true,
                dirty = count,
                "live snapshot rebuilt"
            );
            return Ok(hit);
        }

        #[cfg(test)]
        self.snapshot_cache.wait_if_held().await;

        let want_incremental = !self.snapshot_cache.full_due()
            && incremental_ids(&dirty).is_some()
            && self.snapshot_cache.lock().cached.is_some();

        if want_incremental {
            let ids = incremental_ids(&dirty).expect("checked");
            let cached = self
                .snapshot_cache
                .lock()
                .cached
                .as_ref()
                .map(|c| c.snapshot.clone());
            if let Some(cached) = cached {
                match incremental_snapshot(self, cached, &ids).await {
                    Ok(snapshot) => {
                        self.publish_cache(snapshot.clone(), rev, dirty.generation, false);
                        self.snapshot_cache.lock().last_build =
                            SnapshotBuild::Incremental { dirty: ids.len() };
                        tracing::debug!(
                            target: "scuffed_stat_tracker",
                            incremental = true,
                            dirty = ids.len(),
                            "live snapshot rebuilt"
                        );
                        return Ok(snapshot);
                    }
                    Err(err) => {
                        tracing::debug!(
                            target: "scuffed_stat_tracker",
                            error = %err,
                            "incremental snapshot failed; falling back to a full rebuild"
                        );
                    }
                }
            }
        }

        let snapshot = self.compact_snapshot_paged(EXPORT_PAGE).await?;
        self.publish_cache(snapshot.clone(), rev, dirty.generation, true);
        self.snapshot_cache.lock().last_build = SnapshotBuild::Full { dirty: count };
        tracing::debug!(
            target: "scuffed_stat_tracker",
            incremental = false,
            dirty = count,
            "live snapshot rebuilt"
        );
        Ok(snapshot)
    }

    fn cache_hit(&self, dirty: &DirtySnapshot, rev: u64) -> Option<Snapshot> {
        if !self.snapshot_writes_quiet() || self.snapshot_cache.full_due() {
            return None;
        }
        let inner = self.snapshot_cache.lock();
        let cached = inner.cached.as_ref()?;
        match &dirty.state {
            DirtyState::Sessions(ids) if ids.is_empty() && cached.rev == rev => {
                Some(cached.snapshot.clone())
            }
            DirtyState::Sessions(_)
                if cached.generation == dirty.generation && cached.rev == rev =>
            {
                Some(cached.snapshot.clone())
            }
            _ => None,
        }
    }

    fn publish_cache(&self, snapshot: Snapshot, rev: u64, generation: u64, full: bool) {
        // Same rule as dirty clear: a write still in flight, or one that
        // committed after this rebuild started, must not publish a cache
        // that looks current.
        if !self.snapshot_writes_quiet() {
            return;
        }
        if self.snapshot_dirty().generation != generation {
            return;
        }
        let mut inner = self.snapshot_cache.lock();
        inner.cached = Some(Cached {
            snapshot,
            rev,
            generation,
        });
        if full {
            inner.last_full = Some(Instant::now());
            inner.force_full = false;
        }
    }

    /// True when the next rewrite must full-rebuild: empty cache, forced
    /// full, or the last full rebuild is older than [`FULL_REBUILD_AFTER`]
    /// and the tracker is not stopping.
    pub fn snapshot_full_rebuild_due(&self) -> bool {
        self.snapshot_cache.full_due()
    }

    /// Next [`Self::compact_snapshot`] full-rebuilds.
    #[cfg(test)]
    pub(super) fn force_snapshot_full_rebuild(&self) {
        self.snapshot_cache.force_full();
    }

    /// The tracker is stopping: from now on a snapshot reads only the games
    /// that changed, however old the last full rebuild is. The next start
    /// rebuilds the whole file. Without a usable cache it is still a full one.
    pub fn stop_periodic_snapshot_rebuilds(&self) {
        self.snapshot_cache.lock().stopping = true;
    }

    /// How the last compact snapshot was built.
    pub fn last_snapshot_build(&self) -> SnapshotBuild {
        self.snapshot_cache.last_build()
    }

    /// Drop the cache after a vacuum swap. Swap does not move `rev`.
    pub(super) fn invalidate_snapshot_cache(&self) {
        self.snapshot_cache.invalidate();
    }

    #[cfg(test)]
    pub(super) fn age_last_full_rebuild_for_test(&self, by: Duration) {
        self.snapshot_cache.age_last_full(by);
    }

    #[cfg(test)]
    pub(super) fn hold_snapshot_build_for_test(&self) -> std::sync::Arc<tokio::sync::Notify> {
        self.snapshot_cache.hold_for_test()
    }
}
