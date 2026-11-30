//! Window-capture rules for the portal screen stream.
//!
//! The decisions live here, with no portal and no PipeWire, so each one
//! has a test. The stream applies them: a window source and its own
//! restore token, a wait until the Overwatch window has been seen, no
//! full-screen screenshot unless the member opted in, no output fit, a
//! crop only for a window stream, and a notice when the frame is not a
//! size the readers take.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::config::CaptureMode;

/// Restore token for a window share. Separate from the monitor token, so
/// a rejected window token does not wipe the monitor one.
pub const WINDOW_TOKEN_FILE: &str = "screencast-restore-token-window";

/// Portal persist mode 2: keep the restore token until the member revokes it.
/// The session test checks the ashpd enum matches this. Production passes
/// `PersistMode::ExplicitlyRevoked`.
#[cfg_attr(not(test), allow(dead_code))]
pub const PERSIST_MODE_EXPLICITLY_REVOKED: u32 = 2;

/// How long a running game may go without its window being seen before
/// window capture gives up and pauses (or takes the opt-in full-screen shot).
pub const WINDOW_MAP_WAIT: Duration = Duration::from_secs(15);

/// A grab while the game is up and the Overwatch window has not been seen
/// yet. The share stays closed so the picker is not asked with no window.
pub const WINDOW_NOT_MAPPED: &str =
    "screencast share stays closed until the Overwatch window is up";

/// Shown for as long as a window share that had started is paused.
/// The full screen is not recorded.
pub const WINDOW_PAUSED_NOTICE: &str =
    "Window capture stopped, so capture is paused. The full screen is not recorded.";

/// Shown for as long as the opt-in full-screen shot is standing in for a
/// window share that had started.
pub const WINDOW_FALLBACK_NOTICE: &str = "Window capture stopped. The tracker is capturing the full screen until the window share works again.";

/// The game ran and the Overwatch window was never seen, so the share was
/// not opened. Not "stopped": it never started.
pub const WINDOW_NOT_SEEN_PAUSE: &str = "The Overwatch window was not seen, so the window share was not opened and capture is paused. The full screen is not recorded.";

/// Same wait, with the full-screen opt-in on.
pub const WINDOW_NOT_SEEN_FALLBACK: &str = "The Overwatch window was not seen, so the window share was not opened. The tracker is capturing the full screen until that window is seen.";

/// Window mode on a backend that has no window stream, fallback off.
pub const WINDOW_ROUTE_PAUSED: &str = "Window capture is on, but this capture method has no window stream, so capture is paused. The full screen is not recorded.";

/// Window mode on a backend that has no window stream, fallback on.
pub const WINDOW_ROUTE_FALLBACK: &str = "Window capture is on, but this capture method has no window stream. The tracker is capturing the full screen.";

/// Focus reads keep coming back unreadable, so the share opens anyway.
pub const WINDOW_FOCUS_UNREADABLE: &str = "The focused window could not be read, so the window share opened without waiting for Overwatch. Capture continues.";

/// The only size bans, picks and rank read on this branch. Readers are unchanged.
pub const READER_EXACT_W: u32 = 2560;
pub const READER_EXACT_H: u32 = 1440;

/// What the portal is asked to share.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareSource {
    Monitor,
    Window,
}

pub fn share_source(mode: CaptureMode) -> ShareSource {
    if mode.is_window() {
        ShareSource::Window
    } else {
        ShareSource::Monitor
    }
}

/// A window stream is already the game. Fitting it to a monitor would
/// crop it or reopen a Wayland connection on every frame.
pub fn skip_output_fit(mode: CaptureMode) -> bool {
    mode.is_window()
}

/// What a portal stream said it was, when the stream list is picked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListedSource {
    Monitor,
    Window,
    /// The portal did not name a source type.
    Unspecified,
}

/// Which stream a window share uses. A monitor stream is never taken.
/// One unnamed stream is the window the portal returned.
pub fn pick_window_index(sources: &[ListedSource]) -> Option<usize> {
    if let Some(index) = sources.iter().position(|s| *s == ListedSource::Window) {
        return Some(index);
    }
    if sources.len() == 1 && sources[0] != ListedSource::Monitor {
        return Some(0);
    }
    None
}

