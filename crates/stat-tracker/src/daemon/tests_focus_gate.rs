//! Tests for the focus gate (`focus/mod.rs`): matching, fail open, the
//! unreadable warn rate limit, the opt-out, the status in the status file
//! and the source order. Fake sources only: no compositor, X server or
//! DBus.

use super::focus::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// A source that gives `read` and counts how often it was asked.
pub(crate) struct FakeSource {
    pub(crate) read: std::sync::Mutex<FocusRead>,
    pub(crate) reads: AtomicUsize,
}

impl FakeSource {
    pub(crate) fn new(read: FocusRead) -> Arc<Self> {
        Arc::new(Self {
            read: std::sync::Mutex::new(read),
            reads: AtomicUsize::new(0),
        })
    }

    pub(crate) fn set(&self, read: FocusRead) {
        *self.read.lock().unwrap() = read;
    }
}

impl FocusSource for FakeSource {
    fn name(&self) -> &'static str {
        "fake"
    }

    fn read(&self) -> FocusRead {
        self.reads.fetch_add(1, Ordering::SeqCst);
        self.read.lock().unwrap().clone()
    }
}

pub(crate) fn window(id: &str) -> FocusRead {
    FocusRead::Window(vec![id.to_string()])
}

fn unreadable() -> FocusRead {
    FocusRead::Unreadable("fake: cannot tell".into())
}

#[test]
fn only_the_exact_overwatch_ids_match_ignoring_case() {
    for id in [
        "overwatch.exe",
        "Overwatch.exe",
        "OVERWATCH.EXE",
        "steam_app_2357570",
        "STEAM_APP_2357570",
    ] {
        assert!(matches_overwatch(id), "{id}");
    }
    for id in [
        "steam_app_123",
        "steam_app_23575701",
        "steam_app_",
        "steam_app_235757",
        "overwatch",
        "battle.net.exe",
        "xoverwatch.exe",
        "overwatch.exe ",
        // Other games show these too: only `game_window_ids` adds them.
        "steam_app_0",
        "umu-run",
        "",
    ] {
        assert!(!matches_overwatch(id), "{id}");
    }
    assert_eq!(
        stat_tracker::game_window::OVERWATCH_WINDOW_IDS,
        ["overwatch.exe", "steam_app_2357570"]
    );
}

#[test]
fn overwatch_reads_another_window_pauses_unreadable_reads_on() {
    let now = Instant::now();
    let mut gate = FocusGate::new(true);
    assert_eq!(gate.status(), FocusGateStatus::Unknown);
    let a = gate.apply(&window("Overwatch.exe"), now);
    assert_eq!(
        (a.status, a.decision),
        (FocusGateStatus::Focused, GateDecision::Read)
    );
    // Any of the ids may name it (instance or class).
    let both = FocusRead::Window(vec!["steam".into(), "steam_app_2357570".into()]);
    assert_eq!(gate.apply(&both, now).decision, GateDecision::Read);
    let a = gate.apply(&window("firefox"), now);
    assert_eq!(
        (a.status, a.decision),
        (FocusGateStatus::NotFocused, GateDecision::Pause)
    );
    let a = gate.apply(&FocusRead::Window(Vec::new()), now);
    assert_eq!(a.decision, GateDecision::Pause, "a window with no id");
    let a = gate.apply(&FocusRead::NoWindow, now);
    assert_eq!(
        (a.status, a.decision),
        (FocusGateStatus::NotFocused, GateDecision::Pause)
    );
    // Fail open: unreadable is a warning, not a pause.
    let a = gate.apply(&unreadable(), now);
    assert_eq!(
        (a.status, a.decision),
        (FocusGateStatus::Unreadable, GateDecision::Read)
    );
}

#[test]
fn unreadable_warns_on_entry_then_at_most_every_five_minutes() {
    let t0 = Instant::now();
    let at = |secs: u64| t0 + Duration::from_secs(secs);
    let mut gate = FocusGate::new(true);
    assert!(gate.apply(&unreadable(), at(0)).warn, "entering unreadable");
    for secs in [1, 2, 3, 60, 299] {
        assert!(!gate.apply(&unreadable(), at(secs)).warn, "{secs} s");
    }
    assert_eq!(UNREADABLE_WARN_EVERY, Duration::from_secs(300));
    assert!(gate.apply(&unreadable(), at(300)).warn, "five minutes on");
    assert!(!gate.apply(&unreadable(), at(301)).warn);
    // A good read resets: the next entry warns at once.
    assert!(!gate.apply(&window("overwatch.exe"), at(302)).warn);
    assert!(gate.apply(&unreadable(), at(303)).warn, "a new entry");
    assert!(!gate.apply(&unreadable(), at(304)).warn);
    // Not focused is a good read too.
    assert!(!gate.apply(&FocusRead::NoWindow, at(305)).warn);
    assert!(gate.apply(&unreadable(), at(306)).warn);
}

