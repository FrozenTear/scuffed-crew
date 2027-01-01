//! A clean-up that goes wrong leaves the member's store as it was: a copy
//! that misses a row, a store that does not open again, a clock set back, a
//! full disk.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::idle_vacuum::{
    CompactOutcome, CompactStop, EDIT_QUIET, SWAP_MARKER_FILE, VACUUM_TMP_DIR, compact_open_store,
    compact_open_store_with, make_checked_copy,
};
use super::maintain::{PRE_VACUUM_BACKUP_PREFIX, list_pre_vacuum_backups};
use super::tests::snap;
use super::tests_vacuum_faults::{Fault, arm, set_free_bytes};
use super::*;

async fn two_games(dir: &Path) -> LocalStore {
    let store = LocalStore::open(dir).await.expect("open");
    for sid in ["one", "two"] {
        store.insert_match(snap(sid, 1)).await.expect("insert");
    }
    store
}

async fn close(store: LocalStore, dir: &Path) {
    drop(store);
    assert!(wait_for_engine_close(dir, Duration::from_secs(10)).await);
}

/// Both games are there, nothing was swapped and nothing is left behind.
async fn assert_untouched(store: &LocalStore, dir: &Path) {
    let mut ids: Vec<String> = store
        .get_all_matches()
        .await
        .unwrap()
        .into_iter()
        .map(|m| m.session_id)
        .collect();
    ids.sort();
    assert_eq!(ids, ["one", "two"]);
    assert!(list_pre_vacuum_backups(dir).is_empty());
    assert!(!dir.join(VACUUM_TMP_DIR).exists());
    assert!(!dir.join(SWAP_MARKER_FILE).exists());
}

async fn idle(store: &LocalStore) -> Result<CompactOutcome, String> {
    compact_open_store(store, &AtomicBool::new(false), || async {})
        .await
        .map_err(|e| e.to_string())
}

#[tokio::test]
async fn a_copy_that_misses_a_row_is_not_swapped_in() {
    let dir = tempfile::tempdir().unwrap();
    let store = two_games(dir.path()).await;
    arm(dir.path(), Fault::LoseRow);
    let err = idle(&store).await.expect_err("idle clean-up");
    assert!(err.contains("did not verify"), "{err}");
    assert_untouched(&store, dir.path()).await;
    close(store, dir.path()).await;

    arm(dir.path(), Fault::LoseRow);
    let err = LocalStore::vacuum(dir.path())
        .await
        .expect_err("manual clean-up")
        .to_string();
    assert!(err.contains("did not verify"), "{err}");
    let store = LocalStore::open(dir.path()).await.unwrap();
    assert_untouched(&store, dir.path()).await;
}

#[tokio::test]
async fn a_full_disk_stops_both_before_they_copy() {
    let dir = tempfile::tempdir().unwrap();
    let store = two_games(dir.path()).await;
    set_free_bytes(dir.path(), 1000);
    let err = idle(&store).await.expect_err("idle clean-up");
    assert!(err.contains("not enough free disk space"), "{err}");
    assert_untouched(&store, dir.path()).await;
    close(store, dir.path()).await;

    let err = LocalStore::vacuum(dir.path())
        .await
        .expect_err("manual clean-up")
        .to_string();
    assert!(err.contains("not enough free disk space"), "{err}");
    let store = LocalStore::open(dir.path()).await.unwrap();
    assert_untouched(&store, dir.path()).await;
}

#[tokio::test]
async fn the_old_store_goes_back_when_the_new_one_does_not_open() {
    let dir = tempfile::tempdir().unwrap();
    let store = two_games(dir.path()).await;
    // Only the old directory has this file.
    std::fs::write(dir.path().join("stats.surrealkv/old"), b"").unwrap();
    arm(dir.path(), Fault::Reopen);
    let err = idle(&store).await.expect_err("the new store did not open");
    assert!(err.contains("injected reopen failure"), "{err}");
    assert!(dir.path().join("stats.surrealkv/old").exists());
    assert!(!store.swap_in_progress());
    assert_untouched(&store, dir.path()).await;

    // Still usable, and the next clean-up works.
    store.insert_match(snap("three", 2)).await.unwrap();
    assert!(matches!(
        idle(&store).await.unwrap(),
        CompactOutcome::Swapped { matches: 3, .. }
    ));
}

#[tokio::test]
async fn a_store_that_never_opens_again_waits_for_the_restart() {
    let dir = tempfile::tempdir().unwrap();
    let store = two_games(dir.path()).await;
    arm(dir.path(), Fault::Reopen);
    arm(dir.path(), Fault::Reopen);
    idle(&store).await.expect_err("neither store opened");
    assert!(store.swap_in_progress(), "the daemon restarts on this");
    let read = tokio::time::timeout(Duration::from_millis(50), store.get_all_matches()).await;
    assert!(read.is_err(), "a read waits, it does not panic");

    // What the restarted tracker finds.
    close(store, dir.path()).await;
    let store = LocalStore::open(dir.path()).await.unwrap();
    assert_untouched(&store, dir.path()).await;
}

