//! The tracker data names "Remove saved games" deletes (`uninstall.rs`).

use crate::uninstall::is_tracker_data_name;

#[test]
fn store_backups_are_tracker_data() {
    for name in [
        "stats.surrealkv",
        "stats.surrealkv.pre-vacuum-20261028_223456",
        "stats.surrealkv.pre-timeline-20261029_101500",
        "stats.surrealkv.pre-timeline-20261029_101500.partial",
        "stats.surrealkv.pre-timeline-20261029_101500.pending",
        "matches.jsonl",
        "live_snapshot.json",
        "tracker.sock",
        "companion_game.json",
    ] {
        assert!(is_tracker_data_name(name), "{name}");
    }
    for name in ["keep-me.txt", "stats.surrealkv-other", "other-app"] {
        assert!(!is_tracker_data_name(name), "{name}");
    }
}

/// The size the last vacuum left (`vacuum.last-size`, the auto-vacuum's
/// regrowth check) goes with the saved games, in both uninstallers.
#[test]
fn both_uninstallers_remove_the_last_vacuum_size() {
    assert_eq!(
        stat_tracker::storage::maintain::LAST_VACUUM_SIZE_FILE,
        "vacuum.last-size"
    );
    assert!(is_tracker_data_name("vacuum.last-size"));
    let sh = include_str!("../../stat-tracker/dist/uninstall.sh");
    assert!(sh.contains("|vacuum.last-size|"), "dist/uninstall.sh");
}

/// The store owner lock and the vacuum swap marker go with the saved games,
/// in both uninstallers.
#[test]
fn both_uninstallers_remove_the_store_owner_and_swap_marker() {
    assert_eq!(stat_tracker::storage::STORE_OWNER_LOCK, "stats.owner");
    assert_eq!(
        stat_tracker::storage::idle_vacuum::SWAP_MARKER_FILE,
        "vacuum.swap"
    );
    assert!(is_tracker_data_name("stats.owner"));
    assert!(is_tracker_data_name("vacuum.swap"));
    let sh = include_str!("../../stat-tracker/dist/uninstall.sh");
    assert!(sh.contains("|stats.owner|"), "dist/uninstall.sh");
    assert!(sh.contains("|vacuum.swap|"), "dist/uninstall.sh");
}

/// The shell uninstaller keeps the same list (dist/uninstall.sh).
#[test]
fn the_shell_uninstaller_removes_the_timeline_backups_too() {
    let sh = include_str!("../../stat-tracker/dist/uninstall.sh");
    // Both match every `stats.surrealkv.pre-*` backup (vacuum, hero
    // timeline, a half-done `.partial` copy and its `.pending` note).
    assert!(sh.contains("        stats.surrealkv.pre-*)\n"));
}

/// The training crop folder (`<data_dir>/training_crops/`: waiting crops,
/// game tokens, owner, consent, status and the delete marker) goes with
/// the saved games, in both uninstallers, and the shell prompt names it.
#[test]
fn both_uninstallers_remove_the_training_crops() {
    assert!(is_tracker_data_name("training_crops"));
    let sh = include_str!("../../stat-tracker/dist/uninstall.sh");
    let start = sh.find("tracker_data_name() {").expect("the shell list");
    let end = start + sh[start..].find("\n}\n").expect("end of the shell list");
    let list = &sh[start..end];
    let names: Vec<&str> = list
        .split(['|', ')', '\\', '\n', ' '])
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .collect();
    assert!(names.contains(&"training_crops"), "{list}");
    let prompt = sh
        .lines()
        .find(|line| line.contains("Also delete local data"))
        .expect("the purge prompt");
    assert!(prompt.contains("training crops"), "{prompt}");
}

/// Neither uninstaller deletes the reader packs (`templates`) or the
/// folders sync kept aside (`templates-kept`); the member deletes those.
#[test]
fn both_uninstallers_skip_the_reader_packs_and_the_kept_folders() {
    let sh = include_str!("../../stat-tracker/dist/uninstall.sh");
    let start = sh.find("tracker_data_name() {").expect("the shell list");
    let end = start + sh[start..].find("\n}\n").expect("end of the shell list");
    let list = &sh[start..end];
    let names: Vec<&str> = list
        .split(['|', ')', '\\', '\n', ' '])
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .collect();
    for name in ["templates", "templates-kept"] {
        assert!(!is_tracker_data_name(name), "{name}");
        assert!(!names.contains(&name), "{name} in {list}");
        assert!(
            !names
                .iter()
                .any(|pattern| pattern.ends_with('*')
                    && name.starts_with(pattern.trim_end_matches('*'))),
            "{name} in {list}"
        );
    }
}
