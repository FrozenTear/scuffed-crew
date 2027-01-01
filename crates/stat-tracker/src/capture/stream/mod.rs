//! One long-lived xdg-desktop-portal ScreenCast session.
//!
//! The cursor mode is Hidden. Cursor metadata is never requested: that is the
//! KWin crash when a screenshot and a voice-app share run together. A window
//! stream also asks for `SPA_META_VideoCrop` and applies it only to that
//! stream. The
//! restore token is stored in the data dir so the prompt is once per
//! machine, not once per boot. A rejected token is asked again without it.
//! If the portal is down, the open is logged as unavailable and the token
//! is kept. If the session cannot start, or a grab sees no frame within
//! [`SCREENCAST_FRAME_WAIT`], a screenshot is used only where that is safe
//! (niri, wlroots, forced GNOME), including a quiet stream ([`QUIET_STALL`]).
//! A tabbed-out pre-game poll skips that fallback and writes no file.
//!
//! [`QUIET_STALL`]: policy::QUIET_STALL

mod fit;
mod framebuf;
pub(super) mod pause;
mod pod;
pub(super) mod policy;
pub(super) mod portal_backend;
pub(super) mod pw;
mod session;
mod token;
mod window;

pub use policy::{
    OPEN_IN_PROGRESS, STREAM_MISS, capture_now_blocked_by_daemon_share,
    capture_now_blocked_message, is_declined_capture, is_share_closed_until_game, is_share_opening,
    is_stream_miss, share_close_due, should_close_share,
};
pub use token::{any_restore_token_saved, remove_restore_token};
// The notice constants are for tests in the parent module. The library
// itself reaches them through `window::`.
pub use window::{
    CaptureSurface, WindowControls, focus_follows_window, focus_reads_frame,
    monitor_fallback_notice, selected_output_log, window_controls,
};
#[allow(unused_imports)]
pub use window::{
    WINDOW_NOT_MAPPED, WINDOW_PAUSED_NOTICE, is_window_capture_paused, is_window_not_mapped,
    note_overwatch_window,
};
pub(crate) use window::{apply_gate, gate_for_backend};

use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use image::DynamicImage;

use super::portal;
use super::types::CaptureKind;

use fit::{fit_stream, save_compare};
pub(crate) use policy::scope_pregame_no_shot;
use policy::{
    FRESH_MISS_LIMIT, NEVER_STREAMING_WAIT, Observe, OpenErrorAction, OpenPermit,
    PERMISSION_DIALOG_TIMEOUT, REOPEN_NO_TOKEN, ReopenStep, ReopenWatch, SCREENCAST_FRAME_WAIT,
    SHARE_CLOSED_UNTIL_GAME, STALL_WARN_WINDOW, START_BACKOFF, ShotMethod, Stall, StallSite,
    StreamHealth, TabTimeoutAction, capture_while_declined, classify_stall, clears_share_decline,
    decline_notice, drop_unstarted_stream, fallback_line_for, first_shot_method,
    fresh_miss_should_restart, health_is_dead, may_open_after_death, may_open_share,
    open_error_action, open_permit, poll_wait, portal_warn_due, quiet_poll_shot_due, reopen_step,
    reset_stall_on_game_start, screenshot_fallback_is_safe, screenshot_skip_step,
    session_health_dead, share_prompt_allowed, should_try_stream, stall_fallback_at,
    tab_timeout_action, warn_share_declined, watch_after_close, watch_after_death,
};
use session::{clear_portal_warn, open_session};
use token::read_token_for;
pub(crate) use token::restore_token_saved_for;
use window::{ShotGate, WindowReady};

/// Health after the pause fail-safe, including a portal close from outside.
fn mark_if_portal_closed(stream: &pw::Handle) {
    mark_external_if(portal_session_closed(), stream);
}

fn mark_external_if(closed: bool, stream: &pw::Handle) {
    if closed {
        stream.mark_external_end();
    }
}

fn health_now(stream: &pw::Handle) -> StreamHealth {
    mark_if_portal_closed(stream);
    stream.check_stuck_resume();
    health_of(stream.stream_report())
}

fn health_of(report: pw::StreamReport) -> StreamHealth {
    if portal_session_closed() && report.has_streamed {
        return StreamHealth::PortalClosed;
    }
    if report.core_fault && report.has_streamed {
        return StreamHealth::CoreFault;
    }
    match report.phase {
        pw::ReportedPhase::Error => StreamHealth::Error,
        pw::ReportedPhase::Unconnected if report.has_streamed => StreamHealth::Unconnected,
        // The tracker's own pause between grabs is a healthy stream.
        pw::ReportedPhase::Paused if report.has_streamed && report.self_paused => {
            StreamHealth::Streaming
        }
        pw::ReportedPhase::Paused if report.has_streamed => StreamHealth::Paused {
            paused_for: report.paused_for.unwrap_or(Duration::ZERO),
        },
        pw::ReportedPhase::Streaming => StreamHealth::Streaming,
        _ => StreamHealth::Connecting,
    }
}

const COMPARE_LIMIT: u32 = 4;

struct Live {
    _fd: std::os::fd::OwnedFd,
    stream: Option<std::sync::Arc<pw::Handle>>,
    /// Dropping this asks the task that owns the portal session to call
    /// `Session::close`. Drop alone does not close it.
    close_session: Option<tokio::sync::oneshot::Sender<()>>,
    /// Where the portal says this stream is. One monitor is never cropped.
    place: fit::Place,
}

