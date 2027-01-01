//! Every direct child of the saved-games folder (`data_dir`) that the
//! tracker, the desktop app, the Companion, the updater or the installer
//! writes. One table for three jobs:
//!
//! - the start tightens the modes of these entries only ([`tighten_data_dir`]);
//! - "Delete all local match data" removes what [`Holds`] games;
//! - "Remove saved games" on uninstall removes [`is_tracker_data_name`].
//!   The shell uninstaller keeps the same names in `tracker_data_name`
//!   (`dist/uninstall.sh`); a test in the desktop app compares the two.
//!
//! `data_dir` can be a folder that also holds other things (`~/Games`), so a
//! name that is not here is not ours. A test in `scuffed-stat-tracker`
//! (`tests_data_files.rs`) fails when code joins a name to `data_dir` that is
//! missing here.

use std::path::Path;

use crate::fs_mode::{tighten_private_dir, tighten_private_tree};

/// What an entry says about the member's games.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holds {
    /// Games, or parts of them: rows, pictures, logs with stats.
    Games,
    /// A folder that mixes both, or has a common name another program may
    /// use too: only these children are games of ours. One `*` in a name
    /// stands for any text ([`child_matches`]).
    GamesIn(&'static [&'static str]),
    /// No games: choices, sync state, permissions, locks, packs.
    Other,
}

/// One direct child of the saved-games folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DataFile {
    /// The name, or its start when `prefix` is set.
    pub name: &'static str,
    pub prefix: bool,
    pub holds: Holds,
    /// Uninstall removes it with the saved games.
    pub purge: bool,
}

/// True when `name` is what a [`Holds::GamesIn`] pattern describes.
pub fn child_matches(pattern: &str, name: &str) -> bool {
    match pattern.split_once('*') {
        Some((start, end)) => {
            name.len() >= start.len() + end.len() && name.starts_with(start) && name.ends_with(end)
        }
        None => name == pattern,
    }
}

impl DataFile {
    pub fn matches(&self, name: &str) -> bool {
        if self.prefix {
            name.starts_with(self.name)
        } else {
            name == self.name
        }
    }
}

const fn file(name: &'static str, holds: Holds) -> DataFile {
    DataFile {
        name,
        prefix: false,
        holds,
        purge: true,
    }
}

const fn games(name: &'static str) -> DataFile {
    file(name, Holds::Games)
}

const fn other(name: &'static str) -> DataFile {
    file(name, Holds::Other)
}

const fn starting(entry: DataFile) -> DataFile {
    DataFile {
        prefix: true,
        ..entry
    }
}

/// Ours, but "Remove saved games" leaves it.
const fn kept(name: &'static str) -> DataFile {
    DataFile {
        purge: false,
        ..other(name)
    }
}

/// What the tracker writes in `debug/`, today or in an older version.
const DEBUG_CHILDREN: &[&str] = &[
    "accepted",
    "rejected",
    "mapmiss",
    "mapcrops",
    "poll",
    "pregame",
    "portal-compare",
    "unrecorded_games.jsonl",
    "removed_kits.jsonl",
    "crop.png",
    "preprocessed.png",
    "row_*.png",
    "00_original.png",
    "01_hsv_masked.png",
    "02_grayscale.png",
    "03_sauvola_binary.png",
    "04_final.png",
    // Older versions.
    "01_grayscale.png",
    "02_contrast_enhanced.png",
    "04_morphological_close.png",
];

/// What the app queues in `commands/`.
const COMMAND_CHILDREN: &[&str] = &["cmd_*.json", "cmd_*.json.tmp"];

/// What the extra readers write in `shadow/`.
const SHADOW_CHILDREN: &[&str] = &[
    "digits.jsonl",
    "digits.jsonl.1",
    "heroes.jsonl",
    "heroes.jsonl.1",
];

/// Folders in [`DATA_FILES`] with a common name, and the children that are
/// surely the tracker's. In a saved-games folder shared with other things an
/// uninstall removes only these (S14). `portraits` can hold pictures that
/// are not ours, and `tessdata` is ours only in the default folder. The shell
/// uninstaller keeps the same lists in `common_folder_children`.
pub const COMMON_FOLDERS: &[(&str, &[&str])] = &[
    ("commands", COMMAND_CHILDREN),
    ("debug", DEBUG_CHILDREN),
    ("shadow", SHADOW_CHILDREN),
    ("portraits", &[".seed-geometry"]),
    ("tessdata", &[]),
];

/// The children an uninstall removes from the folder `name` in `data_dir`.
/// `None`: the whole folder goes, for a name only the tracker uses, and for
/// every name in a `data_dir` that is called after the tracker.
pub fn shared_folder_children(data_dir: &Path, name: &str) -> Option<&'static [&'static str]> {
    if data_dir.ends_with("scuffed-stat-tracker") {
        return None;
    }
    COMMON_FOLDERS
        .iter()
        .find(|(folder, _)| *folder == name)
        .map(|(_, children)| *children)
}