#[tokio::test]
async fn the_guard_fails_open_on_an_unreadable_source_and_no_source() {
    let source = FakeSource::new(unreadable());
    let guard = FocusGuard::new(true, Some(source.clone()), None);
    assert_eq!(guard.check(Instant::now()).await, GateDecision::Read);
    assert_eq!(guard.status(), FocusGateStatus::Unreadable);
    source.set(window("steam_app_2357570"));
    assert_eq!(guard.check(Instant::now()).await, GateDecision::Read);
    assert_eq!(guard.status(), FocusGateStatus::Focused);
    source.set(window("org.kde.konsole"));
    assert_eq!(guard.check(Instant::now()).await, GateDecision::Pause);
    assert_eq!(guard.status(), FocusGateStatus::NotFocused);
    assert_eq!(source.reads.load(Ordering::SeqCst), 3);
    // No source for this desktop: reads go on, status unreadable.
    let guard = FocusGuard::new(true, None, None);
    assert_eq!(guard.check(Instant::now()).await, GateDecision::Read);
    assert_eq!(guard.status(), FocusGateStatus::Unreadable);
}

/// A source that never answers in time.
struct SlowSource;

impl FocusSource for SlowSource {
    fn name(&self) -> &'static str {
        "slow"
    }

    fn read(&self) -> FocusRead {
        std::thread::sleep(FOCUS_READ_TIMEOUT * 4);
        window("firefox")
    }
}

#[tokio::test]
async fn a_read_that_times_out_is_unreadable_and_reads_go_on() {
    let guard = FocusGuard::new(true, Some(Arc::new(SlowSource)), None);
    assert_eq!(guard.check(Instant::now()).await, GateDecision::Read);
    assert_eq!(guard.status(), FocusGateStatus::Unreadable);
    // The hung read still runs: the next check starts no second one.
    assert_eq!(guard.check(Instant::now()).await, GateDecision::Read);
    assert_eq!(guard.status(), FocusGateStatus::Unreadable);
}

#[tokio::test]
async fn the_opt_out_never_reads_the_source() {
    let source = FakeSource::new(window("firefox"));
    let guard = FocusGuard::new(false, Some(source.clone()), None);
    for _ in 0..5 {
        assert_eq!(guard.check(Instant::now()).await, GateDecision::Read);
    }
    assert_eq!(source.reads.load(Ordering::SeqCst), 0, "not even polled");
    assert_eq!(guard.status(), FocusGateStatus::Off);
}

#[tokio::test]
async fn the_status_file_gets_the_gate_on_change() {
    let dir = tempfile::tempdir().unwrap();
    let source = FakeSource::new(window("overwatch.exe"));
    let guard = FocusGuard::new(true, Some(source.clone()), Some(dir.path().to_path_buf()));
    guard.check(Instant::now()).await;
    let status = stat_tracker::ocr_status::read_status(dir.path()).unwrap();
    assert_eq!(status.focus_gate, FocusGateStatus::Focused);
    source.set(FocusRead::NoWindow);
    guard.check(Instant::now()).await;
    let status = stat_tracker::ocr_status::read_status(dir.path()).unwrap();
    assert_eq!(status.focus_gate, FocusGateStatus::NotFocused);
}

#[tokio::test]
async fn a_game_start_or_close_clears_the_last_games_status() {
    let dir = tempfile::tempdir().unwrap();
    let source = FakeSource::new(window("firefox"));
    let guard = FocusGuard::new(true, Some(source.clone()), Some(dir.path().to_path_buf()));
    let on_disk = || {
        stat_tracker::ocr_status::read_status(dir.path())
            .unwrap()
            .focus_gate
    };
    guard.check(Instant::now()).await;
    assert_eq!(on_disk(), FocusGateStatus::NotFocused);
    // No edge: the status stays.
    game_edge_with(Some(&guard), true, true);
    game_edge_with(Some(&guard), false, false);
    assert_eq!(on_disk(), FocusGateStatus::NotFocused);
    // The game closes: neither the gate nor the file keeps the old state.
    game_edge_with(Some(&guard), true, false);
    assert_eq!(guard.status(), FocusGateStatus::Unknown);
    assert_eq!(on_disk(), FocusGateStatus::Unknown);
    // The next game's first read lands in the file again, even when it
    // says what the last game ended on.
    guard.check(Instant::now()).await;
    assert_eq!(on_disk(), FocusGateStatus::NotFocused);
    // A game start clears it too.
    game_edge_with(Some(&guard), false, true);
    assert_eq!(on_disk(), FocusGateStatus::Unknown);
    // No gate set up (tests): nothing to reset.
    game_edge_with(None, true, false);
}

