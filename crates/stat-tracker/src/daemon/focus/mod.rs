//! The focus gate (`capture_only_on_screen`): poll and Tab reads pause
//! while a good read says a window other than Overwatch is focused.
//!
//! It fails open. When the focused window cannot be read (no source for
//! this desktop, an error, a timeout), reads go on and the status is
//! [`FocusGateStatus::Unreadable`], a warning state. Only a read that names
//! another window, or says no window is focused where that is reliable,
//! pauses. `window=none` in the log is that second case (no focused window,
//! or a focused window with no id), not a failed read (`window=unknown`).
//!
//! While the poll's pre-game flag is on, on the screencast route only, the
//! poll does not pause. A live stream frame (screen share or window share)
//! is classified on that tick, and only an Overwatch pre-game screen is
//! kept. A full-screen fallback still pauses. A screenshot route still
//! pauses. No fallback screenshot is written to disk. Tab reads still pause.
//! Outside the pre-game the poll pauses as before. `window=none` is a good
//! read (no focused window, or a focused window with no id) and pauses
//! outside that screencast pre-game. `window=unknown` is a failed read and
//! fails open.
//!
//! Sources, in order: niri IPC when `NIRI_SOCKET` is set ([`niri`]); a
//! KWin script on KDE Plasma Wayland ([`kwin`]); X11 or XWayland when
//! `DISPLAY` is set ([`x11`]); else none. niri lists its XWayland windows
//! (xwayland-satellite) itself, so it stays first. The X11 source says not
//! focused only on a session that is positively X11 ([`DesktopEnv`]); on
//! any other it gives focused or unreadable (see [`x11`]). niri and the
//! KWin script can say not focused from a good read.
//!
//! A pause only skips a read. It never ends, resets or splits a game or a
//! session; the poll arm's caller ([`poll_pause`]) drops the poll's frame
//! stability history on the edge into a pause and nothing else.

use crate::*;
use std::time::Duration;

pub(crate) mod kwin;
pub(crate) mod niri;
mod unknown_window;
pub(crate) mod x11;

pub(crate) use stat_tracker::game_window::matches_overwatch;
pub(crate) use stat_tracker::ocr_status::FocusGateStatus;

/// While the focus stays unreadable, at most one warn line this often.
pub(crate) const UNREADABLE_WARN_EVERY: Duration = Duration::from_secs(5 * 60);

/// Longest wait for one focus read, inside the event loop. A slower read
/// counts as unreadable (reads go on). A niri socket round trip, a few X11
/// requests or the KWin script's last report take far less.
pub(crate) const FOCUS_READ_TIMEOUT: Duration = Duration::from_millis(50);

/// One focus read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FocusRead {
    /// The focused window, by its ids: niri's app id, or the instance and
    /// then the class (X11, KWin). The last one names the window to the
    /// member. Empty when the window has none.
    Window(Vec<String>),
    /// The source reliably says no window is focused.
    NoWindow,
    /// The focus could not be read, and why.
    Unreadable(String),
}

/// Where the focused window is read from.
pub(crate) trait FocusSource: Send + Sync {
    /// The source's name, for the startup line.
    fn name(&self) -> &'static str;
    /// Read the focused window. Blocking; the caller bounds it.
    fn read(&self) -> FocusRead;
}

/// What the gate lets a read do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GateDecision {
    Read,
    Pause,
}

/// The gate's verdict on one read: the status it gives, the decision, and
/// whether a warn line is due ([`UNREADABLE_WARN_EVERY`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Applied {
    pub(crate) status: FocusGateStatus,
    pub(crate) decision: GateDecision,
    pub(crate) warn: bool,
}

/// The gate's state between reads: the last status and the warn clock.
#[derive(Debug)]
pub(crate) struct FocusGate {
    status: FocusGateStatus,
    warned_at: Option<Instant>,
}

impl FocusGate {
    pub(crate) fn new(on: bool) -> Self {
        Self {
            status: if on {
                FocusGateStatus::Unknown
            } else {
                FocusGateStatus::Off
            },
            warned_at: None,
        }
    }

