//! `ui_state.json` and `seasons.json`: a write never leaves half a file
//! (Q38), and saving another setting does not choose a season (Q64).

use std::path::Path;

use scuffed_types::Season;

use crate::app::{Message, TrackerApp};
use crate::model::SeasonSel;
use crate::seasons::{
    cache_path, load_cache, load_companion_during_games, load_ui_state, resolve_selection,
    save_companion_during_games, save_last_seen_version, save_overlay_hidden_key,
    save_overlay_hotkey, save_page_keys, save_ui_state, ui_state_path, write_cache,
};

fn seasons(current: &str) -> Vec<Season> {
    let mut list: Vec<Season> =
        serde_json::from_str(crate::fixtures::sample_seasons_json()).expect("sample seasons");
    for season in &mut list {
        season.is_current = season.id == current;
    }
    list
}

fn picked(id: &str) -> SeasonSel {
    SeasonSel::Season(id.into())
}

#[test]
fn saving_another_setting_does_not_choose_a_season() {
    let savers: [Saver; 5] = [
        |dir| save_overlay_hidden_key(dir, None),
        |dir| save_overlay_hotkey(dir, &Default::default()),
        |dir| save_companion_during_games(dir, false),
        |dir| save_last_seen_version(dir, "0.8.0"),
        |dir| save_page_keys(dir, &Default::default()),
    ];
    for (at, save) in savers.into_iter().enumerate() {
        let dir = tempfile::tempdir().unwrap();
        save(dir.path()).unwrap();
        assert!(ui_state_path(dir.path()).exists());
        assert_eq!(load_ui_state(dir.path()), None, "saver {at}");
        assert_eq!(
            resolve_selection(load_ui_state(dir.path()), &seasons("season-17")),
            picked("season-17")
        );
        // All time is a choice, and it stays one.
        save_ui_state(dir.path(), &SeasonSel::AllTime).unwrap();
        save(dir.path()).unwrap();
        assert_eq!(load_ui_state(dir.path()), Some(SeasonSel::AllTime));
    }
}

/// A file of an older version, which wrote `null` for All time.
#[test]
fn a_stored_null_is_still_all_time() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(ui_state_path(dir.path()), r#"{"season": null}"#).unwrap();
    assert_eq!(load_ui_state(dir.path()), Some(SeasonSel::AllTime));
}

fn start(dir: &Path) -> TrackerApp {
    let mut app = TrackerApp::new(crate::fixtures::test_cli(dir)).0;
    app.fixture = None;
    app
}

fn fetched(app: &mut TrackerApp, list: Vec<Season>) {
    let _ = app.update(Message::SeasonsFetched(Ok(list)));
}

/// The current season is shown from the first fetch on, in the next run, and
/// when the next season starts.
#[test]
fn the_default_follows_the_current_season() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = start(dir.path());
    app.seasons.seasons.clear();
    app.season = SeasonSel::AllTime;
    fetched(&mut app, seasons("season-16"));
    assert_eq!(app.season, picked("season-16"));
    fetched(&mut app, seasons("season-17"));
    assert_eq!(app.season, picked("season-17"));
    let mut next = seasons("season-17");
    next.retain(|season| season.id == "season-16");
    fetched(&mut app, next);
    assert_eq!(app.season, SeasonSel::AllTime, "no season is current");
    assert_eq!(load_ui_state(dir.path()), None, "a default is not stored");

    // The next run.
    write_cache(dir.path(), &seasons("season-17")).unwrap();
    let list = load_cache(dir.path()).seasons;
    assert_eq!(
        resolve_selection(load_ui_state(dir.path()), &list),
        picked("season-17")
    );
}

#[test]
fn a_fetch_keeps_what_the_member_chose() {
    for choice in [SeasonSel::AllTime, picked("season-16")] {
        let dir = tempfile::tempdir().unwrap();
        let mut app = start(dir.path());
        let _ = app.update(Message::SelectSeason(choice.clone()));
        fetched(&mut app, seasons("season-17"));
        assert_eq!(app.season, choice);
        // Also when the choice could not be stored.
        std::fs::remove_file(ui_state_path(dir.path())).unwrap();
        fetched(&mut app, seasons("season-17"));
        assert_eq!(app.season, choice);
    }
}

type Saver = fn(&Path) -> std::io::Result<()>;

/// Both files, each with its writer.
fn writers() -> [(std::path::PathBuf, Saver); 2] {
    [
        (ui_state_path(Path::new("")), |dir| {
            save_companion_during_games(dir, false)
        }),
        (cache_path(Path::new("")), |dir| {
            write_cache(dir, &seasons("season-16"))
        }),
    ]
}

#[test]
fn a_failed_write_leaves_the_old_file_whole() {
    for (name, write) in writers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(&name);
        std::fs::write(&path, r#"{"season": "s5"}"#).unwrap();
        // A folder in the way of the temp file.
        let tmp = path.with_extension("json.tmp");
        std::fs::create_dir(&tmp).unwrap();
        assert!(write(dir.path()).is_err(), "{name:?}");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            r#"{"season": "s5"}"#
        );
    }
}

/// A reader that has the old file open still sees all of it, and the new
/// file is private like the one before.
#[cfg(unix)]
#[test]
fn a_write_replaces_the_file_in_one_step() {
    use std::io::Read;
    use std::os::unix::fs::PermissionsExt;
    for (name, write) in writers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(&name);
        std::fs::write(&path, r#"{"season": "s5"}"#).unwrap();
        // Left by a write cut short.
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, "{").unwrap();
        let mut open = std::fs::File::open(&path).unwrap();
        write(dir.path()).unwrap();
        let mut old = String::new();
        open.read_to_string(&mut old).unwrap();
        assert_eq!(old, r#"{"season": "s5"}"#, "{name:?}");
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "{name:?}");
        assert!(!tmp.exists(), "{name:?}");
        let tmp = tmp.file_name().unwrap().to_str().unwrap();
        assert!(stat_tracker::data_files::is_tracker_data_name(tmp), "{tmp}");
    }
    let dir = tempfile::tempdir().unwrap();
    save_ui_state(dir.path(), &picked("s5")).unwrap();
    save_companion_during_games(dir.path(), false).unwrap();
    assert_eq!(load_ui_state(dir.path()), Some(picked("s5")));
    assert!(!load_companion_during_games(dir.path()));
}
