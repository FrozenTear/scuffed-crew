//! A website that answers 403: the app gives its reason and does not say
//! the token is bad.

use stat_tracker::config::SyncConfig;
use stat_tracker::sync::{clear_auth_pause, write_auth_pause, write_forbidden};

use crate::model::Screen;
use crate::nav::NavStyle;
use crate::tracker_status::{HeaderStatus, header_status_for, sync_token_rejected};

const URL: &str = "https://crew.example";

#[test]
fn a_refused_upload_shows_the_websites_reason_and_not_the_token() {
    let (dir, mut app) = crate::fixtures::test_app();
    app.saved_config.sync = Some(SyncConfig::new(URL, "tok"));
    write_forbidden(
        dir.path(),
        URL,
        "tok",
        Some("Member is suspended or banned"),
    )
    .unwrap();
    // What each tick runs: the game list did not change.
    app.refresh_token_rejected();

    let reason = "The website said: Member is suspended or banned.";
    assert!(app.health_status.contains(reason), "{}", app.health_status);
    let card = crate::chrome::texts_of(crate::settings_cards::website_account(&app));
    assert!(card.iter().any(|t| t.contains(reason)), "{card:?}");
    assert!(!card.iter().any(|t| t.contains("refused the token")));
    assert!(!sync_token_rejected(&app));
    assert_ne!(header_status_for(&app), HeaderStatus::TokenRejected);

    // Gone once an upload works.
    clear_auth_pause(dir.path());
    app.refresh_token_rejected();
    assert_eq!(app.health_status, crate::health::HEALTH_READY);

    // A 401 still blames the token.
    write_auth_pause(dir.path(), URL, "tok").unwrap();
    app.refresh_token_rejected();
    assert!(sync_token_rejected(&app));
    let card = crate::chrome::texts_of(crate::settings_cards::website_account(&app));
    assert!(card.iter().any(|t| t.contains("refused the token")));
}

/// Both layouts give the reason on Overview, once: the default one under
/// the title, the classic one in Tracker health.
#[test]
fn overview_shows_the_reason_once_in_both_layouts() {
    let (dir, mut app) = crate::fixtures::test_app();
    app.saved_config.sync = Some(SyncConfig::new(URL, "tok"));
    let reason = "The website said: Member is suspended or banned.";
    let shown = |app: &crate::app::TrackerApp| {
        crate::chrome::texts_of(crate::chrome::window(app))
            .iter()
            .filter(|t| t.contains(reason))
            .count()
    };
    for layout in [NavStyle::TopTabs, NavStyle::ClassicSidebar] {
        app.nav_style = layout;
        app.screen = Screen::Overview;
        clear_auth_pause(dir.path());
        app.refresh_token_rejected();
        assert_eq!(shown(&app), 0, "{layout:?}");

        write_forbidden(
            dir.path(),
            URL,
            "tok",
            Some("Member is suspended or banned"),
        )
        .unwrap();
        app.refresh_token_rejected();
        assert_eq!(shown(&app), 1, "{layout:?}");

        // The other pages stay as they were.
        app.screen = Screen::Games;
        assert_eq!(shown(&app), 0, "{layout:?}");
    }
}