    pub(crate) fn status(&self) -> FocusGateStatus {
        self.status
    }

    /// Replace the stored status after a window share rewrites a pause.
    pub(crate) fn set_status(&mut self, status: FocusGateStatus) {
        self.status = status;
    }

    /// Back to the state before any read: [`FocusGateStatus::Unknown`], or
    /// [`FocusGateStatus::Off`] when the gate is off. The warn clock stays.
    pub(crate) fn reset(&mut self) {
        if self.status != FocusGateStatus::Off {
            self.status = FocusGateStatus::Unknown;
        }
    }

    /// Apply one read taken at `now`. Unreadable reads go on and warn on
    /// entry, then at most every [`UNREADABLE_WARN_EVERY`]; a good read
    /// (focused or not) clears the warn clock, so the next entry warns at
    /// once.
    pub(crate) fn apply(&mut self, read: &FocusRead, now: Instant) -> Applied {
        let (status, decision) = match read {
            FocusRead::Window(ids) if ids.iter().any(|id| matches_overwatch(id)) => {
                (FocusGateStatus::Focused, GateDecision::Read)
            }
            FocusRead::Window(_) | FocusRead::NoWindow => {
                (FocusGateStatus::NotFocused, GateDecision::Pause)
            }
            FocusRead::Unreadable(_) => (FocusGateStatus::Unreadable, GateDecision::Read),
        };
        let warn = if status == FocusGateStatus::Unreadable {
            let due = self
                .warned_at
                .is_none_or(|at| now.saturating_duration_since(at) >= UNREADABLE_WARN_EVERY);
            if due {
                self.warned_at = Some(now);
            }
            due
        } else {
            self.warned_at = None;
            false
        };
        self.status = status;
        Applied {
            status,
            decision,
            warn,
        }
    }
}

/// The desktop facts that pick a source, read from the environment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct DesktopEnv {
    pub(crate) niri_socket: Option<std::path::PathBuf>,
    pub(crate) display: bool,
    /// A Wayland signal: `WAYLAND_DISPLAY` set, or `XDG_SESSION_TYPE` is
    /// `wayland`.
    pub(crate) wayland: bool,
    /// The session is positively X11: `XDG_SESSION_TYPE` is `x11`, or it is
    /// unset, with no Wayland signal either way. Only then may the X11
    /// source say not focused.
    pub(crate) x11_session: bool,
    /// `XDG_CURRENT_DESKTOP` names KDE.
    pub(crate) kde: bool,
}

impl DesktopEnv {
    /// From the process environment ([`Self::from_vars`]).
    pub(crate) fn from_env() -> Self {
        Self::from_vars(|key| std::env::var(key).ok())
    }

    /// `NIRI_SOCKET`, `DISPLAY`, `WAYLAND_DISPLAY`, `XDG_SESSION_TYPE` and
    /// `XDG_CURRENT_DESKTOP` as `var` gives them; an empty value is unset.
    pub(crate) fn from_vars(var: impl Fn(&str) -> Option<String>) -> Self {
        let set = |key: &str| var(key).filter(|value| !value.trim().is_empty());
        let session = set("XDG_SESSION_TYPE").map(|s| s.trim().to_ascii_lowercase());
        let wayland_display = set("WAYLAND_DISPLAY").is_some();
        let wayland = wayland_display || session.as_deref() == Some("wayland");
        let x11_session = !wayland && matches!(session.as_deref(), None | Some("x11"));
        Self {
            niri_socket: set("NIRI_SOCKET").map(Into::into),
            display: set("DISPLAY").is_some(),
            wayland,
            x11_session,
            kde: desktop_is_kde(&set("XDG_CURRENT_DESKTOP").unwrap_or_default()),
        }
    }
}

/// `XDG_CURRENT_DESKTOP` (a colon list) names KDE, ignoring case.
pub(crate) fn desktop_is_kde(desktop: &str) -> bool {
    desktop
        .split(':')
        .any(|part| part.trim().eq_ignore_ascii_case("kde"))
}