/// The folder of what the tracker learned about the member.
pub const PRIVATE_DIR: &str = "private";

/// The folders in [`PRIVATE_DIR`] with pictures of the member's own name and
/// of hero portraits. The two readers name them too; a test of the delete in
/// the desktop app compares.
pub const LEARNED_DIRS: &[&str] = &["own-name", "hud-own-hero"];

pub const DATA_FILES: &[DataFile] = &[
    // The store, its backups (`pre-vacuum-`, `pre-timeline-`) and exports.
    games("stats.surrealkv"),
    starting(games("stats.surrealkv.pre-")),
    games("vacuum.tmp"),
    games("vacuum.last-size"),
    games("vacuum.swap"),
    other("stats.owner"),
    games("live_snapshot.json"),
    games("live_snapshot.json.tmp"),
    games("matches.jsonl"),
    games("matches.jsonl.tmp"),
    // Queued edits and deletes from the app.
    file("commands", Holds::GamesIn(COMMAND_CHILDREN)),
    // The game being recorded.
    games("active_game.json"),
    games("active_game.json.tmp"),
    games("stat_reads.json"),
    games("stat_reads.json.tmp"),
    games("pregame_open_game.json"),
    games("pregame_open_game.json.tmp"),
    games("queue_title_held.json"),
    games("queue_title_held.json.tmp"),
    games("pregame-summary.log"),
    games("pregame-summary.log.tmp"),
    // Pictures, reads and logs of games. `daemon.log` has a stat line per Tab.
    games("report-kit"),
    file("debug", Holds::GamesIn(DEBUG_CHILDREN)),
    file("shadow", Holds::GamesIn(SHADOW_CHILDREN)),
    games("mouse-summaries"),
    games("mouse_status.json"),
    games("daemon.log"),
    games("daemon.log.1"),
    // Unsent crops go. The consent, the owner and the deletes still owed to
    // the website stay.
    file(
        "training_crops",
        Holds::GamesIn(&["outbox", "game_tokens.json", "game_tokens.json.tmp"]),
    ),
    // The Companion's memory of the current game.
    games("companion_game.json"),
    games("companion_game.json.tmp"),
    games("companion_hud_hero.json"),
    games("companion_hud_hero.json.tmp"),
    games("companion_lock_session.json"),
    games("companion_lock_session.json.tmp"),
    // The Companion's page, process and file triggers.
    other("companion_page.json"),
    starting(other("companion_page.json.")),
    other("companion.pid"),
    other("companion_toggle"),
    other("companion_next"),
    other("companion_prev"),
    other("companion_safe"),
    // The app: its state, and its lock when there is no runtime folder.
    other("ui_state.json"),
    other("ui_state.json.tmp"),
    other("seasons.json"),
    other("seasons.json.tmp"),
    other("show_window"),
    other("quit_window"),
    other("scuffed-stat-tracker-gui.lock"),
    other("update-install.log"),
    // The tracker process.
    other("daemon.pid"),
    other("tracker.sock"),
    other("run.marker"),
    other("run.marker.tmp"),
    other("last_crash.marker"),
    other("perf.log"),
    other("perf.log.1"),
    other("ocr_switch.json"),
    other("ocr_switch.json.tmp"),
    other("sync_auth.json"),
    other("sync_auth.json.tmp"),
    other("kwin_focus.js"),
    other(".write-probe"),
    // The screen-share permission. "Delete all local match data" removes it
    // on its own (`capture::remove_restore_token`).
    other("screencast-restore-token"),
    other("screencast-restore-token.tmp"),
    other("screencast-restore-token-window"),
    other("screencast-restore-token-window.tmp"),
    // Reader files and the member's answers about them.
    other("portraits"),
    other("tessdata"),
    other("vision-size-asks.json"),
    starting(other("vision-size-asks.json.unreadable-")),
    starting(other(".vision-size-asks.json.")),
    // Never purge these two: `templates-kept` holds pack folders the member
    // placed or edited by hand, which pack sync moved aside.
    kept("templates"),
    kept("templates-kept"),
    // Every uninstall removes our folders in it, with the games kept or not.
    // Other files in it stay.
    kept(PRIVATE_DIR),
    // The default folder is also `share/scuffed-stat-tracker` of a
    // `~/.local` install. The uninstaller removes this one with the program.
    kept("install-manifest.txt"),
];

/// The table entry for a direct child of the saved-games folder.
pub fn data_file(name: &str) -> Option<&'static DataFile> {
    DATA_FILES.iter().find(|entry| entry.matches(name))
}

/// True when "Remove saved games" on uninstall deletes `name`.
pub fn is_tracker_data_name(name: &str) -> bool {
    data_file(name).is_some_and(|entry| entry.purge)
}

