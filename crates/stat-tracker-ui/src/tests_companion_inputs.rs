//! The companion tick reads its files again only when they change, and a
//! changed season or setting reaches every page.

use std::path::Path;

use crate::cli::{Cli, FixtureKind};
use crate::companion_keys::save_page_state;
use crate::model::SeasonSel;
use crate::overlay::OverlayApp;
use crate::overlay_pages::{Page, PageState};

fn overlay(dir: &Path) -> OverlayApp {
    OverlayApp::load(&Cli {
        data_dir: dir.to_path_buf(),
        fixture: None,
        seasons_url: None,
        companion: true,
        help: false,
        version: false,
        replace: false,
    })
}

/// The sample games and seasons, as a live data folder.
fn sample_dir() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    crate::snapshot::install_fixture(dir.path(), FixtureKind::Sample).unwrap();
    let seasons: Vec<scuffed_types::Season> =
        serde_json::from_str(crate::fixtures::sample_seasons_json()).unwrap();
    crate::seasons::write_cache(dir.path(), &seasons).unwrap();
    crate::seasons::save_ui_state(dir.path(), &SeasonSel::Season("season-17".into())).unwrap();
    dir
}

fn show(dir: &Path, page: Page) {
    let state = PageState {
        page,
        ..PageState::default()
    };
    save_page_state(dir, state).unwrap();
}

#[test]
fn a_season_change_reaches_every_page() {
    let dir = sample_dir();
    let mut app = overlay(dir.path());
    show(dir.path(), Page::BansAndPicks);
    app.refresh();
    let (label, record) = (app.model.season_label.clone(), app.model.record.clone());
    assert_eq!(label, "Season 17");
    app.model.bans_picks.missing_map = Some("not rebuilt".into());

    crate::seasons::save_ui_state(dir.path(), &SeasonSel::Season("season-16".into())).unwrap();
    app.refresh();
    let fresh = overlay(dir.path()).model;
    assert_eq!(app.model.season_label, "Season 16");
    assert_ne!(app.model.record, record, "the seasons differ in the sample");
    assert_eq!(app.model.record, fresh.record);
    assert_eq!(app.model.map_stats, fresh.map_stats, "Map vote's records");
    assert_ne!(
        app.model.bans_picks.missing_map.as_deref(),
        Some("not rebuilt")
    );
}

/// The parsed list and config stay as they are while their files do, and
/// the pages are built from them.
#[test]
fn a_tick_keeps_the_parsed_files_until_they_change() {
    let dir = sample_dir();
    let mut app = overlay(dir.path());
    assert!(app.inputs.list.value.games.len() > 1);
    app.inputs.list.value.games.truncate(1);
    let reader_on = !app.inputs.config.value.bans_picks_reader;
    app.inputs.config.value.bans_picks_reader = reader_on;
    for page in [Page::BansAndPicks, Page::Matchup, Page::MapVote] {
        show(dir.path(), page);
        app.refresh();
        assert_eq!(app.model.pages.page, page);
    }
    assert_eq!(app.inputs.list.value.games.len(), 1, "parsed again");
    assert_eq!(app.inputs.config.value.bans_picks_reader, reader_on);

    let list = dir.path().join("live_snapshot.json");
    let bytes = std::fs::read(&list).unwrap();
    std::fs::remove_file(&list).unwrap();
    app.refresh();
    assert!(app.inputs.list.value.games.is_empty());
    std::fs::write(&list, bytes).unwrap();
    app.refresh();
    assert!(app.inputs.list.value.games.len() > 1);
}

/// A game left an hour ago is still the live one with a two hour window.
#[test]
fn the_companion_uses_the_session_window_setting() {
    let dir = tempfile::tempdir().unwrap();
    let _daemon = crate::tests_fake_tracker::LiveDaemon::start(dir.path());
    let last = (chrono::Utc::now() - chrono::TimeDelta::hours(1)).to_rfc3339();
    std::fs::write(
        dir.path().join("active_game.json"),
        serde_json::json!({
            "session_id": "live-1",
            "outcome": "unknown",
            "map": "Ilios",
            "opened_at": last,
            "last_activity": last,
        })
        .to_string(),
    )
    .unwrap();
    for (window, map) in [(7200, Some("Ilios")), (1800, None)] {
        let mut app = overlay(dir.path());
        app.inputs.config.value.session_window_secs = window;
        show(dir.path(), Page::Matchup);
        app.refresh();
        let locked = app.model.matchup.locked.as_ref();
        assert_eq!(locked.map(|l| l.name.as_str()), map, "window {window}");
    }
}