impl Drop for Live {
    fn drop(&mut self) {
        // Quit and join the PipeWire thread before Session.Close, so the
        // consumer is gone before the portal session ends. A session the
        // portal already closed is not a failed pause.
        if let Some(stream) = self.stream.take() {
            mark_if_portal_closed(&stream);
            drop(stream);
        }
        if let Some(tx) = self.close_session.take() {
            let _ = tx.send(());
        }
    }
}

static SESSION_OPEN: AtomicBool = AtomicBool::new(false);

pub fn session_is_open() -> bool {
    SESSION_OPEN.load(Ordering::Acquire)
}

struct CastState {
    live: Option<Live>,
    /// Bumped when an open starts and when the share is closed. An open
    /// that finishes for an older generation drops its session.
    open_gen: u64,
    /// True while `open_session` is in progress. The permission dialog runs
    /// in that task, not under this mutex.
    opening: bool,
    last_fail: Option<Instant>,
    warned: bool,
    compare_saved: u32,
    compare_warned: bool,
    last_timing_log: Instant,
    /// The task that is waiting on the permission dialog. Shutdown aborts it.
    open_task: Option<tokio::task::JoinHandle<()>>,
    /// Consecutive grabs that found no usable buffer while the session was up.
    fresh_misses: u32,
    /// Dead-stream and Tab soft-miss reopen state. Silence does not move it.
    watch: ReopenWatch,
    /// Data dir for the status file. Set on each capture.
    data_dir: Option<PathBuf>,
    /// The last screenshot a poll took for a quiet stream.
    last_quiet_shot: Option<Instant>,
}

impl Default for CastState {
    fn default() -> Self {
        Self {
            live: None,
            open_gen: 0,
            opening: false,
            last_fail: None,
            warned: false,
            compare_saved: 0,
            compare_warned: false,
            last_timing_log: Instant::now(),
            open_task: None,
            fresh_misses: 0,
            watch: ReopenWatch::default(),
            data_dir: None,
            last_quiet_shot: None,
        }
    }
}

static CAST: LazyLock<tokio::sync::Mutex<CastState>> =
    LazyLock::new(|| tokio::sync::Mutex::new(CastState::default()));

/// Set when the share is closed because the game stopped. Cleared when the
/// next game is seen, so a Tab retry cannot open the dialog again.
static REOPEN_BLOCKED: AtomicBool = AtomicBool::new(false);

/// The user cancelled or closed the permission dialog. In memory for this
/// process. A new Overwatch launch clears it.
static SHARE_DECLINED: AtomicBool = AtomicBool::new(false);

/// The one decline warning has been written. Cleared with [`SHARE_DECLINED`].
static DECLINE_LOGGED: AtomicBool = AtomicBool::new(false);

pub fn note_game_running(running: bool) {
    if running {
        REOPEN_BLOCKED.store(false, Ordering::Release);
    }
}

/// Generation of the portal session whose Closed signal we are watching.
static PORTAL_GEN: AtomicU64 = AtomicU64::new(0);
/// Set to [`PORTAL_GEN`] when that session's Closed signal arrives.
static PORTAL_CLOSED_GEN: AtomicU64 = AtomicU64::new(0);

fn arm_portal_watch() -> u64 {
    let watch = PORTAL_GEN.fetch_add(1, Ordering::AcqRel) + 1;
    PORTAL_CLOSED_GEN.store(0, Ordering::Release);
    watch
}

fn mark_portal_closed(watch: u64) {
    PORTAL_CLOSED_GEN.store(watch, Ordering::Release);
}

fn portal_session_closed() -> bool {
    let watch = PORTAL_GEN.load(Ordering::Acquire);
    watch != 0 && PORTAL_CLOSED_GEN.load(Ordering::Acquire) == watch
}

pub fn share_is_declined() -> bool {
    SHARE_DECLINED.load(Ordering::Acquire)
}

/// Record a decline from a failed open. Other failures are left to the
/// caller, which arms the backoff when [`OpenErrorAction::arm_backoff`] is
/// set. The warn is once per decline.
fn apply_share_decline(
    err: &str,
    fallback_safe: bool,
    data_dir: &Path,
    last_fail: &mut Option<Instant>,
    had_token: bool,
) -> OpenErrorAction {
    let action = open_error_action(err, fallback_safe, had_token);
    if !action.declined {
        return action;
    }
    SHARE_DECLINED.store(true, Ordering::Release);
    *last_fail = None;
    if let Some(notice) = action.notice {
        let prefs = super::state::prefs();
        let notice = window::single_share_notice(
            prefs.mode.is_window(),
            prefs.window_fullscreen_fallback,
            notice,
        )
        .unwrap_or(notice);
        let mut already = DECLINE_LOGGED.swap(true, Ordering::AcqRel);
        warn_share_declined(&mut already, notice);
        super::state::set_window_notice(if prefs.mode.is_window() { notice } else { "" });
        crate::ocr_status::publish_share_notice(data_dir, notice);
    }
    action
}

/// `note_game_running`, and clear a decline on a new Overwatch launch.
/// Set on the not-running to running edge. The next [`capture`] applies it
/// while it holds the session lock, so this function does not take that lock.
static STALL_RESET: AtomicBool = AtomicBool::new(false);

/// Returns whether a new game started since the last call.
fn apply_stall_reset(watch: &mut ReopenWatch) -> bool {
    let new_game = STALL_RESET.swap(false, Ordering::AcqRel);
    if new_game {
        reset_stall_on_game_start(watch);
    }
    new_game
}

