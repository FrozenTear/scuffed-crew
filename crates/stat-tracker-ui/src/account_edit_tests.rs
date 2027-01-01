use super::*;
use crate::chrome::texts_of;
use crate::model::EditField;
use stat_tracker::config::{Config, SyncConfig};
use stat_tracker::storage::{Snapshot, StoreCommand};

/// A live (not demo) app with two saved names and one game under PlayerOne,
/// open in Edit.
fn editing() -> (tempfile::TempDir, TrackerApp) {
    let (dir, mut app) = crate::fixtures::test_app();
    let mut matches = crate::fixtures_games::snapshot().matches;
    matches.retain(|m| m.session_id == crate::fixtures_games::NORMAL);
    matches.truncate(1);
    matches[0].account = Some("PlayerOne".into());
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
        player_names: vec!["PlayerTwo".into()],
        ..Config::default()
    };
    app.reload_games();
    assert_eq!(app.games.len(), 1);
    app.expanded = Some(app.games[0].row_key().to_string());
    let _ = app.update(Message::ToggleEdit);
    assert!(app.editing);
    (dir, app)
}

fn pick(app: &mut TrackerApp, name: Option<&str>) {
    let _ = app.update(Message::EditAccount(name.map(str::to_string)));
}

fn queued_account(app: &TrackerApp) -> Vec<Option<String>> {
    commands::queued(&app.data_dir)
        .into_iter()
        .filter_map(|c| match c {
            StoreCommand::SetGameAccount { account, .. } => Some(account),
            _ => None,
        })
        .collect()
}

#[test]
fn only_save_sends_the_pick_and_it_shows_at_once() {
    let (_dir, mut app) = editing();
    pick(&mut app, Some("PlayerTwo"));
    assert!(commands::queued(&app.data_dir).is_empty());
    let _ = app.update(Message::SaveEdit);
    assert_eq!(queued_account(&app), [Some("PlayerTwo".to_string())]);
    assert_eq!(
        commands::queued(&app.data_dir).len(),
        1,
        "no stat is sent or confirmed with it"
    );
    assert_eq!(app.games[0].account.as_deref(), Some("PlayerTwo"));
    assert_eq!(app.toast.as_deref(), Some("Account set to PlayerTwo"));
    assert!(!app.editing);
}

#[test]
fn a_stat_fix_and_an_account_save_together() {
    let (_dir, mut app) = editing();
    let _ = app.update(Message::EditField(EditField::Deaths, "39".into()));
    pick(&mut app, None);
    let _ = app.update(Message::SaveEdit);
    let queued = commands::queued(&app.data_dir);
    assert!(
        matches!(
            queued.as_slice(),
            [
                StoreCommand::EditMatch { edit, .. },
                StoreCommand::SetGameAccount { account: None, .. }
            ] if edit.deaths == Some(39)
        ),
        "{queued:?}"
    );
    assert_eq!(app.games[0].account, None);
    assert_eq!(
        app.toast.as_deref(),
        Some("Stats corrected. Set to no account")
    );
}

/// A stat that is no number keeps the form open, and the account waits too.
#[test]
fn a_bad_stat_or_the_same_account_sends_nothing() {
    let (_dir, mut app) = editing();
    pick(&mut app, Some("PlayerTwo"));
    let _ = app.update(Message::EditField(EditField::Damage, "12,345".into()));
    let _ = app.update(Message::SaveEdit);
    assert!(app.editing);
    assert!(commands::queued(&app.data_dir).is_empty());

    pick(&mut app, Some("playerone"));
    let _ = app.update(Message::SaveEdit);
    assert!(queued_account(&app).is_empty());
}

#[test]
fn the_row_needs_two_names_and_says_what_the_website_does() {
    let (_dir, mut app) = editing();
    let texts = |app: &TrackerApp| row(app, &app.games[0]).map(texts_of);
    let before = texts(&app).expect("a row");
    assert!(!before.iter().any(|t| t == STAYS), "{before:?}");

    pick(&mut app, None);
    let offline = texts(&app).expect("a row");
    assert!(offline.iter().any(|t| t == STAYS), "{offline:?}");
    assert!(!offline.iter().any(|t| t == SITE_KEEPS), "{offline:?}");
    app.saved_config.sync = Some(SyncConfig {
        server_url: "https://crew.example".into(),
        token: "token".into(),
    });
    let linked = texts(&app).expect("a row");
    assert!(linked.iter().any(|t| t == SITE_KEEPS), "{linked:?}");

    app.saved_config.player_names.clear();
    assert!(texts(&app).is_none());
}