/// Which source a desktop gets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SourceKind {
    Niri(std::path::PathBuf),
    /// The KWin script, on KDE Plasma Wayland.
    Kwin,
    /// X11. `wayland` unless the session is positively X11
    /// ([`DesktopEnv::x11_session`]): then it never says not focused.
    X11 {
        wayland: bool,
    },
}

/// niri IPC first, then the KWin script on KDE Wayland, then X11 or
/// XWayland, else none (unreadable).
pub(crate) fn source_kind(env: &DesktopEnv) -> Option<SourceKind> {
    if let Some(socket) = &env.niri_socket {
        return Some(SourceKind::Niri(socket.clone()));
    }
    if env.kde && env.wayland {
        return Some(SourceKind::Kwin);
    }
    env.display.then_some(SourceKind::X11 {
        wayland: !env.x11_session,
    })
}

fn make_source(kind: SourceKind, data_dir: &std::path::Path) -> Arc<dyn FocusSource> {
    match kind {
        SourceKind::Niri(socket) => Arc::new(niri::NiriSource::new(socket)),
        SourceKind::Kwin => Arc::new(kwin::start(data_dir)),
        SourceKind::X11 { wayland } => Arc::new(x11::X11Source::new(wayland)),
    }
}

/// The gate as the daemon runs it: the source, the gate state, and where
/// the status is written. Shared by the poll arm and the Tab captures.
pub(crate) struct FocusGuard {
    on: bool,
    source: Option<Arc<dyn FocusSource>>,
    gate: std::sync::Mutex<FocusGate>,
    /// A read still running (a hung source): the next check does not start
    /// another one and counts as unreadable.
    in_flight: Arc<std::sync::atomic::AtomicBool>,
    /// The last completed read, before the window-share exception. The
    /// poll reads it before the grab ([`poll_skip_with`], through
    /// [`Self::raw_paused`]), and a fallback frame uses it after the grab
    /// ([`Self::pauses_non_stream`]).
    raw_pause: std::sync::atomic::AtomicBool,
    data_dir: Option<std::path::PathBuf>,
    /// The last read's window label ([`window_of`]), for the pre-game log.
    last_window: std::sync::Mutex<String>,
    /// Tabs ignored before the game's window was ever seen in front.
    ignored_tabs: std::sync::Mutex<unknown_window::IgnoredTabs>,
}

impl FocusGuard {
    /// `on` is `capture_only_on_screen`; off, `source` is never read.
    pub(crate) fn new(
        on: bool,
        source: Option<Arc<dyn FocusSource>>,
        data_dir: Option<std::path::PathBuf>,
    ) -> Self {
        Self {
            on,
            source: source.filter(|_| on),
            gate: std::sync::Mutex::new(FocusGate::new(on)),
            in_flight: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            raw_pause: std::sync::atomic::AtomicBool::new(false),
            data_dir,
            last_window: std::sync::Mutex::new("unknown".to_string()),
            ignored_tabs: std::sync::Mutex::default(),
        }
    }