fn note_game_edge(was_running: bool, running: bool) -> bool {
    note_game_running(running);
    window::note_game_running(running);
    if !clears_share_decline(was_running, running) {
        return false;
    }
    STALL_RESET.store(true, Ordering::Release);
    true
}

pub fn note_game_seen(was_running: bool, running: bool, data_dir: &Path) {
    if !note_game_edge(was_running, running) {
        return;
    }
    if !SHARE_DECLINED.swap(false, Ordering::AcqRel) {
        return;
    }
    DECLINE_LOGGED.store(false, Ordering::Release);
    crate::ocr_status::publish_share_notice(data_dir, "");
}

/// [`stall_fallback_at`] for this desktop and route. A quiet poll that is
/// let through stamps the rate-limit clock.
fn decide_stall(
    state: &mut CastState,
    site: StallSite,
    kind: CaptureKind,
    stall: Option<Stall>,
) -> Option<Stall> {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let now = Instant::now();
    let quiet_due = quiet_poll_shot_due(state.last_quiet_shot, now);
    let take = stall_fallback_at(
        site,
        kind,
        stall,
        &desktop,
        super::state::stream_was_forced(),
        quiet_due,
    );
    if take == Some(Stall::Quiet) && kind == CaptureKind::Poll {
        state.last_quiet_shot = Some(now);
    }
    take
}

static TAB_MISS_COUNT: AtomicU64 = AtomicU64::new(0);
static TAB_SHOT_COUNT: AtomicU64 = AtomicU64::new(0);

/// `(misses, screenshot fallbacks)` since this process started.
#[cfg_attr(not(test), allow(dead_code))]
pub fn tab_timeout_counts() -> (u64, u64) {
    (
        TAB_MISS_COUNT.load(Ordering::Relaxed),
        TAB_SHOT_COUNT.load(Ordering::Relaxed),
    )
}

fn mark_share(open: bool, data_dir: Option<&Path>) {
    SESSION_OPEN.store(open, Ordering::Release);
    if let Some(dir) = data_dir {
        crate::ocr_status::publish_share_open(dir, open);
    }
}

/// Clears `opening` if the open task panics before it can.
struct ClearOpening {
    generation: u64,
}

impl Drop for ClearOpening {
    fn drop(&mut self) {
        let Ok(mut state) = CAST.try_lock() else {
            return;
        };
        if state.open_gen == self.generation && state.opening {
            state.opening = false;
        }
    }
}

fn fresh_capture(image: DynamicImage) -> super::types::CapturedFrame {
    super::types::CapturedFrame {
        image,
        seq: None,
        stream: None,
        is_new: true,
    }
}

/// The window gate said not to open. Retire a held share so the status
/// does not stay "open" while the notice says it was not. A pending Tab
/// reopen is dropped with the share, so it cannot open a new one later.
async fn stop_for_window(
    mut state: tokio::sync::MutexGuard<'static, CastState>,
    output_name: Option<&str>,
    ready: WindowReady,
) -> Result<super::types::CapturedFrame, Box<dyn std::error::Error + Send + Sync>> {
    if ready == WindowReady::Wait {
        let notice = window::current_focus_warning(super::state::prefs().mode).unwrap_or("");
        super::state::set_window_notice(notice);
    }
    let retired = state.live.take();
    if retired.is_some() {
        mark_share(false, state.data_dir.as_deref());
    }
    let held = retired.as_ref().and_then(|live| live.stream.as_ref());
    let dead = held.is_some_and(|stream| session_health_dead(stream.alive(), health_now(stream)));
    let died = dead && held.is_some_and(|stream| stream.has_streamed());
    if dead && !died {
        // It never streamed. That is a failed start, as in monitor mode.
        state.last_fail = Some(Instant::now());
    }
    let watch = std::mem::take(&mut state.watch);
    state.watch = if died {
        watch_after_death(watch)
    } else if watch.released_dead {
        watch
    } else {
        watch_after_close(watch)
    };
    drop(state);
    release_live(retired).await;
    if ready == WindowReady::GiveUp {
        give_up_without_a_window(output_name).await
    } else {
        Err(window::WINDOW_NOT_MAPPED.into())
    }
}

/// Drop a PipeWire session off the async worker. Joining that thread can
/// take the quit timeout, and the session mutex must not be held across it.
async fn release_live(live: Option<Live>) {
    if let Some(live) = live {
        let _ = tokio::task::spawn_blocking(move || drop(live)).await;
    }
}

/// Close the live session when one exists and this process is on the stream
/// route. A no-op otherwise. Does not start the failure backoff. The PipeWire
/// join runs on a blocking thread so a shutdown timer can still fire.
pub async fn close_if_open() {
    if !super::state::stream_route_active() {
        return;
    }
    let mut state = CAST.lock().await;
    let had = state.live.is_some() || state.opening;
    state.open_gen = state.open_gen.wrapping_add(1);
    state.opening = false;
    if let Some(task) = state.open_task.take() {
        task.abort();
    }
    let live = state.live.take();
    state.watch = watch_after_close(std::mem::take(&mut state.watch));
    // A deliberate close does not start the failure backoff. `last_fail`
    // stays whatever it was, which is unset while a session was up, so the
    // next capture opens immediately.
    state.fresh_misses = 0;
    let data_dir = state.data_dir.clone();
    REOPEN_BLOCKED.store(true, Ordering::Release);
    drop(state);
    release_live(live).await;
    mark_share(false, data_dir.as_deref());
    if had {
        tracing::info!("screencast session closed");
    }
}