/// What a full-screen screenshot may do while window capture is the mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShotGate {
    /// Not window mode. The desktop's existing rule stands.
    Inherit,
    /// Take the full-screen shot, and keep `notice` up the whole time.
    Screenshot { notice: &'static str },
    /// Do not take a full-screen shot. Keep `notice` up, and the grab pauses.
    Pause { notice: &'static str },
}

/// `desktop_safe` is the existing rule: KDE must not screenshot beside a share.
pub fn shot_gate(mode: CaptureMode, opt_in: bool, desktop_safe: bool) -> ShotGate {
    if !mode.is_window() {
        return ShotGate::Inherit;
    }
    if opt_in && desktop_safe {
        ShotGate::Screenshot {
            notice: WINDOW_FALLBACK_NOTICE,
        }
    } else {
        ShotGate::Pause {
            notice: WINDOW_PAUSED_NOTICE,
        }
    }
}

pub fn is_window_not_mapped(err: &str) -> bool {
    err.contains(WINDOW_NOT_MAPPED)
}

pub fn is_window_capture_paused(err: &str) -> bool {
    err.contains(WINDOW_PAUSED_NOTICE)
        || err.contains(WINDOW_NOT_SEEN_PAUSE)
        || err.contains(WINDOW_ROUTE_PAUSED)
}

/// What a grab does when window mode is on and this backend has no window stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteGrab {
    /// Not window mode, or this backend has a window stream.
    Proceed,
    /// Pause. Do not capture the full screen.
    Pause(&'static str),
    /// Capture the full screen and keep the notice up.
    FullScreen(&'static str),
}

/// Only the portal screen stream can share a window. Wayshot, X11, KDE
/// direct and the screenshot portal cannot.
pub fn backend_has_window_stream(
    backend: super::super::types::CaptureBackend,
    portal_stream: bool,
) -> bool {
    matches!(backend, super::super::types::CaptureBackend::Portal) && portal_stream
}

/// Window mode on a backend with no window stream follows the fallback
/// switch. It never captures the full screen without a notice.
pub fn route_window_grab(mode: CaptureMode, opt_in: bool, has_window_stream: bool) -> RouteGrab {
    if !mode.is_window() || has_window_stream {
        return RouteGrab::Proceed;
    }
    if opt_in {
        RouteGrab::FullScreen(WINDOW_ROUTE_FALLBACK)
    } else {
        RouteGrab::Pause(WINDOW_ROUTE_PAUSED)
    }
}

/// Whether the window session may open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowReady {
    /// Open the portal session.
    Open,
    /// The window has not been seen, and the wait has not run out.
    Wait,
    /// The wait ran out. Do not open a picker. Pause, or take the opt-in shot.
    GiveUp,
}

/// What the focus gate has told window capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowWatch {
    pub running_since: Option<Instant>,
    /// An Overwatch window has been focused since the game started.
    pub seen: bool,
    /// A focus source can name the focused window. When it cannot, waiting
    /// would never end, so the session opens on the game process as before.
    pub can_observe: bool,
    /// The latest focus read could not name a window. Fail open: do not
    /// keep the share closed for the rest of the game.
    pub unreadable: bool,
}

impl Default for WindowWatch {
    fn default() -> Self {
        Self {
            running_since: None,
            seen: false,
            // Wait until the first focus read says whether it can see windows.
            can_observe: true,
            unreadable: false,
        }
    }
}

pub fn note_game(watch: &mut WindowWatch, running: bool, now: Instant) {
    if running {
        if watch.running_since.is_none() {
            watch.running_since = Some(now);
        }
    } else {
        watch.running_since = None;
        watch.seen = false;
    }
}

pub fn note_focus(
    watch: &mut WindowWatch,
    can_observe: bool,
    overwatch_focused: bool,
    unreadable: bool,
) {
    watch.can_observe = can_observe;
    watch.unreadable = unreadable && !overwatch_focused;
    if overwatch_focused {
        watch.seen = true;
    }
}

/// A warning when window mode opens because focus could not be read.
pub fn focus_open_warning(mode: CaptureMode, watch: WindowWatch) -> Option<&'static str> {
    if mode.is_window() && watch.unreadable && !watch.seen {
        Some(WINDOW_FOCUS_UNREADABLE)
    } else {
        None
    }
}

