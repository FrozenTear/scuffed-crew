//! What the snapshot of a stop reads: the changed games, not every row.

use super::snapshot_cache::{FULL_REBUILD_AFTER, SnapshotBuild};
use super::snapshot_dirty::DirtyState;
use super::tests::snap;
use super::*;

async fn exported() -> (tempfile::TempDir, LocalStore) {
    let dir = tempfile::tempdir().unwrap();
    let store = LocalStore::open(dir.path()).await.unwrap();
    for sid in ["s1", "s2"] {
        store.insert_match(snap(sid, 1)).await.unwrap();
    }
    store.export_snapshot(dir.path()).await.unwrap();
    (dir, store)
}

#[tokio::test]
async fn a_stop_after_a_long_run_reads_only_the_changed_game() {
    let (_dir, store) = exported().await;
    store.age_last_full_rebuild_for_test(FULL_REBUILD_AFTER * 2);
    store.insert_match(snap("s2", 9)).await.unwrap();
    store.stop_periodic_snapshot_rebuilds();
    let stop = store.compact_snapshot().await.unwrap();
    assert_eq!(
        store.last_snapshot_build(),
        SnapshotBuild::Incremental { dirty: 1 }
    );
    let full = store.compact_snapshot_paged(500).await.unwrap();
    assert_eq!(stop.matches, full.matches);
    assert!(stop.matches.iter().any(|m| m.elims == 9));
}

#[tokio::test]
async fn a_stop_after_a_store_swap_still_reads_everything() {
    let (_dir, store) = exported().await;
    store.mark_snapshot_full();
    store.stop_periodic_snapshot_rebuilds();
    assert!(store.snapshot_full_rebuild_due());
    store.compact_snapshot().await.unwrap();
    assert!(matches!(
        store.last_snapshot_build(),
        SnapshotBuild::Full { .. }
    ));
}

/// The daemon asks for the move at every start, after the start's export.
/// With nothing to move, no game counts as changed.
#[tokio::test]
async fn a_start_with_no_timeline_to_move_leaves_no_game_changed() {
    let (dir, store) = exported().await;
    let backup = TimelineBackup::Ready(None);
    store.migrate_timeline_if_needed(&backup).await.unwrap();
    store.export_snapshot(dir.path()).await.unwrap();
    let rev = store.rev();
    store
        .migrate_timeline_if_needed(&TimelineBackup::NotNeeded)
        .await
        .unwrap();
    assert_eq!(store.rev(), rev);
    assert_eq!(
        store.snapshot_dirty().state,
        DirtyState::Sessions(Default::default())
    );
}