pub async fn capture(
    output_name: Option<&str>,
    kind: CaptureKind,
    data_dir: &Path,
    debug_frames: bool,
) -> Result<super::types::CapturedFrame, Box<dyn std::error::Error + Send + Sync>> {
    let max_fps = super::state::prefs().max_fps.max(1);
    let mut state = CAST.lock().await;
    let new_game = apply_stall_reset(&mut state.watch);
    state.data_dir = Some(data_dir.to_path_buf());
    if !share_prompt_allowed(share_is_declined()) {
        let prefs = super::state::prefs();
        let safe = share_fallback_is_safe();
        drop(state);
        if prefs.mode.is_window() {
            // The dialog already published one sentence. Do not add
            // "Window capture stopped" or leave the focus warning up.
            if prefs.window_fullscreen_fallback && safe {
                let (image, _) =
                    take_fullscreen_shot(output_name, window::WINDOW_DECLINED_FALLBACK).await?;
                return Ok(fresh_capture(image));
            }
            let existing = super::state::current_window_notice();
            let notice = if existing.is_empty() {
                window::WINDOW_DECLINED_PAUSE
            } else {
                existing.as_str()
            };
            if existing.is_empty() {
                super::state::set_window_notice(window::WINDOW_DECLINED_PAUSE);
            }
            return Err(notice.to_string().into());
        }
        let notice = decline_notice(safe);
        if capture_while_declined(safe) {
            return screenshot(output_name, notice).await.map(fresh_capture);
        }
        // The decline notice is the one log line. Do not add a skip line.
        return Err(notice.into());
    }
    if !may_open_share(
        REOPEN_BLOCKED.load(Ordering::Acquire),
        state.live.is_some(),
        state.opening,
    ) {
        drop(state);
        return Err(SHARE_CLOSED_UNTIL_GAME.into());
    }
    let (alive, health) = match state.live.as_ref().and_then(|live| live.stream.as_ref()) {
        Some(stream) => (stream.alive(), health_now(stream)),
        None => (true, StreamHealth::Streaming),
    };
    let held_dead = state.live.is_some() && session_health_dead(alive, health);
    let window_mode = super::state::prefs().mode.is_window();
    // A missing session and every dead held session, including portal
    // Closed and a 2 s pause, use one gate. That gate releases the window.
    if (state.live.is_none() && !state.opening)
        || window::held_window_restart(window_mode, held_dead)
    {
        match window::apply_reopen_gate(window_mode, held_dead) {
            WindowReady::Open => {
                if let Some(notice) = window::current_focus_warning(super::state::prefs().mode) {
                    super::state::set_window_notice(notice);
                }
            }
            WindowReady::Wait => {
                return stop_for_window(state, output_name, WindowReady::Wait).await;
            }
            WindowReady::GiveUp => {
                return stop_for_window(state, output_name, WindowReady::GiveUp).await;
            }
        }
    }
    let age = state.last_fail.map(|at| at.elapsed());
    if !should_try_stream(age, START_BACKOFF) {
        drop(state);
        // KDE, Plasma, and KWin stop inside screenshot_if_safe. That path
        // does not call portal::capture.
        return screenshot_if_safe(output_name, "screencast backoff")
            .await
            .map(fresh_capture);
    }
    let token_saved = restore_token_saved_for(data_dir, super::state::prefs().mode);
    let restart = match open_permit(state.opening, state.live.is_some()) {
        OpenPermit::Busy => {
            drop(state);
            return while_opening(output_name).await.map(fresh_capture);
        }
        // A dead share is not reopened here: `reopen_step` below keeps the
        // gap and the no-token rule. With no token, only a new game asks.
        OpenPermit::Reuse => new_game && held_dead && !token_saved,
        OpenPermit::Open => true,
    };
    if restart {
        // The same gate as the top of capture. A restart must not open
        // the picker when that gate says to wait.
        match window::apply_reopen_gate(window_mode, held_dead) {
            WindowReady::Open => {}
            other => return stop_for_window(state, output_name, other).await,
        }
        if !may_open_after_death(token_saved, Instant::now(), &mut state.watch) {
            drop(state);
            return give_up_without_a_window(output_name).await;
        }
        // Drop a dead session before asking for another, so the portal is
        // not holding two screen shares. The dialog runs in its own task.
        // This grab does not wait on it, and a second grab sees `opening`.
        let retired = state.live.take();
        // The latch is for the share that goes now. The next one may end
        // before any grab has seen it streaming.
        state.watch.death_latched = false;
        mark_share(false, Some(data_dir));
        state.open_gen = state.open_gen.wrapping_add(1);
        let generation = state.open_gen;
        state.opening = true;
        let data_dir = data_dir.to_path_buf();
        let output = output_name.map(str::to_string);
        // Whether a token is sent, read before the dialog can time out.
        // A token written during the open does not count.
        let mode = super::state::prefs().mode;
        let had_token = read_token_for(&data_dir, mode).is_some();
        // This share is the successful reopen. The next death must release.
        window::note_share_opened_now();
        if let Some(task) = state.open_task.take() {
            task.abort();
        }
        let task = tokio::spawn(async move {
            let _clear = ClearOpening { generation };
            let result = match tokio::time::timeout(
                PERMISSION_DIALOG_TIMEOUT,
                open_session(&data_dir, output.as_deref(), max_fps),
            )
            .await
            {
                Ok(inner) => inner,
                Err(_elapsed) => {
                    // One warn, from `apply_share_decline`, not a second line
                    // here. A token-less timeout is a No. A timeout after a
                    // token was sent is the backoff.
                    Err("screencast permission dialog timed out".into())
                }
            };
            let mut state = CAST.lock().await;
            if state.open_gen != generation {
                drop(state);
                release_live(result.ok()).await;
                return;
            }
            state.opening = false;
            match result {
                Ok(live) => {
                    let extra = if state.live.is_some() {
                        Some(live)
                    } else {
                        if let Some(stream) = live.stream.as_ref() {
                            pause::register(stream);
                        }
                        state.live = Some(live);
                        state.last_fail = None;
                        clear_portal_warn();
                        mark_share(true, Some(data_dir.as_path()));
                        None
                    };
                    drop(state);
                    release_live(extra).await;
                }
                Err(err) => {
                    let safe = share_fallback_is_safe();
                    let action = apply_share_decline(
                        &err,
                        safe,
                        data_dir.as_path(),
                        &mut state.last_fail,
                        had_token,
                    );
                    let retired = state.live.take();
                    mark_share(false, Some(data_dir.as_path()));
                    if action.arm_backoff {
                        state.last_fail = Some(Instant::now());
                        let line = fallback_line(&format!("screencast session failed ({err})"));
                        note_fallback(&mut state, &line);
                    }
                    drop(state);
                    release_live(retired).await;
                }
            }
        });
        state.open_task = Some(task);
        drop(state);
        release_live(retired).await;
        return while_opening(output_name).await.map(fresh_capture);
    }
    let Some(stream) = state
        .live
        .as_ref()
        .and_then(|live| live.stream.as_ref().map(std::sync::Arc::clone))
    else {
        state.last_fail = Some(Instant::now());
        let line = fallback_line("screencast stream is not running");
        note_fallback(&mut state, &line);
        drop(state);
        return screenshot_if_safe(output_name, "screencast stream is not running")
            .await
            .map(fresh_capture);
    };
    let streamed = stream.has_streamed();
    let health = health_now(&stream);
    // A poll is where a deferred reopen runs. A Tab on a live share never
    // reopens, so the scoreboard it reads is not thrown away. On a dead one
    // there is nothing to read, and with auto-detect off no poll ever comes.
    let dead = session_health_dead(stream.alive(), health);
    if (kind == CaptureKind::Poll || dead) && (streamed || state.watch.pending.is_some()) {
        let step = reopen_step(
            Observe::Poll { health },
            token_saved,
            Instant::now(),
            &mut state.watch,
        );
        match step {
            ReopenStep::Reopen(why) => {
                match window::apply_reopen_gate(super::state::prefs().mode.is_window(), dead) {
                    WindowReady::Open => {
                        tracing::warn!("{why}");
                        drop(stream);
                        let retired = state.live.take();
                        state.fresh_misses = 0;
                        mark_share(false, Some(data_dir));
                        drop(state);
                        release_live(retired).await;
                        return Box::pin(capture(output_name, kind, data_dir, debug_frames)).await;
                    }
                    other => {
                        drop(stream);
                        return stop_for_window(state, output_name, other).await;
                    }
                }
            }
            ReopenStep::KeepNoToken => {
                tracing::warn!("{REOPEN_NO_TOKEN}");
            }
            ReopenStep::Keep | ReopenStep::HoldForPoll => {}
        }
    }
    if !stream.alive() && streamed {
        // The session stays. Dropping it with no restore token would open
        // the share dialog again. Where a screenshot is safe, this grab is
        // one, so a dead stream waiting for its reopen still reads.
        drop(stream);
        let take = decide_stall(&mut state, StallSite::DeadBeforeGrab, kind, None);
        drop(state);
        if let Some(stall) = take {
            return stall_fallback(output_name, stall).await;
        }
        return Err("screencast stream ended".into());
    }
    if !stream.alive() {
        state.last_fail = Some(Instant::now());
        let retired = state.live.take();
        mark_share(false, Some(data_dir));
        let line = fallback_line("screencast stream is not running");
        note_fallback(&mut state, &line);
        drop(stream);
        drop(state);
        release_live(retired).await;
        return screenshot_if_safe(output_name, "screencast stream is not running")
            .await
            .map(fresh_capture);
    }
    if drop_unstarted_stream(streamed, stream.running_for(), NEVER_STREAMING_WAIT) {
        state.last_fail = Some(Instant::now());
        let retired = state.live.take();
        mark_share(false, Some(data_dir));
        let line = fallback_line("screencast never reached streaming");
        note_fallback(&mut state, &line);
        drop(stream);
        drop(state);
        release_live(retired).await;
        return screenshot_if_safe(output_name, "screencast never reached streaming")
            .await
            .map(fresh_capture);
    }
    let tab_press = match kind {
        CaptureKind::Tab => Some(super::tab::tab_press().unwrap_or_else(Instant::now)),
        CaptureKind::Poll => None,
    };
    let fresh = stream.needs_fresh_frame();
    // Resume the stream for this grab. It pauses again when the hold is
    // dropped below, after the post-grab health read, or on any early
    // return. A Tab grab takes over the key hold from the press.
    let (resuming, grab_hold) = pause::prepare_grab(&stream, tab_press, max_fps).await;
    let timeout = if tab_press.is_some() {
        Duration::from_millis(super::tab::TAB_GRAB_TIMEOUT_AFTER_PRESS_MS)
    } else if fresh {
        SCREENCAST_FRAME_WAIT
    } else {
        poll_wait(max_fps, resuming)
    };
    // The mutex stays held so a second caller cannot open another share.
    let grab_started = Instant::now();
    let grabbed = stream.grab(timeout, tab_press).await;
    // Before the grab's verdict: a portal close during an unanswered
    // resume is not a Tab miss or a slow resume.
    mark_if_portal_closed(&stream);
    stream.note_grab_result(&grabbed);
    let timing = stream.timing();
    let alive = stream.alive();
    let stream_id = stream.stream_id();
    let mut keep_session = false;
    let health = health_now(&stream);
    if kind == CaptureKind::Tab {
        let buffer_during_wait = stream.last_buffer_at().is_some_and(|at| at >= grab_started);
        let (waited, got_fresh) = match &grabbed {
            Ok(pw::GrabOutcome::TabMiss { .. }) => (true, false),
            Ok(pw::GrabOutcome::Frame { is_new, .. }) => (true, *is_new),
            Err(_) => (false, false),
        };
        let step = reopen_step(
            Observe::Tab {
                health,
                waited,
                got_fresh,
                buffer_during_wait,
            },
            restore_token_saved_for(data_dir, super::state::prefs().mode),
            Instant::now(),
            &mut state.watch,
        );
        // HoldForPoll and KeepNoToken both leave the session up so this
        // grab's frame or miss is what the caller sees.
        keep_session = matches!(step, ReopenStep::HoldForPoll | ReopenStep::KeepNoToken);
        if matches!(step, ReopenStep::KeepNoToken) {
            tracing::warn!("{REOPEN_NO_TOKEN}");
        }
    }
    // Only read when the grab got no new picture. A Tab miss has its own
    // fallback in `tab_timeout`.
    // Active time only: the tracker's own pauses are not quiet time.
    let quiet_for = stream.quiet_for();
    let stall = classify_stall(
        !alive || health_is_dead(health),
        state.watch.pending.is_some(),
        quiet_for,
    );
    drop(grab_hold);
    // A poll that only got the previous frame back from a stalled stream
    // would read nothing. Where a screenshot is safe, take one instead.
    if matches!(grabbed, Ok(pw::GrabOutcome::Frame { is_new: false, .. }))
        && let Some(stall) = decide_stall(&mut state, StallSite::ReusedFrame, kind, stall)
    {
        drop(stream);
        drop(state);
        return stall_fallback(output_name, stall).await;
    }
    match grabbed {
        Ok(pw::GrabOutcome::TabMiss { delay_ms }) => {
            drop(state);
            tab_timeout(output_name, delay_ms).await.map(fresh_capture)
        }
        Ok(pw::GrabOutcome::Frame { frame, is_new }) => {
            state.last_fail = None;
            state.fresh_misses = 0;
            state.warned = false;
            let grab_ms = timing.avg_grab_ms;
            let log_summary = state.last_timing_log.elapsed() >= Duration::from_secs(60);
            if log_summary {
                state.last_timing_log = Instant::now();
            }
            let window_mode = super::state::prefs().mode.is_window();
            let compare = window::save_debug_compare(
                debug_frames,
                kind == CaptureKind::Tab,
                window_mode,
                state.compare_saved,
                COMPARE_LIMIT,
            );
            let place = state
                .live
                .as_ref()
                .map(|live| live.place)
                .unwrap_or_default();
            let index = state.compare_saved;
            if compare {
                state.compare_saved += 1;
                if !state.compare_warned {
                    state.compare_warned = true;
                    tracing::warn!(
                        "debug portal frames also takes a screenshot; a voice app sharing the screen can hit the KWin cursor crash while this is on"
                    );
                }
            }
            drop(state);
            tracing::debug!(
                grab_ms,
                frames_dropped = timing.frames_dropped,
                "screencast grab"
            );
            if log_summary {
                tracing::info!("{}", pw::timing_line(&timing));
            }
            let seq = frame.clock.seq;
            // Synchronous, no await inside: thread CPU measures it.
            let convert_cpu_started = crate::perf::thread_cpu();
            let img = framebuf::to_dynamic(&frame).ok_or("screencast frame format is not RGB")?;
            let convert_cpu = crate::perf::thread_cpu().saturating_sub(convert_cpu_started);
            let mode = super::state::prefs().mode;
            let img = if window::skip_output_fit(mode) {
                img
            } else {
                fit_stream(img, output_name, place).await?
            };
            if mode.is_window() {
                let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
                let notice = window::with_focus_warning(
                    window::frame_notice(
                        mode,
                        crate::capture::route::is_kde(&desktop),
                        img.width(),
                        img.height(),
                    ),
                    window::current_focus_warning(mode),
                );
                super::state::set_window_notice(&notice);
            }
            // Only a grab that produced an image counts, as on every route.
            crate::perf::record_cpu(crate::perf::Stage::Capture, convert_cpu);
            // A window stream must not save a whole-output screenshot beside
            // the frame. The compare pair is a debug flag, and those files
            // stay on this PC, but the shot is still the whole monitor.
            if compare {
                save_compare(data_dir, index, &img, output_name).await;
            }
            Ok(super::types::CapturedFrame {
                image: img,
                seq: Some(seq),
                stream: Some(stream_id),
                is_new,
            })
        }
        Err(err) => {
            let streamed_now = stream.has_streamed();
            // A dead share stays up, and the next poll's `reopen_step` decides.
            let died = streamed_now && session_health_dead(alive, health);
            let uptime = stream.running_for();
            drop(stream);
            if err == pw::NO_STREAM_FRAME && !died {
                state.fresh_misses = state.fresh_misses.saturating_add(1);
                if fresh_miss_should_restart(state.fresh_misses, FRESH_MISS_LIMIT) {
                    state.fresh_misses = 0;
                    state.last_fail = Some(Instant::now());
                    let retired = state.live.take();
                    mark_share(false, Some(data_dir));
                    let line = fallback_line("screencast had no usable frame");
                    note_fallback(&mut state, &line);
                    drop(state);
                    release_live(retired).await;
                    return screenshot_if_safe(output_name, "screencast had no usable frame")
                        .await
                        .map(fresh_capture);
                }
            }
            if !alive && !died && !keep_session {
                state.last_fail = Some(Instant::now());
                let retired = state.live.take();
                mark_share(false, Some(data_dir));
                let line = fallback_line(&format!("screencast stream ended ({err})"));
                note_fallback(&mut state, &line);
                drop(state);
                release_live(retired).await;
                return screenshot_if_safe(output_name, "screencast stream ended")
                    .await
                    .map(fresh_capture);
            }
            if !keep_session && drop_unstarted_stream(streamed_now, uptime, NEVER_STREAMING_WAIT) {
                state.last_fail = Some(Instant::now());
                let retired = state.live.take();
                mark_share(false, Some(data_dir));
                let line = fallback_line("screencast never reached streaming");
                note_fallback(&mut state, &line);
                drop(state);
                release_live(retired).await;
                return screenshot_if_safe(output_name, "screencast never reached streaming")
                    .await
                    .map(fresh_capture);
            }
            // A core fault, or a poll wait with nothing, on a stalled stream.
            let site = StallSite::GrabError {
                shutting_down: crate::replace::shutdown_requested(),
            };
            let take = decide_stall(&mut state, site, kind, stall);
            drop(state);
            if let Some(stall) = take {
                return stall_fallback(output_name, stall).await;
            }
            Err(err.into())
        }
    }
}

