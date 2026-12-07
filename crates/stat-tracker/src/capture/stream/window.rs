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

/// Focus could not be read, and the share is still closed. Nothing is
/// captured during the wait. Not used once the share is open.
pub const WINDOW_FOCUS_UNREADABLE: &str = "The focused window could not be read, so the window share stays closed. Nothing is captured until Overwatch is in front.";

/// The wait ran out on unreadable focus, fallback off. The picker was not opened.
pub const WINDOW_UNREADABLE_PAUSE: &str = "The focused window could not be read, so the window share was not opened and capture is paused. The full screen is not recorded.";

/// The wait ran out on unreadable focus, fallback on.
pub const WINDOW_UNREADABLE_FALLBACK: &str = "The focused window could not be read, so the window share was not opened. The tracker is capturing the full screen.";

/// A declined picker in window mode, fallback off. One sentence.
pub const WINDOW_DECLINED_PAUSE: &str = "Screen share was declined, so capture is paused until Overwatch is restarted. The full screen is not recorded.";

/// A declined picker in window mode, fallback on. Not "Window capture stopped".
pub const WINDOW_DECLINED_FALLBACK: &str = "Screen share was declined. The tracker is capturing the full screen until Overwatch is restarted.";

/// A timed-out picker in window mode, fallback off.
pub const WINDOW_TIMEOUT_PAUSE: &str = "Screen share permission timed out, so capture is paused until Overwatch is restarted. The full screen is not recorded.";

/// A timed-out picker in window mode, fallback on.
pub const WINDOW_TIMEOUT_FALLBACK: &str = "Screen share permission timed out. The tracker is capturing the full screen until Overwatch is restarted.";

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

/// What `capture outputs` logs as `selected` for a window share. The portal
/// shares the window picked in the share dialog, so a monitor name would be
/// the wrong thing to name.
pub const WINDOW_SELECTED_LOG: &str = "window (picked in share dialog)";

/// The `selected` value of the startup `capture outputs` line. A window
/// share that opens a share dialog names the dialog, never a monitor.
/// Wayshot, X11, KDE direct and the screenshot portal have no dialog, so
/// they name the configured output, else the first available, else
/// `<none>`, the same as a screen share.
pub fn selected_output_log<'a>(
    mode: CaptureMode,
    share_dialog: bool,
    configured: Option<&'a str>,
    first_available: Option<&'a str>,
) -> &'a str {
    if share_source(mode) == ShareSource::Window && share_dialog {
        WINDOW_SELECTED_LOG
    } else {
        configured.or(first_available).unwrap_or("<none>")
    }
}

/// The focus gate follows the game window only while the active share is a
/// window stream. A screen or monitor share still pauses, and so does a
/// window mode that has fallen back to a monitor share.
pub fn focus_follows_window(
    mode: CaptureMode,
    window_stream: bool,
    monitor_fallback: bool,
) -> bool {
    share_source(mode) == ShareSource::Window && window_stream && !monitor_fallback
}

/// Whether this frame is read when another window is focused. Decided from
/// the frame after the grab: a window-stream frame is read, and a
/// full-screen fallback is gated like a screen share. The notice from
/// before the grab does not count, because the grab is what sets it.
pub fn focus_reads_frame(window_mode: bool, from_stream: bool, other_focused: bool) -> bool {
    !other_focused || (window_mode && from_stream)
}

/// A window-mode notice that means frames are the whole monitor.
pub fn monitor_fallback_notice(notice: &str) -> bool {
    notice.contains("capturing the full screen")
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
        || err.contains(WINDOW_UNREADABLE_PAUSE)
        || err.contains(WINDOW_DECLINED_PAUSE)
        || err.contains(WINDOW_TIMEOUT_PAUSE)
}

/// One sentence for a declined or timed-out picker in window mode.
/// Other notices pass through. This replaces "Older screenshot continues"
/// and "Window capture stopped" so the two are not shown together.
pub fn single_share_notice(window_mode: bool, opt_in: bool, notice: &str) -> Option<&'static str> {
    if !window_mode {
        return None;
    }
    if notice.contains("was declined") {
        return Some(if opt_in && notice.contains("Older screenshot") {
            WINDOW_DECLINED_FALLBACK
        } else {
            WINDOW_DECLINED_PAUSE
        });
    }
    if notice.contains("timed out") {
        return Some(if opt_in && notice.contains("Older screenshot") {
            WINDOW_TIMEOUT_FALLBACK
        } else {
            WINDOW_TIMEOUT_PAUSE
        });
    }
    None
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

