//! The notices for capture that stops working after the start.

use super::super::state::capture_notice;
use super::super::{portal, stream};
use super::*;

const ENDED: &str = "screencast stream ended";

fn at(t0: Instant, secs: u64) -> Instant {
    t0 + Duration::from_secs(secs)
}

#[test]
fn grabs_that_keep_failing_show_until_the_next_one_that_works() {
    let t0 = Instant::now();
    let mut health = Health::new();
    for secs in [0, 2, 4, 6] {
        health.grab_failed(CaptureKind::Poll, at(t0, secs));
        assert_eq!(health.text(), "", "{secs} s: may be a hiccup");
    }
    health.grab_failed(CaptureKind::Poll, at(t0, 10));
    assert_eq!(health.text(), GRABS_FAIL_NOTICE);
    health.grab_worked(CaptureKind::Poll);
    assert_eq!(health.text(), "");
    // Two failures far apart are not a run, and a success starts over.
    health.grab_failed(CaptureKind::Poll, at(t0, 20));
    health.grab_failed(CaptureKind::Poll, at(t0, 60));
    assert_eq!(health.text(), "");
    health.grab_worked(CaptureKind::Poll);
    health.grab_failed(CaptureKind::Poll, at(t0, 61));
    assert_eq!(health.text(), "");
}

#[test]
fn a_poll_that_works_does_not_hide_tabs_that_miss() {
    let t0 = Instant::now();
    let mut health = Health::new();
    for secs in [0, 15, 30] {
        health.grab_failed(CaptureKind::Tab, at(t0, secs));
        health.grab_worked(CaptureKind::Poll);
    }
    assert_eq!(health.text(), GRABS_FAIL_NOTICE);
    health.grab_worked(CaptureKind::Tab);
    assert_eq!(health.text(), "");
}

#[test]
fn only_real_failures_count() {
    for (kind, err) in [
        (CaptureKind::Poll, ENDED),
        (CaptureKind::Tab, ENDED),
        (CaptureKind::Poll, "screencast backoff"),
        (CaptureKind::Tab, stream::STREAM_MISS),
    ] {
        assert!(is_failure(kind, err, false, false), "{kind:?} {err}");
        assert!(
            !is_failure(kind, err, true, false),
            "{kind:?} {err}: no screenshot was allowed"
        );
    }
    assert!(!is_failure(
        CaptureKind::Poll,
        stream::STREAM_MISS,
        false,
        false
    ));
    assert!(
        !is_failure(CaptureKind::Tab, stream::STREAM_MISS, false, true),
        "the first Tab grabs again after this miss"
    );
    for known in [
        stream::OPEN_IN_PROGRESS,
        stream::policy::NO_CAPTURE_DECLINE_NOTICE,
        stream::policy::SHARE_CLOSED_UNTIL_GAME,
        stream::WINDOW_PAUSED_NOTICE,
        portal::SHOT_BACKOFF,
        portal::SHOT_UNANSWERED,
    ] {
        for kind in [CaptureKind::Poll, CaptureKind::Tab] {
            assert!(!is_failure(kind, known, false, false), "{kind:?} {known}");
        }
    }
}

/// Through the process-wide state, which is what the daemon publishes. One
/// test, because no other lib test touches it.
#[test]
fn the_capture_notice_carries_the_health() {
    let t0 = Instant::now();
    for secs in [0, 5, 10] {
        note_grab_failed(CaptureKind::Poll, ENDED, at(t0, secs));
        note_tab_failed("store write failed: disk full", at(t0, secs));
    }
    set_unknown_window(Some("steam_app_0"));
    let notice = capture_notice();
    assert!(notice.contains(GRABS_FAIL_NOTICE), "{notice}");
    assert!(notice.contains(TABS_NOT_SAVED_NOTICE), "{notice}");
    assert!(
        notice.contains("game_window_ids = [\"steam_app_0\"]"),
        "{notice}"
    );
    assert!(
        !super::super::monitor_fallback_notice(&notice),
        "not read as a full-screen fallback"
    );
    note_grab_worked(CaptureKind::Tab);
    note_tab_saved();
    set_unknown_window(None);
    let notice = capture_notice();
    assert!(!notice.contains("failed"), "{notice}");
    assert!(!notice.contains("could not be read or saved"), "{notice}");
    assert!(!notice.contains("game_window_ids"), "{notice}");
    // A grab error is counted at the grab, not as a lost save.
    for secs in [20, 30, 40] {
        note_tab_failed(&format!("{GRAB_FAILED}: {ENDED}"), at(t0, secs));
    }
    assert!(!capture_notice().contains("could not be read or saved"));
}

/// Every route's grab ends in the one match that counts it.
#[test]
fn each_grab_is_counted_where_all_routes_meet() {
    let text: String = include_str!("mod.rs").split_whitespace().collect();
    let body = &text[text
        .find("pubasyncfncapture_screen_output_for(")
        .expect("the grab")..];
    let body = &body[..body.find("pubasyncfnlist_outputs(").expect("its end")];
    assert!(body.contains("Ok(_)=>health::note_grab_worked(kind),"));
    assert!(body.contains("Err(err)=>health::note_grab_failed(kind,"));
}
