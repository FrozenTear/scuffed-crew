//! "Delete all local match data" (S4): every copy of the games goes, the
//! settings-like files stay, and what cannot be deleted is named.

use super::tests::snap;
use super::*;
use crate::data_files::{DATA_FILES, Holds};

/// In every folder that mixes games with other things, a file of the
/// member's own (`~/Games/debug/run.sh`) included.
const NOT_GAMES: [&str; 3] = ["consent.json", "pending_deletes.json", "run.sh"];

/// One path per table entry (a real name for a prefix), with what is in it.
fn plant(dir: &Path) {
    for entry in DATA_FILES {
        let end = if entry.prefix { "20261028_1" } else { "" };
        let path = dir.join(format!("{}{end}", entry.name));
        match entry.holds {
            // Left to the test: the store is open, or broken.
            _ if entry.name == "stats.surrealkv" => {}
            // The marker of a dead swap sends the open to its recovery.
            _ if entry.name == idle_vacuum::SWAP_MARKER_FILE => {}
            Holds::Games if !entry.name.contains('.') || entry.prefix => {
                std::fs::create_dir_all(path.join("deep")).unwrap();
                std::fs::write(path.join("deep/games"), "games").unwrap();
            }
            Holds::GamesIn(children) => {
                let real = |child: &str| path.join(child.replace('*', "1_2"));
                std::fs::create_dir_all(real(children[0]).join("map_name")).unwrap();
                for child in &children[1..] {
                    std::fs::write(real(child), "games").unwrap();
                }
                for name in NOT_GAMES {
                    std::fs::write(path.join(name), "mine").unwrap();
                }
            }
            _ => std::fs::write(path, "x").unwrap(),
        }
    }
    std::fs::write(dir.join("keep-me.txt"), "mine").unwrap();
}

fn assert_only_the_games_went(dir: &Path) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let name = entry.file_name().into_string().unwrap();
        let games = crate::data_files::data_file(&name).is_some_and(|e| e.holds == Holds::Games);
        assert!(!games || name == "stats.surrealkv", "{name} is still there");
    }
    for entry in DATA_FILES.iter().filter(|e| e.holds == Holds::Other) {
        let end = if entry.prefix { "20261028_1" } else { "" };
        let name = format!("{}{end}", entry.name);
        assert!(dir.join(&name).exists(), "{name} is not game data");
    }
    for folder in ["training_crops", "debug", "shadow", "commands"] {
        let mut left: Vec<_> = std::fs::read_dir(dir.join(folder))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(left, NOT_GAMES, "{folder}");
    }
    assert!(dir.join("keep-me.txt").exists());
}

#[tokio::test]
async fn a_clear_of_an_open_store_removes_every_copy_of_the_games() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LocalStore::open(dir.path()).await.expect("open");
    store.insert_match(snap("s1", 3)).await.unwrap();
    store.delete_session("old").await.unwrap();
    plant(dir.path());
    std::fs::write(dir.path().join(idle_vacuum::SWAP_MARKER_FILE), "x").unwrap();
    store.clear_all_data().await.expect("clear");
    assert!(store.get_all_matches().await.unwrap().is_empty());
    // A local reset: nothing is left that deletes a game on the website.
    assert!(store.get_pending_tombstones().await.unwrap().is_empty());
    assert_only_the_games_went(dir.path());
}

#[test]
fn a_forced_clear_removes_every_copy_of_the_games() {
    let dir = tempfile::tempdir().expect("tempdir");
    plant(dir.path());
    std::fs::write(dir.path().join(idle_vacuum::SWAP_MARKER_FILE), "x").unwrap();
    std::fs::create_dir(dir.path().join("stats.surrealkv")).unwrap();
    std::fs::write(dir.path().join("stats.surrealkv/LOG"), "torn").unwrap();
    force_clear_data_dir(dir.path()).expect("clear");
    assert!(!dir.path().join("stats.surrealkv").exists());
    assert_only_the_games_went(dir.path());
}

/// A link may lead out of the folder, so it is not followed. It is named in
/// the error, and the clear still removes the rest.
#[cfg(unix)]
#[tokio::test]
async fn what_cannot_be_deleted_is_named_and_a_link_is_not_followed() {
    let outside = tempfile::tempdir().expect("tempdir");
    std::fs::write(outside.path().join("scoreboard.png"), "png").unwrap();
    for open in [true, false] {
        let dir = tempfile::tempdir().expect("tempdir");
        let kit = dir.path().join("report-kit");
        std::os::unix::fs::symlink(outside.path(), &kit).unwrap();
        // Inside a folder a link is unlinked, and its target stays.
        std::fs::create_dir_all(dir.path().join("debug/poll")).unwrap();
        std::os::unix::fs::symlink(outside.path(), dir.path().join("debug/poll/away")).unwrap();
        std::fs::write(dir.path().join("stat_reads.json"), "{}").unwrap();
        let cleared = if open {
            let store = LocalStore::open(dir.path()).await.expect("open");
            store.clear_all_data().await
        } else {
            force_clear_data_dir(dir.path())
        };
        let error = cleared.expect_err("the link is still there").to_string();
        assert!(error.contains(&kit.display().to_string()), "{error}");
        assert!(!error.contains("stat_reads"), "{error}");
        assert!(outside.path().join("scoreboard.png").exists());
        assert!(!dir.path().join("stat_reads.json").exists());
        assert!(!dir.path().join("debug").exists());
    }
}

/// SurrealKV keeps deleted rows in its files, so the emptied store goes too,
/// but never under a tracker that has it open.
#[tokio::test]
async fn no_text_of_a_deleted_game_stays_in_the_store_files() {
    let dir = tempfile::tempdir().expect("tempdir");
    let live = dir.path().join("stats.surrealkv");
    let store = LocalStore::open(dir.path()).await.expect("open");
    store.insert_match(snap("s1", 3)).await.unwrap();
    store.clear_all_data().await.expect("clear");

    let error = force_clear_data_dir(dir.path()).expect_err("open");
    assert!(error.to_string().contains("already open"), "{error}");
    assert!(live.exists());

    drop(store);
    assert!(wait_for_engine_close(dir.path(), std::time::Duration::from_secs(10)).await);
    force_clear_data_dir(dir.path()).expect("closed");
    assert!(!live.exists());
    let store = LocalStore::open(dir.path()).await.expect("a new store");
    assert!(store.get_all_matches().await.unwrap().is_empty());
}