/// No capture backend. Not a window-mode pause: there is no method to blame.
pub const NO_BACKEND: &str = "no capture backend available";

/// What the route gate does with one grab. `Err` is a pause: the caller
/// must not capture. `Ok(Some)` is a full-screen shot that keeps the notice.
/// `Ok(None)` leaves the backend's own capture in charge.
pub fn apply_gate(grab: RouteGrab) -> Result<Option<&'static str>, &'static str> {
    match grab {
        RouteGrab::Proceed => Ok(None),
        RouteGrab::Pause(notice) => Err(notice),
        RouteGrab::FullScreen(notice) => Ok(Some(notice)),
    }
}

/// The gate for one backend. [`CaptureBackend::None`](super::super::types::CaptureBackend::None)
/// is not a capture method, so it does not use the window-mode notice.
pub fn gate_for_backend(
    backend: super::super::types::CaptureBackend,
    portal_stream: bool,
    mode: CaptureMode,
    opt_in: bool,
) -> Result<RouteGrab, &'static str> {
    if matches!(backend, super::super::types::CaptureBackend::None) {
        return Err(NO_BACKEND);
    }
    Ok(route_window_grab(
        mode,
        opt_in,
        backend_has_window_stream(backend, portal_stream),
    ))
}

/// How Settings draws the two window switches. The shown positions are the
/// saved values capture will use. A method with no window stream still
/// shows them, and the fallback stays editable, because that switch is
/// what capture does there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowControls {
    pub window_on: bool,
    pub window_enabled: bool,
    pub fallback_on: bool,
    pub fallback_enabled: bool,
    /// This method cannot share a window. The window switch stays editable.
    pub no_stream: bool,
}

pub fn window_controls(
    has_stream: bool,
    saved_window: bool,
    saved_fallback: bool,
) -> WindowControls {
    WindowControls {
        window_on: saved_window,
        window_enabled: true,
        fallback_on: saved_window && saved_fallback,
        fallback_enabled: saved_window,
        no_stream: !has_stream,
    }
}

/// A capture method the member can be on. Screencast is the only one
/// with a window stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureSurface {
    Wayshot,
    X11,
    KdeDirect,
    Screenshot,
    Screencast,
}

impl CaptureSurface {
    pub fn has_window_stream(self) -> bool {
        matches!(self, Self::Screencast)
    }
}

/// Debug compare pairs are whole-output shots. Window mode does not save them.
pub fn save_debug_compare(
    debug_frames: bool,
    tab: bool,
    window_mode: bool,
    saved: u32,
    limit: u32,
) -> bool {
    debug_frames && tab && !window_mode && saved < limit
}

/// A window share that is still opening must not take a screenshot.
/// That shot would hit the window gate and flash the pause notice.
pub fn quiet_while_opening(mode: CaptureMode) -> bool {
    mode.is_window()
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
    /// Map-wait clock for a reopen. A blind desktop otherwise counts from
    /// game start, so a restart at exit would open at once.
    pub wait_from: Option<Instant>,
    /// The seen latch was cleared for this dead share. A later Overwatch
    /// focus may set it again. Clearing on every grab would undo that focus.
    pub reopen_released: bool,
}