/// Make the tracker's own entries in `data_dir` private to the owner. Other
/// files, and links, are left as they are. The folder itself changes only
/// when nothing else is in it ([`tighten_data_dir_root`]).
pub fn tighten_data_dir(data_dir: &Path) {
    let Ok(entries) = std::fs::read_dir(data_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let ours = entry.file_name().to_str().and_then(data_file).is_some();
        let plain = entry
            .file_type()
            .is_ok_and(|kind| kind.is_dir() || kind.is_file());
        if ours && plain {
            tighten_private_tree(&entry.path());
        }
    }
    tighten_data_dir_root(data_dir);
}

/// Mode 0700 on `data_dir` itself, but only when every entry in it is the
/// tracker's: a folder shared with other things keeps its mode.
pub fn tighten_data_dir_root(data_dir: &Path) {
    let Ok(mut entries) = std::fs::read_dir(data_dir) else {
        return;
    };
    let only_ours = entries.all(|entry| {
        entry.is_ok_and(|entry| entry.file_name().to_str().and_then(data_file).is_some())
    });
    if only_ours {
        tighten_private_dir(data_dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_name_is_listed_twice() {
        for (at, entry) in DATA_FILES.iter().enumerate() {
            for later in &DATA_FILES[at + 1..] {
                assert!(
                    !(entry.matches(later.name) || later.matches(entry.name)),
                    "{} and {}",
                    entry.name,
                    later.name
                );
            }
        }
    }

    #[test]
    fn a_star_in_a_child_name_stands_for_any_text() {
        assert!(child_matches("row_*.png", "row_07.png"));
        assert!(!child_matches("row_*.png", "arrow_07.png"));
        assert!(!child_matches("cmd_*.json", "cmd_1_2.json.tmp"));
        assert!(!child_matches("a*a", "a"));
        assert!(!child_matches("poll", "polls"));
    }

    #[test]
    fn packs_and_foreign_names_are_never_purged() {
        for name in [
            "templates",
            "templates-kept",
            "private",
            "keep-me.txt",
            "stats.surrealkv-other",
            "config.toml",
        ] {
            assert!(!is_tracker_data_name(name), "{name}");
        }
        assert!(is_tracker_data_name(
            "stats.surrealkv.pre-vacuum-20261028_223456"
        ));
        assert!(is_tracker_data_name("screencast-restore-token-window"));
    }

    #[cfg(unix)]
    mod modes {
        use super::*;
        use std::fs::{Permissions, create_dir_all, metadata, set_permissions, write};
        use std::os::unix::fs::PermissionsExt;

        fn mode(path: &Path) -> u32 {
            metadata(path).unwrap().permissions().mode() & 0o777
        }

        fn put(path: &Path, mode: u32) {
            create_dir_all(path.parent().unwrap()).unwrap();
            write(path, b"x").unwrap();
            set_permissions(path, Permissions::from_mode(mode)).unwrap();
        }

        fn chmod(path: &Path, mode: u32) {
            set_permissions(path, Permissions::from_mode(mode)).unwrap();
        }

        /// S1: `data_dir = "~/Games"` with a game and a shared folder in it.
        #[test]
        fn a_shared_folder_keeps_its_own_files_and_mode() {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            let game = root.join("doom/doom.x86_64");
            let shared = root.join("notes.txt");
            let db = root.join("stats.surrealkv/LOG");
            let kit = root.join("report-kit/s1/scoreboard.png");
            // `debug` may be someone else's: its programs must still start.
            let tool = root.join("debug/run.sh");
            put(&game, 0o755);
            put(&shared, 0o664);
            put(&db, 0o644);
            put(&kit, 0o644);
            put(&tool, 0o755);
            for (path, m) in [
                ("doom", 0o775),
                ("stats.surrealkv", 0o755),
                ("debug", 0o755),
            ] {
                chmod(&root.join(path), m);
            }
            let outside = tempfile::tempdir().unwrap();
            let target = outside.path().join("shadow.txt");
            put(&target, 0o644);
            std::os::unix::fs::symlink(outside.path(), root.join("shadow")).unwrap();
            chmod(outside.path(), 0o755);
            chmod(root, 0o775);

            tighten_data_dir(root);

            assert_eq!(mode(&game), 0o755);
            assert_eq!(mode(&root.join("doom")), 0o775);
            assert_eq!(mode(&shared), 0o664);
            assert_eq!(mode(root), 0o775);
            assert_eq!(mode(&db), 0o600);
            assert_eq!(mode(&root.join("stats.surrealkv")), 0o700);
            assert_eq!(mode(&kit), 0o600);
            assert_eq!(mode(&tool), 0o700);
            assert_eq!(mode(&root.join("debug")), 0o700);
            assert_eq!(mode(outside.path()), 0o755);
            assert_eq!(mode(&target), 0o644);
        }

        #[test]
        fn a_folder_with_only_our_entries_becomes_private() {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            put(&root.join("matches.jsonl"), 0o644);
            put(&root.join("templates/pack-versions.json"), 0o644);
            put(&root.join("install-manifest.txt"), 0o644);
            chmod(root, 0o755);
            tighten_data_dir(root);
            assert_eq!(mode(root), 0o700);
            assert_eq!(mode(&root.join("matches.jsonl")), 0o600);
        }
    }
}