pub fn window_ready(mode: CaptureMode, watch: WindowWatch, now: Instant) -> WindowReady {
    if !mode.is_window() || !watch.can_observe || watch.seen || watch.unreadable {
        return WindowReady::Open;
    }
    let Some(since) = watch.running_since else {
        return WindowReady::Wait;
    };
    if now.saturating_duration_since(since) >= WINDOW_MAP_WAIT {
        WindowReady::GiveUp
    } else {
        WindowReady::Wait
    }
}

fn watch_slot() -> std::sync::MutexGuard<'static, WindowWatch> {
    WATCH.lock().unwrap_or_else(|err| err.into_inner())
}

static WATCH: Mutex<WindowWatch> = Mutex::new(WindowWatch {
    running_since: None,
    seen: false,
    can_observe: true,
    unreadable: false,
});

/// The game process started or stopped. A stop forgets the window and
/// takes the window notice down, so the next launch waits for its own window.
pub fn note_game_running(running: bool) {
    note_game(&mut watch_slot(), running, Instant::now());
    if !running {
        super::super::state::set_window_notice("");
    }
}

/// `can_observe` is false when this desktop has no focus source, or the
/// focus gate is off. `overwatch_focused` latches until the game stops.
/// `unreadable` is a focus read that could not name a window.
pub fn note_overwatch_window(can_observe: bool, overwatch_focused: bool, unreadable: bool) {
    note_focus(
        &mut watch_slot(),
        can_observe,
        overwatch_focused,
        unreadable,
    );
}

/// The warning for the current watch, if focus is unreadable in window mode.
pub fn current_focus_warning(mode: CaptureMode) -> Option<&'static str> {
    focus_open_warning(mode, *watch_slot())
}

/// Keep the unreadable-focus warning on the frame notice, so the first
/// good-sized frame does not take it down while focus is still unreadable.
pub fn with_focus_warning(frame_notice: String, warning: Option<&str>) -> String {
    match warning {
        Some(warn) if frame_notice.is_empty() => warn.to_string(),
        Some(warn) => format!("{warn} {frame_notice}"),
        None => frame_notice,
    }
}

pub fn current_ready(mode: CaptureMode) -> WindowReady {
    window_ready(mode, *watch_slot(), Instant::now())
}

/// Bans, picks and rank read only [`READER_EXACT_W`]x[`READER_EXACT_H`].
/// Any other window size still records the game and says so.
pub fn exact_size_notice(width: u32, height: u32) -> Option<String> {
    if width == READER_EXACT_W && height == READER_EXACT_H {
        None
    } else {
        Some(format!(
            "The shared window is {width}x{height}. Bans, picks and rank are read only at {READER_EXACT_W}x{READER_EXACT_H}, so those stay blank. The game still records."
        ))
    }
}

/// Within 2%, the same tolerance the rank layout uses for a client area
/// a few rows short of 16:9. A title bar is more than that.
pub fn roughly_16_9(width: u32, height: u32) -> bool {
    if width == 0 || height == 0 {
        return false;
    }
    let wide = u64::from(width) * 9;
    let tall = u64::from(height) * 16;
    let scale = wide.max(tall);
    wide.abs_diff(tall) * 50 <= scale
}

pub fn kde_titlebar_notice(kde: bool, width: u32, height: u32) -> Option<&'static str> {
    if kde && !roughly_16_9(width, height) {
        Some(
            "On KDE a windowed capture includes the title bar, so this frame is not 16:9 and the readers can miss. Borderless or fullscreen leaves the title bar out.",
        )
    } else {
        None
    }
}

/// The notice for one window frame. Empty when there is nothing to say,
/// which clears a pause or fallback notice once the window stream is back.
pub fn frame_notice(mode: CaptureMode, kde: bool, width: u32, height: u32) -> String {
    if !mode.is_window() {
        return String::new();
    }
    let mut parts = Vec::new();
    if let Some(notice) = exact_size_notice(width, height) {
        parts.push(notice);
    }
    if let Some(notice) = kde_titlebar_notice(kde, width, height) {
        parts.push(notice.to_string());
    }
    parts.join(" ")
}

/// `spa_meta_region`: x, y, width, height, native endian. A zero size is
/// mutter's "no crop".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoCrop {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

pub fn parse_video_crop(bytes: &[u8]) -> Option<VideoCrop> {
    if bytes.len() < 16 {
        return None;
    }
    let x = i32::from_ne_bytes(bytes[0..4].try_into().ok()?);
    let y = i32::from_ne_bytes(bytes[4..8].try_into().ok()?);
    let width = u32::from_ne_bytes(bytes[8..12].try_into().ok()?);
    let height = u32::from_ne_bytes(bytes[12..16].try_into().ok()?);
    if width == 0 || height == 0 {
        None
    } else {
        Some(VideoCrop {
            x,
            y,
            width,
            height,
        })
    }
}