    fn ignored_tabs(&self) -> std::sync::MutexGuard<'_, unknown_window::IgnoredTabs> {
        self.ignored_tabs
            .lock()
            .unwrap_or_else(|err| err.into_inner())
    }

    /// A Tab press was ignored for the window of the last read. The window
    /// id to tell the member about, when there is one.
    pub(crate) fn note_ignored_tab(&self) -> Option<String> {
        self.ignored_tabs().ignored(&self.last_window())
    }

    /// The game started: count its ignored Tabs from zero.
    fn game_started(&self) {
        if self.ignored_tabs().restart(false) {
            stat_tracker::capture::set_unknown_window(None);
        }
    }

    /// The window label of the last completed read ([`window_of`]).
    pub(crate) fn last_window(&self) -> String {
        self.last_window
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .clone()
    }

    /// The live source this gate reads, if it has one. Mouse capture may
    /// share a KWin source so the script is not started twice; each read
    /// still goes to the source, never to a cached gate verdict.
    pub(crate) fn live_source(&self) -> Option<Arc<dyn FocusSource>> {
        self.source.clone()
    }

    pub(crate) fn status(&self) -> FocusGateStatus {
        self.gate
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .status()
    }

    /// Forget the last verdict, in memory and in the status file, so a game
    /// that starts or ends does not show the last game's state until its
    /// first read. Off stays off.
    pub(crate) fn reset(&self) {
        if !self.on {
            return;
        }
        let mut gate = self.gate.lock().unwrap_or_else(|err| err.into_inner());
        let before = gate.status();
        gate.reset();
        // Under the gate's lock, like the writes in `check`.
        if before != gate.status()
            && let Some(dir) = &self.data_dir
        {
            stat_tracker::ocr_status::publish_focus_gate(dir, gate.status());
        }
    }

    /// One focus check at `now`. Off, it reads nothing and always reads on.
    pub(crate) async fn check(&self, now: Instant) -> GateDecision {
        self.check_for(now, stat_tracker::capture::focus_follows_game_window())
            .await
    }

    /// [`check`] with the window-share exception passed in, so a test can
    /// hold a window share and a screen share apart from the process prefs.
    pub(crate) async fn check_for(&self, now: Instant, follows_window: bool) -> GateDecision {
        if !self.on {
            // The gate is off, so this process will not see the window.
            // Window capture then opens on the game process instead of waiting.
            self.note_raw(false);
            stat_tracker::capture::note_overwatch_window(false, false, false);
            return GateDecision::Read;
        }
        let Some(read) = self.read().await else {
            // Another check's read is still running (the Tab capture and
            // the poll overlap, or a hung source): keep the last verdict.
            let status = self.status();
            let decision = decision_of(status);
            if follows_window && decision == GateDecision::Pause {
                return GateDecision::Read;
            }
            return decision;
        };
        *self
            .last_window
            .lock()
            .unwrap_or_else(|err| err.into_inner()) = window_of(&read);
        let mut gate = self.gate.lock().unwrap_or_else(|err| err.into_inner());
        let before = gate.status();
        let raw = gate.apply(&read, now);
        let focused =
            matches!(&read, FocusRead::Window(ids) if ids.iter().any(|id| matches_overwatch(id)));
        let unreadable = matches!(read, FocusRead::Unreadable(_));
        stat_tracker::capture::note_overwatch_window(self.source.is_some(), focused, unreadable);
        if focused && self.ignored_tabs().restart(true) {
            stat_tracker::capture::set_unknown_window(None);
        }
        // Kept before the exception rewrites it. The grab has not run yet,
        // so a fallback frame decides again from this.
        self.note_raw(raw.decision == GateDecision::Pause);
        let applied = verdict_for_share(raw, follows_window, before);
        if applied.status != raw.status {
            gate.set_status(applied.status);
        }
        // A rewritten not-focused verdict is not a pause and not a claim
        // that Overwatch is the focused window. The startup line already
        // said the gate follows the game window.
        if applied.status == raw.status {
            log_read(
                before,
                &applied,
                &read,
                in_pregame(),
                crate::capture::stream_route_active(),
            );
        }
        // Under the gate's lock, so status writes land in read order.
        if before != applied.status
            && let Some(dir) = &self.data_dir
        {
            stat_tracker::ocr_status::publish_focus_gate(dir, applied.status);
        }
        applied.decision
    }

    fn note_raw(&self, pause: bool) {
        self.raw_pause
            .store(pause, std::sync::atomic::Ordering::Release);
    }

    /// The focus read before the window-share exception rewrote it. True
    /// when another window was known to be focused.
    pub(crate) fn raw_paused(&self) -> bool {
        self.raw_pause.load(std::sync::atomic::Ordering::Acquire)
    }

    /// After the grab. A frame that did not come from the window stream is
    /// paused when another window is focused, the same as a screen share.
    /// The pre-grab exception does not apply to it.
    pub(crate) fn pauses_non_stream(&self, from_stream: bool, window_mode: bool) -> bool {
        let other = self.raw_pause.load(std::sync::atomic::Ordering::Acquire);
        if stat_tracker::capture::focus_reads_frame(window_mode, from_stream, other) {
            return false;
        }
        self.show_pause();
        true
    }

    /// Publish not focused, so a fallback frame shows the same pause as a
    /// screen share. The pre-grab exception had hidden that status.
    fn show_pause(&self) {
        let mut gate = self.gate.lock().unwrap_or_else(|err| err.into_inner());
        if gate.status() == FocusGateStatus::NotFocused {
            return;
        }
        gate.set_status(FocusGateStatus::NotFocused);
        if let Some(dir) = &self.data_dir {
            stat_tracker::ocr_status::publish_focus_gate(dir, FocusGateStatus::NotFocused);
        }
    }

    /// One read, or `None` while another read is still running.
    async fn read(&self) -> Option<FocusRead> {
        let Some(source) = self.source.clone() else {
            return Some(FocusRead::Unreadable(
                "no focus source for this desktop".into(),
            ));
        };
        if self
            .in_flight
            .swap(true, std::sync::atomic::Ordering::AcqRel)
        {
            return None;
        }
        // Cleared when the read ends, a panic in it included.
        let done = InFlight(Arc::clone(&self.in_flight));
        let task = tokio::task::spawn_blocking(move || {
            let _done = done;
            source.read()
        });
        Some(match tokio::time::timeout(FOCUS_READ_TIMEOUT, task).await {
            Ok(Ok(read)) => read,
            Ok(Err(err)) => FocusRead::Unreadable(format!("focus read failed: {err}")),
            Err(_) => FocusRead::Unreadable("focus read timed out".into()),
        })
    }
}

