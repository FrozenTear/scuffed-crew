use std::time::Duration;

use super::*;
use crate::chrome::texts_of;
use crate::status_pill::{Item, items};
use crate::tests_fake_tracker::{spawn_retrying_busy, write_fake_tracker};
use crate::work::StoreJob;

const RELAUNCHED: &str = "Could not start the new version (tests start no app)";

/// An app with a game open.
fn in_game() -> (tempfile::TempDir, TrackerApp) {
    let (dir, mut app) = crate::fixtures::test_app();
    app.fixture = None;
    app.toast = None;
    app.daemon.pid = None;
    std::fs::write(dir.path().join("active_game.json"), "{}").unwrap();
    (dir, app)
}

fn relaunched(app: &TrackerApp) -> bool {
    app.toast
        .as_deref()
        .is_some_and(|t| t.starts_with(RELAUNCHED))
}

/// A running tracker whose file was replaced, as an update leaves it.
struct Replaced(std::process::Child);

impl Replaced {
    fn start(app: &mut TrackerApp, dir: &std::path::Path) -> Self {
        let bin = dir.join(daemon::DAEMON_BIN);
        write_fake_tracker(&bin);
        let tracker = Self(spawn_retrying_busy(&bin));
        let pid = tracker.0.id();
        // Spawn can return just before /proc shows the new program.
        let deadline = Instant::now() + Duration::from_secs(5);
        while !daemon::pid_is_live_tracker(pid) {
            assert!(Instant::now() < deadline, "the tracker never showed");
            std::thread::sleep(Duration::from_millis(10));
        }
        std::fs::remove_file(&bin).unwrap();
        std::fs::write(&bin, "new").unwrap();
        app.daemon.pid = Some(pid);
        assert_eq!(replace::pid_binary_replaced(pid), Some(true));
        tracker
    }
}

impl Drop for Replaced {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn an_app_that_restarts_alone_does_not_wait_for_the_game() {
    let (dir, mut app) = in_game();
    let _ = app.update(Message::RestartGui);
    assert!(relaunched(&app), "{:?}", app.toast);
    assert!(!app.daemon_busy && app.restart_wait.is_none());