/// Crop metadata is applied only for a window stream. A monitor stream
/// keeps the whole frame even if a crop was attached.
pub fn crop_for_stream(window_stream: bool, crop: Option<VideoCrop>) -> Option<VideoCrop> {
    if window_stream { crop } else { None }
}

/// The crop as an origin and size inside the frame. `None` when it is
/// missing, outside the frame, or already the whole frame, so the grab
/// keeps the buffer instead of failing.
pub fn crop_inside(frame_w: u32, frame_h: u32, crop: VideoCrop) -> Option<(u32, u32, u32, u32)> {
    if crop.x < 0 || crop.y < 0 || crop.width == 0 || crop.height == 0 {
        return None;
    }
    let x = u32::try_from(crop.x).ok()?;
    let y = u32::try_from(crop.y).ok()?;
    let right = x.checked_add(crop.width)?;
    let bottom = y.checked_add(crop.height)?;
    if right > frame_w || bottom > frame_h {
        return None;
    }
    if x == 0 && y == 0 && crop.width == frame_w && crop.height == frame_h {
        return None;
    }
    Some((x, y, crop.width, crop.height))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_mode_asks_for_a_window_and_persist_mode_2() {
        assert_eq!(share_source(CaptureMode::Window), ShareSource::Window);
        assert_eq!(share_source(CaptureMode::Screen), ShareSource::Monitor);
        assert_eq!(PERSIST_MODE_EXPLICITLY_REVOKED, 2);
        assert_ne!(WINDOW_TOKEN_FILE, "screencast-restore-token");
    }

    #[test]
    fn a_window_share_takes_the_window_stream_and_never_a_monitor() {
        assert_eq!(
            pick_window_index(&[ListedSource::Monitor, ListedSource::Window]),
            Some(1)
        );
        assert_eq!(pick_window_index(&[ListedSource::Monitor]), None);
        assert_eq!(pick_window_index(&[ListedSource::Unspecified]), Some(0));
        assert_eq!(
            pick_window_index(&[ListedSource::Unspecified, ListedSource::Unspecified]),
            None
        );
        assert!(skip_output_fit(CaptureMode::Window));
        assert!(!skip_output_fit(CaptureMode::Screen));
    }

    #[test]
    fn the_window_session_waits_until_the_window_is_seen() {
        let start = Instant::now();
        let mut watch = WindowWatch::default();
        assert_eq!(
            window_ready(CaptureMode::Screen, watch, start),
            WindowReady::Open
        );
        assert_eq!(
            window_ready(CaptureMode::Window, watch, start),
            WindowReady::Wait,
            "no game yet"
        );
        note_game(&mut watch, true, start);
        assert_eq!(
            window_ready(CaptureMode::Window, watch, start + Duration::from_secs(1)),
            WindowReady::Wait
        );
        note_focus(&mut watch, true, true, false);
        assert_eq!(
            window_ready(CaptureMode::Window, watch, start),
            WindowReady::Open
        );
        note_game(&mut watch, false, start);
        assert!(!watch.seen);
        assert_eq!(
            window_ready(CaptureMode::Window, watch, start),
            WindowReady::Wait,
            "the next launch waits for its own window"
        );
    }

    #[test]
    fn a_window_that_never_appears_gives_up_and_a_blind_desktop_opens() {
        let start = Instant::now();
        let mut watch = WindowWatch::default();
        note_game(&mut watch, true, start);
        assert_eq!(
            window_ready(
                CaptureMode::Window,
                watch,
                start + WINDOW_MAP_WAIT - Duration::from_millis(1)
            ),
            WindowReady::Wait
        );
        assert_eq!(
            window_ready(CaptureMode::Window, watch, start + WINDOW_MAP_WAIT),
            WindowReady::GiveUp
        );
        note_focus(&mut watch, false, false, false);
        assert_eq!(
            window_ready(CaptureMode::Window, watch, start + WINDOW_MAP_WAIT),
            WindowReady::Open,
            "no focus source cannot wait forever"
        );
    }

    #[test]
    fn an_unreadable_focus_source_opens_the_share_and_warns() {
        let start = Instant::now();
        let mut watch = WindowWatch::default();
        note_game(&mut watch, true, start);
        note_focus(&mut watch, true, false, true);
        assert_eq!(
            window_ready(CaptureMode::Window, watch, start + WINDOW_MAP_WAIT),
            WindowReady::Open,
            "unreadable focus does not pause the share for the whole game"
        );
        assert_eq!(
            focus_open_warning(CaptureMode::Window, watch),
            Some(WINDOW_FOCUS_UNREADABLE)
        );
        note_focus(&mut watch, true, false, false);
        assert_eq!(
            window_ready(CaptureMode::Window, watch, start),
            WindowReady::Wait,
            "a good read that is not Overwatch waits again"
        );
        assert_eq!(focus_open_warning(CaptureMode::Window, watch), None);
    }

    #[test]
    fn every_backend_without_a_window_stream_pauses_or_notifies() {
        use super::super::super::types::CaptureBackend;
        let cases = [
            (CaptureBackend::Wayshot, false),
            (CaptureBackend::X11, false),
            (CaptureBackend::Kwin, false),
            (CaptureBackend::Portal, false),
            (CaptureBackend::None, false),
        ];
        for (backend, portal_stream) in cases {
            let has = backend_has_window_stream(backend, portal_stream);
            assert!(!has, "{backend:?}");
            assert_eq!(
                route_window_grab(CaptureMode::Window, false, has),
                RouteGrab::Pause(WINDOW_ROUTE_PAUSED),
                "{backend:?} paused"
            );
            assert_eq!(
                route_window_grab(CaptureMode::Window, true, has),
                RouteGrab::FullScreen(WINDOW_ROUTE_FALLBACK),
                "{backend:?} fallback names itself"
            );
            assert!(
                WINDOW_ROUTE_FALLBACK.contains("full screen"),
                "{backend:?} fallback notice"
            );
            assert!(
                WINDOW_ROUTE_PAUSED.contains("paused"),
                "{backend:?} pause notice"
            );
        }
        assert!(backend_has_window_stream(CaptureBackend::Portal, true));
        assert_eq!(
            route_window_grab(CaptureMode::Window, false, true),
            RouteGrab::Proceed
        );
        assert_eq!(
            route_window_grab(CaptureMode::Screen, false, false),
            RouteGrab::Proceed
        );
    }

    #[test]
    fn window_mode_pauses_unless_the_full_screen_fallback_is_on() {
        assert_eq!(
            shot_gate(CaptureMode::Screen, false, true),
            ShotGate::Inherit
        );
        assert_eq!(
            shot_gate(CaptureMode::Screen, true, true),
            ShotGate::Inherit,
            "the opt-in does nothing outside window mode"
        );
        assert_eq!(
            shot_gate(CaptureMode::Window, false, true),
            ShotGate::Pause {
                notice: WINDOW_PAUSED_NOTICE
            }
        );
        assert_eq!(
            shot_gate(CaptureMode::Window, true, false),
            ShotGate::Pause {
                notice: WINDOW_PAUSED_NOTICE
            },
            "KDE still must not screenshot beside a share"
        );
        assert_eq!(
            shot_gate(CaptureMode::Window, true, true),
            ShotGate::Screenshot {
                notice: WINDOW_FALLBACK_NOTICE
            }
        );
        assert!(is_window_capture_paused(WINDOW_PAUSED_NOTICE));
        assert!(is_window_capture_paused(WINDOW_NOT_SEEN_PAUSE));
        assert!(is_window_capture_paused(WINDOW_ROUTE_PAUSED));
        assert!(!is_window_capture_paused(WINDOW_FALLBACK_NOTICE));
        assert!(!is_window_capture_paused(WINDOW_NOT_SEEN_FALLBACK));
        assert!(!is_window_capture_paused(WINDOW_ROUTE_FALLBACK));
        assert!(!is_window_capture_paused(WINDOW_FOCUS_UNREADABLE));
        assert!(is_window_not_mapped(WINDOW_NOT_MAPPED));
        assert!(!is_window_capture_paused("screencast stream ended"));
    }

    #[test]
    fn an_unreadable_focus_warning_stays_on_the_frame_notice() {
        let warn = WINDOW_FOCUS_UNREADABLE;
        assert_eq!(with_focus_warning(String::new(), Some(warn)), warn);
        let sized = with_focus_warning("The shared window is 1920x1080.".into(), Some(warn));
        assert!(sized.starts_with(warn), "{sized}");
        assert!(sized.contains("1920x1080"), "{sized}");
        assert_eq!(
            with_focus_warning("The shared window is 1920x1080.".into(), None),
            "The shared window is 1920x1080."
        );
    }

    #[test]
    fn stopping_the_game_clears_the_window_notice() {
        let src = include_str!("window.rs");
        let start = src
            .find("pub fn note_game_running")
            .expect("note_game_running");
        let body = &src[start..];
        let end = body[1..].find("\npub fn ").expect("next fn") + 1;
        let body = &body[..end];
        assert!(
            body.contains("set_window_notice(\"\")"),
            "a stopped game must take the window notice down:\n{body}"
        );
    }

    #[test]
    fn a_window_that_is_not_2560x1440_gets_an_exact_size_notice() {
        assert!(exact_size_notice(READER_EXACT_W, READER_EXACT_H).is_none());
        let notice = exact_size_notice(1920, 1080).unwrap();
        assert!(
            notice.contains("The shared window is 1920x1080"),
            "{notice}"
        );
        assert!(!notice.contains("This Overwatch window"), "{notice}");
        assert!(notice.contains("2560x1440"), "{notice}");
        assert!(notice.contains("still records"), "{notice}");
        let odd = exact_size_notice(1650, 926).unwrap();
        assert!(odd.contains("1650x926"), "{odd}");
    }

    #[test]
    fn kde_warns_when_the_title_bar_breaks_16_9() {
        assert!(roughly_16_9(1920, 1080));
        assert!(roughly_16_9(2560, 1440));
        assert!(roughly_16_9(1650, 926), "a few rows short of 16:9");
        assert!(!roughly_16_9(1920, 1110), "a title bar");
        assert!(kde_titlebar_notice(true, 1920, 1080).is_none());
        assert!(kde_titlebar_notice(false, 1920, 1110).is_none());
        let warn = kde_titlebar_notice(true, 1920, 1110).unwrap();
        assert!(warn.contains("title bar"), "{warn}");
        assert!(warn.contains("KDE"), "{warn}");
        let both = frame_notice(CaptureMode::Window, true, 1920, 1110);
        assert!(both.contains("1920x1110"), "{both}");
        assert!(both.contains("title bar"), "{both}");
        assert!(
            frame_notice(CaptureMode::Window, false, READER_EXACT_W, READER_EXACT_H).is_empty()
        );
        assert!(frame_notice(CaptureMode::Screen, true, 800, 600).is_empty());
    }

    #[test]
    fn video_crop_is_applied_only_for_a_window_stream_and_only_inside_the_frame() {
        let mut bytes = [0u8; 16];
        bytes[0..4].copy_from_slice(&10i32.to_ne_bytes());
        bytes[4..8].copy_from_slice(&20i32.to_ne_bytes());
        bytes[8..12].copy_from_slice(&640u32.to_ne_bytes());
        bytes[12..16].copy_from_slice(&360u32.to_ne_bytes());
        let crop = parse_video_crop(&bytes).unwrap();
        assert_eq!(
            crop,
            VideoCrop {
                x: 10,
                y: 20,
                width: 640,
                height: 360
            }
        );
        assert!(
            parse_video_crop(&[0u8; 16]).is_none(),
            "a zero size is no crop"
        );
        assert!(parse_video_crop(&[0u8; 8]).is_none());
        assert_eq!(crop_for_stream(false, Some(crop)), None);
        assert_eq!(crop_for_stream(true, Some(crop)), Some(crop));
        assert_eq!(crop_inside(1920, 1080, crop), Some((10, 20, 640, 360)));
        assert_eq!(
            crop_inside(
                1920,
                1080,
                VideoCrop {
                    x: 0,
                    y: 0,
                    width: 1920,
                    height: 1080
                }
            ),
            None,
            "the whole frame needs no crop"
        );
        assert_eq!(
            crop_inside(
                100,
                100,
                VideoCrop {
                    x: -1,
                    y: 0,
                    width: 10,
                    height: 10
                }
            ),
            None
        );
        assert_eq!(
            crop_inside(
                100,
                100,
                VideoCrop {
                    x: 90,
                    y: 0,
                    width: 20,
                    height: 10
                }
            ),
            None,
            "a crop past the frame is ignored"
        );
    }
}
