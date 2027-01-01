//! A share that ended goes through the reopen rules: the gap, and no new
//! prompt without a saved permission. Also which streams are never cropped.
//!
//! These run `capture` itself. `open_session` refuses in a test build, so an
//! open shows as a new `open_gen` and never reaches the desktop.

use std::sync::Arc;

use super::fit::{Place, fit_stream_image, reports_one_monitor};
use super::pw::tests_streams;
use super::token::write_token_for;
use super::*;
use crate::capture::geom::OutputRect;
use crate::capture::outputs;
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
        place: Place::default(),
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
async fn a_dead_share_with_a_token_reopens_on_any_grab_and_keeps_the_gap() {
    for first in [CaptureKind::Poll, CaptureKind::Tab] {
        with_share(dead_stream(), true, async |_, dir| {
            CAST.lock().await.watch.last_reopen = Some(Instant::now());
            for kind in [CaptureKind::Tab, CaptureKind::Poll, CaptureKind::Poll] {
                assert_eq!(grab(kind, dir).await, "screencast stream ended");
            }
            assert_eq!(state().await, (0, true), "reopened inside the gap");
            CAST.lock().await.watch.last_reopen = None;
            // With auto-detect off there are only Tabs.
            assert_eq!(grab(first, dir).await, OPEN_IN_PROGRESS);
            assert_eq!(state().await.0, 1);
            assert!(CAST.lock().await.watch.last_reopen.is_some());
        })
        .await;
    }
}

/// The new share ends before any grab has seen it streaming.
#[tokio::test]
async fn a_second_death_reopens_again_after_the_gap() {
    with_share(dead_stream(), true, async |_, dir| {
        assert_eq!(grab(CaptureKind::Poll, dir).await, OPEN_IN_PROGRESS);
        {
            let mut state = CAST.lock().await;
            if let Some(task) = state.open_task.take() {
                task.abort();
            }
            state.opening = false;
            state.last_fail = None;
            state.live = Some(live(&Arc::new(dead_stream())));
        }
        assert_eq!(
            grab(CaptureKind::Poll, dir).await,
            "screencast stream ended"
        );
        assert_eq!(state().await, (1, true), "reopened inside the gap");
        let past = Instant::now().checked_sub(policy::REOPEN_GAP_MIN);
        CAST.lock().await.watch.last_reopen = past;
        assert_eq!(grab(CaptureKind::Poll, dir).await, OPEN_IN_PROGRESS);
        assert_eq!(state().await.0, 2);
    })
    .await;
}

/// The Tab reads what it can from a share that is up. Only a later grab on
/// the dead share opens a new one.
#[tokio::test]
async fn a_tab_on_a_share_that_dies_during_it_does_not_reopen() {
    with_share(pw::test_stream(true), true, async |stream, dir| {
        let ends = async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            tests_streams::end(&stream);
        };
        let (err, ()) = tokio::join!(grab(CaptureKind::Tab, dir), ends);
        assert_eq!(err, "screencast stream ended");
        assert_eq!(state().await, (0, true));
        assert_eq!(grab(CaptureKind::Tab, dir).await, OPEN_IN_PROGRESS);
        assert_eq!(state().await.0, 1);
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
        assert!(CAST.lock().await.last_fail.is_none());
    })
    .await;
    // It failed before its first frame: a failed start, tried again later.
    let failed = pw::test_stream(false);
    tests_streams::end(&failed);
    with_share(failed, false, async |_, _| {
        let _ = stop_for_window(CAST.lock().await, None, WindowReady::Wait).await;
        assert!(!CAST.lock().await.watch.released_dead);
        assert!(CAST.lock().await.last_fail.is_some());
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
    let fresh = session
        .find("outputs::invalidate_output_geometry();")
        .expect("a fresh layout for a new share");
    let place = session
        .find("Place::new(chosen.position(), chosen.size(), &outputs)")
        .expect("what the portal reported");
    assert!(fresh < place);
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

/// A picture of DP-2 (384x216) from `capture`, with DP-1 as the chosen
/// monitor.
async fn picture_size(place: Place, layout: &[OutputRect]) -> (u32, u32) {
    let mut size = (0, 0);
    with_share(pw::test_stream(true), false, async |stream, dir| {
        if let Some(live) = CAST.lock().await.live.as_mut() {
            live.place = place;
        }
        outputs::seed_output_geometry(layout.to_vec());
        let (got, ()) = tokio::join!(
            capture(Some("DP-1"), CaptureKind::Poll, dir, false),
            tests_streams::deliver(&stream, 384, 216)
        );
        let image = got.expect("a picture").image;
        size = (image.width(), image.height());
    })
    .await;
    outputs::invalidate_output_geometry();
    size
}

#[tokio::test]
async fn capture_keeps_a_bigger_shared_monitor_whole() {
    let layout = [
        output("DP-1", 0, 192, 108, 1),
        output("DP-2", 192, 192, 108, 2),
    ];
    let (at, size) = (Some((192, 0)), Some((192, 108)));
    let whole = (384, 216);
    assert_eq!(
        picture_size(Place::new(at, size, &layout), &layout).await,
        whole
    );
    // The layout could not be read while the share opened.
    assert_eq!(
        picture_size(Place::new(at, size, &[]), &layout).await,
        whole
    );
    // The monitor was moved after the share opened.
    let mut moved = layout.clone();
    moved[1].x = 500;
    assert_eq!(
        picture_size(Place::new(at, size, &layout), &moved).await,
        whole
    );
    // A portal that reports nothing keeps the area rule.
    let unknown = picture_size(Place::default(), &layout).await;
    assert_ne!(unknown, whole);
}
