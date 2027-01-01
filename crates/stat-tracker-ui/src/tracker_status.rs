//! What the tracker is doing, as the window shows it.
//!
//! One [`HeaderStatus`] feeds the dot and words in the 0.6 top bar, and
//! the Tracker service row in Settings uses the same long words. The
//! classic (0.5) header keeps its own text ("Last game HH:MM"), its 0.5 dot rules
//! ([`classify_classic_status`]: a capture the app runs is mint, a failed
//! one red) and its 0.5 dot colours ([`classic_status_color`]).

use chrono::{DateTime, Datelike, Local, TimeZone, Utc};
use iced::Color;

use stat_tracker::ocr_status::FocusGateStatus;

use crate::app::TrackerApp;
use crate::daemon::DaemonVerb;
use crate::model::Game;
use crate::theme;

/// What the tracker is doing, for the top bar and the classic header dot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeaderStatus {
    /// The tracker runs and Overwatch is open (menus included). The focus
    /// gate says Overwatch is in front, or has not said yet.
    Capturing,
    /// Capturing with the focus gate off in Settings.
    CapturingAnyWindow,
    /// Capturing, but another window is in front: reads pause.
    Paused,
    /// Capturing, and the tracker cannot tell which window is in front:
    /// reads go on. The only state that opens Settings.
    FocusUnknown,
    /// The tracker runs and waits for Overwatch, or this is the demo.
    Waiting,
    /// The tracker may be running, but `live_snapshot.json` did not parse.
    CantReadGames,
    /// The tracker service is not running.
    Down,
    /// The website answered 401 for the sync token.
    TokenRejected,
    /// A Start runs and has not answered yet ([`crate::status_pill`]).
    Starting,
    /// A Restart runs and has not answered yet.
    Restarting,
    /// A Stop runs and has not answered yet (it can take up to 90 s).
    Stopping,
    /// The last Start or Restart failed. It stays until the next verb, or
    /// until the tracker came up and stayed up.
    StartFailed,
}

/// Every status, for tests that walk all of them.
pub const ALL: [HeaderStatus; 12] = [
    HeaderStatus::Capturing,
    HeaderStatus::CapturingAnyWindow,
    HeaderStatus::Paused,
    HeaderStatus::FocusUnknown,
    HeaderStatus::Waiting,
    HeaderStatus::CantReadGames,
    HeaderStatus::Down,
    HeaderStatus::TokenRejected,
    HeaderStatus::Starting,
    HeaderStatus::Restarting,
    HeaderStatus::Stopping,
    HeaderStatus::StartFailed,
];

#[derive(Debug, Clone, Copy)]
pub struct HeaderStatusInput {
    pub demo: bool,
    pub daemon_running: bool,
    pub game_running: bool,
    pub sync_token_rejected: bool,
    /// The focus gate as the bar shows it (debounced,
    /// [`crate::focus_status::FocusDisplay`]). Read only while Capturing.
    pub focus: FocusGateStatus,
    /// The verb the app runs now ([`crate::status_pill`]).
    pub busy: Option<DaemonVerb>,
    /// The last Start or Restart failed ([`crate::status_pill`]).
    pub start_failed: bool,
}

/// A failed test capture (Capture now, Check the picture) is not part of
/// this: its error shows under Check the picture, and the tracker still
/// runs. A capture the GUI runs itself is not a game either.
pub fn classify_header_status(input: HeaderStatusInput) -> HeaderStatus {
    // The demo runs no verb and always shows Ready.
    if !input.demo {
        match input.busy {
            Some(DaemonVerb::Start) => return HeaderStatus::Starting,
            Some(DaemonVerb::Restart) => return HeaderStatus::Restarting,
            Some(DaemonVerb::Stop) => return HeaderStatus::Stopping,
            None if input.start_failed => return HeaderStatus::StartFailed,
            None => {}
        }
    }
    if input.sync_token_rejected {
        return HeaderStatus::TokenRejected;
    }
    if input.demo {
        return HeaderStatus::Waiting;
    }
    match (input.daemon_running, input.game_running) {
        (false, _) => HeaderStatus::Down,
        (true, true) => match input.focus {
            FocusGateStatus::Off => HeaderStatus::CapturingAnyWindow,
            FocusGateStatus::NotFocused => HeaderStatus::Paused,
            FocusGateStatus::Unreadable => HeaderStatus::FocusUnknown,
            FocusGateStatus::Focused | FocusGateStatus::Unknown => HeaderStatus::Capturing,
        },
        (true, false) => HeaderStatus::Waiting,
    }
}