/// Clears the in-flight flag when the read that set it ends.
struct InFlight(Arc<std::sync::atomic::AtomicBool>);

impl Drop for InFlight {
    fn drop(&mut self) {
        self.0.store(false, std::sync::atomic::Ordering::Release);
    }
}

/// A window share does not pause and is not published as not focused.
/// A monitor share, including a window mode that fell back to one, keeps
/// the verdict the read produced.
pub(crate) fn verdict_for_share(
    applied: Applied,
    follows_window: bool,
    before: FocusGateStatus,
) -> Applied {
    if !follows_window || applied.status != FocusGateStatus::NotFocused {
        return applied;
    }
    Applied {
        status: if before == FocusGateStatus::NotFocused {
            FocusGateStatus::Focused
        } else {
            before
        },
        decision: GateDecision::Read,
        warn: false,
    }
}

/// The decision a status stands for: only not focused pauses.
fn decision_of(status: FocusGateStatus) -> GateDecision {
    if status == FocusGateStatus::NotFocused {
        GateDecision::Pause
    } else {
        GateDecision::Read
    }
}

/// Whether a game is in its pre-game at the latest poll tick, for the focus
/// log lines ([`note_pregame`]). The poll's pause decision takes the same
/// flag as an argument, so a test can pass it without this static.
static IN_PREGAME: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The poll arm says whether a game is in its pre-game now, so the focus
/// lines can say it. The pause decision uses the bool the poll passes in,
/// which is this same value.
pub(crate) fn note_pregame(on: bool) {
    IN_PREGAME.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn in_pregame() -> bool {
    IN_PREGAME.load(std::sync::atomic::Ordering::Relaxed)
}

/// The focused window's ids for a log line: `none` when no window is
/// focused or it has no ids.
pub(crate) fn window_of(read: &FocusRead) -> String {
    match read {
        FocusRead::Window(ids) if !ids.is_empty() => ids.join(","),
        FocusRead::Window(_) | FocusRead::NoWindow => "none".into(),
        FocusRead::Unreadable(_) => "unknown".into(),
    }
}

pub(crate) fn log_read(
    before: FocusGateStatus,
    applied: &Applied,
    read: &FocusRead,
    pregame: bool,
    screencast: bool,
) {
    if applied.warn
        && let FocusRead::Unreadable(why) = read
    {
        tracing::warn!(
            target: "scuffed_stat_tracker",
            reason = %why,
            "focus gate: the focused window cannot be read, reads go on (status unreadable; repeats are logged at most every 5 minutes)"
        );
    }
    if before == applied.status {
        return;
    }
    match applied.status {
        FocusGateStatus::Focused => {
            tracing::info!(target: "scuffed_stat_tracker", window = %window_of(read), pregame, "focus gate: Overwatch is focused, reads go on");
        }
        // A screencast pre-game poll logs its own line and keeps reading.
        // A screenshot route still pauses, and this line names the window.
        FocusGateStatus::NotFocused if !(pregame && screencast) => {
            tracing::info!(
                target: "scuffed_stat_tracker",
                window = %window_of(read),
                pregame,
                "focus gate: another window is focused, reads pause"
            );
        }
        // The warn line above already names the reason on this tick.
        FocusGateStatus::Unreadable if !applied.warn => {
            let reason = match read {
                FocusRead::Unreadable(why) => why.as_str(),
                _ => "unknown",
            };
            tracing::info!(
                target: "scuffed_stat_tracker",
                reason,
                pregame,
                "focus gate: focus unknown, recording"
            );
        }
        _ => {}
    }
}

static GUARD: std::sync::OnceLock<FocusGuard> = std::sync::OnceLock::new();

/// Set up the daemon's gate once at startup, log which source it uses and
/// write its first status. A second call keeps the first gate.
pub(crate) fn install(on: bool, data_dir: &std::path::Path) {
    let kind = on.then(|| source_kind(&DesktopEnv::from_env())).flatten();
    let source = kind.map(|kind| make_source(kind, data_dir));
    if stat_tracker::capture::focus_follows_game_window() {
        tracing::info!(target: "scuffed_stat_tracker", "focus gate off: window capture follows the game window");
    } else {
        match (on, &source) {
            (false, _) => {
                tracing::info!(target: "scuffed_stat_tracker", "focus gate off (capture_only_on_screen = false): reads go on whatever window is focused");
            }
            (true, Some(source)) => {
                tracing::info!(target: "scuffed_stat_tracker", source = source.name(), "focus gate on: reads pause while another window is focused");
            }
            (true, None) => {
                tracing::info!(target: "scuffed_stat_tracker", "focus gate on, but no focus source for this desktop (no NIRI_SOCKET, not KDE Wayland, no DISPLAY): reads go on, status unreadable");
            }
        }
    }
    let guard = FocusGuard::new(on, source, Some(data_dir.to_path_buf()));
    stat_tracker::ocr_status::publish_focus_gate(data_dir, guard.status());
    let _ = GUARD.set(guard);
}

/// Undo what the gate set up outside the daemon (the KWin script).
pub(crate) async fn shutdown() {
    kwin::shutdown().await;
}

/// A live focus source for mouse capture. Independent of the screenshot
/// gate's fail-open verdict: mouse samples stay fail-closed. Reuses the
/// installed source when the gate already started one (KWin must not load
/// twice). Otherwise builds the same niri, KWin or X11 source the tracker
/// uses where it can read focus.
pub(crate) fn live_source_for_mouse(data_dir: &std::path::Path) -> Option<Arc<dyn FocusSource>> {
    if let Some(source) = GUARD.get().and_then(FocusGuard::live_source) {
        return Some(source);
    }
    source_kind(&DesktopEnv::from_env()).map(|kind| make_source(kind, data_dir))
}

/// True only when a good read says another window is focused. Unreadable,
/// off, unknown, or no gate fails open.
pub(crate) fn knows_other_window() -> bool {
    GUARD
        .get()
        .is_some_and(|guard| guard.status() == FocusGateStatus::NotFocused)
}

/// The daemon's focus check. With no gate set up (tests), reads go on.
pub(crate) async fn check(now: Instant) -> GateDecision {
    check_with(GUARD.get(), now).await
}

/// The game process started or stopped (`was` differs from `running`):
/// reset the gate's status, so the next game does not open on the last
/// one's state.
pub(crate) fn game_edge(was: bool, running: bool) {
    game_edge_with(GUARD.get(), was, running);
}

/// [`game_edge`] on a given gate.
pub(crate) fn game_edge_with(guard: Option<&FocusGuard>, was: bool, running: bool) {
    if was != running
        && let Some(guard) = guard
    {
        guard.reset();
        if running {
            guard.game_started();
        }
    }
}

/// [`check`] on a given gate, `None` meaning none is set up.
pub(crate) async fn check_with(guard: Option<&FocusGuard>, now: Instant) -> GateDecision {
    match guard {
        Some(guard) => guard.check(now).await,
        None => GateDecision::Read,
    }
}

/// The poll arm's focus step: check, then [`poll_pause`]. True when this
/// tick reads nothing. A screencast poll during the pre-game still reads.
/// A screenshot route pauses during the pre-game too, and logs the window.
/// `unfocused_logged` is the poll's edge for the pre-game read line, so it
/// is logged once per stretch. `unfocused_pregame` is set when this tick
/// reads while another window is focused during the pre-game.
pub(crate) async fn poll_skip(
    paused: &mut bool,
    st: &mut SessionState,
    now: Instant,
    pregame: bool,
    screencast: bool,
    unfocused_logged: &mut bool,
    unfocused_pregame: &mut bool,
) -> bool {
    poll_skip_with(
        GUARD.get(),
        paused,
        st,
        now,
        pregame,
        screencast,
        unfocused_logged,
        unfocused_pregame,
    )
    .await
}

/// What the poll does with one focus decision while `pregame` is on.
/// A pause becomes a read only on the screencast route. A screenshot route
/// keeps pausing. The screencast read still skips a screenshot fallback, so
/// no fallback screenshot is written.
pub(crate) fn pregame_poll_decision(
    decision: GateDecision,
    pregame: bool,
    screencast: bool,
) -> (GateDecision, bool) {
    if pregame && screencast && decision == GateDecision::Pause {
        (GateDecision::Read, true)
    } else {
        (decision, false)
    }
}

/// The pre-game classifier path. A screen share's pause becomes a read.
/// A window share's decision is already a read while another window is
/// focused (`raw_other`); that frame is classified too, not fully read.
pub(crate) fn reading_unfocused_pregame(
    pregame: bool,
    screencast: bool,
    decision: GateDecision,
    raw_other: bool,
) -> (GateDecision, bool) {
    let (decision, unfocused) = pregame_poll_decision(decision, pregame, screencast);
    let unfocused = unfocused || (pregame && screencast && raw_other);
    (decision, unfocused)
}

/// Whether the post-grab gate drops this frame before the pre-game classifier.
///
/// A live stream frame during the pre-game is not dropped. Dropping it would
/// reset the phase thumbnail and log a pause, then the next tick would log
/// a resume. A full-screen fallback still drops. Outside the pre-game,
/// `pauses` is the screen-share rule: a screen stream pauses, a window
/// stream does not.
pub(crate) fn drops_before_unfocused(pregame: bool, from_stream: bool, pauses: bool) -> bool {
    pauses && !(pregame && from_stream)
}

/// [`poll_skip`] on a given gate. `screencast` is the long-lived screen
/// stream. A screenshot route passes false and pauses as before.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn poll_skip_with(
    guard: Option<&FocusGuard>,
    paused: &mut bool,
    st: &mut SessionState,
    now: Instant,
    pregame: bool,
    screencast: bool,
    unfocused_logged: &mut bool,
    unfocused_pregame: &mut bool,
) -> bool {
    let decision = check_with(guard, now).await;
    let raw_other = guard.is_some_and(FocusGuard::raw_paused);
    let (decision, reading_unfocused) =
        reading_unfocused_pregame(pregame, screencast, decision, raw_other);
    *unfocused_pregame = reading_unfocused;
    if reading_unfocused {
        if !*unfocused_logged {
            let window = guard
                .map(FocusGuard::last_window)
                .unwrap_or_else(|| "unknown".to_string());
            tracing::info!(
                target: "scuffed_stat_tracker",
                window = %window,
                pregame = true,
                "focus gate: pre-game read while another window is focused"
            );
            *unfocused_logged = true;
        }
    } else {
        *unfocused_logged = false;
    }
    // Phase history stays. A dropped tick must leave the previous thumbnail
    // so the next pre-game screen can confirm. `poll_pause` clears it only
    // when this tick really pauses.
    poll_pause(paused, decision, st)
}

