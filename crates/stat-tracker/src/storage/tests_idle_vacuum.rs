//! Idle auto-vacuum: scheduling, abort, a write during the copy, crash recovery.

use std::sync::atomic::{AtomicBool, Ordering};

use super::idle_vacuum::{
    CompactOutcome, CompactStop, GameIdle, SWAP_MARKER_FILE, VACUUM_TMP_DIR, auto_compact_wanted,
    compact_open_store, recover_interrupted_swap,
};
use super::maintain::{
    AUTO_VACUUM_THRESHOLD_BYTES, auto_vacuum_due, list_pre_vacuum_backups, store_live_path,
};
use super::tests::snap;
use super::*;

#[test]
fn auto_compact_runs_only_when_the_store_is_due_and_the_game_is_stopped() {
    let over = AUTO_VACUUM_THRESHOLD_BYTES + 1;
    assert!(auto_vacuum_due(over, None));
    assert!(auto_compact_wanted(over, None, GameIdle::Stopped));
    assert!(!auto_compact_wanted(over, None, GameIdle::Running));
    assert!(!auto_compact_wanted(over, None, GameIdle::Unknown));
    assert!(!auto_compact_wanted(
        AUTO_VACUUM_THRESHOLD_BYTES,
        None,
        GameIdle::Stopped
    ));
}

async fn store_with_row(dir: &std::path::Path, session: &str) -> LocalStore {
    let store = LocalStore::open(dir).await.expect("open");
    store.insert_match(snap(session, 1)).await.expect("insert");
    store
}

#[tokio::test]
async fn abort_during_copy_keeps_the_live_store() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = store_with_row(dir.path(), "keep").await;
    let abort = AtomicBool::new(false);
    let outcome = compact_open_store(&store, &abort, || {
        abort.store(true, Ordering::Release);
        async {}
    })
    .await
    .expect("abort is not an error");
    assert_eq!(outcome, CompactOutcome::Stopped(CompactStop::Aborted));
    assert!(store_live_path(dir.path()).is_dir());
    assert!(list_pre_vacuum_backups(dir.path()).is_empty());
    let rows = store.get_all_matches().await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].session_id, "keep");
}

#[tokio::test]
async fn a_write_during_the_copy_is_kept() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = store_with_row(dir.path(), "first").await;
    let abort = AtomicBool::new(false);
    let writer = store.clone();
    let wrote = AtomicBool::new(false);
    let outcome = compact_open_store(&store, &abort, || {
        let writer = writer.clone();
        let first = !wrote.swap(true, Ordering::AcqRel);
        async move {
            if first {
                writer
                    .insert_match(snap("during", 2))
                    .await
                    .expect("write during compact");
            }
        }
    })
    .await
    .expect("compact");
    assert!(
        matches!(outcome, CompactOutcome::Swapped { .. }),
        "{outcome:?}"
    );
    let mut ids: Vec<_> = store
        .get_all_matches()
        .await
        .unwrap()
        .into_iter()
        .map(|m| m.session_id)
        .collect();
    ids.sort();
    assert_eq!(ids, ["during", "first"]);
    assert!(
        !dir.path().join(VACUUM_TMP_DIR).exists(),
        "tmp copy cleaned up"
    );
    assert_eq!(list_pre_vacuum_backups(dir.path()).len(), 1);
}

#[tokio::test]
async fn recover_restores_the_live_store_when_the_directory_is_missing() {
    let dir = tempfile::tempdir().expect("tempdir");
    {
        let store = store_with_row(dir.path(), "saved").await;
        drop(store);
        assert!(
            wait_for_engine_close(dir.path(), std::time::Duration::from_secs(10)).await,
            "store closed"
        );
    }
    let live = store_live_path(dir.path());
    let backup = dir.path().join("stats.surrealkv.pre-vacuum-crash");
    std::fs::rename(&live, &backup).unwrap();
    std::fs::write(
        dir.path().join(SWAP_MARKER_FILE),
        "stats.surrealkv.pre-vacuum-crash",
    )
    .unwrap();
    assert!(!live.exists());

    recover_interrupted_swap(dir.path()).expect("recover");
    assert!(live.is_dir(), "live store directory is back");
    let store = LocalStore::open(dir.path()).await.expect("open recovered");
    let rows = store.get_all_matches().await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].session_id, "saved");
}

#[tokio::test]
async fn recover_prefers_a_finished_compact_copy_over_the_backup() {
    let dir = tempfile::tempdir().expect("tempdir");
    {
        let store = store_with_row(dir.path(), "compacted").await;
        drop(store);
        assert!(
            wait_for_engine_close(dir.path(), std::time::Duration::from_secs(10)).await,
            "store closed"
        );
    }
    let live = store_live_path(dir.path());
    let tmp = dir.path().join(VACUUM_TMP_DIR);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::rename(&live, tmp.join("stats.surrealkv")).unwrap();
    // Stale backup from the interrupted first rename: recovery must not
    // need it when the compact copy is already in vacuum.tmp.
    std::fs::create_dir_all(dir.path().join("stats.surrealkv.pre-vacuum-old")).unwrap();
    std::fs::write(
        dir.path().join(SWAP_MARKER_FILE),
        "stats.surrealkv.pre-vacuum-old",
    )
    .unwrap();

    recover_interrupted_swap(dir.path()).expect("recover");
    let store = LocalStore::open(dir.path()).await.expect("open recovered");
    let rows = store.get_all_matches().await.unwrap();
    assert_eq!(rows[0].session_id, "compacted");
}