/// Whether the long and medium words end in the last game's time. The
/// pause, the unreadable pill, a verb in flight and a failed start drop it.
pub fn shows_time(status: HeaderStatus) -> bool {
    !matches!(
        status,
        HeaderStatus::Paused
            | HeaderStatus::FocusUnknown
            | HeaderStatus::StartFailed
            | HeaderStatus::CantReadGames
    ) && !is_busy(status)
}

/// Starting, Restarting or Stopping: the pill has no menu then.
pub fn is_busy(status: HeaderStatus) -> bool {
    matches!(
        status,
        HeaderStatus::Starting | HeaderStatus::Restarting | HeaderStatus::Stopping
    )
}

/// The detail line (tooltip) for a status, if it has one.
pub fn detail(status: HeaderStatus) -> Option<&'static str> {
    match status {
        HeaderStatus::CapturingAnyWindow => Some(crate::focus_status::OFF_DETAIL),
        HeaderStatus::Paused => Some(crate::focus_status::PAUSED_DETAIL),
        HeaderStatus::FocusUnknown => Some(crate::focus_status::UNREADABLE_DETAIL),
        _ => None,
    }
}

/// Dot colour in the 0.6 top bar (the status pill).
pub fn header_status_color(status: HeaderStatus) -> Color {
    match status {
        // Running is green, whether Overwatch is open or the tracker waits
        // for it. The words say which.
        HeaderStatus::Capturing | HeaderStatus::CapturingAnyWindow | HeaderStatus::Waiting => {
            theme::OK
        }
        HeaderStatus::CantReadGames => theme::WARN,
        // The pause is neutral: drawn as a grey ring, no warning.
        HeaderStatus::Paused => theme::TEXT_3,
        // Amber is kept for real warnings and the unsure focus only.
        HeaderStatus::TokenRejected | HeaderStatus::FocusUnknown => theme::WARN,
        // A verb in flight: a static amber dot, never Ready's green. The
        // app has no reduced-motion source, so it never pulses.
        HeaderStatus::Starting | HeaderStatus::Restarting | HeaderStatus::Stopping => theme::WARN,
        HeaderStatus::Down | HeaderStatus::StartFailed => theme::DANGER,
    }
}

/// Dot colour in the classic (0.5) header, unchanged from 0.5: mint while
/// a game is open or Capture now runs, amber while idle, red when stopped
/// or after a failed capture ([`classify_classic_status`]).
pub fn classic_status_color(status: HeaderStatus) -> Color {
    match status {
        HeaderStatus::Capturing
        | HeaderStatus::CapturingAnyWindow
        | HeaderStatus::Paused
        | HeaderStatus::FocusUnknown => theme::OK,
        HeaderStatus::Waiting
        | HeaderStatus::CantReadGames
        | HeaderStatus::TokenRejected
        | HeaderStatus::Starting
        | HeaderStatus::Restarting
        | HeaderStatus::Stopping => theme::WARN,
        HeaderStatus::Down | HeaderStatus::StartFailed => theme::DANGER,
    }
}

/// Top bar words on a narrow window: a short label, never a bare time.
pub fn short_label(status: HeaderStatus) -> &'static str {
    match status {
        HeaderStatus::Capturing | HeaderStatus::CapturingAnyWindow => "In game",
        HeaderStatus::Paused => crate::focus_status::PAUSED_SHORT,
        HeaderStatus::FocusUnknown => crate::focus_status::UNREADABLE_SHORT,
        HeaderStatus::Waiting => "Ready",
        HeaderStatus::CantReadGames => "Can't read games",
        HeaderStatus::Down => "Stopped",
        HeaderStatus::TokenRejected => "Token rejected",
        HeaderStatus::StartFailed => "Couldn't start",
        busy => busy_label(busy),
    }
}

/// The words while a verb runs, the same at every width.
fn busy_label(status: HeaderStatus) -> &'static str {
    match status {
        HeaderStatus::Starting => "Starting...",
        HeaderStatus::Restarting => "Restarting...",
        _ => "Stopping...",
    }
}

