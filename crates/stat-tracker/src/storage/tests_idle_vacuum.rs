//! Idle auto-vacuum: scheduling, abort, a write during the copy, crash recovery.

use std::sync::atomic::{AtomicBool, Ordering};

use super::idle_vacuum::{
    CompactOutcome, CompactStop, GameIdle, SWAP_MARKER_FILE, VACUUM_TMP_DIR, auto_compact_wanted,
    compact_open_store, compact_open_store_with, marker_backup, recover_interrupted_swap,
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
async fn a_write_during_the_snapshot_is_kept() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = store_with_row(dir.path(), "first").await;
    let abort = AtomicBool::new(false);
    let writer = store.clone();
    let wrote = AtomicBool::new(false);
    let outcome = compact_open_store_with(
        &store,
        &abort,
        || {
            let writer = writer.clone();
            let first = !wrote.swap(true, Ordering::AcqRel);
            async move {
                if first {
                    writer
                        .insert_match(snap("during-snap", 3))
                        .await
                        .expect("write during snapshot");
                }
            }
        },
        || async {},
    )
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
    assert_eq!(ids, ["during-snap", "first"]);
}

#[tokio::test]
async fn an_in_progress_write_blocks_the_swap() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = store_with_row(dir.path(), "held").await;
    let _guard = store.rev_guard();
    let abort = AtomicBool::new(false);
    let result = compact_open_store(&store, &abort, || async {}).await;
    assert!(
        result.is_err() || matches!(result, Ok(CompactOutcome::Stopped(_))),
        "{result:?}"
    );
    assert!(list_pre_vacuum_backups(dir.path()).is_empty());
    drop(_guard);
    let rows = store.get_all_matches().await.unwrap();
    assert_eq!(rows[0].session_id, "held");
}

#[tokio::test]
async fn compact_preserves_match_record_ids() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = store_with_row(dir.path(), "id-keep").await;
    let before = store.get_all_matches_raw().await.unwrap();
    let id = before[0].id.clone().expect("id");
    let abort = AtomicBool::new(false);
    let outcome = compact_open_store(&store, &abort, || async {})
        .await
        .expect("compact");
    assert!(matches!(outcome, CompactOutcome::Swapped { .. }));
    let after = store.get_all_matches_raw().await.unwrap();
    assert_eq!(after[0].id.as_ref(), Some(&id));
    store
        .mark_synced(&SyncClaim::capture(&after))
        .await
        .expect("mark by preserved id");
    let synced = store.get_all_matches_raw().await.unwrap();
    assert!(synced[0].synced);
}

#[tokio::test]
async fn recover_does_not_run_without_the_swap_marker() {
    let dir = tempfile::tempdir().expect("tempdir");
    {
        let store = store_with_row(dir.path(), "old").await;
        drop(store);
        assert!(
            wait_for_engine_close(dir.path(), std::time::Duration::from_secs(10)).await,
            "store closed"
        );
    }
    let live = store_live_path(dir.path());
    let backup = dir.path().join("stats.surrealkv.pre-vacuum-kept");
    std::fs::rename(&live, &backup).unwrap();
    recover_interrupted_swap(dir.path()).expect("no marker");
    assert!(
        !live.exists(),
        "must not resurrect a backup without a marker"
    );
    assert!(backup.is_dir());
}

#[tokio::test]
async fn recover_does_not_promote_an_unfinished_vacuum_tmp() {
    let dir = tempfile::tempdir().expect("tempdir");
    {
        let store = store_with_row(dir.path(), "live-row").await;
        drop(store);
        assert!(
            wait_for_engine_close(dir.path(), std::time::Duration::from_secs(10)).await,
            "store closed"
        );
    }
    let live = store_live_path(dir.path());
    let backup = dir.path().join("stats.surrealkv.pre-vacuum-crash");
    std::fs::rename(&live, &backup).unwrap();
    let tmp = dir.path().join(VACUUM_TMP_DIR).join("stats.surrealkv");
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("partial"), b"no").unwrap();
    std::fs::write(
        dir.path().join(SWAP_MARKER_FILE),
        "stats.surrealkv.pre-vacuum-crash",
    )
    .unwrap();

    recover_interrupted_swap(dir.path()).expect("recover");
    let store = LocalStore::open(dir.path()).await.expect("open recovered");
    let rows = store.get_all_matches().await.unwrap();
    assert_eq!(rows[0].session_id, "live-row");
}

