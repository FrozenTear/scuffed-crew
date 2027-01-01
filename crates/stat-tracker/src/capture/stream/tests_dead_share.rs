//! A share that ended goes through the reopen rules: the gap, and no new
//! prompt without a saved permission. Also which streams are never cropped.
//!
//! These run `capture` itself. `open_session` refuses in a test build, so an
//! open shows as a new `open_gen` and never reaches the desktop.

use std::sync::Arc;

use super::fit::{fit_stream_image, reports_one_monitor};
use super::pw::tests_streams;
use super::token::write_token_for;
use super::*;
use crate::capture::geom::OutputRect;
use crate::config::CaptureMode;

/// Hold the process-wide capture state for one test, with `stream` as the
/// live share, and clear it again at the end.
async fn with_share(
    stream: pw::Handle,
    token: bool,
    test: impl AsyncFnOnce(Arc<pw::Handle>, &Path),
) {
    let _globals = tests::GLOBALS.lock().await;
    let dir = tempfile::tempdir().unwrap();
    if token {
        write_token_for(dir.path(), CaptureMode::Screen, "secret");
    }
    STALL_RESET.store(false, Ordering::Release);
    REOPEN_BLOCKED.store(false, Ordering::Release);
    let stream = Arc::new(stream);
    *CAST.lock().await = CastState {
        live: Some(live(&stream)),
        ..CastState::default()
    };
    // No screenshot stands in for the dead stream on the PC running this.
    scope_pregame_no_shot(true, test(Arc::clone(&stream), dir.path())).await;
    if let Some(task) = CAST.lock().await.open_task.take() {
        task.abort();
    }
    *CAST.lock().await = CastState::default();
    STALL_RESET.store(false, Ordering::Release);
}

fn live(stream: &Arc<pw::Handle>) -> Live {
    Live {
        _fd: std::fs::File::open("/dev/null").unwrap().into(),
        stream: Some(Arc::clone(stream)),
        close_session: None,
        one_monitor: false,
    }
}

fn dead_stream() -> pw::Handle {
    let stream = pw::test_stream(true);
    tests_streams::end(&stream);
    stream
}

async fn grab(kind: CaptureKind, dir: &Path) -> String {
    match capture(None, kind, dir, false).await {
        Ok(_) => panic!("there is no picture to give"),
        Err(err) => err.to_string(),
    }
}

/// `(how many opens, the share is still held)`.
async fn state() -> (u64, bool) {
    let state = CAST.lock().await;
    (state.open_gen, state.live.is_some())
}

#[tokio::test]
async fn a_dead_share_without_a_token_is_not_asked_for_again_until_the_next_game() {
    with_share(dead_stream(), false, async |_, dir| {
        for kind in [CaptureKind::Tab, CaptureKind::Poll, CaptureKind::Poll] {
            assert_eq!(grab(kind, dir).await, "screencast stream ended");
        }
        assert_eq!(state().await, (0, true), "the share dialog came back");
        assert!(note_game_edge(false, true));
        assert_eq!(grab(CaptureKind::Poll, dir).await, OPEN_IN_PROGRESS);
        assert_eq!(state().await.0, 1, "a new game asks once");
    })
    .await;
}

#[tokio::test]
async fn a_dead_share_with_a_token_reopens_on_a_poll_and_keeps_the_gap() {
    with_share(dead_stream(), true, async |_, dir| {
        CAST.lock().await.watch.last_reopen = Some(Instant::now());
        for kind in [CaptureKind::Tab, CaptureKind::Poll, CaptureKind::Poll] {
            assert_eq!(grab(kind, dir).await, "screencast stream ended");
        }
        assert_eq!(state().await, (0, true), "reopened inside the gap");
        CAST.lock().await.watch.last_reopen = None;
        assert_eq!(grab(CaptureKind::Tab, dir).await, "screencast stream ended");
        assert_eq!(state().await, (0, true), "a Tab never reopens");
        assert_eq!(grab(CaptureKind::Poll, dir).await, OPEN_IN_PROGRESS);
        assert_eq!(state().await.0, 1);
        assert!(CAST.lock().await.watch.last_reopen.is_some());
    })
    .await;
}

#[tokio::test]
async fn a_share_that_dies_during_a_poll_stays_for_the_reopen_rules() {
    with_share(pw::test_stream(true), false, async |stream, dir| {
        let ends = async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            tests_streams::end(&stream);
        };
        let (err, ()) = tokio::join!(grab(CaptureKind::Poll, dir), ends);
        assert_eq!(err, "screencast stream ended");
        assert_eq!(state().await, (0, true));
        assert!(CAST.lock().await.last_fail.is_none(), "not a failed start");
    })
    .await;
}

