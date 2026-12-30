//! Tests for idle auto-vacuum scheduling, next to `idle_vacuum.rs`.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use super::idle_vacuum::{DUE_CHECK_EVERY, IdleVacuum, RETRY_BACKOFF};
use crate::*;

#[test]
fn idle_compact_does_not_start_when_the_game_state_is_unknown() {
    assert!(!storage::idle_vacuum::auto_compact_wanted(
        storage::maintain::AUTO_VACUUM_THRESHOLD_BYTES + 1,
        None,
        storage::idle_vacuum::GameIdle::Unknown,
    ));
    let mut gate = detect::game_running::GameProcessGate::new(&[]);
    assert!(!gate.confirmed_stopped());
}

#[tokio::test]
async fn a_recent_due_check_skips_the_store_walk() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    let mut idle = IdleVacuum::new();
    let mut gate = detect::game_running::GameProcessGate::new(&["no-such-process-zzz.exe".into()]);
    let now = Instant::now();
    idle.tick_at(&store, dir.path(), &mut gate, now);
    assert!(idle.last_due_check.is_some());
    idle.tick_at(&store, dir.path(), &mut gate, now + Duration::from_secs(3));
    assert_eq!(idle.last_due_check, Some(now));
}

fn make_store_due(data_dir: &std::path::Path) {
    let live = data_dir.join("stats.surrealkv");
    std::fs::File::create(live.join("due-size"))
        .unwrap()
        .set_len(storage::maintain::AUTO_VACUUM_THRESHOLD_BYTES + 1)
        .unwrap();
}

async fn wait_until_compact_stops(store: &storage::LocalStore) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while store.compact_task_running() {
        assert!(
            Instant::now() < deadline,
            "compact task did not finish after abort"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn backoff_holds_after_an_unsuccessful_attempt() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    make_store_due(dir.path());
    let mut idle = IdleVacuum::new();
    let mut gate = detect::game_running::GameProcessGate::new(&["no-such-process-zzz.exe".into()]);
    let started = Instant::now();
    idle.tick_at(&store, dir.path(), &mut gate, started);
    assert!(
        store.compact_task_running(),
        "a due idle store must start a compact"
    );
    store.compact_abort().store(true, Ordering::Release);
    wait_until_compact_stops(&store).await;
    assert!(
        idle.last_outcome_failed.load(Ordering::Acquire),
        "an aborted compact is unsuccessful"
    );

    // Past the 60 s due-check gap, still inside the 5 min retry backoff.
    let during_backoff = started + DUE_CHECK_EVERY + Duration::from_secs(1);
    idle.tick_at(&store, dir.path(), &mut gate, during_backoff);
    assert!(
        !store.compact_task_running(),
        "a tick inside RETRY_BACKOFF must not start a new compact"
    );
    assert_eq!(
        idle.last_due_check,
        Some(started),
        "a tick inside RETRY_BACKOFF must not run a new due check"
    );

    let after_backoff = during_backoff + RETRY_BACKOFF + Duration::from_secs(1);
    idle.tick_at(&store, dir.path(), &mut gate, after_backoff);
    assert_eq!(
        idle.last_due_check,
        Some(after_backoff),
        "a tick after RETRY_BACKOFF must run a new due check"
    );
    assert!(
        store.compact_task_running(),
        "a tick after RETRY_BACKOFF must start a new compact"
    );
    store.compact_abort().store(true, Ordering::Release);
    wait_until_compact_stops(&store).await;
}
