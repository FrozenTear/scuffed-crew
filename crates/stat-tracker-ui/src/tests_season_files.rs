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

/// A start with `list` cached. The demo window drops a cached list itself.
fn start_with(dir: &Path, list: Vec<Season>) -> TrackerApp {
    let mut app = start(dir);
    app.season = resolve_selection(load_ui_state(dir), &list);
    app.seasons.seasons = list;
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
    let mut app = start_with(dir.path(), Vec::new());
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

/// The stored season is gone from the website: the default is shown and it is
/// followed, as the Companion does, until the stored one is back.
#[test]
fn a_stored_season_that_is_gone_leaves_the_default_in_charge() {
    let dir = tempfile::tempdir().unwrap();
    save_ui_state(dir.path(), &picked("s-old")).unwrap();
    let mut app = start_with(dir.path(), seasons("season-16"));
    assert_eq!(app.season, picked("season-16"));
    let mut back = seasons("season-17");
    back[0].id = "s-old".into();
    back[0].is_current = false;
    for (list, wanted) in [(seasons("season-17"), "season-17"), (back, "s-old")] {
        fetched(&mut app, list.clone());
        assert_eq!(app.season, picked(wanted));
        assert_eq!(
            resolve_selection(load_ui_state(dir.path()), &list),
            app.season
        );
    }
    assert_eq!(load_ui_state(dir.path()), Some(picked("s-old")));
}

/// With no cached list the app starts on All time. The first fetch brings
/// the stored season back.
#[test]
fn a_stored_season_comes_back_with_the_first_list() {
    let dir = tempfile::tempdir().unwrap();
    save_ui_state(dir.path(), &picked("season-16")).unwrap();
    let mut app = start_with(dir.path(), Vec::new());
    fetched(&mut app, seasons("season-17"));
    assert_eq!(app.season, picked("season-16"));
}

/// The "need a look" and Review chips change the season on screen only.
#[test]
fn a_chip_does_not_choose_a_season() {
    for stored in [None, Some(picked("season-16"))] {
        let dir = tempfile::tempdir().unwrap();
        if let Some(sel) = &stored {
            save_ui_state(dir.path(), sel).unwrap();
        }
        for review in [None, Some("season-17".to_string())] {
            let mut app = start_with(dir.path(), seasons("season-17"));
            let shown = review.clone().map_or(SeasonSel::AllTime, SeasonSel::Season);
            let _ = app.update(match review {
                None => crate::nav::chip_message(),
                some => Message::Pages(crate::tab_bits::PageMsg::Review(some)),
            });
            assert_eq!(app.season, shown);
            fetched(&mut app, seasons("season-17"));
            assert_eq!(app.season, shown, "a fetch leaves the list alone");
            assert_eq!(load_ui_state(dir.path()), stored);
        }
    }
    // Clicked before the first list came in.
    let dir = tempfile::tempdir().unwrap();
    let mut app = start_with(dir.path(), Vec::new());
    let _ = app.update(crate::nav::chip_message());
    fetched(&mut app, seasons("season-17"));
    assert_eq!(app.season, SeasonSel::AllTime);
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

/// A link stays a link, and the file behind it gets the new text.
#[cfg(unix)]
#[test]
fn a_write_goes_through_a_symlink() {
    for (name, write) in writers() {
        let dir = tempfile::tempdir().unwrap();
        let real = tempfile::tempdir().unwrap();
        let target = real.path().join("mine.json");
        std::fs::write(&target, "{}").unwrap();
        let path = dir.path().join(&name);
        std::os::unix::fs::symlink(&target, &path).unwrap();
        write(dir.path()).unwrap();
        assert_eq!(std::fs::read_link(&path).unwrap(), target, "{name:?}");
        assert_ne!(std::fs::read_to_string(&target).unwrap(), "{}");
        for folder in [&dir, &real] {
            let files = std::fs::read_dir(folder.path()).unwrap().count();
            assert_eq!(files, 1, "no temp file is left");
        }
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
