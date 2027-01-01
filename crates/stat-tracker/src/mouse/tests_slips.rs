//! Small capture slips: the end of another game, a mouse with keys, a dead
//! handle, long matches and the time out of focus.

use super::baseline::{LOW_BURSTS, good_sample};
use super::capture::{end_match, stays_open, sysfs_bits_reject};
use super::device::{is_mouse_device, mouse_caps, touchpad_caps};
use super::devices::MatchCapture;
use super::types::{BIN_MS, DT, MAX_BINS};

const MOUSE: &str = "/dev/input/event2";

#[test]
fn the_end_of_another_game_leaves_the_live_recording_alone() {
    let mut live = Some(MatchCapture::new("now".into(), false));
    let mut start = Some(12.5);
    assert!(end_match(&mut live, &mut start, "earlier").is_none());
    assert_eq!(live.as_ref().map(MatchCapture::session_id), Some("now"));
    assert_eq!(start, Some(12.5), "samples need the start time");

    let summary = end_match(&mut live, &mut start, "now").expect("the live match ends");
    assert_eq!(summary.session_id, "now");
    assert!(live.is_none());
    assert_eq!(start, None);
}

#[test]
fn a_mouse_with_keys_is_used_only_when_the_config_names_it() {
    let mut caps = mouse_caps();
    caps.keys.push(30); // KEY_A
    assert!(!is_mouse_device(&caps, None));
    assert!(!is_mouse_device(&caps, Some("")));
    assert!(!is_mouse_device(&caps, Some("Another Mouse")));
    for sel in ["/dev/input/event2", "event2", "USB Mouse", "usb-mouse"] {
        assert!(is_mouse_device(&caps, Some(sel)), "{sel}");
    }
    assert!(!is_mouse_device(&touchpad_caps(), Some("Touchpad")));
}

#[test]
fn the_sysfs_check_lets_a_named_mouse_with_keys_through() {
    let rel = [0b11];
    let key_a = [1 << 30];
    assert!(sysfs_bits_reject(&key_a, &rel, &[0], &[0], false));
    assert!(!sysfs_bits_reject(&key_a, &rel, &[0], &[0], true));
    // No relative axes, or a direct touch device: refused even when named.
    assert!(sysfs_bits_reject(&key_a, &[0], &[0], &[0], true));
    assert!(sysfs_bits_reject(&key_a, &rel, &[0], &[0b10], true));
}

#[test]
fn a_dead_device_is_closed_even_when_its_path_exists() {
    let present = [MOUSE.to_string()];
    assert!(stays_open(MOUSE, false, &present));
    assert!(!stays_open(MOUSE, true, &present));
    assert!(!stays_open("/dev/input/event9", false, &present));
}

#[test]
fn a_match_over_thirty_minutes_can_be_a_good_sample() {
    let mut capture = MatchCapture::new("long".into(), false);
    capture.push_delta(MOUSE, 1.0, 4, 0, true);
    capture.push_delta(MOUSE, (MAX_BINS - 1) as f64 * DT, 4, 0, true);
    capture.push_delta(MOUSE, (MAX_BINS + 10) as f64 * DT, 4, 0, true);
    let mut summary = capture.finish();
    assert!(summary.quality.buffer_overflow);
    assert!(!summary.quality.partial);
    assert_eq!(summary.captured_ms, MAX_BINS as u64 * u64::from(BIN_MS));
    summary.flick.count = LOW_BURSTS;
    assert!(good_sample(&summary));
}

#[test]
fn time_in_other_windows_is_not_focused_time() {
    const SEC: u64 = 1_000_000_000;
    let mut capture = MatchCapture::new("s1".into(), false);
    capture.tick(0, true);
    capture.tick(10 * SEC, true);
    capture.push_delta(MOUSE, 9.998, 4, 0, true);
    // 20 seconds in another window, then 10 more in the game.
    capture.tick(30 * SEC, false);
    capture.tick(40 * SEC, true);
    capture.push_delta(MOUSE, 39.998, 4, 0, true);
    // Away again with no movement after it: that time was never counted.
    capture.tick(100 * SEC, false);
    assert_eq!(capture.snapshot().captured_ms, 20_000);
    let summary = capture.finish();
    assert_eq!(summary.captured_ms, 20_000);
    assert_eq!(summary.quality.focus_unconfirmed_ms, 80_000);
}

#[test]
fn time_away_after_the_cap_does_not_shrink_a_full_buffer() {
    const SEC: u64 = 1_000_000_000;
    let cap_secs = (MAX_BINS as f64 * DT) as u64;
    let mut capture = MatchCapture::new("long".into(), false);
    capture.tick(0, true);
    capture.push_delta(MOUSE, (MAX_BINS - 1) as f64 * DT, 4, 0, true);
    capture.tick(cap_secs * SEC, true);
    capture.tick((cap_secs + 600) * SEC, false);
    capture.push_delta(MOUSE, (cap_secs + 600) as f64, 4, 0, true);
    assert_eq!(capture.finish().captured_ms, cap_secs * 1000);
}
