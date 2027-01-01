//! Tests for the timer that closes a quiet game while a Tab is read (Q40).

use crate::{main_tests::*, *};

const QUIET: Duration = Duration::from_secs(300);

fn board(elims: u32, deaths: u32, damage: u32) -> Counters {
    Counters {
        elims,
        assists: 0,
        deaths,
        damage,
        healing: 0,
        mitigation: 0,
    }
}

/// A finished, quiet game that holds the next game's first board.
fn finished_with_a_held_board(now: Instant) -> ActiveGame {
    let mut g = game(detect::MatchOutcome::Victory, Some(600), now);
    g.session_id = "old".into();
    g.last_activity = now - Duration::from_secs(600);
    g.deferred = Some(board(2, 1, 500));
    g.deferred_at = Some(Utc::now() - chrono::Duration::minutes(8));
    g
}

/// The quiet close of the command tick, as the run loop calls it. Returns
/// whether it closed the game.
async fn command_tick(
    st: &mut SessionState,
    store: &storage::LocalStore,
    dir: &std::path::Path,
    now: Instant,
    task: Option<&tokio::task::JoinHandle<()>>,
    reports: &CaptureReports,
) -> bool {
    !capture_pending(task, reports)
        && close_quiet_session_and_sync(st, store, dir, now, QUIET, || std::future::ready(())).await
}

/// The old game's quiet time ends while the next game's last Tab is read.
/// That Tab's board is the game: no extra game opens with only the held
/// board, and the report is applied.
#[tokio::test]
async fn a_quiet_game_stays_open_until_the_tab_report_is_applied() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    let path = dir.path();
    let now = test_now();
    store
        .insert_match(test_match("old", "victory"))
        .await
        .unwrap();
    let mut st = session(Some(finished_with_a_held_board(now)), now);
    let req = tab_capture_request(&mut st, &store, path, now, || std::future::ready(())).await;
    let fresh = req.session_id.clone();
    assert_eq!(req.carried_deferred, Some(board(2, 1, 500)));

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let (read_done, read) = tokio::sync::oneshot::channel::<()>();
    let (row_store, sid) = (store.clone(), fresh.clone());
    let task = tokio::spawn(async move {
        read.await.unwrap();
        let mut row = test_match(&sid, "unknown");
        (row.elims, row.deaths, row.damage) = (25, 8, 12_000);
        row_store.insert_match(row).await.unwrap();
        let mut report = rejected_report(&sid);
        report.recorded = true;
        let _ = tx.send((sid, Ok(report)));
    });
    assert!(!command_tick(&mut st, &store, path, now, Some(&task), &rx).await);
    read_done.send(()).unwrap();
    while !task.is_finished() {
        tokio::task::yield_now().await;
    }
    // The task is done, and its report still waits.
    assert!(!command_tick(&mut st, &store, path, now, Some(&task), &rx).await);
    assert_eq!(st.active_game.as_ref().unwrap().session_id, "old");

    let (sid, result) = rx.recv().await.unwrap();
    let sid = settle_tab_probe(&mut st, &store, path, sid, &result, now, || {
        std::future::ready(())
    })
    .await;
    assert!(apply_capture_report(&mut st, &store, path, &sid, result, now).await);
    assert_eq!(st.active_game.as_ref().unwrap().session_id, fresh);
    assert!(!capture_pending(Some(&task), &rx));
    retire_active_game(&mut st, &store, path, None, "test close").await;
    let rows = store.get_all_matches().await.unwrap();
    assert_eq!(rows.len(), 2, "the old game and this one: {rows:?}");
    let last = rows.iter().find(|row| row.session_id == fresh).unwrap();
    assert_eq!((last.elims, last.deaths, last.damage), (25, 8, 12_000));
}

/// With no capture, and after one that ended with no report, the timer
/// closes the game as before.
#[tokio::test]
async fn a_capture_that_is_gone_does_not_hold_the_quiet_close() {
    let now = test_now();
    let (_tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let gone = tokio::spawn(async {});
    while !gone.is_finished() {
        tokio::task::yield_now().await;
    }
    for task in [None, Some(&gone)] {
        let dir = tempfile::tempdir().unwrap();
        let store = storage::LocalStore::open(dir.path()).await.unwrap();
        let mut g = finished_with_a_held_board(now);
        g.deferred = None;
        let mut st = session(Some(g), now);
        assert!(command_tick(&mut st, &store, dir.path(), now, task, &rx).await);
        assert!(st.active_game.is_none());
    }
}

/// The command tick asks before it closes a quiet game.
#[test]
fn the_command_tick_waits_for_a_capture_before_the_quiet_close() {
    let body = fn_source("run_loop");
    let commands = body.find("cmd_timer.tick() =>").expect("command arm");
    let arm = &body[commands..];
    let asks = arm
        .find("if !capture_pending(capture_task.as_ref(), &capture_rx) {")
        .expect("asked");
    let close = arm.find("close_quiet_session_and_sync(").expect("closes");
    assert!(asks < close);
    assert!(
        !arm[asks..close].contains('}'),
        "the close is inside the if"
    );
}