static TAB_STRETCH_LOGGED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// The Tab arm's and each Tab attempt's focus step: true when the press or
/// attempt is skipped (another window is focused). A read that says
/// Overwatch is focused starts a new stretch for [`tab_ignored_is_info`].
pub(crate) async fn tab_skip(now: Instant) -> bool {
    let pause = check(now).await == GateDecision::Pause;
    if !pause {
        TAB_STRETCH_LOGGED.store(false, std::sync::atomic::Ordering::Relaxed);
    }
    pause
}

/// A Tab press was skipped ([`tab_skip`]) while the game process was seen
/// running. When Overwatch was never seen in front, the app shows which
/// window was: it may be the game under an id the tracker does not know.
pub(crate) fn note_ignored_tab() {
    if let Some(id) = GUARD.get().and_then(FocusGuard::note_ignored_tab) {
        stat_tracker::capture::set_unknown_window(Some(&id));
    }
}

/// Whether a skipped Tab is an info line: every press during the pre-game,
/// and the first press of a stretch outside it. Later presses are debug.
pub(crate) fn tab_ignored_is_info() -> bool {
    tab_ignored_is_info_with(in_pregame(), &TAB_STRETCH_LOGGED)
}

/// [`tab_ignored_is_info`] on a given pre-game flag and stretch bit, so a
/// test does not share the process-wide ones.
pub(crate) fn tab_ignored_is_info_with(
    pregame: bool,
    logged: &std::sync::atomic::AtomicBool,
) -> bool {
    pregame || !logged.swap(true, std::sync::atomic::Ordering::Relaxed)
}

