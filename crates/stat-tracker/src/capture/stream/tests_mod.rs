use crate::capture::geom::OutputRect;

use super::fit::*;
use super::policy::*;
use super::session::*;
use super::token::*;
use super::*;

/// Held by a test that uses the process-wide capture state.
pub(super) static GLOBALS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn output(name: &str, w: u32, h: u32) -> OutputRect {
    OutputRect {
        name: name.to_string(),
        x: 0,
        y: 0,
        width: w,
        height: h,
        real_width: w,
        real_height: h,
    }
}

#[test]
fn backoff_skips_a_recent_failure_and_allows_a_later_try() {
    assert!(should_try_stream(None, START_BACKOFF));
    assert!(!should_try_stream(
        Some(Duration::from_secs(1)),
        START_BACKOFF
    ));
    assert!(should_try_stream(Some(START_BACKOFF), START_BACKOFF));
    assert_eq!(SCREENCAST_FRAME_WAIT, Duration::from_secs(2));
}

#[test]
fn a_single_monitor_frame_is_not_cropped() {
    let outputs = [output("eDP-1", 1920, 1200), output("DP-1", 1920, 1080)];
    assert!(!stream_should_crop(
        1920,
        1080,
        outputs[1].area(),
        outputs.len()
    ));
    assert!(stream_should_crop(
        3840,
        1200,
        outputs[1].area(),
        outputs.len()
    ));
    assert!(!stream_should_crop(1920, 1080, outputs[0].area(), 1));
}

#[test]
fn a_desktop_sized_stream_crops_and_a_monitor_sized_one_does_not() {
    let mut dp = output("DP-1", 1920, 1080);
    dp.x = 1920;
    let outputs = [output("eDP-1", 1920, 1080), dp];
    let desktop = image::DynamicImage::ImageRgb8(image::RgbImage::new(3840, 1080));
    let cropped = fit_stream_image(desktop, &outputs, Some("DP-1"), false).unwrap();
    assert_eq!((cropped.width(), cropped.height()), (1920, 1080));
    let one = image::DynamicImage::ImageRgb8(image::RgbImage::new(1920, 1080));
    let kept = fit_stream_image(one, &outputs, Some("eDP-1"), false).unwrap();
    assert_eq!((kept.width(), kept.height()), (1920, 1080));
}

#[test]
fn the_share_closes_on_the_running_edge_and_only_on_the_stream() {
    assert!(should_close_share(true, true, false, true));
    assert!(!should_close_share(true, true, false, false));
    assert!(!should_close_share(true, false, false, true));
    assert!(!should_close_share(true, true, true, true));
    assert!(!should_close_share(false, true, false, true));
    assert!(should_try_stream(None, START_BACKOFF));
    assert_eq!(open_permit(true, false), OpenPermit::Busy);
    assert_eq!(open_permit(false, true), OpenPermit::Reuse);
    assert_eq!(open_permit(false, false), OpenPermit::Open);
    let mut placed = output("DP-1", 1920, 1080);
    placed.x = 1920;
    assert!(monitor_matches(
        Some((1920, 0)),
        Some((1920, 1080)),
        &placed
    ));
    assert!(!monitor_matches(Some((0, 0)), Some((1920, 1080)), &placed));
    assert!(!monitor_matches(None, Some((1920, 1080)), &placed));
    assert!(must_close_session(true, false));
    assert!(!must_close_session(true, true));
    assert!(!must_close_session(false, false));
}

#[test]
fn a_cancel_is_not_retried_and_kde_does_not_screenshot_a_late_tab() {
    assert!(is_user_cancel("org.freedesktop.portal.Error.Cancelled"));
    assert!(is_user_cancel("Dialog dismissed by the user"));
    assert!(!is_user_cancel("select_sources failed"));
    assert_eq!(tab_timeout_action("KDE", true), TabTimeoutAction::Skip);
    assert_eq!(tab_timeout_action("KDE", false), TabTimeoutAction::Skip);
    assert_eq!(tab_timeout_action("GNOME", false), TabTimeoutAction::Skip);
    assert_eq!(
        tab_timeout_action("GNOME", true),
        TabTimeoutAction::Screenshot
    );
    assert_eq!(
        tab_timeout_action("niri", true),
        TabTimeoutAction::Screenshot
    );
    assert_eq!(
        tab_timeout_action("Hyprland", false),
        TabTimeoutAction::Screenshot
    );
    assert!(screenshot_fallback_is_safe("sway", true));
    assert!(!screenshot_fallback_is_safe("ubuntu:GNOME", false));
    let _ = tab_timeout_counts();
    assert_eq!(PERMISSION_DIALOG_TIMEOUT, Duration::from_secs(60));
    assert_eq!(NEVER_STREAMING_WAIT, Duration::from_secs(6));
    assert!(!drop_unstarted_stream(
        false,
        Duration::from_secs(2),
        NEVER_STREAMING_WAIT
    ));
    assert!(drop_unstarted_stream(
        false,
        NEVER_STREAMING_WAIT,
        NEVER_STREAMING_WAIT
    ));
    assert!(!drop_unstarted_stream(
        true,
        Duration::from_secs(30),
        NEVER_STREAMING_WAIT
    ));
    assert!(capture_now_blocked_by_daemon_share("KDE", true));
    assert!(capture_now_blocked_by_daemon_share("KDE Plasma", true));
    assert!(capture_now_blocked_by_daemon_share("kwin", true));
    assert!(!capture_now_blocked_by_daemon_share("KDE", false));
    assert!(!capture_now_blocked_by_daemon_share("niri", true));
    assert_eq!(
        fallback_line_for("screencast backoff", Some(ShotMethod::Portal)),
        "screencast backoff; falling back to Older screenshot"
    );
    assert_eq!(
        fallback_line_for("screencast backoff", Some(ShotMethod::Wayshot)),
        "screencast backoff; falling back to a wayshot screenshot"
    );
    assert_eq!(
        fallback_line_for("screencast backoff", None),
        "screencast backoff; screenshot skipped"
    );
    match select_error("org.freedesktop.portal.Error.Cancelled".into(), true) {
        OpenFail::Other(msg) => assert_eq!(msg, "select_sources cancelled"),
        OpenFail::Select(_) => panic!("a decline must keep the restore token"),
    }
    match select_error("portal rejected the request".into(), true) {
        OpenFail::Select(_) => {}
        OpenFail::Other(msg) => panic!("a token failure should retry without it: {msg}"),
    }
    assert!(is_stream_miss(STREAM_MISS));
    assert!(is_share_opening(OPEN_IN_PROGRESS));
    assert!(!is_stream_miss(OPEN_IN_PROGRESS));
    assert!(!may_open_share(true, false, false));
    assert!(may_open_share(true, true, false));
    assert!(may_open_share(false, false, false));
    assert!(fresh_miss_should_restart(
        FRESH_MISS_LIMIT,
        FRESH_MISS_LIMIT
    ));
    assert!(!fresh_miss_should_restart(
        FRESH_MISS_LIMIT - 1,
        FRESH_MISS_LIMIT
    ));
    let mut reads = 0u32;
    assert!(!share_close_due(false, true, false, false, || {
        reads += 1;
        true
    }));
    assert_eq!(reads, 0);
    assert!(share_close_due(true, true, false, false, || {
        reads += 1;
        true
    }));
    assert_eq!(reads, 1);
    assert!(
        share_close_due(true, true, false, true, || false),
        "a window share closes at game stop with no token"
    );
    assert!(!share_close_due(true, true, false, false, || false));
    let now = Instant::now();
    assert!(portal_warn_due(None, now, START_BACKOFF));
    assert!(!portal_warn_due(Some(now), now, START_BACKOFF));
    assert!(portal_warn_due(
        Some(now - START_BACKOFF),
        now,
        START_BACKOFF
    ));
}

