//! Tests for idle auto-vacuum scheduling, next to `idle_vacuum.rs`.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use super::idle_vacuum::{
    CompactBusy, DUE_CHECK_EVERY, IdleVacuum, RETRY_BACKOFF, restart_if_store_lost,
};
use crate::*;

#[tokio::test]
async fn idle_compact_does_not_start_when_the_game_state_is_unknown() {
    assert!(!storage::idle_vacuum::auto_compact_wanted(
        storage::maintain::AUTO_VACUUM_THRESHOLD_BYTES + 1,
        None,
        storage::idle_vacuum::GameIdle::Unknown,
    ));
    let mut gate = detect::game_running::GameProcessGate::new(&[]);
    assert!(!gate.confirmed_stopped().await);
}

#[tokio::test]
async fn a_recent_due_check_skips_the_store_walk() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    let mut idle = IdleVacuum::new();
    let mut gate = detect::game_running::GameProcessGate::new(&["no-such-process-zzz.exe".into()]);
    let now = Instant::now();
    idle.tick_at(&store, dir.path(), &mut gate, CompactBusy::default(), now)
        .await;
    assert!(idle.last_due_check.is_some());
    idle.tick_at(
        &store,
        dir.path(),
        &mut gate,
        CompactBusy::default(),
        now + Duration::from_secs(3),
    )
    .await;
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
    idle.tick_at(
        &store,
        dir.path(),
        &mut gate,
        CompactBusy::default(),
        started,
    )
    .await;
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
    idle.tick_at(
        &store,
        dir.path(),
        &mut gate,
        CompactBusy::default(),
        during_backoff,
    )
    .await;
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
    idle.tick_at(
        &store,
        dir.path(),
        &mut gate,
        CompactBusy::default(),
        after_backoff,
    )
    .await;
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

async fn due_idle() -> (
    tempfile::TempDir,
    storage::LocalStore,
    IdleVacuum,
    detect::game_running::GameProcessGate,
) {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    make_store_due(dir.path());
    let idle = IdleVacuum::new();
    let gate = detect::game_running::GameProcessGate::new(&["no-such-process-zzz.exe".into()]);
    (dir, store, idle, gate)
}

#[tokio::test]
async fn compact_does_not_start_while_a_session_is_active() {
    let (dir, store, mut idle, mut gate) = due_idle().await;
    idle.tick_at(
        &store,
        dir.path(),
        &mut gate,
        CompactBusy {
            session_open: true,
            ..CompactBusy::default()
        },
        Instant::now(),
    )
    .await;
    assert!(
        !store.compact_task_running(),
        "an open session must keep idle compact from starting"
    );
}

#[tokio::test]
async fn compact_does_not_start_while_a_capture_is_in_flight() {
    let (dir, store, mut idle, mut gate) = due_idle().await;
    idle.tick_at(
        &store,
        dir.path(),
        &mut gate,
        CompactBusy {
            capture_in_flight: true,
            ..CompactBusy::default()
        },
        Instant::now(),
    )
    .await;
    assert!(
        !store.compact_task_running(),
        "a capture in flight must keep idle compact from starting"
    );
}

#[tokio::test]
async fn a_running_compact_aborts_when_a_session_appears() {
    let (dir, store, mut idle, mut gate) = due_idle().await;
    let now = Instant::now();
    idle.tick_at(&store, dir.path(), &mut gate, CompactBusy::default(), now)
        .await;
    assert!(store.compact_task_running(), "compact started");
    idle.tick_at(
        &store,
        dir.path(),
        &mut gate,
        CompactBusy {
            session_open: true,
            ..CompactBusy::default()
        },
        now + Duration::from_secs(1),
    )
    .await;
    assert!(
        store.compact_abort().load(Ordering::Acquire),
        "an open session must abort a running compact"
    );
    wait_until_compact_stops(&store).await;
}

#[tokio::test]
async fn a_running_compact_aborts_when_a_capture_appears() {
    let (dir, store, mut idle, mut gate) = due_idle().await;
    let now = Instant::now();
    idle.tick_at(&store, dir.path(), &mut gate, CompactBusy::default(), now)
        .await;
    assert!(store.compact_task_running(), "compact started");
    idle.tick_at(
        &store,
        dir.path(),
        &mut gate,
        CompactBusy {
            capture_in_flight: true,
            ..CompactBusy::default()
        },
        now + Duration::from_secs(1),
    )
    .await;
    assert!(
        store.compact_abort().load(Ordering::Acquire),
        "a capture in flight must abort a running compact"
    );
    wait_until_compact_stops(&store).await;
}

/// A compact that ends with the store still closed restarts the tracker,
/// unless it is stopping anyway.
#[tokio::test]
async fn a_store_that_did_not_open_again_restarts_the_tracker() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    restart_if_store_lost(&store, false, || panic!("the store is open"));

    // Held with the live engine closed, as a failed reopen leaves it.
    let release = store.hold_swap_for_test();
    let abort = store.compact_abort();
    let compact_store = store.clone();
    store.set_compact_task(tokio::spawn(async move {
        let _ = storage::idle_vacuum::compact_open_store(&compact_store, &abort, || async {}).await;
    }));
    let deadline = Instant::now() + Duration::from_secs(5);
    while !store.swap_in_progress() {
        assert!(Instant::now() < deadline, "compact never reached the swap");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    restart_if_store_lost(&store, true, || panic!("already stopping"));
    let mut restarts = 0;
    restart_if_store_lost(&store, false, || restarts += 1);
    assert_eq!(restarts, 1);
    release.notify_one();
    wait_until_compact_stops(&store).await;
    assert!(!store.swap_in_progress(), "the swap opened the store again");
}