/// After the grab. True when this frame should be dropped before the
/// pre-game classifier. A live stream frame during the pre-game returns
/// false without publishing a pause, so the thumbnail stays and the pause
/// log does not flap. A full-screen fallback still drops.
pub(crate) fn skip_fallback(from_stream: bool) -> bool {
    skip_fallback_with(GUARD.get(), in_pregame(), from_stream)
}

/// [`skip_fallback`] on a given gate and pre-game flag, so a test can pass
/// both without the process-wide ones.
pub(crate) fn skip_fallback_with(
    guard: Option<&FocusGuard>,
    pregame: bool,
    from_stream: bool,
) -> bool {
    // Asking the gate publishes a pause. A stream frame we will classify
    // must not do that, and must not reset the phase thumbnail.
    let pauses = if pregame && from_stream {
        false
    } else {
        match guard {
            Some(guard) => {
                guard.pauses_non_stream(from_stream, stat_tracker::capture::window_capture_on())
            }
            None => false,
        }
    };
    drops_before_unfocused(pregame, from_stream, pauses)
}

/// The poll arm's pause, given the focus `decision` for this tick. True
/// when the tick reads nothing. `paused` is the poll's own edge: on the
/// edge into a pause the frame stability history is dropped, so frames on
/// either side of an alt-tab never count as consecutive. Nothing else in
/// the session is touched: no game, timer, wake, streak or held state.
pub(crate) fn poll_pause(paused: &mut bool, decision: GateDecision, st: &mut SessionState) -> bool {
    match decision {
        GateDecision::Read => {
            if *paused {
                tracing::info!(target: "scuffed_stat_tracker", pregame = in_pregame(), "focus gate: poll resumed");
            }
            *paused = false;
            false
        }
        GateDecision::Pause => {
            if !*paused {
                tracing::info!(target: "scuffed_stat_tracker", pregame = in_pregame(), "focus gate: poll paused, another window is focused");
                st.ocr_stability.reset();
                *paused = true;
            }
            true
        }
    }
}
