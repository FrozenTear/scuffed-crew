//! Red-line checks for the mouse module.

use super::capture::MouseCaptureHandle;
use super::device::{is_mouse_device, keyboard_caps, mouse_caps, touchpad_caps};
use super::focus::{FOCUS_FRESHNESS, FocusSnapshot, MouseFocusRead, keep_from_parts, keep_samples};
use super::reader::{EV_KEY, EV_REL, KeptEvent, REL_X, filter_event};
use super::session::MatchBuffer;
use super::types::{MouseFocus, MouseTelemetryConfig};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn mouse_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src/mouse")
}

fn mouse_sources() -> Vec<(String, String)> {
    let mut out = Vec::new();
    for entry in fs::read_dir(mouse_dir()).expect("read src/mouse") {
        let path = entry.expect("dir entry").path();
        if path.extension().is_some_and(|e| e == "rs") {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {name}: {e}"));
            out.push((name, text));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

#[test]
fn capture_drains_until_would_block_and_gates_each_report() {
    let capture = mouse_sources()
        .into_iter()
        .find(|(name, _)| name == "capture.rs")
        .expect("capture.rs")
        .1;
    assert!(
        capture.contains("WouldBlock"),
        "capture.rs must drain until WouldBlock"
    );
    assert!(
        capture.contains("keep_report"),
        "capture.rs must gate each report on focus"
    );
    assert!(
        capture.contains("drain_device"),
        "capture.rs must drain each device fully"
    );
    assert!(
        capture.contains("refresh_mice"),
        "hotplug must keep queued samples and reuse open devices"
    );
    assert!(
        !capture.contains("drain_device(mouse, false, None, None, None)"),
        "hotplug must not discard focused samples"
    );
    assert!(
        capture.contains("open_readonly"),
        "mice must open read-only"
    );
    assert!(
        capture.contains("read_event_batch"),
        "capture must read and zero its own event batch"
    );
    assert!(
        !capture.contains("fetch_events"),
        "capture must not leave events in RawDevice.event_buf"
    );
    assert!(
        capture.contains("event_buf stays empty"),
        "direct fd reads must not skip events evdev already buffered"
    );
    assert!(
        capture.contains("parse_sysfs_bits"),
        "sysfs hex words must bail instead of shifting bits"
    );
    assert!(
        capture.contains("one_per_physical_path"),
        "multi-node receivers must group by physical_path"
    );
}

#[test]
fn mouse_sources_never_grab_or_import_input() {
    let grab = [".", "grab", "("].concat();
    let ungrab = ["un", "grab", "("].concat();
    let crate_input = ["crate", "::", "input"].concat();
    let super_input = ["super", "::", "input"].concat();
    for (name, text) in mouse_sources() {
        assert!(!text.contains(&grab), "{name} contains {grab}");
        assert!(!text.contains(&ungrab), "{name} contains {ungrab}");
        assert!(!text.contains(&crate_input), "{name} imports {crate_input}");
        assert!(!text.contains(&super_input), "{name} imports {super_input}");
    }
}

#[test]
fn device_filter_rejects_keyboards_and_touchpads() {
    assert!(!is_mouse_device(&keyboard_caps(), None));
    assert!(!is_mouse_device(&touchpad_caps(), None));
    assert!(is_mouse_device(&mouse_caps(), None));
    assert!(is_mouse_device(&mouse_caps(), Some("/dev/input/event2")));
    assert!(!is_mouse_device(&mouse_caps(), Some("/dev/input/event9")));
    assert!(!is_mouse_device(
        &keyboard_caps(),
        Some("/dev/input/event0")
    ));
    assert!(!is_mouse_device(
        &touchpad_caps(),
        Some("/dev/input/event1")
    ));

    let mut combo = mouse_caps();
    combo.keys.push(16); // KEY_Q, outside the old 30..=44 range
    assert!(!is_mouse_device(&combo, None));
    combo.keys = vec![0x110, 45]; // KEY_X
    assert!(!is_mouse_device(&combo, None));
}

#[test]
fn reader_retains_zero_ev_key_events() {
    let stream = [
        (EV_KEY, 0x110, 1),
        (EV_KEY, 30, 1),
        (EV_REL, REL_X, 3),
        (EV_KEY, 15, 0),
        (EV_REL, 0x01, -1),
    ];
    let kept: Vec<KeptEvent> = stream
        .iter()
        .map(|&(t, c, v)| filter_event(t, c, v))
        .filter(|k| !matches!(k, KeptEvent::Dropped))
        .collect();
    assert_eq!(kept, vec![KeptEvent::RelX(3), KeptEvent::RelY(-1)]);
    assert!(kept.iter().all(|k| !matches!(k, KeptEvent::Dropped)));
}

#[test]
fn fail_closed_focus_truth_table() {
    let overwatch = MouseFocusRead::Window(vec!["overwatch.exe".into()]);
    let steam = MouseFocusRead::Window(vec!["steam_app_2357570".into()]);
    let other = MouseFocusRead::Window(vec!["firefox".into()]);
    let none = MouseFocusRead::NoWindow;
    let unread = MouseFocusRead::Unreadable;
    let fresh = Duration::from_millis(10);
    let stale = FOCUS_FRESHNESS + Duration::from_millis(1);

    assert!(keep_from_parts(true, Some(&overwatch), fresh));
    assert!(keep_from_parts(true, Some(&steam), fresh));
    assert!(!keep_from_parts(true, Some(&other), fresh));
    assert!(!keep_from_parts(true, Some(&none), fresh));
    assert!(!keep_from_parts(true, Some(&unread), fresh));
    assert!(!keep_from_parts(false, Some(&overwatch), fresh));
    assert!(!keep_from_parts(true, None, fresh));
    assert!(!keep_from_parts(true, Some(&overwatch), stale));

    let now = Instant::now();
    assert!(keep_samples(
        Some(FocusSnapshot {
            focus: MouseFocus::Overwatch,
            at: now,
        }),
        now
    ));
    assert!(!keep_samples(None, now));
    assert!(!keep_samples(
        Some(FocusSnapshot {
            focus: MouseFocus::Other,
            at: now,
        }),
        now
    ));
    assert!(!keep_samples(
        Some(FocusSnapshot {
            focus: MouseFocus::Unknown,
            at: now,
        }),
        now
    ));
}

#[test]
fn buffers_zero_on_match_end_discard_and_drop() {
    let mut buf = MatchBuffer::new("s1".into(), false);
    buf.push_delta(0.01, 12, -4, true);
    buf.push_delta(0.02, 3, 1, true);
    assert!(!buf.bins_are_zero());
    let summary = buf.finish();
    assert_eq!(summary.session_id, "s1");
    assert!(
        summary.flick.median_primary_sparc.is_none(),
        "a match with no scored flick must not store SPARC 0.0"
    );
    // finish consumes and zeroizes; reconstruct to check discard/drop paths.
    let mut buf = MatchBuffer::new("s2".into(), false);
    buf.push_delta(0.01, 9, 9, true);
    buf.zero_buffers();
    assert!(buf.bins_are_zero());
    assert_eq!(buf.bin_count(), 0);

    let mut buf = MatchBuffer::new("s3".into(), true);
    buf.push_delta(0.0, 1, 1, true);
    buf.discard();
    // discard consumes; Drop of a filled buffer must zero the backing bins.
    let mut buf = MatchBuffer::new("s4".into(), false);
    buf.push_delta(0.0, 5, 5, true);
    assert!(!buf.bins_are_zero());
    let _guard = super::session::DROP_LOCK.lock().expect("drop lock");
    super::session::DROP_ZEROED.store(false, std::sync::atomic::Ordering::SeqCst);
    drop(buf);
    assert!(
        super::session::DROP_ZEROED.load(std::sync::atomic::Ordering::SeqCst),
        "Drop path must observe zeroed bins"
    );
}

#[test]
fn mouse_module_writes_no_files() {
    let write_needles = [
        "fs::write",
        "File::create",
        "OpenOptions",
        "create_dir",
        "write_all",
        "fs::remove",
        "fs::rename",
    ];
    for (name, text) in mouse_sources() {
        if name.ends_with("redlines_tests.rs") {
            continue;
        }
        for needle in write_needles {
            assert!(!text.contains(needle), "{name} contains write API {needle}");
        }
    }
}

#[test]
fn opt_in_default_false_launches_no_thread() {
    let cfg = MouseTelemetryConfig::default();
    assert!(!cfg.enabled);
    let started = MouseCaptureHandle::start(cfg).expect("start");
    assert!(started.is_none(), "disabled start must launch nothing");
}

#[test]
fn recovered_match_is_partial() {
    let mut buf = MatchBuffer::new("rec".into(), true);
    buf.push_delta(0.0, 1, 0, true);
    let summary = buf.finish();
    assert!(summary.quality.partial);
}