/// Top bar words on a wide window, before "· last game".
pub fn long_label(status: HeaderStatus) -> &'static str {
    match status {
        HeaderStatus::Capturing => "Watching Overwatch",
        HeaderStatus::CapturingAnyWindow => crate::focus_status::OFF_LONG,
        HeaderStatus::Paused => crate::focus_status::PAUSED_LONG,
        HeaderStatus::FocusUnknown => crate::focus_status::UNREADABLE_LONG,
        HeaderStatus::Waiting => "Tracker ready",
        HeaderStatus::CantReadGames => "Can't read games",
        HeaderStatus::Down => "Tracker stopped",
        HeaderStatus::TokenRejected => "Website token rejected",
        HeaderStatus::StartFailed => "Couldn't start the tracker",
        busy => busy_label(busy),
    }
}

/// What the classic header dot reads besides [`HeaderStatusInput`].
#[derive(Debug, Clone, Copy)]
pub struct ClassicStatusInput {
    pub shared: HeaderStatusInput,
    /// Capture now runs.
    pub capturing: bool,
    /// The last test capture failed.
    pub capture_error: bool,
}

/// The classic header dot, with the 0.5 rules: a rejected token first,
/// then a failed test capture or a stopped tracker is Down, then a capture
/// the app runs or a game open is Capturing.
pub fn classify_classic_status(input: ClassicStatusInput) -> HeaderStatus {
    let shared = input.shared;
    if shared.sync_token_rejected {
        return HeaderStatus::TokenRejected;
    }
    if input.capture_error || (!shared.demo && !shared.daemon_running) {
        return HeaderStatus::Down;
    }
    let live = input.capturing || (!shared.demo && shared.daemon_running && shared.game_running);
    if live {
        HeaderStatus::Capturing
    } else {
        HeaderStatus::Waiting
    }
}

pub(crate) fn classic_status_for(app: &TrackerApp) -> HeaderStatus {
    classify_classic_status(ClassicStatusInput {
        shared: header_input(app),
        capturing: app.capturing,
        capture_error: app.preview_error.is_some(),
    })
}

fn header_input(app: &TrackerApp) -> HeaderStatusInput {
    HeaderStatusInput {
        demo: app.fixture.is_some(),
        daemon_running: app.daemon.running(),
        game_running: app.game_running,
        sync_token_rejected: sync_token_rejected(app),
        focus: app.page_state.focus.shown(),
        busy: app.pill.in_flight,
        start_failed: app.pill.failure.is_some(),
    }
}

pub(crate) fn header_status_for(app: &TrackerApp) -> HeaderStatus {
    let status = classify_header_status(header_input(app));
    // "Tracker ready" is the green idle pill. An unreadable list is not idle.
    if app.games_list_unreadable() && status == HeaderStatus::Waiting {
        HeaderStatus::CantReadGames
    } else {
        status
    }
}

/// Site sync is set up in `config`: a URL and a token, neither blank.
pub fn sync_on_for(config: &stat_tracker::config::Config) -> bool {
    config
        .sync
        .as_ref()
        .is_some_and(|s| !s.server_url.trim().is_empty() && !s.token.trim().is_empty())
}

/// The website answered 401 for the saved token. The top bar and
/// the Website account card read this. It is the value [`TrackerApp::refresh_token_rejected`] last read, so a frame does
/// not read `auth_pause.json`.
pub(crate) fn sync_token_rejected(app: &TrackerApp) -> bool {
    app.page_state.token_rejected
}

/// Read `auth_pause.json` for the saved pair.
fn read_token_rejected(app: &TrackerApp) -> bool {
    app.saved_config.sync.as_ref().is_some_and(|sync| {
        stat_tracker::sync::auth_pause_matches(&app.data_dir, &sync.server_url, &sync.token)
    })
}

/// Why the website refuses uploads for now (403), in the health line's
/// words. The token is fine then, so [`sync_token_rejected`] is false.
fn read_uploads_refused(app: &TrackerApp) -> Option<String> {
    use stat_tracker::sync::{AuthPauseReason, auth_pause_reason, auth_pause_status};
    let sync = app.saved_config.sync.as_ref()?;
    let (url, token) = (sync.server_url.as_str(), sync.token.as_str());
    (auth_pause_reason(&app.data_dir, url, token) == Some(AuthPauseReason::Forbidden))
        .then(|| auth_pause_status(&app.data_dir, url, token))?
}

