//! Which sessions changed since the last snapshot export.
//!
//! Default is [`DirtyState::Full`]. A writer that does not name its
//! sessions, an empty session id, or a vacuum swap all mean Full. Missing
//! a writer is safe: the next snapshot rebuilds everything. Marking the
//! wrong session is not.
//!
//! A generation counter moves on every mark and on a successful clear.
//! An export records the generation it started from and clears only when
//! that generation is unchanged, so a write that races the export stays
//! dirty.

use std::collections::BTreeSet;
use std::sync::{Mutex, MutexGuard};

use super::LocalStore;

/// Full rebuild, or the session ids that changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum DirtyState {
    /// Rebuild every session.
    Full,
    /// Rebuild only these session ids. Empty means nothing is dirty.
    Sessions(BTreeSet<String>),
}

/// Dirty state plus the generation an export started from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct DirtySnapshot {
    pub(super) state: DirtyState,
    pub(super) generation: u64,
}

/// Shared dirty state for one [`LocalStore`]. Clones of the store share it.
pub(super) struct SnapshotDirty {
    inner: Mutex<Inner>,
}

struct Inner {
    state: DirtyState,
    generation: u64,
}

impl SnapshotDirty {
    /// A new store cannot tell what changed: start at Full.
    pub(super) fn new() -> Self {
        Self {
            inner: Mutex::new(Inner {
                state: DirtyState::Full,
                generation: 0,
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn bump(inner: &mut Inner) {
        inner.generation = inner.generation.wrapping_add(1);
    }

    /// Mark the whole store dirty.
    pub(super) fn mark_full(&self) {
        let mut inner = self.lock();
        inner.state = DirtyState::Full;
        Self::bump(&mut inner);
    }

    /// Mark these session ids, unless the state is already Full or an id
    /// is empty. An empty iterator is treated as unknown and becomes Full.
    pub(super) fn mark_sessions<'a>(&self, ids: impl IntoIterator<Item = &'a str>) {
        let mut inner = self.lock();
        if matches!(inner.state, DirtyState::Full) {
            Self::bump(&mut inner);
            return;
        }
        let mut named = false;
        for id in ids {
            named = true;
            if id.is_empty() {
                inner.state = DirtyState::Full;
                Self::bump(&mut inner);
                return;
            }
            if let DirtyState::Sessions(set) = &mut inner.state {
                set.insert(id.to_string());
            }
        }
        if !named {
            inner.state = DirtyState::Full;
        }
        Self::bump(&mut inner);
    }

    /// Copy the current dirty state and generation.
    pub(super) fn snapshot(&self) -> DirtySnapshot {
        let inner = self.lock();
        DirtySnapshot {
            state: inner.state.clone(),
            generation: inner.generation,
        }
    }

    /// Drop the dirty mark only when `generation` still matches. A write
    /// that landed after the snapshot bumped the generation, so the clear
    /// is refused and that write stays dirty.
    pub(super) fn clear_if_generation(&self, generation: u64) -> bool {
        let mut inner = self.lock();
        if inner.generation != generation {
            return false;
        }
        inner.state = DirtyState::Sessions(BTreeSet::new());
        Self::bump(&mut inner);
        true
    }
}

impl LocalStore {
    /// Bump rev and mark the whole store dirty. Default for every writer
    /// that has not opted in.
    pub(super) fn rev_guard(&self) -> super::RevGuard {
        self.snapshot_dirty.mark_full();
        self.begin_write()
    }

    /// Bump rev and mark one session. An empty id is Full.
    pub(super) fn rev_guard_session(&self, session_id: &str) -> super::RevGuard {
        self.rev_guard_sessions(std::iter::once(session_id))
    }

    /// Bump rev and mark these sessions. Empty ids, an empty iterator, or
    /// a store that is already Full stay Full.
    pub(super) fn rev_guard_sessions<'a>(
        &self,
        ids: impl IntoIterator<Item = &'a str>,
    ) -> super::RevGuard {
        self.snapshot_dirty.mark_sessions(ids);
        self.begin_write()
    }

    /// Bump rev without changing dirty state. Only for a dispatcher whose
    /// callees mark dirty themselves (`apply_command` on
    /// `RetryRejectedUploads`). A callee that forgets to mark leaves rev
    /// moved with an empty or stale set; a later rebuild treats a moved
    /// rev with an empty set as Full.
    pub(super) fn rev_guard_dispatch(&self) -> super::RevGuard {
        self.begin_write()
    }

    fn begin_write(&self) -> super::RevGuard {
        self.writes_in_progress
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        self.rev.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        super::RevGuard {
            rev: self.rev.clone(),
            writes: self.writes_in_progress.clone(),
        }
    }

    /// Mark Full after a vacuum swap, or when the live engine is closed
    /// for one. Swap does not move `rev`. Also drops the in-memory cache.
    pub(super) fn mark_snapshot_full(&self) {
        self.snapshot_dirty.mark_full();
        self.invalidate_snapshot_cache();
    }

    /// Dirty state and generation at this moment.
    pub(super) fn snapshot_dirty(&self) -> DirtySnapshot {
        self.snapshot_dirty.snapshot()
    }

    /// Clear dirty state only if no write marked it since `generation`.
    pub(super) fn clear_snapshot_dirty_if(&self, generation: u64) -> bool {
        self.snapshot_dirty.clear_if_generation(generation)
    }
}

/// Session ids from sync claims, or `None` when the set is empty or any
/// claim has a blank session id (those rows are each their own game).
pub(super) fn claim_session_ids(claims: &[super::SyncClaim]) -> Option<Vec<&str>> {
    if claims.is_empty() {
        return None;
    }
    let mut ids = Vec::new();
    for claim in claims {
        if claim.session_id.is_empty() {
            return None;
        }
        ids.push(claim.session_id.as_str());
    }
    Some(ids)
}