/// One screenshot for a stalled stream, taken without the session lock.
/// The session stays as it is: the reopen, if one is due, still runs on a
/// poll. The line names the method that took the picture, and is a warn
/// once per [`STALL_WARN_WINDOW`], then debug.
async fn stall_fallback(
    output_name: Option<&str>,
    stall: Stall,
) -> Result<super::types::CapturedFrame, Box<dyn std::error::Error + Send + Sync>> {
    let why = stall.reason();
    let (image, method) = screenshot_with(output_name, why).await?;
    let line = fallback_line_for(why, Some(method));
    let warn = {
        let mut last = STALL_WARN_AT.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let due = portal_warn_due(*last, now, STALL_WARN_WINDOW);
        if due {
            *last = Some(now);
        }
        due
    };
    if warn {
        tracing::warn!("{line}");
    } else {
        tracing::debug!("{line}");
    }
    Ok(fresh_capture(image))
}

static STALL_WARN_AT: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);

async fn tab_timeout(
    output_name: Option<&str>,
    delay_ms: u64,
) -> Result<DynamicImage, Box<dyn std::error::Error + Send + Sync>> {
    // A late frame on a live window stream is a miss, not a dead share.
    // niri would otherwise screenshot, or flash the pause notice.
    if super::state::prefs().mode.is_window() {
        note_tab_stream_miss(delay_ms, super::tab::stream_miss_log_suppressed());
        return Err(STREAM_MISS.into());
    }
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    match tab_timeout_action(&desktop, super::state::stream_was_forced()) {
        TabTimeoutAction::Screenshot => {
            let count = TAB_SHOT_COUNT.fetch_add(1, Ordering::Relaxed) + 1;
            tracing::info!(
                delay_ms,
                count,
                "Tab grab: stream timeout, screenshot fallback"
            );
            screenshot(output_name, "Tab stream timeout").await
        }
        TabTimeoutAction::Skip => {
            // A press the open already pushed past the frame budget is
            // discarded and grabbed again. That miss is not a log line.
            note_tab_stream_miss(delay_ms, super::tab::stream_miss_log_suppressed());
            Err(STREAM_MISS.into())
        }
    }
}