#[test]
fn an_unavailable_portal_is_not_a_missing_hidden_cursor() {
    assert_eq!(
        cursor_modes_block(true, false, false),
        CursorModesBlock::PortalUnavailable
    );
    assert_eq!(
        cursor_modes_block(false, true, false),
        CursorModesBlock::PortalUnavailable
    );
    assert_eq!(
        cursor_modes_block(true, true, true),
        CursorModesBlock::PortalUnavailable
    );
    assert_eq!(
        cursor_modes_block(false, false, false),
        CursorModesBlock::NoHiddenCursor
    );
    assert_eq!(cursor_modes_block(false, false, true), CursorModesBlock::Ok);
    assert_eq!(PORTAL_UNAVAILABLE, "screencast portal is unavailable");
    // Backoff on KDE calls screenshot_if_safe, which uses this predicate
    // and does not call portal::capture.
    assert!(!screenshot_fallback_is_safe("KDE", true));
    assert!(!screenshot_fallback_is_safe("KDE", false));
    assert!(!screenshot_fallback_is_safe("plasma", true));
    assert!(!screenshot_fallback_is_safe("kwin", false));
    assert!(!screenshot_fallback_is_safe("KDE:plasma", true));
}

#[test]
fn restore_token_is_replaced_atomically_and_private() {
    let dir = tempfile::tempdir().unwrap();
    write_token(dir.path(), "secret-token");
    let path = token_path(dir.path());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "secret-token");
    assert!(!dir.path().join(format!("{TOKEN_FILE}.tmp")).exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        let mut perms = std::fs::metadata(&path).unwrap().permissions();
        perms.set_mode(0o644);
        std::fs::set_permissions(&path, perms).unwrap();
    }
    write_token(dir.path(), "next-token");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "next-token");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    assert!(!dir.path().join(format!("{TOKEN_FILE}.tmp")).exists());
}

/// Clears the process-wide decline flags if a test stops early.
struct DeclineReset;

impl Drop for DeclineReset {
    fn drop(&mut self) {
        SHARE_DECLINED.store(false, Ordering::Release);
        DECLINE_LOGGED.store(false, Ordering::Release);
        crate::ocr_status::set_share_notice("");
    }
}

