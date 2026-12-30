//! Per-device match choice: the mouse that moved most wins.

use super::devices::MatchCapture;
use super::session::MatchBuffer;

fn feed(capture: &mut MatchCapture, path: &str, dx: i32, dy: i32, keep: bool) {
    capture.push_delta(path, 0.01, dx, dy, keep);
}

fn alone(path_dx: i32, path_dy: i32) -> super::types::MatchMouseSummary {
    let mut buf = MatchBuffer::new("s1".into(), false);
    buf.push_delta(0.01, path_dx, path_dy, true);
    buf.finish()
}

#[test]
fn busier_device_wins_and_matches_that_device_alone() {
    let mut capture = MatchCapture::new("s1".into(), false);
    feed(&mut capture, "/dev/input/event2", 3, 1, true);
    feed(&mut capture, "/dev/input/event6", 40, 10, true);
    assert_eq!(capture.chosen_path(), Some("/dev/input/event6"));
    let summary = capture.finish();
    let expected = alone(40, 10);
    assert_eq!(summary.captured_ms, expected.captured_ms);
    assert_eq!(summary.flick, expected.flick);
    assert_eq!(summary.tracking, expected.tracking);
}

#[test]
fn unfocused_movement_does_not_influence_the_choice() {
    let mut capture = MatchCapture::new("s1".into(), false);
    feed(&mut capture, "/dev/input/event2", 100, 100, false);
    feed(&mut capture, "/dev/input/event6", 2, 0, true);
    assert_eq!(capture.chosen_path(), Some("/dev/input/event6"));
}

#[test]
fn movement_tie_breaks_by_path() {
    let mut capture = MatchCapture::new("s1".into(), false);
    feed(&mut capture, "/dev/input/event6", 5, 5, true);
    feed(&mut capture, "/dev/input/event2", 4, 6, true);
    assert_eq!(capture.chosen_path(), Some("/dev/input/event2"));
}

#[test]
fn no_movement_keeps_an_empty_summary() {
    let capture = MatchCapture::new("s1".into(), false);
    assert!(capture.chosen_path().is_none());
    let summary = capture.finish();
    assert_eq!(summary.session_id, "s1");
    assert_eq!(summary.captured_ms, 0);
    assert!(summary.flick.median_primary_sparc.is_none());
    assert!(!summary.quality.partial);
}

#[test]
fn side_device_loss_does_not_mark_partial() {
    let mut capture = MatchCapture::new("s1".into(), false);
    feed(&mut capture, "/dev/input/event2", 1, 0, true);
    feed(&mut capture, "/dev/input/event6", 20, 0, true);
    capture.note_device_lost("/dev/input/event2");
    let summary = capture.finish();
    assert!(!summary.quality.device_lost);
    assert!(!summary.quality.partial);
}

#[test]
fn chosen_device_loss_marks_partial() {
    let mut capture = MatchCapture::new("s1".into(), false);
    feed(&mut capture, "/dev/input/event2", 1, 0, true);
    feed(&mut capture, "/dev/input/event6", 20, 0, true);
    capture.note_device_lost("/dev/input/event6");
    let summary = capture.finish();
    assert!(summary.quality.device_lost);
    assert!(summary.quality.partial);
}

#[test]
fn no_mice_open_marks_empty_summary_lost() {
    let mut capture = MatchCapture::new("s1".into(), false);
    capture.note_all_devices_lost();
    let summary = capture.finish();
    assert_eq!(summary.captured_ms, 0);
    assert!(summary.quality.device_lost);
    assert!(summary.quality.partial);
}

#[test]
fn mouse_plugged_in_after_no_mice_marks_chosen_summary_partial() {
    let mut capture = MatchCapture::new("s1".into(), false);
    capture.note_all_devices_lost();
    feed(&mut capture, "/dev/input/event6", 12, 3, true);
    let summary = capture.finish();
    assert!(summary.captured_ms > 0);
    assert!(summary.quality.device_lost);
    assert!(summary.quality.partial);
}

#[test]
fn syn_dropped_alone_does_not_allocate_a_device_buffer() {
    let mut capture = MatchCapture::new("s1".into(), false);
    capture.note_syn_dropped("/dev/input/event2");
    assert_eq!(capture.device_count(), 0);
    feed(&mut capture, "/dev/input/event2", 4, 0, true);
    assert_eq!(capture.device_count(), 1);
    let summary = capture.finish();
    assert_eq!(summary.quality.syn_dropped, 1);
}

#[test]
fn first_movement_reserves_full_bin_capacity() {
    let mut buf = MatchBuffer::new("s1".into(), false);
    assert_eq!(buf.bin_capacity(), 0);
    buf.push_delta(0.01, 1, 0, true);
    assert!(buf.bin_capacity() >= super::types::MAX_BINS);
}

#[test]
fn discard_clears_every_device_buffer() {
    let mut capture = MatchCapture::new("s1".into(), false);
    feed(&mut capture, "/dev/input/event2", 3, 1, true);
    feed(&mut capture, "/dev/input/event6", 8, 2, true);
    assert_eq!(capture.device_count(), 2);
    capture.clear_for_test();
    assert!(capture.buffers_are_zero());
    assert_eq!(capture.device_count(), 0);
}

#[test]
fn snapshot_leaves_the_live_buffer_running() {
    let mut capture = MatchCapture::new("s1".into(), false);
    feed(&mut capture, "/dev/input/event6", 40, 10, true);
    let early = capture.snapshot();
    assert_eq!(capture.device_count(), 1);
    assert!(!capture.buffers_are_zero());
    feed(&mut capture, "/dev/input/event6", 8, 2, true);
    let later = capture.finish();
    assert!(later.captured_ms >= early.captured_ms);
    assert_eq!(later.session_id, "s1");
}