    // The same with a tracker that runs the installed version.
    let tracker = crate::tests_fake_tracker::LiveDaemon::start(dir.path());
    app.daemon.pid = Some(tracker.pid);
    app.toast = None;
    let _ = app.update(Message::RestartGui);
    assert!(relaunched(&app), "{:?}", app.toast);
}

#[test]
fn a_restart_that_waits_for_the_game_locks_nothing_and_can_be_cancelled() {
    let (dir, mut app) = in_game();
    let _tracker = Replaced::start(&mut app, dir.path());
    let _ = app.update(Message::RestartGui);
    assert!(!app.daemon_busy);
    assert_eq!(items(&app), [Item::Restart, Item::Stop]);
    assert!(app.restart_bar_visible() && !app.update_banner_visible());
    assert_eq!(waiting_bar(&app), Some(Bar::Waiting(WAITS_FOR_GAME)));
    let shown = texts_of(crate::restart_prompt::bar(waiting_bar(&app).unwrap()));
    assert!(shown.iter().any(|t| t == "Cancel"), "{shown:?}");
    assert!(!shown.iter().any(|t| t == "Restart now"), "{shown:?}");

    let _ = app.update(Message::CancelRestart);
    assert!(!app.restart_bar_visible());
    std::fs::remove_file(dir.path().join("active_game.json")).unwrap();
    let _ = advance(&mut app, Instant::now());
    assert!(!app.daemon_busy && app.toast.is_none(), "cancelled");
}

/// Through the real Tick, in the demo so that it looks at nothing else.
#[test]
fn a_waiting_restart_goes_ahead_once_the_game_is_saved() {
    let (dir, mut app) = in_game();
    let _tracker = Replaced::start(&mut app, dir.path());
    app.fixture = Some(crate::cli::FixtureKind::Empty);
    let _ = app.update(Message::RestartGui);
    let _ = app.update(Message::Tick);
    assert!(!app.daemon_busy && app.restart_wait.is_some());
    std::fs::remove_file(dir.path().join("active_game.json")).unwrap();
    let _ = app.update(Message::Tick);
    assert!(app.daemon_busy, "the tracker restarts first");
    assert_eq!(waiting_bar(&app), Some(Bar::Waiting(WAITS_FOR_WORK)));
    let _ = app.update(Message::RestartGuiReady(Ok(String::new())));
    assert!(relaunched(&app) && !app.daemon_busy, "{:?}", app.toast);
    assert!(app.restart_wait.is_none());
}

#[test]
fn cancel_while_the_tracker_restarts_keeps_the_app_open() {
    let (dir, mut app) = in_game();
    let _tracker = Replaced::start(&mut app, dir.path());
    std::fs::remove_file(dir.path().join("active_game.json")).unwrap();
    let _ = app.update(Message::RestartGui);
    assert!(app.daemon_busy && app.restart_bar_visible());
    let _ = app.update(Message::CancelRestart);
    assert!(app.daemon_busy, "the tracker's restart goes on");
    let _ = app.update(Message::RestartGuiReady(Ok(String::new())));
    assert!(!app.daemon_busy && app.toast.is_none(), "{:?}", app.toast);
}

/// Typed while the restart waits for the game, and while the tracker
/// restarts.
#[test]
fn typed_settings_text_holds_a_waiting_restart_back() {
    let (dir, mut app) = in_game();
    let _tracker = Replaced::start(&mut app, dir.path());
    let saved = app.settings.cooldown_secs.clone();
    let type_cooldown = |app: &mut TrackerApp, value: &str| {
        let field = crate::settings::SettingsField::Cooldown;
        let _ = app.update(Message::SettingsText(field, value.into()));
    };
    let _ = app.update(Message::RestartGui);
    type_cooldown(&mut app, "45");
    std::fs::remove_file(dir.path().join("active_game.json")).unwrap();
    let _ = advance(&mut app, Instant::now());
    assert!(!app.daemon_busy, "held back");
    assert_eq!(waiting_bar(&app), Some(Bar::Waiting(WAITS_FOR_DRAFTS)));
    type_cooldown(&mut app, &saved);
    let _ = advance(&mut app, Instant::now());
    assert!(app.daemon_busy, "goes ahead");

    type_cooldown(&mut app, "45");
    let _ = app.update(Message::RestartGuiReady(Ok(String::new())));
    assert!(!relaunched(&app) && app.settings.cooldown_secs == "45");
    assert_eq!(waiting_bar(&app), Some(Bar::Waiting(WAITS_FOR_DRAFTS)));
    app.daemon.pid = None;
    type_cooldown(&mut app, &saved);
    let _ = advance(&mut app, Instant::now());
    assert!(relaunched(&app), "{:?}", app.toast);
}

#[test]
fn a_waiting_restart_goes_ahead_after_an_hour() {
    let (dir, mut app) = in_game();
    let _tracker = Replaced::start(&mut app, dir.path());
    let _ = app.update(Message::RestartGui);
    let since = app.restart_wait.expect("waits");
    let hour = replace::GAME_WAIT_MAX;
    let _ = advance(&mut app, since + hour - Duration::from_secs(1));
    assert!(!app.daemon_busy);
    let _ = advance(&mut app, since + hour);
    assert!(app.daemon_busy);
}

#[test]
fn a_restart_does_not_cut_off_other_work() {
    let (_dir, mut app) = in_game();
    app.store_job = Some(StoreJob::Compact);
    let _ = app.update(Message::RestartGui);
    assert!(!relaunched(&app));
    assert_eq!(waiting_bar(&app), Some(Bar::Waiting(WAITS_FOR_WORK)));
    let _ = app.update(Message::VacuumReady(Ok("Compacted".into())));
    let _ = advance(&mut app, Instant::now());
    assert!(relaunched(&app), "{:?}", app.toast);
}
