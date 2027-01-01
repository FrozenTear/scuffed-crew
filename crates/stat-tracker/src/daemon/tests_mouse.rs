//! Mouse telemetry daemon wiring: off by default, fail-closed focus,
//! lifecycle, and a mouse failure that does not stop recording.

use super::mouse;
use crate::config::Config;
use stat_tracker::mouse::{
    FocusSnapshot, MouseFocus, MouseFocusRead, MouseFocusSource, classify_read, keep_samples,
};
use std::time::Instant;

struct Unreadable;

impl MouseFocusSource for Unreadable {
    fn read(&self) -> MouseFocusRead {
        MouseFocusRead::Unreadable
    }
}

#[test]
fn mouse_telemetry_is_off_by_default() {
    let cfg = Config::default();
    assert!(!cfg.mouse_telemetry);
    assert!(cfg.mouse_device.is_none());
}

#[test]
fn mouse_focus_fails_closed_when_unreadable() {
    let src = Unreadable;
    assert_eq!(classify_read(&src.read()), MouseFocus::Unknown);
    let now = Instant::now();
    assert!(!keep_samples(
        Some(FocusSnapshot {
            focus: MouseFocus::Unknown,
            at: now,
        }),
        now
    ));
    assert!(!keep_samples(None, now));
}

#[test]
fn start_off_opens_no_thread() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = Config {
        data_dir: dir.path().to_path_buf(),
        mouse_telemetry: false,
        ..Config::default()
    };
    mouse::start(&cfg);
    assert!(!mouse::thread_started());
    mouse::stop();
}

#[test]
fn mouse_start_failure_does_not_panic_recording_path() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = Config {
        data_dir: dir.path().to_path_buf(),
        mouse_telemetry: true,
        ..Config::default()
    };
    // No /dev/input mouse is required. Start may find none; recording
    // helpers must still run.
    mouse::start(&cfg);
    mouse::stop();
}

#[test]
fn shutdown_saves_a_summary_retired_just_before_stop() {
    mouse::stop();
    let dir = tempfile::tempdir().unwrap();
    let cfg = Config {
        data_dir: dir.path().to_path_buf(),
        mouse_telemetry: true,
        ..Config::default()
    };
    mouse::start(&cfg);
    mouse::begin_match_for_test("s1");
    mouse::on_retired("s1", true);
    mouse::stop();
    let loaded: Option<stat_tracker::mouse::MatchMouseSummary> =
        stat_tracker::storage::load_mouse_summary(dir.path(), "s1");
    let summary = loaded.expect("shutdown must save the retired match summary");
    assert_eq!(summary.session_id, "s1");
}

fn mouse_cfg(dir: &std::path::Path) -> Config {
    Config {
        data_dir: dir.to_path_buf(),
        mouse_telemetry: true,
        ..Config::default()
    }
}

fn open_mouse_game(
    session_id: &str,
    session_created: bool,
    outcome: crate::detect::MatchOutcome,
) -> crate::SessionState {
    let now = crate::main_tests::test_now();
    let mut g = crate::main_tests::game(outcome, None, now);
    g.session_id = session_id.into();
    g.session_created = session_created;
    if outcome.is_decided() {
        g.record_outcome(outcome);
    }
    crate::main_tests::session(Some(g), now)
}

fn load_summary(
    dir: &std::path::Path,
    session_id: &str,
) -> Option<stat_tracker::mouse::MatchMouseSummary> {
    stat_tracker::storage::load_mouse_summary(dir, session_id)
}