#[tokio::test]
async fn a_clock_set_back_does_not_delete_the_backup_just_made() {
    let dir = tempfile::tempdir().unwrap();
    let store = two_games(dir.path()).await;
    let later = |ms: u32| {
        let name = format!("{PRE_VACUUM_BACKUP_PREFIX}29991231_235959_{ms:03}");
        std::fs::create_dir_all(dir.path().join(&name)).unwrap();
        name
    };
    let assert_kept_own = |old: &str| {
        let left = list_pre_vacuum_backups(dir.path());
        assert_eq!(left.len(), 1, "{left:?}");
        assert!(!left[0].ends_with(old), "{left:?}");
        assert!(left[0].join("LOCK").exists(), "a real store: {left:?}");
    };
    let old = later(1);
    idle(&store).await.expect("idle clean-up");
    assert_kept_own(&old);
    close(store, dir.path()).await;

    let old = later(2);
    LocalStore::vacuum(dir.path())
        .await
        .expect("manual clean-up");
    assert_kept_own(&old);
}

/// The copy starts again only once the member has stopped editing.
#[tokio::test]
async fn an_edit_pauses_the_copy() {
    let dir = tempfile::tempdir().unwrap();
    let store = two_games(dir.path()).await;
    let snapshots = std::sync::Mutex::new(Vec::new());
    let edited = std::sync::Mutex::new(None);
    let outcome = compact_open_store_with(
        &store,
        &AtomicBool::new(false),
        || {
            snapshots.lock().unwrap().push(std::time::Instant::now());
            async {}
        },
        || async {
            if edited.lock().unwrap().is_none() {
                store.insert_match(snap("three", 2)).await.unwrap();
                *edited.lock().unwrap() = Some(std::time::Instant::now());
            }
        },
    )
    .await
    .unwrap();
    assert!(
        matches!(outcome, CompactOutcome::Swapped { matches: 3, .. }),
        "{outcome:?}"
    );
    let (snapshots, edited) = (
        snapshots.into_inner().unwrap(),
        edited.into_inner().unwrap(),
    );
    assert_eq!(snapshots.len(), 2);
    assert!(snapshots[1].duration_since(edited.unwrap()) >= EDIT_QUIET);
}

/// Edits keep landing, so the pause would never end by itself: only the game
/// start ends it.
#[tokio::test]
async fn a_game_start_ends_the_pause() {
    let dir = tempfile::tempdir().unwrap();
    let store = two_games(dir.path()).await;
    let abort = AtomicBool::new(false);
    let compact = compact_open_store(&store, &abort, || async {
        store.insert_match(snap("three", 2)).await.unwrap();
    });
    let edits = async {
        let start = std::time::Instant::now();
        loop {
            store.insert_match(snap("three", 2)).await.unwrap();
            if start.elapsed() > EDIT_QUIET * 3 {
                abort.store(true, Ordering::Release);
            }
            tokio::time::sleep(EDIT_QUIET / 20).await;
        }
    };
    let outcome = tokio::select! {
        outcome = compact => outcome.unwrap(),
        () = edits => unreachable!(),
        () = tokio::time::sleep(Duration::from_secs(20)) => panic!("still in the pause"),
    };
    assert_eq!(outcome, CompactOutcome::Stopped(CompactStop::Aborted));
    assert!(list_pre_vacuum_backups(dir.path()).is_empty());
}

/// An edit makes the copy out of date, so the rest of it is not written.
#[tokio::test]
async fn an_edit_stops_the_copy_before_it_is_complete() {
    let dir = tempfile::tempdir().unwrap();
    let store = two_games(dir.path()).await;
    let raw = store.raw_rows().await.unwrap();
    let err = make_checked_copy(dir.path(), &raw, &AtomicBool::new(false), &|| true)
        .await
        .expect_err("the copy went on after an edit")
        .to_string();
    assert_eq!(err, "aborted");
    assert_untouched(&store, dir.path()).await;
}

/// Rows are copied by record id, so two session rows of one game both stay
/// and the count agrees.
#[tokio::test]
async fn two_session_rows_of_one_game_do_not_stop_it() {
    let dir = tempfile::tempdir().unwrap();
    let store = two_games(dir.path()).await;
    for id in ["a", "b"] {
        store
            .write("CREATE $rid SET session_id = 'one'")
            .bind(("rid", surrealdb_types::RecordId::new("match_session", id)))
            .await
            .unwrap();
    }
    let before = store.raw_rows().await.unwrap();
    assert!(matches!(
        idle(&store).await.expect("idle clean-up"),
        CompactOutcome::Swapped { sessions: 2, .. }
    ));
    close(store, dir.path()).await;
    LocalStore::vacuum(dir.path())
        .await
        .expect("manual clean-up");
    let store = LocalStore::open(dir.path()).await.unwrap();
    assert_eq!(store.raw_rows().await.unwrap(), before);
}