impl TrackerApp {
    /// Re-read whether the website refused the saved token or the uploads:
    /// at start, once a tick and whenever the health line is rebuilt. The
    /// health line follows a refusal that came or went since.
    pub(crate) fn refresh_token_rejected(&mut self) {
        self.page_state.token_rejected = read_token_rejected(self);
        let refused = read_uploads_refused(self);
        if refused != self.page_state.uploads_refused {
            self.page_state.uploads_refused = refused;
            self.health_status = self.health_now();
        }
    }

    /// Rebuild the health line and the token state after something they
    /// read changed.
    pub(crate) fn refresh_health(&mut self) {
        self.health_status = self.health_now();
        self.refresh_token_rejected();
    }
}

/// When the newest game was played, for the top bar and the Settings
/// strip: "00:40" today, "Oct 18, 23:14" on an earlier day, with the year
/// when it is not this year. `now` is the app clock.
pub fn last_game_when(games: &[Game], now: DateTime<Utc>) -> Option<String> {
    games.first().map(|g| when_in(g.played_at, now, &Local))
}

fn when_in<Tz: TimeZone>(at: DateTime<Utc>, now: DateTime<Utc>, tz: &Tz) -> String
where
    Tz::Offset: std::fmt::Display,
{
    let at = at.with_timezone(tz);
    let now = now.with_timezone(tz);
    if at.date_naive() == now.date_naive() {
        at.format("%H:%M").to_string()
    } else if at.year() == now.year() {
        at.format("%b %-d, %H:%M").to_string()
    } else {
        at.format("%b %-d %Y, %H:%M").to_string()
    }
}