#[tokio::test]
async fn a_reset_keeps_the_opt_out_off() {
    let dir = tempfile::tempdir().unwrap();
    let guard = FocusGuard::new(false, None, Some(dir.path().to_path_buf()));
    guard.reset();
    assert_eq!(guard.status(), FocusGateStatus::Off);
}

#[test]
fn the_status_names_read_across_versions() {
    use stat_tracker::ocr_status::Status;
    for (gate, name) in [
        (FocusGateStatus::Off, "off"),
        (FocusGateStatus::Focused, "focused"),
        (FocusGateStatus::NotFocused, "not_focused"),
        (FocusGateStatus::Unreadable, "unreadable"),
        (FocusGateStatus::Unknown, "unknown"),
    ] {
        let status = Status {
            focus_gate: gate,
            ..Status::default()
        };
        let json = serde_json::to_value(&status).unwrap();
        assert_eq!(json["focus_gate"], name);
        let back: Status = serde_json::from_value(json).unwrap();
        assert_eq!(back.focus_gate, gate);
    }
    // A name from a newer daemon reads as unknown; the file still loads.
    let newer: Status = serde_json::from_str(r#"{"pid":7,"focus_gate":"dimmed"}"#).unwrap();
    assert_eq!((newer.pid, newer.focus_gate), (7, FocusGateStatus::Unknown));
    // A file from before the field loads too.
    let older: Status = serde_json::from_str(r#"{"pid":7}"#).unwrap();
    assert_eq!(older.focus_gate, FocusGateStatus::Unknown);
}

/// The environment as `vars` gives it, through [`DesktopEnv::from_vars`].
fn env_of(vars: &[(&str, &str)]) -> DesktopEnv {
    let vars: Vec<(String, String)> = vars
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    DesktopEnv::from_vars(|key| vars.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone()))
}

const NIRI: (&str, &str) = ("NIRI_SOCKET", "/run/user/1000/niri.sock");
const WAYLAND: (&str, &str) = ("WAYLAND_DISPLAY", "wayland-1");
const DISPLAY: (&str, &str) = ("DISPLAY", ":0");

#[test]
fn sources_go_niri_then_kwin_on_kde_wayland_then_x11() {
    let niri = SourceKind::Niri("/run/user/1000/niri.sock".into());
    let kind = |vars: &[(&str, &str)]| source_kind(&env_of(vars));
    assert_eq!(kind(&[NIRI, WAYLAND, DISPLAY]), Some(niri.clone()));
    assert_eq!(
        kind(&[NIRI, WAYLAND, DISPLAY, ("XDG_CURRENT_DESKTOP", "KDE")]),
        Some(niri),
        "niri first"
    );
    // Another Wayland desktop with XWayland: the X11 source, Wayland rules.
    assert_eq!(
        kind(&[WAYLAND, DISPLAY, ("XDG_CURRENT_DESKTOP", "GNOME")]),
        Some(SourceKind::X11 { wayland: true })
    );
    assert_eq!(kind(&[WAYLAND]), None);
    assert_eq!(kind(&[]), None);
    // Empty values are unset.
    assert_eq!(kind(&[("NIRI_SOCKET", ""), ("DISPLAY", " ")]), None);
}

/// Environment variables for a table row.
type Vars = &'static [(&'static str, &'static str)];

#[test]
fn kde_sessions_pick_the_kwin_script_only_on_wayland() {
    let kwin = Some(SourceKind::Kwin);
    let x11_trusted = Some(SourceKind::X11 { wayland: false });
    let table: [(Vars, Option<SourceKind>); 7] = [
        (
            &[("XDG_CURRENT_DESKTOP", "KDE"), WAYLAND, DISPLAY],
            kwin.clone(),
        ),
        (&[("XDG_CURRENT_DESKTOP", "KDE"), WAYLAND], kwin.clone()),
        (
            &[
                ("XDG_CURRENT_DESKTOP", "KDE"),
                ("XDG_SESSION_TYPE", "wayland"),
                DISPLAY,
            ],
            kwin.clone(),
        ),
        (&[("XDG_CURRENT_DESKTOP", "ubuntu:kde"), WAYLAND], kwin),
        (
            &[
                ("XDG_CURRENT_DESKTOP", "KDE"),
                ("XDG_SESSION_TYPE", "x11"),
                DISPLAY,
            ],
            x11_trusted.clone(),
        ),
        (&[("XDG_CURRENT_DESKTOP", "KDE"), DISPLAY], x11_trusted),
        (&[("XDG_CURRENT_DESKTOP", "KDE")], None),
    ];
    for (vars, want) in table {
        assert_eq!(source_kind(&env_of(vars)), want, "{vars:?}");
    }
    assert!(desktop_is_kde("KDE"));
    assert!(desktop_is_kde("kde"));
    assert!(desktop_is_kde("ubuntu:KDE"));
    assert!(!desktop_is_kde("GNOME"));
    assert!(!desktop_is_kde("niri"));
    assert!(!desktop_is_kde(""));
    assert!(!desktop_is_kde("KDEx"));
}

#[test]
fn x11_says_not_focused_only_on_a_positively_x11_session() {
    // DISPLAY set and no WAYLAND_DISPLAY, but the session says Wayland:
    // the X11 source runs under the Wayland rules, never not focused.
    let env = env_of(&[DISPLAY, ("XDG_SESSION_TYPE", "wayland")]);
    assert!(env.wayland && !env.x11_session);
    assert_eq!(source_kind(&env), Some(SourceKind::X11 { wayland: true }));
    // Positively X11: the session says so, or there is no Wayland signal.
    for vars in [
        &[DISPLAY, ("XDG_SESSION_TYPE", "x11")][..],
        &[DISPLAY, ("XDG_SESSION_TYPE", "X11")][..],
        &[DISPLAY][..],
    ] {
        let env = env_of(vars);
        assert!(env.x11_session, "{vars:?}");
        assert_eq!(source_kind(&env), Some(SourceKind::X11 { wayland: false }));
    }
    // Anything else is not positively X11.
    for vars in [
        &[DISPLAY, ("XDG_SESSION_TYPE", "tty")][..],
        &[DISPLAY, ("XDG_SESSION_TYPE", "x11"), WAYLAND][..],
        &[DISPLAY, WAYLAND][..],
    ] {
        let env = env_of(vars);
        assert!(!env.x11_session, "{vars:?}");
        assert_eq!(source_kind(&env), Some(SourceKind::X11 { wayland: true }));
    }
}

#[tokio::test]
async fn a_window_share_keeps_reading_when_another_window_is_focused() {
    let dir = tempfile::tempdir().unwrap();
    let source = FakeSource::new(window("Alacritty"));
    let guard = FocusGuard::new(true, Some(source), Some(dir.path().to_path_buf()));
    let now = Instant::now();
    let first = guard.check_for(now, true).await;
    assert_eq!(first, GateDecision::Read, "reads continue");
    assert_ne!(guard.status(), FocusGateStatus::NotFocused);
    // A monitor fallback pauses. Coming back to the window share clears it,
    // including the snapshot the app reads.
    let paused = guard.check_for(now, false).await;
    assert_eq!(paused, GateDecision::Pause);
    let decision = guard.check_for(now, true).await;
    assert_eq!(decision, GateDecision::Read, "reads continue again");
    assert_ne!(guard.status(), FocusGateStatus::NotFocused);
    let on_disk = stat_tracker::ocr_status::read_status(dir.path()).unwrap();
    assert_ne!(
        on_disk.focus_gate,
        FocusGateStatus::NotFocused,
        "no pause warning in the snapshot"
    );
    let mut paused = false;
    let mut st = crate::main_tests::session(None, now);
    assert!(!poll_pause(&mut paused, decision, &mut st));
    assert!(!paused);
}

#[tokio::test]
async fn the_first_fallback_frame_is_gated_like_a_screen_share() {
    let guard = FocusGuard::new(true, Some(FakeSource::new(window("Alacritty"))), None);
    // Before the grab the window exception says read. The notice is not set.
    assert_eq!(
        guard.check_for(Instant::now(), true).await,
        GateDecision::Read
    );
    assert_ne!(guard.status(), FocusGateStatus::NotFocused);
    // The grab then returns a screenshot. That frame pauses.
    assert!(guard.pauses_non_stream(false, true));
    assert_eq!(guard.status(), FocusGateStatus::NotFocused);
    // A frame from the window stream still reads.
    assert!(!guard.pauses_non_stream(true, true));
    let screen = FocusGuard::new(true, Some(FakeSource::new(window("Alacritty"))), None);
    assert_eq!(
        screen.check_for(Instant::now(), false).await,
        GateDecision::Pause
    );
    assert!(screen.pauses_non_stream(false, false));
    assert!(
        screen.pauses_non_stream(true, false),
        "a screen stream pauses"
    );
}

#[test]
fn the_fallback_is_regated_after_the_grab() {
    let poll = include_str!("event_loop.rs");
    let grab_at = poll.find("capture::poll_grab(").expect("poll grab");
    let again = poll[grab_at..]
        .find("skip_fallback(captured.stream.is_some())")
        .expect("re-gate after the grab");
    assert!(again > 0);
    // The post-grab skip notes the pause for the pre-game dump before it
    // moves on (#1040 nit 49).
    let skip = &poll[grab_at + again..];
    let next = skip.find("continue;").expect("the skip moves on");
    assert!(
        skip[..next].contains("note_focus_pause_of(pregame_dump.as_mut()"),
        "a post-grab skip notes the focus pause"
    );
    let tab = include_str!("tab/grab.rs");
    let attempt = tab.find("grab_tab_attempt(backend").expect("tab grab");
    assert!(
        tab[attempt..].contains("skip_fallback(captured.stream.is_some())"),
        "a tab fallback is gated after the grab"
    );
}

/// The startup `capture outputs` line names the share dialog only while the
/// stream route is on (#1040 nit 41). At startup that is the route flag, not
/// an open stream: see `selected_output_log` in capture/stream/window.rs.
#[test]
fn the_startup_output_line_takes_the_stream_route_flag() {
    let lifecycle: String = include_str!("lifecycle.rs").split_whitespace().collect();
    assert!(lifecycle.contains(
        "capture::selected_output_log(config.capture_mode,capture::stream_route_active(),"
    ));
}

/// The post-grab gate takes the real pre-game flag (#1054). Another window
/// is focused and the window-share exception said read before the grab.
/// During the pre-game a stream frame is kept and no pause is published.
/// With the flag false the same frame follows the share rule, so a
/// hardcoded `pregame = false` fails here.
#[tokio::test]
async fn the_post_grab_gate_takes_the_real_pregame_flag() {
    let guard = FocusGuard::new(true, Some(FakeSource::new(window("Alacritty"))), None);
    assert_eq!(
        guard.check_for(Instant::now(), true).await,
        GateDecision::Read
    );
    assert!(
        guard.raw_paused(),
        "another window is focused before the grab"
    );
    assert!(
        !skip_fallback_with(Some(&guard), true, true),
        "a pre-game stream frame reaches the classifier"
    );
    assert_ne!(
        guard.status(),
        FocusGateStatus::NotFocused,
        "a pre-game stream frame publishes no pause"
    );
    let window_mode = stat_tracker::capture::window_capture_on();
    assert_eq!(
        skip_fallback_with(Some(&guard), false, true),
        !window_mode,
        "outside the pre-game a screen stream drops and a window stream reads"
    );
    assert!(
        skip_fallback_with(Some(&guard), true, false),
        "a pre-game fallback frame still drops"
    );
    assert_eq!(guard.status(), FocusGateStatus::NotFocused);
    assert!(
        !skip_fallback_with(None, true, false),
        "no gate set up drops nothing"
    );

    // The daemon's entry passes the process-wide pre-game flag, not a constant.
    let entry: String = crate::main_tests::source_text::fn_source("skip_fallback")
        .split_whitespace()
        .collect();
    assert!(
        entry.contains("skip_fallback_with(GUARD.get(),in_pregame(),from_stream)"),
        "skip_fallback must pass the real pre-game flag: {entry}"
    );
}

#[tokio::test]
async fn a_screen_share_still_pauses_when_another_window_is_focused() {
    let dir = tempfile::tempdir().unwrap();
    let source = FakeSource::new(window("Alacritty"));
    let guard = FocusGuard::new(true, Some(source), Some(dir.path().to_path_buf()));
    let decision = guard.check_for(Instant::now(), false).await;
    assert_eq!(decision, GateDecision::Pause);
    assert_eq!(guard.status(), FocusGateStatus::NotFocused);
    let on_disk = stat_tracker::ocr_status::read_status(dir.path()).unwrap();
    assert_eq!(on_disk.focus_gate, FocusGateStatus::NotFocused);
}
