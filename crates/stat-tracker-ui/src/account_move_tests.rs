use super::*;
use crate::chrome::texts_of;
use stat_tracker::config::Config;
use stat_tracker::storage::{Snapshot, read_commands};

/// A live (not demo) app that saves PlayerOne and PlayerNew, with two games
/// under PlayerOld, one under each other tag and one untagged.
fn renamed_app() -> (tempfile::TempDir, TrackerApp) {
    let (dir, mut app) = crate::fixtures::test_app();
    let mut matches = crate::fixtures_games::snapshot().matches;
    let mut seen = std::collections::HashSet::new();
    matches.retain(|m| !m.session_id.is_empty() && seen.insert(m.session_id.clone()));
    matches.truncate(5);
    let tags = [
        Some("PlayerOld"),
        Some("PlayerOne"),
        Some("playerold"),
        None,
        Some("PlayerNew"),
    ];
    assert_eq!(matches.len(), tags.len());
    for (m, tag) in matches.iter_mut().zip(tags) {
        m.account = tag.map(str::to_string);
        m.synced = true;
    }
    let snap = Snapshot {
        matches,
        ..Snapshot::default()
    };
    std::fs::write(
        dir.path().join("live_snapshot.json"),
        serde_json::to_vec(&snap).unwrap(),
    )
    .unwrap();
    app.fixture = None;
    app.saved_config = Config {
        player_name: Some("PlayerOne".into()),
        player_names: vec!["PlayerNew".into()],
        ..Config::default()
    };
    app.page_state = crate::settings_update::PageState::new(app.saved_config.clone(), None, true);
    app.reload_games();
    assert_eq!(app.games.len(), 5);
    (dir, app)
}

fn send(app: &mut TrackerApp, msg: Msg) {
    let _ = app.update(Message::SettingsPage(msg));
}

fn tags(app: &TrackerApp) -> Vec<Option<&str>> {
    app.games.iter().map(|g| g.account.as_deref()).collect()
}

fn card_texts(app: &TrackerApp) -> Vec<String> {
    texts_of(crate::settings_cards::player(app, false))
}

#[test]
fn games_under_an_unsaved_name_are_counted_and_said() {
    let (_dir, mut app) = renamed_app();
    assert_eq!(old_names(&app), [("PlayerOld".to_string(), 2)]);
    for view in [AccountView::Main, AccountView::Named("PlayerNew".into())] {
        app.account_view = view;
        let note = left_out_note(&app).expect("a note");
        assert!(note.starts_with("2 games are under"), "{note}");
        let shown = texts_of(crate::account_filter::switcher(&app).unwrap());
        assert!(shown.contains(&note), "{shown:?}");
    }
    // All accounts shows them, and so does any view with one saved name.
    app.account_view = AccountView::All;
    assert_eq!(left_out_note(&app), None);
    app.account_view = AccountView::Main;
    app.saved_config.player_names.clear();
    assert!(old_names(&app).is_empty());
    assert_eq!(crate::account_filter::visible_games(&app).len(), 5);
}

#[test]
fn nothing_moves_before_the_button_and_then_only_the_old_names_games() {
    let (dir, mut app) = renamed_app();
    let before = tags(&app)
        .iter()
        .map(|t| t.map(str::to_string))
        .collect::<Vec<_>>();
    assert!(card_texts(&app).iter().any(|t| t == ROW_TITLE));
    assert!(!card_texts(&app).iter().any(|t| t == "Move games"));
    send(&mut app, Msg::MoveAccountGames);
    send(
        &mut app,
        Msg::PickAccountMove(Some(("PlayerOld".into(), "PlayerNew".into()))),
    );
    assert!(card_texts(&app).iter().any(|t| t == "Move games"));
    assert!(read_commands(dir.path()).is_empty(), "a pick moves nothing");
    assert_eq!(
        tags(&app),
        before.iter().map(Option::as_deref).collect::<Vec<_>>()
    );

    send(&mut app, Msg::MoveAccountGames);
    let queued = read_commands(dir.path());
    assert!(
        matches!(
            queued.as_slice(),
            [(_, StoreCommand::MoveAccountGames { from, to })]
                if from == "PlayerOld" && to == "PlayerNew"
        ),
        "{queued:?}"
    );
    assert_eq!(
        tags(&app),
        [
            Some("PlayerNew"),
            Some("PlayerOne"),
            Some("PlayerNew"),
            None,
            Some("PlayerNew"),
        ]
    );
    assert!(old_names(&app).is_empty());
    assert!(!card_texts(&app).iter().any(|t| t == ROW_TITLE));
    let toast = app.toast.clone().unwrap_or_default();
    assert!(toast.starts_with("2 games moved to PlayerNew"), "{toast}");

    // A second press has nothing left to move.
    send(&mut app, Msg::MoveAccountGames);
    assert_eq!(read_commands(dir.path()).len(), 1);
}

/// A move can hide the games from the crew on the website, or show hidden
/// ones, so the row says so before the button is pressed.
#[test]
fn a_linked_member_is_told_what_the_move_does_on_the_website() {
    let (_dir, mut app) = renamed_app();
    let said = |app: &TrackerApp| {
        card_texts(app)
            .iter()
            .any(|t| *t == website_line("PlayerNew"))
    };
    let pick = Msg::PickAccountMove(Some(("PlayerOld".into(), "PlayerNew".into())));
    send(&mut app, pick);
    assert!(!said(&app), "no website is set");
    app.saved_config.sync = Some(stat_tracker::config::SyncConfig {
        server_url: "https://crew.example".into(),
        token: "token".into(),
    });
    assert!(said(&app));
    app.page_state.account_move = None;
    assert!(!said(&app), "nothing is picked");
}

#[test]
fn a_pick_that_is_no_longer_saved_moves_nothing() {
    let (dir, mut app) = renamed_app();
    send(
        &mut app,
        Msg::PickAccountMove(Some(("PlayerOld".into(), "PlayerGone".into()))),
    );
    assert!(!card_texts(&app).iter().any(|t| t == "Move games"));
    send(&mut app, Msg::MoveAccountGames);
    assert!(read_commands(dir.path()).is_empty());
}

#[test]
fn the_offer_waits_for_a_tracker_that_still_has_the_old_names() {
    let (_dir, mut app) = renamed_app();
    let mut running = app.saved_config.clone();
    running.player_names = vec!["PlayerOld".into()];
    app.page_state = crate::settings_update::PageState::new(running, None, true);
    send(
        &mut app,
        Msg::PickAccountMove(Some(("PlayerOld".into(), "PlayerNew".into()))),
    );
    let texts = card_texts(&app);
    assert!(texts.iter().any(|t| t == RESTART_FIRST), "{texts:?}");
    assert!(!texts.iter().any(|t| t == "Move games"), "{texts:?}");
}