#[tokio::test]
async fn a_paused_share_is_not_closed_for_having_no_frames() {
    let paused = tests_streams::paused_by_the_desktop();
    with_share(paused, false, async |_, dir| {
        for _ in 0..=FRESH_MISS_LIMIT {
            grab(CaptureKind::Poll, dir).await;
        }
        assert_eq!(state().await, (0, true));
        assert!(CAST.lock().await.last_fail.is_none());
    })
    .await;
}

/// Window mode closes a dead share at once and waits for the window.
#[tokio::test]
async fn a_dead_window_share_is_closed_and_remembered() {
    with_share(dead_stream(), false, async |_, _| {
        let err = stop_for_window(CAST.lock().await, None, WindowReady::Wait).await;
        assert!(err.is_err());
        assert!(!state().await.1);
        assert!(CAST.lock().await.watch.released_dead);
        let again = stop_for_window(CAST.lock().await, None, WindowReady::Wait).await;
        assert!(again.is_err());
        assert!(CAST.lock().await.watch.released_dead, "still a reopen");
    })
    .await;
    with_share(pw::test_stream(true), false, async |_, _| {
        let _ = stop_for_window(CAST.lock().await, None, WindowReady::Wait).await;
        assert!(!CAST.lock().await.watch.released_dead);
    })
    .await;
}

#[test]
fn a_new_window_share_after_a_dead_one_keeps_the_reopen_rules() {
    let now = Instant::now();
    let mut first = ReopenWatch::default();
    assert!(may_open_after_death(false, now, &mut first), "a first open");
    let mut watch = watch_after_death(ReopenWatch::default());
    assert!(may_open_after_death(true, now, &mut watch));
    assert!(!watch.released_dead);
    assert_eq!(watch.last_reopen, Some(now));

    let mut second = watch_after_death(watch);
    assert_eq!(second.reopens_this_game, 1);
    let gap = policy::REOPEN_GAP_MIN;
    let soon = now + gap - Duration::from_millis(1);
    assert!(!may_open_after_death(true, soon, &mut second));
    assert!(may_open_after_death(true, now + gap, &mut second));

    let mut no_token = watch_after_death(ReopenWatch::default());
    for minutes in 0..20 {
        let at = now + Duration::from_secs(60 * minutes);
        assert!(!may_open_after_death(false, at, &mut no_token));
    }
    reset_stall_on_game_start(&mut no_token);
    assert!(
        may_open_after_death(false, now, &mut no_token),
        "a new game"
    );
}

#[test]
fn capture_asks_the_reopen_rules_before_a_new_share() {
    let src = include_str!("mod.rs");
    let ask = src
        .find("if !may_open_after_death(token_saved,")
        .expect("the check");
    let open = src.find("open_session(&data_dir,").expect("the open");
    assert!(ask < open);
    let session = include_str!("session.rs");
    assert!(session.contains("reports_one_monitor(chosen.position(), chosen.size(), &outputs)"));
}

fn output(name: &str, x: i32, w: u32, h: u32, scale: u32) -> OutputRect {
    OutputRect {
        name: name.to_string(),
        x,
        y: 0,
        width: w,
        height: h,
        real_width: w * scale,
        real_height: h * scale,
    }
}

#[test]
fn a_bigger_monitor_than_the_chosen_one_is_kept_whole() {
    let outputs = [
        output("DP-1", 0, 1920, 1080, 1),
        output("DP-2", 1920, 1920, 1080, 2),
    ];
    let shared = reports_one_monitor(Some((1920, 0)), Some((1920, 1080)), &outputs);
    assert!(shared);
    let four_k = image::DynamicImage::ImageRgb8(image::RgbImage::new(3840, 2160));
    let kept = fit_stream_image(four_k, &outputs, Some("DP-1"), shared).unwrap();
    assert_eq!((kept.width(), kept.height()), (3840, 2160));

    let desktop = reports_one_monitor(Some((0, 0)), Some((3840, 1080)), &outputs);
    assert!(!desktop);
    let whole = image::DynamicImage::ImageRgb8(image::RgbImage::new(3840, 1080));
    let cut = fit_stream_image(whole, &outputs, Some("DP-1"), desktop).unwrap();
    assert_eq!((cut.width(), cut.height()), (1920, 1080));

    // Rounded by a fractional scale, and a portal that reports nothing.
    assert!(reports_one_monitor(
        Some((1921, 0)),
        Some((1919, 1080)),
        &outputs
    ));
    assert!(!reports_one_monitor(None, Some((1920, 1080)), &outputs));
    assert!(!reports_one_monitor(Some((0, 0)), None, &outputs));
    assert!(!reports_one_monitor(Some((0, 0)), Some((1920, 1080)), &[]));
}