/// The classic header's capture line. It keeps the 0.5 copy.
pub fn classic_live_status(games: &[Game]) -> String {
    if let Some(g) = games.first() {
        format!("Last game {}", crate::model::local_hm(g.played_at))
    } else {
        "Waiting for a capture".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    fn input(demo: bool, daemon: bool, game: bool) -> HeaderStatusInput {
        HeaderStatusInput {
            demo,
            daemon_running: daemon,
            game_running: game,
            sync_token_rejected: false,
            focus: FocusGateStatus::Unknown,
            busy: None,
            start_failed: false,
        }
    }

    #[test]
    fn header_dot_follows_capture_state() {
        assert_eq!(
            classify_header_status(input(false, true, true)),
            HeaderStatus::Capturing
        );
        assert_eq!(header_status_color(HeaderStatus::Capturing), theme::OK);
        assert_eq!(
            classify_header_status(input(false, true, false)),
            HeaderStatus::Waiting,
            "daemon up, no game, is idle"
        );
        assert_eq!(
            classify_header_status(input(true, false, true)),
            HeaderStatus::Waiting,
            "demo mode is not a live capture, even though the fixture reports a game"
        );
        assert_eq!(
            header_status_color(HeaderStatus::Waiting),
            theme::OK,
            "running and idle (\"Tracker running\" / \"Ready\") is green"
        );
        assert_eq!(
            classify_header_status(input(false, false, false)),
            HeaderStatus::Down
        );
        assert_eq!(
            classify_header_status(input(false, false, true)),
            HeaderStatus::Down,
            "Overwatch open with no tracker is still stopped"
        );
        assert_eq!(header_status_color(HeaderStatus::Down), theme::DANGER);

        let mut rejected = input(false, true, true);
        rejected.sync_token_rejected = true;
        assert_eq!(
            classify_header_status(rejected),
            HeaderStatus::TokenRejected
        );
        assert_eq!(
            header_status_color(HeaderStatus::TokenRejected),
            theme::WARN,
            "token rejection reuses the warning colour"
        );
        assert_ne!(
            header_status_color(HeaderStatus::Waiting),
            theme::WARN,
            "amber is only for warnings, not a running tracker"
        );
        assert_ne!(
            header_status_color(HeaderStatus::Down),
            theme::OK,
            "a stopped tracker must not look running"
        );
    }

    #[test]
    fn the_focus_words_show_only_while_capturing() {
        let with = |daemon, game, token, focus| HeaderStatusInput {
            focus,
            sync_token_rejected: token,
            ..input(false, daemon, game)
        };
        let cases = [
            (FocusGateStatus::Unknown, HeaderStatus::Capturing),
            (FocusGateStatus::Focused, HeaderStatus::Capturing),
            (FocusGateStatus::Off, HeaderStatus::CapturingAnyWindow),
            (FocusGateStatus::NotFocused, HeaderStatus::Paused),
            (FocusGateStatus::Unreadable, HeaderStatus::FocusUnknown),
        ];
        for (focus, want) in cases {
            assert_eq!(classify_header_status(with(true, true, false, focus)), want);
            // Waiting, Down and a rejected token win the slot.
            assert_eq!(
                classify_header_status(with(true, false, false, focus)),
                HeaderStatus::Waiting
            );
            assert_eq!(
                classify_header_status(with(false, true, false, focus)),
                HeaderStatus::Down
            );
            assert_eq!(
                classify_header_status(with(true, true, true, focus)),
                HeaderStatus::TokenRejected
            );
        }
        // Demo never shows a focus state.
        let demo = HeaderStatusInput {
            focus: FocusGateStatus::NotFocused,
            ..input(true, true, true)
        };
        assert_eq!(classify_header_status(demo), HeaderStatus::Waiting);
    }

    #[test]
    fn the_focus_states_read_as_the_ux_spec_says() {
        use crate::focus_status::*;
        let table = [
            (
                HeaderStatus::Capturing,
                "Watching Overwatch",
                "In game",
                None,
                theme::OK,
            ),
            (
                HeaderStatus::CapturingAnyWindow,
                "Capturing in any window",
                "In game",
                Some("Only capture while Overwatch is in front is off in Settings."),
                theme::OK,
            ),
            (
                HeaderStatus::Paused,
                "Paused while Overwatch isn't in front",
                "Paused",
                Some("Your game keeps going. Reading resumes when you switch back."),
                theme::TEXT_3,
            ),
            (
                HeaderStatus::FocusUnknown,
                "Can't tell which window is in front",
                "?",
                Some("Capturing all the time on this desktop."),
                theme::WARN,
            ),
        ];
        for (status, long, short, tip, color) in table {
            assert_eq!(long_label(status), long);
            assert_eq!(short_label(status), short);
            assert_eq!(detail(status), tip);
            assert_eq!(header_status_color(status), color, "{status:?}");
        }
        assert_eq!(UNREADABLE_ACTION, "Select to change this in Settings.");
        assert!(
            shows_time(HeaderStatus::Capturing) && shows_time(HeaderStatus::CapturingAnyWindow)
        );
        assert!(!shows_time(HeaderStatus::Paused) && !shows_time(HeaderStatus::FocusUnknown));
        // Red is never a focus colour; the classic header ignores them.
        for status in [HeaderStatus::Paused, HeaderStatus::FocusUnknown] {
            assert_ne!(header_status_color(status), theme::DANGER);
            assert_eq!(classic_status_color(status), theme::OK);
        }
    }

    /// Spec 1.2: the states the status pill adds.
    #[test]
    fn the_pill_states_read_as_spec_1_2() {
        let table = [
            (
                HeaderStatus::Starting,
                "Starting...",
                "Starting...",
                theme::WARN,
            ),
            (
                HeaderStatus::Restarting,
                "Restarting...",
                "Restarting...",
                theme::WARN,
            ),
            (
                HeaderStatus::Stopping,
                "Stopping...",
                "Stopping...",
                theme::WARN,
            ),
            (
                HeaderStatus::StartFailed,
                "Couldn't start",
                "Couldn't start the tracker",
                theme::DANGER,
            ),
        ];
        for (status, short, long, color) in table {
            assert_eq!(short_label(status), short);
            assert_eq!(long_label(status), long);
            assert_eq!(header_status_color(status), color);
            assert!(!shows_time(status), "{status:?}");
            assert_eq!(is_busy(status), status != HeaderStatus::StartFailed);
        }
        // A verb in flight wins over every reported state, a rejected
        // token included; the demo never runs one.
        for (verb, want) in [
            (DaemonVerb::Start, HeaderStatus::Starting),
            (DaemonVerb::Restart, HeaderStatus::Restarting),
            (DaemonVerb::Stop, HeaderStatus::Stopping),
        ] {
            let mut busy = input(false, true, true);
            busy.sync_token_rejected = true;
            busy.start_failed = true;
            busy.busy = Some(verb);
            assert_eq!(classify_header_status(busy), want);
            busy.demo = true;
            busy.sync_token_rejected = false;
            assert_eq!(classify_header_status(busy), HeaderStatus::Waiting);
        }
        let mut failed = input(false, false, false);
        failed.start_failed = true;
        assert_eq!(classify_header_status(failed), HeaderStatus::StartFailed);
        failed.daemon_running = true;
        assert_eq!(classify_header_status(failed), HeaderStatus::StartFailed);
        // The classic header keeps its own rules.
        let classic = ClassicStatusInput {
            shared: failed,
            capturing: false,
            capture_error: false,
        };
        assert_eq!(classify_classic_status(classic), HeaderStatus::Waiting);
    }

    #[test]
    fn classic_header_keeps_the_0_5_dot() {
        assert_eq!(classic_status_color(HeaderStatus::Capturing), theme::OK);
        assert_eq!(classic_status_color(HeaderStatus::Waiting), theme::WARN);
        assert_ne!(
            classic_status_color(HeaderStatus::Waiting),
            theme::OK,
            "idle must not stay the old always-mint dot"
        );
        assert_eq!(
            classic_status_color(HeaderStatus::TokenRejected),
            theme::WARN
        );
        assert_eq!(classic_status_color(HeaderStatus::Down), theme::DANGER);
    }

    #[test]
    fn bar_and_strip_agree_on_every_status() {
        for status in ALL {
            let stopped = status == HeaderStatus::Down;
            assert_eq!(short_label(status) == "Stopped", stopped, "{status:?}");
            assert_eq!(
                long_label(status) == "Tracker stopped",
                stopped,
                "{status:?}"
            );
            let rejected = status == HeaderStatus::TokenRejected;
            assert_eq!(short_label(status).contains("rejected"), rejected);
            assert_eq!(long_label(status).contains("rejected"), rejected);
            for text in [short_label(status), long_label(status)] {
                assert!(!text.is_empty());
                assert!(!text.chars().any(|c| c.is_ascii_digit()), "no bare time");
            }
        }
    }

    /// The classic dot keeps the 0.5 rules for a capture the app runs and
    /// one that failed; the 0.6 views leave both out.
    #[test]
    fn classic_dot_keeps_the_0_5_capture_rules() {
        let classic = |shared, capturing, capture_error| {
            classify_classic_status(ClassicStatusInput {
                shared,
                capturing,
                capture_error,
            })
        };
        let idle = input(false, true, false);
        assert_eq!(classic(idle, false, false), HeaderStatus::Waiting);
        assert_eq!(classic(idle, true, false), HeaderStatus::Capturing);
        assert_eq!(classic(idle, false, true), HeaderStatus::Down);
        assert_eq!(
            classic(input(true, false, false), true, false),
            HeaderStatus::Capturing
        );
        assert_eq!(
            classic(input(true, false, true), false, false),
            HeaderStatus::Waiting
        );
        assert_eq!(
            classic(input(false, true, true), false, false),
            HeaderStatus::Capturing
        );
        assert_eq!(
            classic(input(false, false, false), false, false),
            HeaderStatus::Down
        );
        let mut rejected = idle;
        rejected.sync_token_rejected = true;
        assert_eq!(classic(rejected, false, true), HeaderStatus::TokenRejected);
        assert_eq!(classify_header_status(idle), HeaderStatus::Waiting);
    }

    #[test]
    fn last_game_adds_the_day_when_not_today() {
        let tz = FixedOffset::east_opt(2 * 3600).unwrap();
        let at = |s: &str| DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc);
        // 22:40 UTC is 00:40 local on the 19th, the same local day as now.
        let now = at("2026-10-19T10:00:00Z");
        assert_eq!(when_in(at("2026-10-18T22:40:00Z"), now, &tz), "00:40");
        // One minute earlier is 23:59 local on the 18th: another day.
        assert_eq!(
            when_in(at("2026-10-18T21:59:00Z"), now, &tz),
            "Oct 18, 23:59"
        );
        assert_eq!(
            when_in(at("2025-12-31T20:00:00Z"), now, &tz),
            "Dec 31 2025, 22:00"
        );
        assert_eq!(last_game_when(&[], now), None);
    }

    #[test]
    fn classic_line_keeps_its_copy() {
        assert_eq!(classic_live_status(&[]), "Waiting for a capture");
    }
}