impl Default for WindowWatch {
    fn default() -> Self {
        Self {
            running_since: None,
            seen: false,
            // Wait until the first focus read says whether it can see windows.
            can_observe: true,
            unreadable: false,
            wait_from: None,
            reopen_released: false,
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
        watch.unreadable = false;
        watch.wait_from = None;
        watch.reopen_released = false;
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
    // A desktop that cannot name windows does not get this sentence: the
    // share opens after the wait, so "stays closed" would be wrong.
    if mode.is_window() && watch.can_observe && watch.unreadable && !watch.seen {
        Some(WINDOW_FOCUS_UNREADABLE)
    } else {
        None
    }
}

/// A held window session whose stream is dead by health (portal Closed, a
/// 2 s pause, or a stream that is not alive). Every reopen path asks this
/// before it opens another share.
pub fn held_window_restart(window_mode: bool, held_dead: bool) -> bool {
    window_mode && held_dead
}

/// Drop the seen latch once for this dead share and start the map wait
/// again. A stale Focused verdict from an overlapping read does not keep
/// the picker open. A later Overwatch focus may set the latch again.
pub fn release_for_reopen(watch: &mut WindowWatch, now: Instant) {
    if watch.reopen_released {
        return;
    }
    watch.seen = false;
    watch.wait_from = Some(now);
    watch.reopen_released = true;
}

/// A new share is up. The next dead share must release again. The game
/// stopping is not the only time the latch clears.
pub fn note_share_opened(watch: &mut WindowWatch) {
    watch.reopen_released = false;
}

pub fn note_share_opened_now() {
    note_share_opened(&mut watch_slot());
}

/// The one reopen gate. A health-dead window share releases the held
/// window, then [`window_ready`] decides. Other callers get the gate with
/// no release.
pub fn reopen_gate(
    mode: CaptureMode,
    health_dead: bool,
    watch: &mut WindowWatch,
    now: Instant,
) -> WindowReady {
    if held_window_restart(mode.is_window(), health_dead) {
        release_for_reopen(watch, now);
    }
    window_ready(mode, *watch, now)
}

pub fn apply_reopen_gate(window_mode: bool, health_dead: bool) -> WindowReady {
    let mode = if window_mode {
        CaptureMode::Window
    } else {
        CaptureMode::Screen
    };
    reopen_gate(mode, health_dead, &mut watch_slot(), Instant::now())
}

pub fn reopen_was_released() -> bool {
    watch_slot().reopen_released
}

pub fn window_ready(mode: CaptureMode, watch: WindowWatch, now: Instant) -> WindowReady {
    // The share opens when Overwatch has been seen. A blind desktop (the
    // focus gate is off, or nothing can name windows) waits the same map
    // time, then opens, so the picker is not up before the window exists.
    // An unreadable read never opens the picker: the wait ends in GiveUp.
    if !mode.is_window() || watch.seen {
        return WindowReady::Open;
    }
    let Some(since) = watch.wait_from.or(watch.running_since) else {
        return WindowReady::Wait;
    };
    if now.saturating_duration_since(since) < WINDOW_MAP_WAIT {
        return WindowReady::Wait;
    }
    if !watch.can_observe {
        WindowReady::Open
    } else {
        WindowReady::GiveUp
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
    wait_from: None,
    reopen_released: false,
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
    fn window_mode_logs_the_share_dialog_and_not_a_monitor() {
        assert_eq!(
            selected_output_log(CaptureMode::Window, true, Some("DP-4"), Some("DP-3")),
            "window (picked in share dialog)"
        );
        assert_eq!(
            selected_output_log(CaptureMode::Window, false, Some("DP-4"), Some("DP-3")),
            "DP-4"
        );
        assert_eq!(
            selected_output_log(CaptureMode::Screen, false, Some("DP-4"), Some("DP-3")),
            "DP-4"
        );
        assert_eq!(
            selected_output_log(CaptureMode::Screen, false, None, Some("DP-3")),
            "DP-3"
        );
        assert_eq!(
            selected_output_log(CaptureMode::Screen, false, None, None),
            "<none>"
        );
    }

    #[test]
    fn the_focus_gate_follows_a_window_share_and_pauses_a_monitor_share() {
        assert!(focus_follows_window(CaptureMode::Window, true, false));
        assert!(
            !focus_follows_window(CaptureMode::Window, true, true),
            "a window mode that fell back to the monitor still pauses"
        );
        assert!(
            !focus_follows_window(CaptureMode::Window, false, false),
            "no window stream means the share is not a window"
        );
        assert!(!focus_follows_window(CaptureMode::Screen, true, false));
        assert!(monitor_fallback_notice(WINDOW_ROUTE_FALLBACK));
        assert!(monitor_fallback_notice(WINDOW_FALLBACK_NOTICE));
        assert!(!monitor_fallback_notice("The shared window is 2560x1440."));
        assert!(!monitor_fallback_notice(WINDOW_ROUTE_PAUSED));
    }

    #[test]
    fn the_first_fallback_frame_is_gated_like_a_screen_share() {
        // The focus check runs before the grab, while the notice is still
        // empty, so the old exception would read this frame.
        assert!(focus_follows_window(CaptureMode::Window, true, false));
        let fallback = focus_reads_frame(true, false, true);
        let screen = focus_reads_frame(false, false, true);
        assert!(!fallback, "the screenshot is not the window stream");
        assert_eq!(fallback, screen, "gated like a screen share");
        assert!(
            !focus_reads_frame(false, true, true),
            "a screen stream pauses"
        );
        assert!(
            focus_reads_frame(true, true, true),
            "the window stream still reads"
        );
        assert!(
            focus_reads_frame(true, false, false),
            "Overwatch focused reads"
        );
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
            window_ready(CaptureMode::Window, watch, start),
            WindowReady::Wait,
            "a blind desktop does not open the picker on the first grab"
        );
        assert_eq!(
            window_ready(CaptureMode::Window, watch, start + WINDOW_MAP_WAIT),
            WindowReady::Open,
            "after the wait a blind desktop opens, because it cannot see the window"
        );
    }

    #[test]
    fn a_dead_held_window_session_uses_the_same_gate() {
        use super::super::policy::{StreamHealth, session_health_dead};
        assert!(session_health_dead(true, StreamHealth::PortalClosed));
        assert!(session_health_dead(
            true,
            StreamHealth::Paused {
                paused_for: super::super::policy::PAUSED_PERSIST,
            }
        ));
        assert!(!session_health_dead(
            true,
            StreamHealth::Paused {
                paused_for: super::super::policy::PAUSED_PERSIST - Duration::from_millis(1),
            }
        ));
        assert!(session_health_dead(false, StreamHealth::Streaming));
        assert!(!session_health_dead(true, StreamHealth::Streaming));
        assert!(!held_window_restart(false, true));
        assert!(!held_window_restart(true, false));
        assert!(held_window_restart(true, true));
        let start = Instant::now();
        let mut watch = WindowWatch::default();
        note_game(&mut watch, true, start);
        note_focus(&mut watch, true, true, false);
        assert_eq!(
            reopen_gate(CaptureMode::Window, true, &mut watch, start),
            WindowReady::Wait,
            "a stale Focused latch must not open the picker after the share dies"
        );
        assert!(!watch.seen);
        note_focus(&mut watch, true, true, false);
        assert_eq!(
            reopen_gate(CaptureMode::Window, true, &mut watch, start),
            WindowReady::Open,
            "a later Overwatch focus may open"
        );
        let mut blind = WindowWatch::default();
        note_game(&mut blind, true, start);
        note_focus(&mut blind, false, false, false);
        assert_eq!(
            window_ready(CaptureMode::Window, blind, start + WINDOW_MAP_WAIT),
            WindowReady::Open
        );
        let exit = start + WINDOW_MAP_WAIT + Duration::from_secs(1);
        assert_eq!(
            reopen_gate(CaptureMode::Window, true, &mut blind, exit),
            WindowReady::Wait,
            "a blind desktop restarts the map wait when the share dies"
        );
        assert_eq!(
            reopen_gate(
                CaptureMode::Window,
                true,
                &mut blind,
                exit + WINDOW_MAP_WAIT
            ),
            WindowReady::Open
        );
        let src = include_str!("mod.rs");
        let capture_at = src.find("pub async fn capture(").expect("capture");
        let capture = &src[capture_at..src[capture_at..].find("\nasync fn ").unwrap() + capture_at];
        assert_eq!(
            capture.matches("apply_reopen_gate(").count(),
            3,
            "fresh open, session restart and poll reopen"
        );
        let loop_src = include_str!("../../daemon/event_loop.rs");
        assert_eq!(
            loop_src.matches("capture::window_capture_on()").count(),
            3,
            "each game-stop close must pass window mode"
        );
    }

    #[test]
    fn two_dead_shares_in_one_game_each_release() {
        let start = Instant::now();
        let mut watch = WindowWatch::default();
        note_game(&mut watch, true, start);
        note_focus(&mut watch, true, true, false);
        assert_eq!(
            reopen_gate(CaptureMode::Window, true, &mut watch, start),
            WindowReady::Wait
        );
        note_focus(&mut watch, true, true, false);
        assert_eq!(
            reopen_gate(CaptureMode::Window, true, &mut watch, start),
            WindowReady::Open
        );
        note_share_opened(&mut watch);
        let exit = start + Duration::from_secs(30);
        assert_eq!(
            reopen_gate(CaptureMode::Window, true, &mut watch, exit),
            WindowReady::Wait,
            "the second death releases again and does not open the picker"
        );
        assert!(!watch.seen);
        assert_eq!(watch.wait_from, Some(exit));
        let src = include_str!("mod.rs");
        assert!(
            src.contains("window::note_share_opened_now()"),
            "a successful reopen must re-arm the release"
        );
    }

    #[test]
    fn an_unreadable_focus_read_does_not_open_the_picker() {
        let start = Instant::now();
        let mut watch = WindowWatch::default();
        note_game(&mut watch, true, start);
        note_focus(&mut watch, true, false, true);
        assert_eq!(
            window_ready(CaptureMode::Window, watch, start),
            WindowReady::Wait,
            "one unreadable read must not open the picker"
        );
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
            WindowReady::GiveUp,
            "the wait ends without opening the picker"
        );
        assert_eq!(
            focus_open_warning(CaptureMode::Window, watch),
            Some(WINDOW_FOCUS_UNREADABLE),
            "the wait says nothing is captured"
        );
        assert!(!WINDOW_FOCUS_UNREADABLE.contains("Capture continues"));
        note_focus(&mut watch, true, false, false);
        assert_eq!(
            window_ready(CaptureMode::Window, watch, start),
            WindowReady::Wait,
            "a good read that is not Overwatch waits again"
        );
        assert!(focus_open_warning(CaptureMode::Window, watch).is_none());
        note_focus(&mut watch, true, true, false);
        assert_eq!(
            window_ready(CaptureMode::Window, watch, start),
            WindowReady::Open,
            "the share opens once Overwatch is in front"
        );
        let mut blind = WindowWatch::default();
        note_game(&mut blind, true, start);
        note_focus(&mut blind, false, false, true);
        assert_eq!(
            window_ready(CaptureMode::Window, blind, start),
            WindowReady::Wait,
            "no focus source waits out the map time"
        );
        assert_eq!(
            window_ready(CaptureMode::Window, blind, start + WINDOW_MAP_WAIT),
            WindowReady::Open
        );
        assert!(
            focus_open_warning(CaptureMode::Window, blind).is_none(),
            "a blind desktop does not say the share stays closed"
        );
    }

    #[test]
    fn shown_switches_match_what_each_method_captures() {
        use super::super::super::types::CaptureBackend;
        for surface in [
            CaptureSurface::Wayshot,
            CaptureSurface::X11,
            CaptureSurface::KdeDirect,
            CaptureSurface::Screenshot,
            CaptureSurface::Screencast,
        ] {
            for saved_window in [false, true] {
                for saved_fallback in [false, true] {
                    let shown =
                        window_controls(surface.has_window_stream(), saved_window, saved_fallback);
                    assert_eq!(shown.window_on, saved_window, "{surface:?}");
                    assert!(shown.window_enabled, "{surface:?} stays editable");
                    assert_eq!(
                        shown.fallback_on,
                        saved_window && saved_fallback,
                        "{surface:?}"
                    );
                    assert_eq!(shown.fallback_enabled, saved_window, "{surface:?}");
                    assert_eq!(shown.no_stream, !surface.has_window_stream());
                    let grab = route_window_grab(
                        if saved_window {
                            CaptureMode::Window
                        } else {
                            CaptureMode::Screen
                        },
                        saved_fallback,
                        surface.has_window_stream(),
                    );
                    let claimed = if !shown.window_on || surface.has_window_stream() {
                        RouteGrab::Proceed
                    } else if shown.fallback_on {
                        RouteGrab::FullScreen(WINDOW_ROUTE_FALLBACK)
                    } else {
                        RouteGrab::Pause(WINDOW_ROUTE_PAUSED)
                    };
                    assert_eq!(
                        grab, claimed,
                        "{surface:?} window={saved_window} fallback={saved_fallback}"
                    );
                    let effect = apply_gate(grab);
                    match claimed {
                        RouteGrab::Pause(notice) => assert_eq!(effect, Err(notice)),
                        RouteGrab::FullScreen(notice) => assert_eq!(effect, Ok(Some(notice))),
                        RouteGrab::Proceed => assert_eq!(effect, Ok(None)),
                    }
                }
            }
        }
        assert_eq!(
            gate_for_backend(CaptureBackend::None, false, CaptureMode::Window, false),
            Err(NO_BACKEND)
        );
        assert!(!NO_BACKEND.contains("capture method"));
        assert!(quiet_while_opening(CaptureMode::Window));
        assert!(!quiet_while_opening(CaptureMode::Screen));
        assert!(!save_debug_compare(true, true, true, 0, 4));
        assert!(save_debug_compare(true, true, false, 0, 4));
        assert_eq!(
            single_share_notice(
                true,
                true,
                "Screen share was declined: Older screenshot continues until Overwatch is restarted"
            ),
            Some(WINDOW_DECLINED_FALLBACK)
        );
        assert_eq!(
            single_share_notice(
                true,
                false,
                "Screen share was declined: no captures until Overwatch is restarted"
            ),
            Some(WINDOW_DECLINED_PAUSE)
        );
        assert!(
            single_share_notice(
                false,
                true,
                "Screen share was declined: Older screenshot continues until Overwatch is restarted"
            )
            .is_none()
        );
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
