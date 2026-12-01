//! A tabbed-out pre-game poll skips every screenshot fallback. Each path
//! below is one that `capture` takes when the stream has no frame.

use std::sync::atomic::Ordering;

use super::policy::{
    PREGAME_BLOCKS, ShotMethod, Stall, fallback_line_for, fallback_shot, first_shot_method,
    scope_pregame_no_shot, screenshot_fallback_is_safe,
};
use super::{
    screenshot, screenshot_if_safe, screenshot_with, stall_fallback, take_fullscreen_shot,
};

const N: u32 = 20;

fn shot_src() -> &'static str {
    include_str!("mod.rs")
}

/// `name`'s own body, from `fn name(` through its closing brace.
fn own_body(name: &str) -> &'static str {
    let src = shot_src();
    let marker = format!("fn {name}(");
    let start = src
        .find(&marker)
        .unwrap_or_else(|| panic!("missing {name}"));
    let bytes = &src.as_bytes()[start..];
    let mut depth = 0i32;
    for (i, byte) in bytes.iter().enumerate() {
        match byte {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return &src[start..start + i + 1];
                }
            }
            _ => {}
        }
    }
    panic!("unclosed {name}");
}

fn fn_body(name: &str) -> &'static str {
    let src = shot_src();
    let marker = format!("fn {name}(");
    let start = src
        .find(&marker)
        .unwrap_or_else(|| panic!("missing {name}"));
    let rest = &src[start..];
    let end = rest[marker.len()..]
        .find("\nfn ")
        .or_else(|| rest[marker.len()..].find("\nasync fn "))
        .map(|at| at + marker.len())
        .unwrap_or(rest.len());
    &rest[..end]
}

fn bumped(before: u64, why: &str) {
    assert!(
        PREGAME_BLOCKS.load(Ordering::Relaxed) > before,
        "{why}: the grab was not refused"
    );
}

#[tokio::test]
async fn a_declined_share_does_not_write_a_screenshot_during_pregame_bypass() {
    let body = fn_body("capture");
    assert!(
        body.contains("screenshot(output_name, notice)"),
        "a declined share falls back through screenshot()"
    );
    let why = super::policy::SAFE_DECLINE_NOTICE;
    for _ in 0..N {
        let before = PREGAME_BLOCKS.load(Ordering::Relaxed);
        let err = match scope_pregame_no_shot(true, screenshot(None, why)).await {
            Err(err) => err,
            Ok(_) => panic!("declined share must not screenshot"),
        };
        assert_eq!(err.to_string(), why);
        bumped(before, why);
    }
}

#[tokio::test]
async fn a_stall_does_not_write_a_screenshot_during_pregame_bypass() {
    let body = fn_body("capture");
    assert!(body.contains("stall_fallback(output_name, stall)"));
    let why = Stall::Dead.reason();
    for _ in 0..N {
        let before = PREGAME_BLOCKS.load(Ordering::Relaxed);
        let err = match scope_pregame_no_shot(true, stall_fallback(None, Stall::Dead)).await {
            Err(err) => err,
            Ok(_) => panic!("a stall must not screenshot"),
        };
        assert_eq!(err.to_string(), why);
        bumped(before, why);
    }
}

#[tokio::test]
async fn a_backoff_does_not_write_a_screenshot_during_pregame_bypass() {
    let body = fn_body("capture");
    assert!(body.contains("screenshot_if_safe(output_name, \"screencast backoff\")"));
    let why = "screencast backoff";
    for _ in 0..N {
        let before = PREGAME_BLOCKS.load(Ordering::Relaxed);
        let err = match scope_pregame_no_shot(true, screenshot_if_safe(None, why)).await {
            Err(err) => err,
            Ok(_) => panic!("backoff must not screenshot"),
        };
        assert_eq!(err.to_string(), why);
        bumped(before, why);
    }
}

#[tokio::test]
async fn a_forced_stream_gnome_fallback_does_not_write_a_screenshot_during_pregame_bypass() {
    assert!(screenshot_fallback_is_safe("GNOME", true));
    assert!(
        !screenshot_fallback_is_safe("GNOME", false),
        "automatic GNOME does not take this fallback"
    );
    let body = fn_body("capture");
    assert!(body.contains("screenshot_if_safe(output_name, \"screencast stream is not running\")"));
    let why = "screencast stream is not running";
    for _ in 0..N {
        let before = PREGAME_BLOCKS.load(Ordering::Relaxed);
        let err = match scope_pregame_no_shot(true, screenshot_if_safe(None, why)).await {
            Err(err) => err,
            Ok(_) => panic!("forced GNOME must not screenshot"),
        };
        assert_eq!(err.to_string(), why);
        bumped(before, why);
    }
}