/// Log a Tab stream miss unless this is the first Tab discarding a press
/// the share open already pushed past the frame budget. Returns whether
/// the line was written.
fn note_tab_stream_miss(delay_ms: u64, suppressed: bool) -> bool {
    if suppressed {
        return false;
    }
    let count = TAB_MISS_COUNT.fetch_add(1, Ordering::Relaxed) + 1;
    tracing::info!(delay_ms, count, "Tab grab: no fresh stream frame (timeout)");
    true
}

fn note_fallback(state: &mut CastState, message: &str) {
    if state.warned {
        tracing::debug!("{message}");
    } else {
        tracing::warn!("{message}");
        state.warned = true;
    }
}

/// A grab while the permission dialog is still up. KDE does not screenshot beside it.
async fn while_opening(
    output_name: Option<&str>,
) -> Result<DynamicImage, Box<dyn std::error::Error + Send + Sync>> {
    // A window share that is still opening must not screenshot. On niri
    // that shot hits the window gate and flashes the pause notice.
    if window::quiet_while_opening(super::state::prefs().mode) {
        return Err(OPEN_IN_PROGRESS.into());
    }
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    if screenshot_fallback_is_safe(&desktop, super::state::stream_was_forced()) {
        return screenshot(output_name, OPEN_IN_PROGRESS).await;
    }
    Err(OPEN_IN_PROGRESS.into())
}

