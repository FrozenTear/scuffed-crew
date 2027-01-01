//! Tests for the sleep check and for a failed save of the open game (Q39).

use crate::{main_tests::*, *};

fn no_backoff() -> Arc<std::sync::Mutex<sync::SyncBackoff>> {
    Arc::new(std::sync::Mutex::new(sync::SyncBackoff::default()))
}

/// The PC slept two hours with a game open. In memory the game looks
/// seconds old, on disk it is two hours old.
#[tokio::test]
async fn a_wake_drops_the_old_game_before_it_can_be_saved_again() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    let old = restart_skeleton(Some("Busan"), chrono::Duration::hours(2));
    std::fs::write(
        active_game_path(dir.path()),
        serde_json::to_vec(&old).unwrap(),
    )
    .unwrap();
    let now = Instant::now();
    let mut g = game(detect::MatchOutcome::Unknown, None, test_now());
    g.session_id = old.session_id.clone();
    let mut st = session(Some(g), now);
    st.settle_closed_unknown = Some("closed-before-the-sleep".into());
    let (mut task, backoff) = (None, no_backoff());

    assert!(!reset_if_suspended(&mut st, dir.path(), &mut task, &backoff, &store, None).await);
    assert!(st.active_game.is_some(), "no sleep, nothing changes");

    st.suspend_probe.1 -= chrono::Duration::hours(2);
    assert!(reset_if_suspended(&mut st, dir.path(), &mut task, &backoff, &store, None).await);
    assert!(st.active_game.is_none(), "the old game is not the open one");
    assert!(!active_game_path(dir.path()).exists());
    assert_eq!(
        st.settle_closed_unknown.as_deref(),
        Some("closed-before-the-sleep")
    );
    assert!(
        !reset_if_suspended(&mut st, dir.path(), &mut task, &backoff, &store, None).await,
        "one sleep resets once"
    );
}

/// The Tab, the capture report, the poll (again after its read) and the
/// command tick check for a sleep before they can save the game.
#[test]
fn the_run_loop_checks_for_a_sleep_before_it_saves_the_game() {
    let body = fn_source("run_loop");
    const CHECK: &str = "reset_if_suspended(";
    assert_eq!(body.matches(CHECK).count(), 5);
    for (arm, save) in [
        ("kbd.wait_tab()", "start_tab_capture("),
        ("capture_rx.recv() =>", "settle_tab_probe("),
        ("ticked = poll_timer.tick()", "keep_unstored_rank("),
        ("shutdown_requested()", "apply_poll_tick("),
        ("cmd_timer.tick() =>", "close_quiet_session_and_sync("),
    ] {
        let from = body.find(arm).unwrap_or_else(|| panic!("{arm}"));
        let to = from + body[from..].find(save).unwrap_or_else(|| panic!("{save}"));
        assert!(body[from..to].contains(CHECK), "{arm} .. {save}");
    }
}

/// The PC woke and the tracker is stopped before the run loop saw the sleep.
/// The saved file keeps its true times, so the next start does not resume
/// the old game, and a waiting report does not save it either.
#[tokio::test]
async fn a_stop_right_after_a_wake_leaves_the_saved_game_file() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    let old = restart_skeleton(Some("Busan"), chrono::Duration::hours(8));
    let saved = serde_json::to_vec(&old).unwrap();
    for (slept, resumes) in [(true, false), (false, true)] {
        std::fs::write(active_game_path(dir.path()), &saved).unwrap();
        let mut g = game(detect::MatchOutcome::Unknown, None, test_now());
        g.session_id = old.session_id.clone();
        g.map = Some("Busan".into());
        let mut st = session(Some(g), Instant::now());
        if slept {
            st.suspend_probe.1 -= chrono::Duration::hours(8);
        }
        let mut report = rejected_report(&old.session_id);
        report.recorded = true;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        tx.send((old.session_id.clone(), Ok(report))).unwrap();
        let stopped = shutdown_from_signal(
            &mut st,
            &mut None,
            &mut rx,
            &mut None,
            None,
            &std::sync::Mutex::new(sync::SyncBackoff::default()),
            &store,
            dir.path(),
        )
        .await;
        assert_eq!(stopped, None);
        let left = std::fs::read(active_game_path(dir.path())).unwrap();
        assert_eq!(left == saved, slept, "the file is left alone after a sleep");
        let next = startup_session(dir.path()).active_game;
        assert_eq!(next.is_some(), resumes, "slept: {slept}");
    }
}

/// A save that fails is a warning, and so is a file that stays. No file to
/// remove is fine.
#[test]
fn a_failed_save_of_the_open_game_is_a_warning() {
    let dir = tempfile::tempdir().unwrap();
    let log = main_tests::test_log::TestLog::default();
    let text = || String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(log.clone())
        .with_ansi(false)
        .finish();
    tracing::subscriber::with_default(subscriber, || {
        let g = game(detect::MatchOutcome::Unknown, None, test_now());
        persist_active_game(dir.path(), Some(&g));
        persist_active_game(dir.path(), None);
        persist_active_game(dir.path(), None);
        assert_eq!(text(), "", "a good save logs nothing");
        persist_active_game(&dir.path().join("missing"), Some(&g));
        assert!(text().contains("WARN"), "{}", text());
        assert!(text().contains("the open game was not saved"), "{}", text());
        std::fs::create_dir(active_game_path(dir.path())).unwrap();
        persist_active_game(dir.path(), None);
        assert!(text().contains("was not removed"), "{}", text());
    });
}
