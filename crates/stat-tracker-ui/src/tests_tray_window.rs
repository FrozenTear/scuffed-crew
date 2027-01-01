//! The window after a tray click or a close.

use super::{Message, TrackerApp, window_settings};
use crate::tray::{TEST_CLICK, TrayAction};
use crate::tray_host::TEST_HOST;
use crate::update::UpdateProgress;

/// Closes the window while an update runs, so a quit shows as deferred
/// instead of ending the process.
fn close_quits(host: Option<bool>) -> bool {
    let (_dir, mut app) = crate::fixtures::test_app();
    app.update_gate = Box::leak(Box::new(crate::update::UpdateGate::new()));
    app.update_progress = UpdateProgress::Running;
    TEST_HOST.with(|cell| cell.set(Some(host)));
    let _ = app.update(Message::WindowClosed(app.window_id.unwrap()));
    TEST_HOST.with(|cell| cell.set(None));
    app.quit_gate.update_finished()
}

#[test]
fn closing_the_window_quits_only_when_nothing_shows_the_tray_icon() {
    assert!(close_quits(Some(false)), "plain GNOME");
    assert!(!close_quits(Some(true)));
    assert!(!close_quits(None), "D-Bus did not answer");
}

fn tick_with(app: &mut TrackerApp, clicks: &[TrayAction]) {
    TEST_CLICK.with(|cell| cell.set(clicks.to_vec()));
    let _ = app.update(Message::Tick);
}

#[test]
fn one_tick_handles_every_waiting_click() {
    let (_dir, mut app) = crate::fixtures::test_app();
    let first = app.window_id;
    assert!(first.is_some());
    tick_with(&mut app, &[TrayAction::Hide, TrayAction::Show]);
    assert!(app.window_id.is_some(), "the Show waited for the next tick");
    assert_ne!(app.window_id, first);
    tick_with(&mut app, &[TrayAction::Show, TrayAction::Hide]);
    assert_eq!(app.window_id, None, "the Hide waited for the next tick");
}

/// The taskbar matches the window to `<app id>.desktop`.
#[test]
fn the_window_has_the_desktop_files_name() {
    let id = window_settings().platform_specific.application_id;
    assert!(crate::uninstall::INSTALL_PATHS_SH.contains(&format!("/applications/{id}.desktop\n")));
}