fn fallback_is_safe() -> bool {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    screenshot_fallback_is_safe(&desktop, super::state::stream_was_forced())
}

/// A declined window share with the fallback off is not "Older screenshot
/// continues": nothing full-screen is taken.
fn share_fallback_is_safe() -> bool {
    let prefs = super::state::prefs();
    if prefs.mode.is_window() && !prefs.window_fullscreen_fallback {
        return false;
    }
    fallback_is_safe()
}

/// The window was never seen. Pause, or take the opt-in shot, with a notice
/// that says the share was not opened.
async fn give_up_without_a_window(
    output_name: Option<&str>,
) -> Result<super::types::CapturedFrame, Box<dyn std::error::Error + Send + Sync>> {
    let prefs = super::state::prefs();
    let unreadable = window::current_focus_warning(prefs.mode).is_some();
    // A share that had started and was released says it stopped. A share
    // that never opened does not.
    let pause = if window::reopen_was_released() {
        window::WINDOW_PAUSED_NOTICE
    } else if unreadable {
        window::WINDOW_UNREADABLE_PAUSE
    } else {
        window::WINDOW_NOT_SEEN_PAUSE
    };
    let full = if window::reopen_was_released() {
        window::WINDOW_FALLBACK_NOTICE
    } else if unreadable {
        window::WINDOW_UNREADABLE_FALLBACK
    } else {
        window::WINDOW_NOT_SEEN_FALLBACK
    };
    if prefs.window_fullscreen_fallback && fallback_is_safe() {
        super::state::set_window_notice(full);
        let (image, _) = take_fullscreen_shot(output_name, full).await?;
        super::state::set_window_notice(full);
        return Ok(fresh_capture(image));
    }
    super::state::set_window_notice(pause);
    Err(pause.into())
}