fn wait_for_summary(
    dir: &std::path::Path,
    session_id: &str,
    st: &crate::SessionState,
) -> stat_tracker::mouse::MatchMouseSummary {
    for _ in 0..100 {
        mouse::tick(st);
        if let Some(summary) = load_summary(dir, session_id) {
            return summary;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("mouse summary for {session_id} was not saved");
}

#[test]
fn confirmed_outcome_saves_mouse_summary_before_retire() {
    mouse::stop();
    let dir = tempfile::tempdir().unwrap();
    mouse::start(&mouse_cfg(dir.path()));
    mouse::begin_match_for_test("s1");
    let playing = open_mouse_game("s1", true, crate::detect::MatchOutcome::Unknown);
    mouse::tick(&playing);
    assert!(
        load_summary(dir.path(), "s1").is_none(),
        "an unfinished match must not save yet"
    );
    let finished = open_mouse_game("s1", true, crate::detect::MatchOutcome::Victory);
    let summary = wait_for_summary(dir.path(), "s1", &finished);
    assert_eq!(summary.session_id, "s1");
    mouse::stop();
}

#[test]
fn retire_without_outcome_still_saves_the_fallback_summary() {
    mouse::stop();
    let dir = tempfile::tempdir().unwrap();
    mouse::start(&mouse_cfg(dir.path()));
    mouse::begin_match_for_test("s1");
    let playing = open_mouse_game("s1", true, crate::detect::MatchOutcome::Unknown);
    mouse::tick(&playing);
    mouse::on_retired("s1", true);
    mouse::stop();
    let summary =
        load_summary(dir.path(), "s1").expect("retire must save when no outcome confirmed");
    assert_eq!(summary.session_id, "s1");
}

#[test]
fn retire_after_early_save_does_not_replace_or_duplicate() {
    mouse::stop();
    let dir = tempfile::tempdir().unwrap();
    mouse::start(&mouse_cfg(dir.path()));
    mouse::begin_match_for_test("s1");
    let finished = open_mouse_game("s1", true, crate::detect::MatchOutcome::Victory);
    let first = wait_for_summary(dir.path(), "s1", &finished);
    mouse::tick(&finished);
    mouse::tick(&finished);
    assert_eq!(
        mouse::capturing_id().as_deref(),
        Some("s1"),
        "the still-open finished session keeps the same mouse buffer"
    );
    mouse::on_retired("s1", true);
    mouse::stop();
    let loaded = load_summary(dir.path(), "s1").unwrap();
    assert_eq!(
        loaded, first,
        "retire must not overwrite the early summary data"
    );
    let ids = stat_tracker::storage::list_mouse_summary_ids(dir.path());
    assert_eq!(ids, vec!["s1".to_string()]);
}

#[test]
fn outcome_before_session_row_saves_once_the_session_exists() {
    mouse::stop();
    let dir = tempfile::tempdir().unwrap();
    mouse::start(&mouse_cfg(dir.path()));
    mouse::begin_match_for_test("s1");
    let finished_unrecorded = open_mouse_game("s1", false, crate::detect::MatchOutcome::Defeat);
    for _ in 0..20 {
        mouse::tick(&finished_unrecorded);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        load_summary(dir.path(), "s1").is_none(),
        "no session row yet: hold the summary, do not write it"
    );
    let finished_recorded = open_mouse_game("s1", true, crate::detect::MatchOutcome::Defeat);
    let summary = wait_for_summary(dir.path(), "s1", &finished_recorded);
    assert_eq!(summary.session_id, "s1");
    mouse::on_retired("s1", true);
    mouse::stop();
    let ids = stat_tracker::storage::list_mouse_summary_ids(dir.path());
    assert_eq!(ids, vec!["s1".to_string()]);
}

#[test]
fn withdrawn_outcome_drops_the_early_summary_and_retire_saves_again() {
    mouse::stop();
    let dir = tempfile::tempdir().unwrap();
    mouse::start(&mouse_cfg(dir.path()));
    mouse::begin_match_for_test("s1");
    let finished = open_mouse_game("s1", true, crate::detect::MatchOutcome::Victory);
    wait_for_summary(dir.path(), "s1", &finished);
    let playing = open_mouse_game("s1", true, crate::detect::MatchOutcome::Unknown);
    mouse::tick(&playing);
    assert!(
        load_summary(dir.path(), "s1").is_none(),
        "a withdrawn outcome must drop the early summary"
    );
    assert_eq!(
        mouse::capturing_id().as_deref(),
        Some("s1"),
        "a withdrawn outcome keeps accumulating in the same buffer"
    );
    mouse::on_retired("s1", true);
    mouse::stop();
    let summary = load_summary(dir.path(), "s1").expect("retire after a continued game saves");
    assert_eq!(summary.session_id, "s1");
}

#[test]
fn restored_finished_game_does_not_mark_the_next_game_recovered() {
    mouse::stop();
    let dir = tempfile::tempdir().unwrap();
    mouse::start(&mouse_cfg(dir.path()));
    assert!(mouse::recovered_pending());
    let restored = open_mouse_game("s-old", true, crate::detect::MatchOutcome::Victory);
    mouse::tick(&restored);
    assert!(
        !mouse::recovered_pending(),
        "seeing the restored finished game must clear recovered_pending"
    );
    mouse::on_retired("s-old", true);
    mouse::after_retire("s-old", true);
    let next = open_mouse_game("s-new", true, crate::detect::MatchOutcome::Unknown);
    mouse::tick(&next);
    assert_eq!(mouse::capturing_id().as_deref(), Some("s-new"));
    assert!(!mouse::recovered_pending());
    mouse::stop();
}

#[test]
fn after_retire_without_a_row_drops_a_pending_early_reply() {
    mouse::stop();
    let dir = tempfile::tempdir().unwrap();
    mouse::start(&mouse_cfg(dir.path()));
    mouse::begin_match_for_test("s1");
    let finished_unrecorded = open_mouse_game("s1", false, crate::detect::MatchOutcome::Defeat);
    mouse::tick(&finished_unrecorded);
    mouse::on_retired("s1", false);
    mouse::after_retire("s1", false);
    for _ in 0..20 {
        mouse::tick(&crate::main_tests::session(
            None,
            crate::main_tests::test_now(),
        ));
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        mouse::held_session().is_none(),
        "a late early reply must not stay held after an unrecorded close"
    );
    assert!(load_summary(dir.path(), "s1").is_none());
    mouse::stop();
}

#[test]
fn drain_unlatch_after_the_last_tick_does_not_survive_restart() {
    mouse::stop();
    let dir = tempfile::tempdir().unwrap();
    mouse::start(&mouse_cfg(dir.path()));
    mouse::begin_match_for_test("s1");
    let finished = open_mouse_game("s1", true, crate::detect::MatchOutcome::Victory);
    wait_for_summary(dir.path(), "s1", &finished);
    // Shutdown drain unlatches after the last mouse tick: no later tick.
    mouse::on_outcome_withdrawn("s1");
    assert!(
        load_summary(dir.path(), "s1").is_none(),
        "unlatch must delete the early snapshot without waiting for tick"
    );
    let unfinished = open_mouse_game("s1", true, crate::detect::MatchOutcome::Unknown);
    mouse::stop_open(Some(&unfinished));
    mouse::start(&mouse_cfg(dir.path()));
    mouse::begin_match_for_test("s1");
    let playing = open_mouse_game("s1", true, crate::detect::MatchOutcome::Unknown);
    mouse::tick(&playing);
    mouse::on_retired("s1", true);
    mouse::stop();
    let summary = load_summary(dir.path(), "s1").expect("restart must save the full-match summary");
    assert_eq!(summary.session_id, "s1");
}

#[test]
fn shutdown_after_an_early_save_keeps_the_summary() {
    mouse::stop();
    let dir = tempfile::tempdir().unwrap();
    mouse::start(&mouse_cfg(dir.path()));
    mouse::begin_match_for_test("s1");
    let finished = open_mouse_game("s1", true, crate::detect::MatchOutcome::Victory);
    let first = wait_for_summary(dir.path(), "s1", &finished);
    mouse::stop_open(Some(&finished));
    let loaded = load_summary(dir.path(), "s1").expect("shutdown must keep a valid early save");
    assert_eq!(loaded, first);
}

#[test]
fn failed_early_write_still_saves_on_retirement() {
    mouse::stop();
    let dir = tempfile::tempdir().unwrap();
    mouse::start(&mouse_cfg(dir.path()));
    mouse::begin_match_for_test("s1");
    std::fs::write(dir.path().join("mouse-summaries"), b"not a directory").unwrap();
    let finished = open_mouse_game("s1", true, crate::detect::MatchOutcome::Victory);
    for _ in 0..20 {
        mouse::tick(&finished);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(load_summary(dir.path(), "s1").is_none());
    std::fs::remove_file(dir.path().join("mouse-summaries")).unwrap();
    mouse::on_retired("s1", true);
    mouse::stop();
    let summary =
        load_summary(dir.path(), "s1").expect("retirement must save when the early write failed");
    assert_eq!(summary.session_id, "s1");
}

#[test]
fn later_full_match_save_replaces_an_early_snapshot() {
    mouse::stop();
    let dir = tempfile::tempdir().unwrap();
    let leftover = serde_json::json!({
        "schema_version": 2,
        "session_id": "s1",
        "bin_ms": 4,
        "captured_ms": 1,
        "early": true,
        "quality": {
            "syn_dropped": 0,
            "partial": false,
            "focus_unconfirmed_ms": 0,
            "device_lost": false,
            "buffer_overflow": false
        },
        "flick": {
            "count": 0,
            "with_correction": 0,
            "linked_corrections": 0,
            "median_primary_sparc": null,
            "median_settle_ms": null,
            "median_straightness": null,
            "median_corr_ratio": null,
            "median_peak_counts_per_s": null
        },
        "tracking": {
            "segments": 0,
            "total_ms": 0,
            "median_sparc": null,
            "lateral_tremor_ratio": null
        }
    });
    stat_tracker::storage::save_mouse_summary(dir.path(), "s1", &leftover).unwrap();
    mouse::start(&mouse_cfg(dir.path()));
    mouse::begin_match_for_test("s1");
    mouse::on_retired("s1", true);
    mouse::stop();
    let summary = load_summary(dir.path(), "s1").expect("full-match save");
    assert_ne!(
        summary.captured_ms, 1,
        "a later full-match save must replace an early snapshot"
    );
}

#[test]
fn the_status_follows_a_mouse_that_goes_away_after_the_start() {
    mouse::stop();
    let dir = tempfile::tempdir().unwrap();
    mouse::start(&Config {
        mouse_device: Some("no such mouse for this test".into()),
        ..mouse_cfg(dir.path())
    });
    mouse::report_ready_for_test("/dev/input/event2");
    let state = || {
        stat_tracker::storage::load_mouse_status(dir.path())
            .expect("status file")
            .state
    };
    assert_eq!(state(), "ready");
    let idle = crate::main_tests::session(None, crate::main_tests::test_now());
    for _ in 0..500 {
        mouse::tick(&idle);
        if state() != "ready" {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    mouse::stop();
    assert_ne!(
        state(),
        "ready",
        "the status must not keep the answer from the start"
    );
}