#[tokio::test]
async fn a_wayshot_failure_on_niri_does_not_fall_through_to_the_portal_during_pregame_bypass() {
    assert_eq!(first_shot_method("niri", true), ShotMethod::Wayshot);
    assert_eq!(first_shot_method("wlroots", true), ShotMethod::Wayshot);
    assert_eq!(first_shot_method("sway", true), ShotMethod::Wayshot);
    let body = own_body("take_fullscreen_shot");
    assert!(
        !body.contains("async fn screenshot"),
        "the slice must be take_fullscreen_shot only"
    );
    let gate = body
        .find("pregame_blocks_screenshot")
        .expect("take_fullscreen_shot checks the pre-game rule");
    let wayshot = body
        .find("wayshot::capture_with_output")
        .expect("wayshot is the first method");
    let portal = body
        .find("portal::capture")
        .expect("the portal is the second");
    assert!(gate < wayshot && gate < portal);
    let why = "wayshot screenshot failed";
    for _ in 0..N {
        let before = PREGAME_BLOCKS.load(Ordering::Relaxed);
        let err = match scope_pregame_no_shot(true, screenshot_with(None, why)).await {
            Err(err) => err,
            Ok(_) => panic!("wayshot must not fall through to the portal"),
        };
        assert_eq!(err.to_string(), why);
        bumped(before, why);
    }
}

#[tokio::test]
async fn a_blocked_fallback_does_not_name_the_method() {
    let body = own_body("fallback_line");
    assert!(
        !body.contains("fn screenshot"),
        "the slice must stop at the end of fallback_line"
    );
    let flat: String = body.split_whitespace().collect();
    assert!(
        flat.contains("policy::fallback_shot(policy::pregame_no_shot(),"),
        "fallback_line must ask whether the pre-game bypass is on"
    );
    assert!(
        !flat.contains("pregame_blocks_screenshot"),
        "a log lookup must not count as a refused grab"
    );
    let line =
        scope_pregame_no_shot(true, async { super::fallback_line("screencast backoff") }).await;
    assert_eq!(line, "screencast backoff; screenshot skipped");
    assert!(
        !line.contains("falling back"),
        "a refused fallback named a method: {line}"
    );
    assert_eq!(
        fallback_line_for(
            "screencast backoff",
            fallback_shot(true, true, ShotMethod::Wayshot)
        ),
        "screencast backoff; screenshot skipped"
    );
    assert_eq!(
        fallback_line_for(
            "screencast stream is not running",
            fallback_shot(true, true, ShotMethod::Portal)
        ),
        "screencast stream is not running; screenshot skipped"
    );
    assert_eq!(
        fallback_line_for(
            "screencast backoff",
            fallback_shot(false, true, ShotMethod::Wayshot)
        ),
        "screencast backoff; falling back to a wayshot screenshot"
    );
    assert_eq!(
        fallback_line_for(
            "screencast backoff",
            fallback_shot(false, true, ShotMethod::Portal)
        ),
        "screencast backoff; falling back to Older screenshot"
    );
}

/// Window mode's opt-in full-screen fallback calls `take_fullscreen_shot`
/// directly. The shot is refused there, before wayshot or the portal runs.
#[tokio::test]
async fn a_direct_fullscreen_shot_is_not_taken_during_pregame_bypass() {
    let body = own_body("take_fullscreen_shot");
    let gate = body
        .find("pregame_blocks_screenshot")
        .expect("the shot itself checks the pre-game rule");
    let wayshot = body.find("wayshot::capture_with_output").expect("wayshot");
    let portal = body.find("portal::capture").expect("portal");
    assert!(gate < wayshot && gate < portal);
    let src = shot_src();
    for call in [
        "take_fullscreen_shot(output_name, window::WINDOW_DECLINED_FALLBACK)",
        "take_fullscreen_shot(output_name, full)",
    ] {
        assert!(
            src.contains(call),
            "a window-mode fallback must go through take_fullscreen_shot: {call}"
        );
    }
    let why = "window full-screen fallback";
    let err = match scope_pregame_no_shot(true, take_fullscreen_shot(None, why)).await {
        Err(err) => err,
        Ok(_) => panic!("the full-screen shot was taken"),
    };
    assert_eq!(err.to_string(), why);
}