/// The method [`screenshot`] tries first on this desktop.
fn planned_shot_method() -> ShotMethod {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    first_shot_method(&desktop, super::wayshot::is_available())
}

/// The line logged before a fallback. A refused grab says the shot was skipped.
fn fallback_line(why: &str) -> String {
    fallback_line_for(
        why,
        policy::fallback_shot(
            policy::pregame_no_shot(),
            fallback_is_safe(),
            planned_shot_method(),
        ),
    )
}

async fn screenshot(
    output_name: Option<&str>,
    why: &str,
) -> Result<DynamicImage, Box<dyn std::error::Error + Send + Sync>> {
    screenshot_with(output_name, why)
        .await
        .map(|(image, _)| image)
}

/// wayshot first where the compositor has screencopy, then the portal.
/// Returns which one produced the image.
fn current_shot_gate() -> ShotGate {
    let prefs = super::state::prefs();
    window::shot_gate(
        prefs.mode,
        prefs.window_fullscreen_fallback,
        fallback_is_safe(),
    )
}

/// Publish the window-mode notice and, when the gate pauses, return it as
/// the grab error. `None` means the screenshot may proceed.
fn window_shot_stop() -> Option<&'static str> {
    match current_shot_gate() {
        ShotGate::Pause { notice } => {
            super::state::set_window_notice(notice);
            Some(notice)
        }
        ShotGate::Screenshot { notice } => {
            super::state::set_window_notice(notice);
            None
        }
        ShotGate::Inherit => None,
    }
}

async fn screenshot_with(
    output_name: Option<&str>,
    why: &str,
) -> Result<(DynamicImage, ShotMethod), Box<dyn std::error::Error + Send + Sync>> {
    if let Some(notice) = window_shot_stop() {
        return Err(notice.into());
    }
    if policy::pregame_blocks_screenshot() {
        return Err(why.into());
    }
    take_fullscreen_shot(output_name, why).await
}

/// The shot itself. The pre-game bypass refuses it here, so a caller that
/// does not go through [`screenshot_with`] still does not write a file.
async fn take_fullscreen_shot(
    output_name: Option<&str>,
    why: &str,
) -> Result<(DynamicImage, ShotMethod), Box<dyn std::error::Error + Send + Sync>> {
    if policy::pregame_blocks_screenshot() {
        return Err(why.into());
    }
    if planned_shot_method() == ShotMethod::Wayshot {
        match super::wayshot::capture_with_output(output_name).await {
            Ok(image) => {
                tracing::debug!(why, "screencast skipped; using wayshot");
                return Ok((image, ShotMethod::Wayshot));
            }
            Err(err) => {
                tracing::info!(why, error = %err, "wayshot screenshot failed; using Older screenshot");
            }
        }
    }
    tracing::debug!(why, "screencast skipped; using Older screenshot");
    portal::capture(output_name)
        .await
        .map(|image| (image, ShotMethod::Portal))
}

/// Screenshot only on niri, wlroots, and forced GNOME. KDE skips and logs,
/// the same rule as a Tab timeout.
async fn screenshot_if_safe(
    output_name: Option<&str>,
    why: &str,
) -> Result<DynamicImage, Box<dyn std::error::Error + Send + Sync>> {
    if let Some(notice) = window_shot_stop() {
        return Err(notice.into());
    }
    if policy::pregame_blocks_screenshot() {
        return Err(why.into());
    }
    if fallback_is_safe() {
        screenshot(output_name, why).await
    } else {
        log_screenshot_skipped(why);
        Err(why.into())
    }
}

static SKIP_LOG_AT: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);

fn log_screenshot_skipped(why: &str) {
    let info = {
        let mut last = SKIP_LOG_AT.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let (info, next) = screenshot_skip_step(*last, now);
        *last = next;
        info
    };
    if info {
        tracing::info!(why, "screencast screenshot skipped");
    } else {
        tracing::debug!(why, "screencast screenshot skipped");
    }
}

#[cfg(test)]
mod tests_dead_share;
#[cfg(test)]
mod tests_pregame_shot;

#[cfg(test)]
#[path = "tests_mod.rs"]
mod tests;
