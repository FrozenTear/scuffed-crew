//! App and overlay wiring tests for companion page keys (0.7.1 C5).

#![cfg(test)]

use crate::app::Message;
use crate::cli::{Cli, FixtureKind};
use crate::companion_keys::{
    NEXT_TRIGGER, PageCmd, PageKeys, hotkey_subscriptions, load_page_state, save_page_keys,
    save_page_state, trigger_path,
};
use crate::fixtures::test_app;
use crate::overlay::OverlayApp;
use crate::overlay_pages::{self, Page, PageState, Stage};

fn companion_cli(data_dir: &std::path::Path, fixture: Option<FixtureKind>) -> Cli {
    Cli {
        data_dir: data_dir.to_path_buf(),
        fixture,
        seasons_url: None,
        companion: true,
        help: false,
        version: false,
        replace: false,
    }
}

#[test]
fn companion_page_message_and_tick_write_the_page_file() {
    let (dir, mut app) = test_app();
    app.fixture = None;
    let _ = app.update(Message::CompanionPage(PageCmd::Next));
    let state = load_page_state(dir.path());
    assert_eq!(state.page, Page::MapVote);

    let next = trigger_path(dir.path(), NEXT_TRIGGER);
    std::fs::write(&next, b"").unwrap();
    let _ = app.update(Message::Tick);
    assert_eq!(load_page_state(dir.path()).page, Page::MapVote);

    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(&next, b"").unwrap();
    let _ = app.update(Message::Tick);
    assert_eq!(load_page_state(dir.path()).page, Page::BansAndPicks);

    app.daemon.pid = Some(7);
    let seen = chrono::Utc::now().timestamp();
    let status = stat_tracker::ocr_status::status_path(dir.path());
    std::fs::write(
        &status,
        format!(
            r#"{{"pid":7,"companion_stage":{{"kind":"in_game","maps":[],"since":{seen},"seen":{seen}}}}}"#
        ),
    )
    .unwrap();
    // Tick's refresh_view clears a pid that is not a live tracker, so
    // call the page tick directly after setting the live pid.
    app.tick_companion_pages();
    assert_eq!(load_page_state(dir.path()).page, Page::Tonight);
}

#[test]
fn new_companion_starts_on_tonight_and_keeps_hold() {
    let dir = tempfile::tempdir().unwrap();
    let saved = PageState {
        page: Page::BansAndPicks,
        held: true,
        stage: Stage::MapLocked { map_read: false },
        in_match: true,
        more_maps_open: false,
    };
    save_page_state(dir.path(), saved).unwrap();
    let app = OverlayApp::load(&companion_cli(dir.path(), Some(FixtureKind::Empty)));
    assert_eq!(app.model.pages.page, Page::Tonight);
    assert!(app.model.pages.held);
    assert_eq!(app.model.pages.stage, Stage::MapLocked { map_read: false });
    assert!(app.model.pages.in_match);
    assert_eq!(load_page_state(dir.path()).page, Page::Tonight);
}

#[test]
fn fixture_refresh_loads_the_page_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = OverlayApp::load(&companion_cli(dir.path(), Some(FixtureKind::Empty)));
    assert_eq!(app.model.pages.page, Page::Tonight);
    let stepped = overlay_pages::next_page(app.model.pages);
    save_page_state(dir.path(), stepped).unwrap();
    app.refresh();
    assert_eq!(app.model.pages.page, Page::MapVote);
}

#[test]
fn live_refresh_loads_the_page_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = OverlayApp::load(&companion_cli(dir.path(), None));
    let stepped = overlay_pages::next_page(PageState::default());
    save_page_state(dir.path(), stepped).unwrap();
    app.refresh();
    assert_eq!(app.model.pages.page, Page::MapVote);
}

/// The hide bind and the three page binds listen only while the companion
/// is on. With it off there is no evdev listener at all.
#[test]
fn hotkey_subscriptions_follow_the_companion_switch() {
    let (_dir, mut app) = test_app();
    app.nav_style = crate::nav::NavStyle::TopTabs;
    app.overlay_hotkey = crate::hotkey::OverlayHotkey::default();
    app.page_state.companion_during_games = false;
    assert!(!app.companion_enabled());
    assert!(hotkey_subscriptions(&app).is_empty());
    app.page_state.companion_during_games = true;
    assert!(app.companion_enabled());
    assert_eq!(
        hotkey_subscriptions(&app).len(),
        4,
        "hide bind and three page binds"
    );
    app.overlay_hotkey.enabled = false;
    assert_eq!(hotkey_subscriptions(&app).len(), 3, "the three page binds");
}

/// A safe-page bind saved in Settings reaches the companion's hold
/// footer, not the default bind.
#[test]
fn a_custom_safe_bind_reaches_the_hold_footer() {
    let dir = tempfile::tempdir().unwrap();
    let keys = PageKeys {
        safe_bind: "Super+Shift+J".into(),
        ..PageKeys::default()
    };
    save_page_keys(dir.path(), &keys).unwrap();
    save_page_state(dir.path(), overlay_pages::safe_page(PageState::default())).unwrap();
    let app = OverlayApp::load(&companion_cli(dir.path(), Some(FixtureKind::Empty)));
    assert!(app.model.pages.held);
    assert_eq!(app.model.safe_bind, "Super+Shift+J");
    let view = crate::overlay::view(&app.model).map(|_| Message::Tick);
    let texts = crate::chrome::texts_of(view);
    assert!(
        texts.iter().any(|t| t == "Safe page with Super+Shift+J"),
        "{texts:?}"
    );
    assert!(
        !texts
            .iter()
            .any(|t| t.contains(overlay_pages::DEFAULT_SAFE_BIND)),
        "{texts:?}"
    );
}
