//! What the page on screen shows from files. Drawing runs after every
//! message, so it must not read them: they are read here, when the page
//! comes up and then once a second.

use std::path::Path;

use chrono::{DateTime, Utc};

use crate::app::TrackerApp;
use crate::model::Screen;
use crate::nav::NavStyle;
use crate::overlay;
use crate::settings_model::AdvancedSection;

#[derive(Debug, Default)]
pub(crate) struct PageReads {
    /// What was last read, `None` when the page needs nothing.
    read: Option<Part>,
    /// The session the tracker still holds open, for the Rank cells.
    pub open_session: Option<String>,
    /// The mouse row's lines about reading the mouse.
    pub mouse_lines: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    GamesTable,
    MouseRow,
}

/// The part that is drawn now.
fn drawn(app: &TrackerApp, window_open: bool) -> Option<Part> {
    if !window_open || app.nav_style != NavStyle::TopTabs {
        return None;
    }
    match app.screen {
        Screen::Games => Some(Part::GamesTable),
        Screen::Settings if app.page_state.is_open(AdvancedSection::CaptureReading) => {
            Some(Part::MouseRow)
        }
        _ => None,
    }
}

/// Read again on a tick, or when another part came up.
pub(crate) fn after_message(app: &mut TrackerApp, tick: bool, window_open: bool) {
    let part = drawn(app, window_open);
    if !tick && part == app.page_reads.read {
        return;
    }
    app.page_reads.read = part;
    match part {
        Some(Part::GamesTable) => {
            app.page_reads.open_session = overlay::open_session_id(
                &app.data_dir,
                app.saved_config.session_window_secs,
                crate::games_state::now(app),
                app.game_running,
            );
        }
        Some(Part::MouseRow) => {
            app.page_reads.mouse_lines = crate::settings_mouse::permission_lines(app);
        }
        None => {}
    }
}

pub(crate) fn live_game_session_now(
    data_dir: &Path,
    window_secs: u64,
    fixture: bool,
    now: DateTime<Utc>,
    process_running: bool,
) -> Option<String> {
    if fixture {
        return None;
    }
    overlay::in_progress_session_id(data_dir, window_secs, now, process_running)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Message;
    use crate::chrome::texts_of;
    use crate::cli::FixtureKind;
    use crate::tray::TrayAction;

    fn open_file(dir: &Path, sid: &str, at: DateTime<Utc>) {
        let body = serde_json::json!({
            "session_id": sid,
            "outcome": "victory",
            "last_activity": at.to_rfc3339(),
        });
        std::fs::write(dir.join("active_game.json"), body.to_string()).unwrap();
    }

    fn games_app() -> (tempfile::TempDir, TrackerApp) {
        let dir = tempfile::tempdir().unwrap();
        let mut cli = crate::fixtures::test_cli(dir.path());
        cli.fixture = Some(FixtureKind::Games);
        let app = TrackerApp::new(cli).0;
        (dir, app)
    }

    #[test]
    fn the_open_session_is_read_when_games_comes_up_and_on_a_tick() {
        let (dir, mut app) = games_app();
        let now = crate::games_state::now(&app);
        open_file(dir.path(), "first", now);
        let _ = app.update(Message::Tick);
        assert_eq!(app.page_reads.open_session, None, "Overview shows none");

        let _ = app.update(Message::Navigate(Screen::Games));
        let held = |app: &TrackerApp| app.page_reads.open_session.clone();
        assert_eq!(held(&app).as_deref(), Some("first"));

        // Another message draws the page again and reads nothing.
        open_file(dir.path(), "second", now);
        let _ = app.update(Message::DismissToast);
        assert_eq!(held(&app).as_deref(), Some("first"));
        let _ = app.update(Message::Tick);
        assert_eq!(held(&app).as_deref(), Some("second"));

        // Hidden in the tray nothing is read; Show reads at once.
        let _ = app.update(Message::Tray(TrayAction::Hide));
        open_file(dir.path(), "third", now);
        let _ = app.update(Message::Tick);
        assert_eq!(held(&app).as_deref(), Some("second"));
        let _ = app.update(Message::Tray(TrayAction::Show));
        assert_eq!(held(&app).as_deref(), Some("third"));
    }

    #[test]
    fn the_games_table_draws_the_open_session_it_was_given() {
        let (_dir, mut app) = games_app();
        let _ = app.update(Message::Navigate(Screen::Games));
        let ranks = |app: &TrackerApp| texts_of(crate::games::view(app, 1300.0, 1340.0));
        let before = ranks(&app);
        let sids: Vec<String> = app.games.iter().map(|g| g.session_id.clone()).collect();
        let waiting = sids.into_iter().any(|sid| {
            app.page_reads.open_session = Some(sid);
            ranks(&app) != before
        });
        assert!(waiting, "a Rank cell waits for the open session");
    }

    #[test]
    fn the_mouse_row_is_read_when_it_opens_and_on_a_tick() {
        let (dir, mut app) = crate::fixtures::test_app();
        let status = |message: &str| {
            let body = serde_json::json!({ "state": "on", "device": null, "message": message });
            std::fs::write(dir.path().join("mouse_status.json"), body.to_string()).unwrap();
        };
        status("first");
        let _ = app.update(Message::Navigate(Screen::Settings));
        assert!(app.page_reads.mouse_lines.is_empty(), "its card is closed");

        let toggle = crate::settings_update::Msg::ToggleAdvanced(AdvancedSection::CaptureReading);
        let _ = app.update(Message::SettingsPage(toggle));
        let first = app.page_reads.mouse_lines.clone();
        assert_eq!(first[0], "first");
        assert!(first[1].starts_with("evdev read access:"), "{first:?}");

        status("second");
        let _ = app.update(Message::DismissToast);
        assert_eq!(app.page_reads.mouse_lines, first);
        let drawn = texts_of(crate::settings_mouse::row(&app, false));
        assert!(drawn.iter().any(|t| t == "first"), "{drawn:?}");
        assert!(!drawn.iter().any(|t| t == "second"), "{drawn:?}");
        let _ = app.update(Message::Tick);
        assert_eq!(app.page_reads.mouse_lines[0], "second");
    }
}
