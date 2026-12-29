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