#[derive(Clone, Default)]
struct LogBuf(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for LogBuf {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for LogBuf {
    type Writer = LogBuf;
    fn make_writer(&'a self) -> LogBuf {
        self.clone()
    }
}

fn with_log_level(level: tracing::Level, f: impl FnOnce()) -> String {
    let buf = LogBuf::default();
    let sub = tracing_subscriber::fmt()
        .with_writer(buf.clone())
        .with_ansi(false)
        .with_max_level(level)
        .finish();
    tracing::subscriber::with_default(sub, f);
    String::from_utf8(buf.0.lock().unwrap().clone()).unwrap()
}

fn with_log(f: impl FnOnce()) -> String {
    with_log_level(tracing::Level::WARN, f)
}

#[test]
fn a_skipped_screenshot_is_info_once_per_backoff_window() {
    let now = Instant::now();
    for last in [None, Some(now), Some(now - START_BACKOFF)] {
        assert_eq!(
            screenshot_skip_log_is_info(last, now),
            portal_warn_due(last, now, START_BACKOFF)
        );
    }
    let (info, next) = screenshot_skip_step(None, now);
    assert!(info);
    assert_eq!(next, Some(now));
    let (info, next) = screenshot_skip_step(Some(now), now);
    assert!(!info);
    assert_eq!(next, Some(now));
    let (info, next) = screenshot_skip_step(Some(now - START_BACKOFF), now);
    assert!(info);
    assert_eq!(next, Some(now));

    *SKIP_LOG_AT.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let first = with_log_level(tracing::Level::INFO, || {
        log_screenshot_skipped("screencast backoff");
    });
    let second = with_log_level(tracing::Level::INFO, || {
        log_screenshot_skipped("screencast backoff");
    });
    assert_eq!(first.matches("screencast screenshot skipped").count(), 1);
    assert!(first.contains("INFO"));
    assert!(first.contains("screencast backoff"));
    assert!(
        !second.contains("screencast screenshot skipped"),
        "a second skip inside the window is debug, and this subscriber stops at info: {second}"
    );
    *SKIP_LOG_AT.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

#[test]
fn an_unavailable_portal_warns_once_per_backoff_episode() {
    let now = Instant::now();
    assert!(portal_should_warn(None, now, PortalFail::Proxy));
    let again = now + START_BACKOFF;
    assert!(
        !portal_should_warn(Some((now, PortalFail::Proxy)), again, PortalFail::Proxy),
        "a retry one backoff later does not warn again"
    );
    assert!(
        portal_should_warn(
            Some((now, PortalFail::Proxy)),
            again,
            PortalFail::CursorEmpty
        ),
        "a different failure kind warns"
    );
    assert!(portal_should_warn(
        Some((now, PortalFail::Proxy)),
        now + PORTAL_WARN_WINDOW,
        PortalFail::Proxy
    ));
    assert!(!portal_should_warn(
        Some((now, PortalFail::Proxy)),
        now + PORTAL_WARN_WINDOW - Duration::from_secs(1),
        PortalFail::Proxy
    ));

    // A local slot, the same way match-end OCR fallback takes an
    // AtomicBool. The process-wide slot is what a full-suite run shares.
    let slot = std::sync::Mutex::new(None);
    let first = with_log_level(tracing::Level::WARN, || {
        let _ = portal_unavailable_in(&slot, PortalFail::Proxy, &"portal down");
        let _ = portal_unavailable_in(&slot, PortalFail::Proxy, &"portal is gone");
    });
    assert_eq!(first.matches(PORTAL_UNAVAILABLE).count(), 1);
    assert!(first.contains("WARN"));
    assert!(first.contains("portal down"));
    let second = with_log_level(tracing::Level::WARN, || {
        let _ = portal_unavailable_in(&slot, PortalFail::Proxy, &"portal down");
    });
    assert!(
        !second.contains(PORTAL_UNAVAILABLE),
        "the same kind inside the window does not warn again: {second}"
    );
    let other = with_log_level(tracing::Level::WARN, || {
        let _ = portal_unavailable_in(&slot, PortalFail::CursorRead, &"cursor read failed");
    });
    assert_eq!(other.matches(PORTAL_UNAVAILABLE).count(), 1);
    clear_portal_warn_in(&slot);
    let after_clear = with_log_level(tracing::Level::WARN, || {
        let _ = portal_unavailable_in(&slot, PortalFail::Proxy, &"portal down");
    });
    assert_eq!(
        after_clear.matches(PORTAL_UNAVAILABLE).count(),
        1,
        "a successful open clears the episode, so the next outage warns"
    );
}

fn tab_obs(waited: bool, got_fresh: bool, buffer_during_wait: bool) -> Observe {
    Observe::Tab {
        health: StreamHealth::Streaming,
        waited,
        got_fresh,
        buffer_during_wait,
    }
}

fn quiet_polls(watch: &mut ReopenWatch, now: Instant, n: u32) {
    for _ in 0..n {
        assert_eq!(
            reopen_step(
                Observe::Poll {
                    health: StreamHealth::Streaming
                },
                true,
                now,
                watch
            ),
            ReopenStep::Keep
        );
    }
}

#[test]
fn a_quiet_stream_never_reopens_and_a_dead_one_is_reopened_but_not_twice_in_a_row() {
    let now = Instant::now();
    let mut watch = ReopenWatch::default();
    quiet_polls(&mut watch, now + Duration::from_secs(60), 8);
    assert!(watch.pending.is_none());
    assert_eq!(watch.reopens_this_game, 0);
    assert_eq!(watch.soft_misses, 0);

    let mut dead = ReopenWatch::default();
    assert_eq!(
        reopen_step(
            Observe::Poll {
                health: StreamHealth::Error
            },
            true,
            now,
            &mut dead
        ),
        ReopenStep::Reopen(REOPEN_DEAD)
    );
    assert_eq!(
        reopen_step(
            Observe::Poll {
                health: StreamHealth::Error
            },
            true,
            now,
            &mut dead
        ),
        ReopenStep::Keep,
        "the same dead stream is not reopened twice in a row"
    );
    let mut unconnected = ReopenWatch::default();
    assert_eq!(
        reopen_step(
            Observe::Poll {
                health: StreamHealth::Unconnected
            },
            true,
            now,
            &mut unconnected
        ),
        ReopenStep::Reopen(REOPEN_DEAD)
    );
    assert_eq!(
        reopen_step(
            Observe::Poll {
                health: StreamHealth::Unconnected
            },
            true,
            now,
            &mut unconnected
        ),
        ReopenStep::Keep
    );
    let mut paused = ReopenWatch::default();
    assert_eq!(
        reopen_step(
            Observe::Poll {
                health: StreamHealth::Paused {
                    paused_for: Duration::from_secs(1)
                }
            },
            true,
            now,
            &mut paused
        ),
        ReopenStep::Keep
    );
    assert_eq!(
        reopen_step(
            Observe::Poll {
                health: StreamHealth::Paused {
                    paused_for: PAUSED_PERSIST
                }
            },
            true,
            now,
            &mut paused
        ),
        ReopenStep::Reopen(REOPEN_DEAD)
    );
}

#[test]
fn two_tab_soft_misses_reopen_on_the_next_poll_and_again_after_the_gap() {
    let now = Instant::now();
    let mut watch = ReopenWatch::default();
    assert_eq!(
        reopen_step(tab_obs(true, false, false), true, now, &mut watch),
        ReopenStep::Keep,
        "one soft miss does not reopen"
    );
    assert_eq!(watch.soft_misses, 1);
    assert_eq!(
        reopen_step(tab_obs(true, false, false), true, now, &mut watch),
        ReopenStep::HoldForPoll,
        "the Tab that trips the stall keeps its result"
    );
    assert!(matches!(watch.pending, Some(Pending::Tabs)));
    assert_eq!(
        reopen_step(
            Observe::Poll {
                health: StreamHealth::Streaming
            },
            true,
            now,
            &mut watch
        ),
        ReopenStep::Reopen(REOPEN_TABS)
    );
    assert_eq!(watch.reopens_this_game, 1);
    assert_eq!(watch.soft_misses, 0);

    assert_eq!(
        reopen_step(tab_obs(true, false, false), true, now, &mut watch),
        ReopenStep::Keep
    );
    assert_eq!(
        reopen_step(tab_obs(true, false, false), true, now, &mut watch),
        ReopenStep::HoldForPoll,
        "a second pair in the same game asks for another reopen"
    );
    assert_eq!(
        reopen_step(
            Observe::Poll {
                health: StreamHealth::Streaming
            },
            true,
            now,
            &mut watch
        ),
        ReopenStep::Keep,
        "inside the gap the reopen waits"
    );
    assert!(matches!(watch.pending, Some(Pending::Tabs)));
    assert_eq!(
        reopen_step(
            Observe::Poll {
                health: StreamHealth::Streaming
            },
            true,
            now + REOPEN_GAP_MIN,
            &mut watch
        ),
        ReopenStep::Reopen(REOPEN_TABS),
        "after the gap the second stall in the same game reopens"
    );

    let mut buffered = ReopenWatch::default();
    assert_eq!(
        reopen_step(tab_obs(true, false, true), true, now, &mut buffered),
        ReopenStep::Keep
    );
    assert_eq!(
        reopen_step(tab_obs(true, false, true), true, now, &mut buffered),
        ReopenStep::Keep,
        "a PipeWire buffer during the wait is not a soft miss"
    );
    assert_eq!(buffered.soft_misses, 0);

    let mut fresh = ReopenWatch::default();
    assert_eq!(
        reopen_step(tab_obs(true, false, false), true, now, &mut fresh),
        ReopenStep::Keep
    );
    assert_eq!(fresh.soft_misses, 1);
    assert_eq!(
        reopen_step(tab_obs(true, true, false), true, now, &mut fresh),
        ReopenStep::Keep
    );
    assert_eq!(fresh.soft_misses, 0, "a fresh Tab frame clears the streak");
}

#[test]
fn a_reopen_waits_out_the_gap_and_a_new_game_keeps_that_clock() {
    let now = Instant::now();
    let mut watch = ReopenWatch::default();
    assert_eq!(
        reopen_step(tab_obs(true, false, false), true, now, &mut watch),
        ReopenStep::Keep
    );
    assert_eq!(
        reopen_step(tab_obs(true, false, false), true, now, &mut watch),
        ReopenStep::HoldForPoll
    );
    assert_eq!(
        reopen_step(
            Observe::Poll {
                health: StreamHealth::Streaming
            },
            true,
            now,
            &mut watch
        ),
        ReopenStep::Reopen(REOPEN_TABS)
    );
    let opened_at = watch.last_reopen.expect("the reopen stamps the clock");

    reset_stall_on_game_start(&mut watch);
    assert_eq!(watch.reopens_this_game, 0);
    assert_eq!(watch.soft_misses, 0);
    assert_eq!(watch.last_reopen, Some(opened_at));
    assert_eq!(
        reopen_step(tab_obs(true, false, false), true, now, &mut watch),
        ReopenStep::Keep
    );
    assert_eq!(
        reopen_step(tab_obs(true, false, false), true, now, &mut watch),
        ReopenStep::HoldForPoll
    );
    let too_soon = now + REOPEN_GAP_MIN - Duration::from_secs(1);
    assert_eq!(
        reopen_step(
            Observe::Poll {
                health: StreamHealth::Streaming
            },
            true,
            too_soon,
            &mut watch
        ),
        ReopenStep::Keep,
        "the gap has not elapsed"
    );
    assert!(matches!(watch.pending, Some(Pending::Tabs)));
    assert_eq!(
        reopen_step(
            Observe::Poll {
                health: StreamHealth::Streaming
            },
            true,
            now + REOPEN_GAP_MIN,
            &mut watch
        ),
        ReopenStep::Reopen(REOPEN_TABS)
    );

    let closed = watch_after_close(watch);
    assert_eq!(closed.last_reopen, Some(now + REOPEN_GAP_MIN));
    assert_eq!(closed.reopens_this_game, 0);
}

#[test]
fn a_relaunch_without_a_token_never_reopens() {
    let now = Instant::now();
    let mut watch = ReopenWatch::default();
    assert_eq!(
        reopen_step(
            Observe::Poll {
                health: StreamHealth::Error
            },
            false,
            now,
            &mut watch
        ),
        ReopenStep::KeepNoToken
    );
    for _ in 0..4 {
        assert_eq!(
            reopen_step(
                Observe::Poll {
                    health: StreamHealth::Error
                },
                false,
                now,
                &mut watch
            ),
            ReopenStep::Keep
        );
    }
    let mut tabs = ReopenWatch::default();
    assert_eq!(
        reopen_step(tab_obs(true, false, false), false, now, &mut tabs),
        ReopenStep::Keep
    );
    assert_eq!(
        reopen_step(tab_obs(true, false, false), false, now, &mut tabs),
        ReopenStep::KeepNoToken
    );
    assert_eq!(
        reopen_step(
            Observe::Poll {
                health: StreamHealth::Streaming
            },
            false,
            now,
            &mut tabs
        ),
        ReopenStep::Keep
    );
    assert!(tabs.pending.is_none());
    assert_eq!(tabs.reopens_this_game, 0);
}

#[test]
fn a_new_game_resets_the_stall_watch_except_the_gap_clock() {
    let now = Instant::now();
    let mut watch = ReopenWatch {
        soft_misses: 2,
        last_reopen: Some(now),
        pending: Some(Pending::Tabs),
        death_latched: true,
        token_warned: true,
        reopens_this_game: 3,
        released_dead: true,
    };
    let _globals = GLOBALS.blocking_lock();
    STALL_RESET.store(false, Ordering::Release);
    assert!(!note_game_edge(true, true));
    apply_stall_reset(&mut watch);
    assert_eq!(
        watch.reopens_this_game, 3,
        "staying in a game does not reset"
    );
    assert!(note_game_edge(false, true));
    apply_stall_reset(&mut watch);
    assert_eq!(watch.reopens_this_game, 0);
    assert_eq!(watch.soft_misses, 0);
    assert!(watch.pending.is_none());
    assert!(!watch.death_latched);
    assert!(!watch.token_warned && !watch.released_dead);
    assert_eq!(watch.last_reopen, Some(now));
    STALL_RESET.store(false, Ordering::Release);
}

fn poll(health: StreamHealth, now: Instant, watch: &mut ReopenWatch) -> ReopenStep {
    reopen_step(Observe::Poll { health }, true, now, watch)
}

#[test]
fn the_reopen_gap_escalates_and_never_closes() {
    assert_eq!(reopen_gap(0), REOPEN_GAP_MIN);
    assert_eq!(reopen_gap(1), REOPEN_GAP_MIN);
    assert_eq!(reopen_gap(2), REOPEN_GAP_MIN * 2);
    assert_eq!(reopen_gap(3), REOPEN_GAP_MIN * 4);
    assert_eq!(reopen_gap(4), REOPEN_GAP_MAX);
    assert_eq!(reopen_gap(u32::MAX), REOPEN_GAP_MAX);
    for n in 0..64 {
        assert!(reopen_gap(n) >= REOPEN_GAP_MIN);
        assert!(reopen_gap(n) <= REOPEN_GAP_MAX);
    }
}

#[test]
fn a_second_dead_stream_in_the_same_game_reopens_after_the_gap() {
    let start = Instant::now();
    let mut watch = ReopenWatch::default();
    assert_eq!(
        poll(StreamHealth::Error, start, &mut watch),
        ReopenStep::Reopen(REOPEN_DEAD)
    );
    // The new stream comes up, then dies again in the same game.
    let up = start + Duration::from_secs(5);
    assert_eq!(
        poll(StreamHealth::Streaming, up, &mut watch),
        ReopenStep::Keep
    );
    let died = start + Duration::from_secs(20);
    for at in [died, died + Duration::from_secs(10)] {
        assert_eq!(
            poll(StreamHealth::Error, at, &mut watch),
            ReopenStep::Keep,
            "a stall inside the gap waits"
        );
    }
    // A Tab that sees the dead stream inside the gap holds for a poll and
    // keeps the reopen wanted.
    assert_eq!(
        reopen_step(
            Observe::Tab {
                health: StreamHealth::Error,
                waited: false,
                got_fresh: false,
                buffer_during_wait: false,
            },
            true,
            died + Duration::from_secs(15),
            &mut watch
        ),
        ReopenStep::HoldForPoll
    );
    assert_eq!(
        poll(
            StreamHealth::Error,
            start + REOPEN_GAP_MIN - Duration::from_secs(1),
            &mut watch
        ),
        ReopenStep::Keep
    );
    assert!(matches!(watch.pending, Some(Pending::Dead)));
    assert_eq!(
        poll(StreamHealth::Error, start + REOPEN_GAP_MIN, &mut watch),
        ReopenStep::Reopen(REOPEN_DEAD),
        "the second stall in one game is not left dead"
    );
    assert_eq!(watch.reopens_this_game, 2);
    assert!(watch.pending.is_none());
}

#[test]
fn a_stream_that_keeps_dying_is_reopened_without_a_storm() {
    // Polls every 1.5 s for two hours of one game. Each reopened stream
    // streams once and then dies again.
    let start = Instant::now();
    let step = Duration::from_millis(1500);
    let mut watch = ReopenWatch::default();
    let mut reopens: Vec<Instant> = Vec::new();
    let mut fresh_stream = false;
    let mut at = start;
    while at < start + Duration::from_secs(2 * 60 * 60) {
        let health = if fresh_stream {
            fresh_stream = false;
            StreamHealth::Streaming
        } else {
            StreamHealth::Error
        };
        if let ReopenStep::Reopen(_) = poll(health, at, &mut watch) {
            reopens.push(at);
            fresh_stream = true;
        }
        at += step;
    }
    for pair in reopens.windows(2) {
        assert!(
            pair[1] - pair[0] >= REOPEN_GAP_MIN,
            "two reopens closer than the minimum gap"
        );
        assert!(
            pair[1] - pair[0] <= REOPEN_GAP_MAX + step,
            "a dead stream waited longer than the longest gap"
        );
    }
    // Reopens at about 0, 1, 3 and 7 minutes, then every 5 minutes.
    assert!(
        reopens.len() <= 30,
        "{} reopens in two hours is a storm",
        reopens.len()
    );
    let last = *reopens.last().expect("the stream was reopened");
    assert!(
        start + Duration::from_secs(2 * 60 * 60) - last <= REOPEN_GAP_MAX + step,
        "the stream was left dead at the end of the game"
    );
}

fn report(
    phase: pw::ReportedPhase,
    paused_for: Option<Duration>,
    self_paused: bool,
) -> pw::StreamReport {
    pw::StreamReport {
        phase,
        paused_for,
        self_paused,
        core_fault: false,
        has_streamed: true,
    }
}

#[test]
fn our_own_pause_is_a_healthy_stream_and_a_foreign_pause_still_dies() {
    let ours = health_of(report(
        pw::ReportedPhase::Paused,
        Some(Duration::ZERO),
        true,
    ));
    assert_eq!(ours, StreamHealth::Streaming);
    assert!(!health_is_dead(ours));
    let foreign = health_of(report(
        pw::ReportedPhase::Paused,
        Some(PAUSED_PERSIST),
        false,
    ));
    assert_eq!(
        foreign,
        StreamHealth::Paused {
            paused_for: PAUSED_PERSIST
        }
    );
    assert!(health_is_dead(foreign));
    // A dead foreign pause reopens on the next poll, as before.
    let now = Instant::now();
    let mut watch = ReopenWatch::default();
    assert_eq!(
        reopen_step(Observe::Poll { health: foreign }, true, now, &mut watch),
        ReopenStep::Reopen(REOPEN_DEAD)
    );
    // Our pause keeps a latched death from blocking the next one: it
    // reads as Streaming and clears the latch.
    assert!(watch.death_latched);
    assert_eq!(
        reopen_step(Observe::Poll { health: ours }, true, now, &mut watch),
        ReopenStep::Keep
    );
    assert!(!watch.death_latched);
    // Tab soft misses still count while our pause reads as Streaming.
    let tab = Observe::Tab {
        health: ours,
        waited: true,
        got_fresh: false,
        buffer_during_wait: false,
    };
    reopen_step(tab, true, now, &mut watch);
    assert_eq!(watch.soft_misses, 1);
}

#[test]
fn a_closed_session_marks_the_stream_as_ended_from_outside() {
    let open = pw::test_stream(true);
    mark_external_if(false, &open);
    assert!(!open.external_end_for_test());
    let closed = pw::test_stream(true);
    mark_external_if(true, &closed);
    assert!(closed.external_end_for_test());
}

/// Where a closed portal session is told to the pause fail-safe, and
/// that it comes first: in `health_now` before the stuck check, in
/// `Live::drop` before the stream (and its retire check) is dropped, and
/// in `capture` before the grab's verdict.
#[test]
fn a_closed_session_is_marked_before_each_pause_verdict() {
    let src = include_str!("mod.rs");
    let body = |start: &str, end: &str| -> String {
        let at = src.find(start).unwrap_or_else(|| panic!("{start}"));
        let rest = &src[at..];
        rest[..rest.find(end).unwrap_or_else(|| panic!("{end}"))].to_string()
    };
    let mark = concat!("mark_if_portal_closed(", "");
    let health = body(concat!("fn health_now(", "stream"), "\n}\n");
    assert!(
        health.find(mark).expect("health_now marks")
            < health
                .find(concat!("check_stuck_", "resume()"))
                .expect("stuck check")
    );
    let live = body(concat!("impl Drop for ", "Live {"), "\n}\n");
    assert!(
        live.find(mark).expect("Live::drop marks")
            < live
                .find(concat!("drop(", "stream);"))
                .expect("stream dropped")
    );
    let capture = body(concat!("pub async fn ", "capture("), "\n}\n");
    let grab = capture
        .find(concat!("stream.grab(", "timeout"))
        .expect("the grab");
    let after = &capture[grab..];
    assert!(
        after.find(mark).expect("capture marks after the grab")
            < after
                .find(concat!("note_grab_", "result(&grabbed)"))
                .expect("the verdict")
    );
}

/// The round-1 fix's wiring: `health_now` runs the stuck-resume check
/// before it reads health, so a stream stuck after the tracker's own
/// pause trips (and is counted) before the 2 s paused rule reopens it.
#[test]
fn health_now_trips_a_stuck_resume_before_reading_health() {
    let stream = pw::test_stream_stuck_after_our_pause();
    assert!(!stream.pause_tripped());
    let health = health_now(&stream);
    assert!(stream.pause_tripped(), "tripped by the health read");
    assert!(stream.wants_active(), "running as rc.6 from here");
    // The pause is still real, so health still reports it.
    assert!(matches!(health, StreamHealth::Paused { .. }));
}

#[test]
fn a_poll_that_resumes_waits_longer_but_under_the_poll() {
    assert_eq!(poll_wait(4, false), Duration::from_millis(350));
    assert_eq!(poll_wait(4, true), Duration::from_millis(750));
    assert_eq!(poll_wait(2, true), Duration::from_millis(1_000));
    for fps in 1..=5 {
        assert!(poll_wait(fps, true) <= crate::config::NEW_READER_POLL_INTERVAL);
    }
}

#[test]
fn a_stall_classifies_as_dead_then_waiting_then_quiet() {
    let short = QUIET_STALL - Duration::from_millis(1);
    assert_eq!(classify_stall(true, true, short), Some(Stall::Dead));
    assert_eq!(
        classify_stall(false, true, Duration::ZERO),
        Some(Stall::ReopenWaiting)
    );
    assert_eq!(
        classify_stall(false, false, QUIET_STALL),
        Some(Stall::Quiet)
    );
    assert_eq!(classify_stall(false, false, short), None);
}

const KINDS: [CaptureKind; 2] = [CaptureKind::Tab, CaptureKind::Poll];
const STALLS: [Stall; 3] = [Stall::Dead, Stall::ReopenWaiting, Stall::Quiet];

#[test]
fn a_stalled_stream_screenshots_on_niri_wlroots_and_forced_gnome_never_on_kde() {
    for stall in STALLS {
        for kind in KINDS {
            for forced in [false, true] {
                for kde in ["KDE", "plasma", "KDE:plasma", "kwin"] {
                    assert!(
                        !stall_screenshot(kde, forced, Some(stall), kind),
                        "{kde} forced={forced} {stall:?} {kind:?} must not screenshot"
                    );
                }
                for safe in ["niri", "sway", "Hyprland", "wlroots", "river"] {
                    assert!(
                        stall_screenshot(safe, forced, Some(stall), kind),
                        "{safe} forced={forced} {stall:?} {kind:?} must fall back"
                    );
                }
            }
            assert!(!stall_screenshot("GNOME", false, Some(stall), kind));
        }
    }
    for desktop in ["niri", "sway", "GNOME", "KDE"] {
        for kind in KINDS {
            assert!(
                !stall_screenshot(desktop, true, None, kind),
                "{desktop}: a healthy stream is not replaced by a screenshot"
            );
        }
    }
}

#[test]
fn forced_gnome_never_screenshots_a_quiet_poll() {
    for gnome in ["GNOME", "ubuntu:GNOME"] {
        assert!(
            !stall_screenshot(gnome, true, Some(Stall::Quiet), CaptureKind::Poll),
            "{gnome}: the portal flashes the screen on every quiet poll"
        );
        assert!(stall_screenshot(
            gnome,
            true,
            Some(Stall::Quiet),
            CaptureKind::Tab
        ));
        for stall in [Stall::Dead, Stall::ReopenWaiting] {
            for kind in KINDS {
                assert!(
                    stall_screenshot(gnome, true, Some(stall), kind),
                    "{gnome} {stall:?} {kind:?} keeps its fallback"
                );
            }
        }
    }
}

#[test]
fn wayshot_is_tried_first_on_screencopy_desktops_only() {
    for desktop in ["niri", "sway", "Hyprland", "wayfire", "river", "labwc"] {
        assert_eq!(first_shot_method(desktop, true), ShotMethod::Wayshot);
        assert_eq!(
            first_shot_method(desktop, false),
            ShotMethod::Portal,
            "{desktop}: no Wayland socket, no wayshot"
        );
    }
    for desktop in ["GNOME", "ubuntu:GNOME", "KDE", "plasma", ""] {
        assert_eq!(first_shot_method(desktop, true), ShotMethod::Portal);
    }
}

#[test]
fn quiet_poll_screenshots_are_at_most_one_per_gap() {
    let now = Instant::now();
    assert!(quiet_poll_shot_due(None, now));
    assert!(!quiet_poll_shot_due(Some(now), now));
    assert!(!quiet_poll_shot_due(
        Some(now),
        now + QUIET_SHOT_GAP - Duration::from_millis(1)
    ));
    assert!(quiet_poll_shot_due(Some(now), now + QUIET_SHOT_GAP));

    // 1.5 s polls on a still niri screen for one minute: about six shots.
    let mut last = None;
    let mut shots = 0;
    let mut at = now;
    while at < now + Duration::from_secs(60) {
        let due = quiet_poll_shot_due(last, at);
        if stall_fallback_at(
            StallSite::ReusedFrame,
            CaptureKind::Poll,
            Some(Stall::Quiet),
            "niri",
            true,
            due,
        )
        .is_some()
        {
            shots += 1;
            last = Some(at);
        }
        at += Duration::from_millis(1500);
    }
    assert!((5..=6).contains(&shots), "{shots} quiet shots in a minute");
}

#[test]
fn each_capture_site_decides_its_own_stall_fallback() {
    use StallSite::*;
    let running = GrabError {
        shutting_down: false,
    };
    let stopping = GrabError {
        shutting_down: true,
    };
    // A dead stream before the grab is a Dead stall for Tab and poll.
    for kind in KINDS {
        assert_eq!(
            stall_fallback_at(DeadBeforeGrab, kind, None, "niri", true, false),
            Some(Stall::Dead)
        );
        assert_eq!(
            stall_fallback_at(DeadBeforeGrab, kind, None, "KDE", true, true),
            None
        );
    }
    // A reused frame only matters to a poll.
    for stall in STALLS {
        assert_eq!(
            stall_fallback_at(
                ReusedFrame,
                CaptureKind::Tab,
                Some(stall),
                "niri",
                true,
                true
            ),
            None
        );
        assert_eq!(
            stall_fallback_at(
                ReusedFrame,
                CaptureKind::Poll,
                Some(stall),
                "niri",
                true,
                true
            ),
            Some(stall)
        );
    }
    // The quiet rate limit holds back a poll; dead and waiting ones are not limited.
    assert_eq!(
        stall_fallback_at(
            ReusedFrame,
            CaptureKind::Poll,
            Some(Stall::Quiet),
            "niri",
            true,
            false
        ),
        None
    );
    for stall in [Stall::Dead, Stall::ReopenWaiting] {
        for site in [ReusedFrame, running] {
            assert_eq!(
                stall_fallback_at(site, CaptureKind::Poll, Some(stall), "sway", false, false),
                Some(stall)
            );
        }
    }
    // A Tab grab error on a quiet stream is not rate limited.
    assert_eq!(
        stall_fallback_at(
            running,
            CaptureKind::Tab,
            Some(Stall::Quiet),
            "niri",
            true,
            false
        ),
        Some(Stall::Quiet)
    );
    // Nothing during shutdown, nothing without a stall, nothing on KDE.
    for kind in KINDS {
        assert_eq!(
            stall_fallback_at(stopping, kind, Some(Stall::Dead), "niri", true, true),
            None
        );
        assert_eq!(
            stall_fallback_at(running, kind, None, "niri", true, true),
            None
        );
        for stall in STALLS {
            for site in [ReusedFrame, running] {
                assert_eq!(
                    stall_fallback_at(site, kind, Some(stall), "KDE", true, true),
                    None
                );
            }
        }
    }
    // Forced GNOME: no quiet poll, but a dead stream still falls back.
    assert_eq!(
        stall_fallback_at(
            ReusedFrame,
            CaptureKind::Poll,
            Some(Stall::Quiet),
            "GNOME",
            true,
            true
        ),
        None
    );
    assert_eq!(
        stall_fallback_at(DeadBeforeGrab, CaptureKind::Poll, None, "GNOME", true, true),
        Some(Stall::Dead)
    );
}

#[test]
fn capture_calls_reopen_step_and_a_poll_waits_one_frame_plus_margin() {
    assert_eq!(reuse_wait(2), Duration::from_millis(600));
    assert_eq!(reuse_wait(4), Duration::from_millis(350));
    assert_eq!(REOPEN_GAP_MIN, Duration::from_secs(60));
    assert_eq!(REOPEN_GAP_MAX, Duration::from_secs(5 * 60));
    let src = include_str!("mod.rs");
    let capture_at = src.find("pub async fn capture(").expect("capture");
    let after = &src[capture_at..];
    let end = after.find("\nasync fn tab_timeout(").expect("tab_timeout");
    let body = &after[..end];
    assert!(
        body.contains("reopen_step("),
        "deleting the reopen call from capture must fail"
    );
    assert!(
        body.contains("apply_stall_reset("),
        "a new game must reset the stall watch inside capture"
    );
    assert!(
        body.contains("release_live("),
        "capture must drop the PipeWire thread off the session lock"
    );
    assert_eq!(
        body.matches("apply_reopen_gate(").count(),
        3,
        "the fresh gate, the session restart and the poll reopen must share one function"
    );
    assert!(body.contains("had_token"));
    assert!(body.contains("clear_portal_warn()"));
    assert!(body.contains("stop_for_window("));
    let stop_at = src.find("async fn stop_for_window(").expect("stop");
    let stop_body = &src[stop_at..src[stop_at..].find("\nasync fn ").unwrap() + stop_at];
    assert!(
        stop_body.contains("give_up_without_a_window"),
        "a window that was never seen must not say the share stopped"
    );
    assert!(
        body.contains("share_fallback_is_safe()"),
        "a declined window share must not say an older screenshot continues while paused"
    );
    assert!(
        body.contains("save_debug_compare("),
        "window mode must not save a whole-output compare frame"
    );
    let skip = src
        .find("fn note_tab_stream_miss(")
        .expect("note_tab_stream_miss");
    let timeout = &src[src.find("async fn tab_timeout(").unwrap()..skip];
    assert!(
        timeout
            .contains("note_tab_stream_miss(delay_ms, super::tab::stream_miss_log_suppressed())"),
        "the first-Tab suppress flag must gate the miss log"
    );
    let window_first = timeout
        .find("mode.is_window()")
        .expect("a window Tab timeout is its own miss");
    let shot = timeout
        .find("TabTimeoutAction::Screenshot")
        .expect("screenshot fallback");
    assert!(
        window_first < shot,
        "a window-stream Tab timeout returns before any screenshot"
    );
    let early = &timeout[window_first..shot];
    assert!(
        early.contains("STREAM_MISS"),
        "a late window frame is retried, not a final miss:\n{early}"
    );
    assert!(
        !early.contains("set_window_notice"),
        "a late window frame must not flash the pause notice:\n{early}"
    );
    let before = tab_timeout_counts().0;
    assert!(!note_tab_stream_miss(12, true));
    assert_eq!(tab_timeout_counts().0, before);
    assert!(note_tab_stream_miss(12, false));
    assert_eq!(tab_timeout_counts().0, before + 1);
    assert!(capture_now_blocked_message(true, false).contains("Quit Overwatch"));
    assert!(capture_now_blocked_message(false, true).contains("Quit Overwatch"));
    assert!(!capture_now_blocked_message(false, false).contains("Quit Overwatch"));
    assert!(capture_now_blocked_message(false, false).contains("Stop the tracker"));
}

#[test]
fn a_declined_share_stops_prompts_and_captures_until_overwatch_starts() {
    let _globals = GLOBALS.blocking_lock();
    let _reset = DeclineReset;
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(decline_notice(false), NO_CAPTURE_DECLINE_NOTICE);
    assert!(!NO_CAPTURE_DECLINE_NOTICE.contains("KDE"));
    assert!(NO_CAPTURE_DECLINE_NOTICE.starts_with("Screen share was declined"));
    assert!(!decline_notice(true).contains("no captures"));
    assert!(!screenshot_fallback_is_safe("KDE", false));
    assert!(!capture_while_declined(screenshot_fallback_is_safe(
        "KDE", false
    )));
    assert!(capture_while_declined(screenshot_fallback_is_safe(
        "niri", false
    )));
    assert!(!share_prompt_allowed(true));
    assert!(share_prompt_allowed(false));
    assert!(is_share_declined("org.freedesktop.portal.Error.Cancelled"));
    assert!(is_share_declined("Dialog dismissed by the user"));
    assert!(is_share_declined("Dialog was closed"));
    assert!(!is_share_declined("screencast session closed"));
    assert!(!is_share_declined("screencast permission dialog timed out"));
    assert!(is_permission_timeout(
        "screencast permission dialog timed out"
    ));
    assert!(is_declined_capture(NO_CAPTURE_DECLINE_NOTICE));
    assert!(is_declined_capture(timeout_notice(false)));

    let declined = open_error_action("select_sources cancelled", false, false);
    assert!(declined.declined);
    assert!(!declined.arm_backoff);
    assert_eq!(declined.notice, Some(NO_CAPTURE_DECLINE_NOTICE));
    let timeout = open_error_action("screencast permission dialog timed out", false, false);
    assert!(
        timeout.declined,
        "a timeout with no token sent is a No for this launch"
    );
    assert!(!timeout.arm_backoff);
    assert_eq!(timeout.notice, Some(timeout_notice(false)));
    let timeout_with_token =
        open_error_action("screencast permission dialog timed out", false, true);
    assert!(
        !timeout_with_token.declined,
        "a timeout after a token was sent is not a No"
    );
    assert!(timeout_with_token.arm_backoff);
    assert!(timeout_with_token.notice.is_none());
    let timeout_with_token_safe =
        open_error_action("screencast permission dialog timed out", true, true);
    assert!(!timeout_with_token_safe.declined);
    assert!(timeout_with_token_safe.arm_backoff);
    assert!(timeout_notice(false).contains("no captures"));
    assert!(!timeout_notice(true).contains("no captures"));
    assert!(timeout_notice(true).contains("Older screenshot"));
    let safe = open_error_action("Dialog was closed", true, false);
    assert_eq!(safe.notice, Some(SAFE_DECLINE_NOTICE));
    assert!(!SAFE_DECLINE_NOTICE.contains("no captures"));
    assert!(SAFE_DECLINE_NOTICE.contains("Older screenshot"));

    match select_error("Dialog was closed".into(), true) {
        OpenFail::Other(msg) => assert_eq!(msg, "select_sources cancelled"),
        OpenFail::Select(_) => panic!("closing the dialog must keep the restore token"),
    }
    match select_error("portal rejected the request".into(), true) {
        OpenFail::Select(_) => {}
        OpenFail::Other(msg) => panic!("a rejected token is still dropped: {msg}"),
    }

    let once = with_log(|| {
        let mut logged = false;
        assert!(warn_share_declined(&mut logged, NO_CAPTURE_DECLINE_NOTICE));
        assert!(!warn_share_declined(&mut logged, NO_CAPTURE_DECLINE_NOTICE));
    });
    assert_eq!(once.matches(NO_CAPTURE_DECLINE_NOTICE).count(), 1);
    assert!(once.contains("WARN"));

    let mut last_fail = Some(Instant::now());
    let first = with_log(|| {
        let action = apply_share_decline(
            "select_sources cancelled",
            false,
            dir.path(),
            &mut last_fail,
            false,
        );
        assert!(action.declined);
        assert!(!action.arm_backoff);
        assert!(last_fail.is_none());
        assert!(should_try_stream(None, START_BACKOFF));
        assert!(!share_prompt_allowed(share_is_declined()));
        assert!(!capture_while_declined(false));
        let mut again = None;
        assert!(
            apply_share_decline(
                "Dialog dismissed by the user",
                false,
                dir.path(),
                &mut again,
                false,
            )
            .declined
        );
    });
    assert_eq!(first.matches(NO_CAPTURE_DECLINE_NOTICE).count(), 1);
    let status = crate::ocr_status::read_status(dir.path()).unwrap();
    assert_eq!(status.share_notice, NO_CAPTURE_DECLINE_NOTICE);
    crate::ocr_status::publish_share_open(dir.path(), false);
    assert_eq!(
        crate::ocr_status::read_status(dir.path())
            .unwrap()
            .share_notice,
        NO_CAPTURE_DECLINE_NOTICE
    );

    assert!(!clears_share_decline(true, true));
    assert!(!clears_share_decline(true, false));
    assert!(!clears_share_decline(false, false));
    note_game_seen(true, true, dir.path());
    assert!(share_is_declined(), "staying in a game does not ask again");
    assert!(clears_share_decline(false, true));
    note_game_seen(false, true, dir.path());
    assert!(!share_is_declined());
    assert!(share_prompt_allowed(share_is_declined()));
    assert!(
        crate::ocr_status::read_status(dir.path())
            .unwrap()
            .share_notice
            .is_empty()
    );

    let mut relaunch = Some(Instant::now());
    let second = with_log(|| {
        assert!(
            apply_share_decline(
                "select_sources cancelled",
                false,
                dir.path(),
                &mut relaunch,
                false,
            )
            .declined
        );
        let mut poll = None;
        assert!(
            apply_share_decline(
                "select_sources cancelled",
                false,
                dir.path(),
                &mut poll,
                false,
            )
            .declined
        );
    });
    assert_eq!(second.matches(NO_CAPTURE_DECLINE_NOTICE).count(), 1);
    assert!(relaunch.is_none());
}

#[test]
fn screenshot_with_calls_the_window_gate() {
    let src = include_str!("mod.rs");
    let start = src
        .find("async fn screenshot_with(")
        .expect("screenshot_with");
    let rest = &src[start..];
    let end = rest
        .find("async fn take_fullscreen_shot(")
        .expect("take_fullscreen_shot follows screenshot_with");
    let body = &rest[..end];
    assert!(
        body.contains("window_shot_stop()"),
        "screenshot_with must stop a full-screen shot in window mode:\n{body}"
    );
}