#[tokio::test]
async fn force_clear_does_not_let_the_next_open_restore_a_backup() {
    let dir = tempfile::tempdir().expect("tempdir");
    {
        let store = store_with_row(dir.path(), "gone").await;
        drop(store);
        assert!(
            wait_for_engine_close(dir.path(), std::time::Duration::from_secs(10)).await,
            "store closed"
        );
    }
    let backup = dir.path().join("stats.surrealkv.pre-vacuum-old");
    std::fs::rename(store_live_path(dir.path()), &backup).unwrap();
    // Put a live store back so force_clear has something to remove, and
    // leave the old backup in place as a real clear does today.
    {
        let store = store_with_row(dir.path(), "current").await;
        drop(store);
        assert!(
            wait_for_engine_close(dir.path(), std::time::Duration::from_secs(10)).await,
            "store closed"
        );
    }
    force_clear_data_dir(dir.path()).unwrap();
    assert!(!dir.path().join(SWAP_MARKER_FILE).exists());
    assert!(!dir.path().join(VACUUM_TMP_DIR).exists());
    let store = LocalStore::open(dir.path())
        .await
        .expect("open after clear");
    assert!(store.get_all_matches().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_second_open_cannot_clean_the_owners_vacuum_tmp() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = store_with_row(dir.path(), "owner").await;
    let tmp = dir.path().join(VACUUM_TMP_DIR);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("marker"), b"in-progress").unwrap();
    match LocalStore::open(dir.path()).await {
        Ok(_) => panic!("second open must fail while the owner holds the store"),
        Err(err) => assert!(is_store_busy(err.as_ref()), "{err}"),
    }
    assert!(tmp.join("marker").exists(), "busy open must not clean tmp");
    drop(store);
}

#[tokio::test]
async fn a_failed_swap_reopens_a_usable_store() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = store_with_row(dir.path(), "survive").await;
    tests_vacuum_faults::arm(dir.path(), tests_vacuum_faults::Fault::Swap);
    let abort = AtomicBool::new(false);
    let err = compact_open_store(&store, &abort, || async {})
        .await
        .expect_err("injected failure");
    assert!(err.to_string().contains("injected swap failure"), "{err}");
    let rows = store.get_all_matches().await.unwrap();
    assert_eq!(rows[0].session_id, "survive");
    store
        .insert_match(snap("after", 4))
        .await
        .expect("store still writable");
}

#[tokio::test]
async fn open_does_not_create_an_empty_store_while_the_swap_marker_is_present() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join(SWAP_MARKER_FILE), "missing-backup").unwrap();
    match LocalStore::open(dir.path()).await {
        Ok(_) => panic!("must not create an empty store while the marker is present"),
        Err(err) => assert!(
            err.to_string().contains("swap marker")
                || err.to_string().contains("not creating an empty store"),
            "{err}"
        ),
    }
    assert!(!store_live_path(dir.path()).exists());
}

#[cfg(unix)]
#[tokio::test]
async fn stats_owner_is_created_private() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().expect("tempdir");
    let _store = LocalStore::open(dir.path()).await.unwrap();
    let mode = std::fs::metadata(dir.path().join("stats.owner"))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600);
}

#[test]
fn marker_backup_accepts_only_a_plain_pre_vacuum_name() {
    let dir = tempfile::tempdir().expect("tempdir");
    let good = "stats.surrealkv.pre-vacuum-ok";
    std::fs::create_dir_all(dir.path().join(good)).unwrap();
    std::fs::write(dir.path().join(SWAP_MARKER_FILE), good).unwrap();
    assert_eq!(
        marker_backup(dir.path()).as_deref(),
        Some(dir.path().join(good).as_path())
    );

    for bad in [
        "../stats.surrealkv.pre-vacuum-ok",
        "stats.surrealkv.pre-vacuum-ok/../other",
        "stats.surrealkv",
        "vacuum.tmp",
        "other-backup",
        "",
    ] {
        std::fs::write(dir.path().join(SWAP_MARKER_FILE), bad).unwrap();
        assert!(
            marker_backup(dir.path()).is_none(),
            "must reject marker name {bad:?}"
        );
    }
}

#[tokio::test]
async fn abort_during_snapshot_gives_up_without_waiting_out_the_hook() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = store_with_row(dir.path(), "snap-abort").await;
    let abort = AtomicBool::new(false);
    let started = std::time::Instant::now();
    let outcome = compact_open_store_with(
        &store,
        &abort,
        || {
            abort.store(true, Ordering::Release);
            async {
                tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            }
        },
        || async {},
    )
    .await
    .expect("compact");
    assert!(
        matches!(outcome, CompactOutcome::Stopped(CompactStop::Aborted)),
        "{outcome:?}"
    );
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "snapshot abort must not wait out the hook: {:?}",
        started.elapsed()
    );
    let rows = store.get_all_matches().await.unwrap();
    assert_eq!(rows[0].session_id, "snap-abort");
}

#[tokio::test]
async fn wait_idle_compact_does_not_hard_abort_a_running_task() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LocalStore::open(dir.path()).await.unwrap();
    let finished = std::sync::Arc::new(AtomicBool::new(false));
    let flag = finished.clone();
    store.set_compact_task(tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        flag.store(true, Ordering::Release);
    }));
    store.abort_idle_compact();
    store
        .wait_idle_compact(std::time::Duration::from_millis(20))
        .await;
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    assert!(
        finished.load(Ordering::Acquire),
        "a compact wait timeout must detach, not hard-abort"
    );
}
