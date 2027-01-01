//! The tracker data names "Remove saved games" deletes: the app takes them
//! from `stat_tracker::data_files`, `dist/uninstall.sh` keeps its own list.

use std::collections::BTreeSet;

use stat_tracker::data_files::{COMMON_FOLDERS, DATA_FILES, is_tracker_data_name};

const UNINSTALL_SH: &str = include_str!("../../stat-tracker/dist/uninstall.sh");

/// The `case` patterns of `tracker_data_name` in `dist/uninstall.sh`.
fn shell_names() -> BTreeSet<String> {
    let start = UNINSTALL_SH
        .find("tracker_data_name() {")
        .expect("the shell list");
    let list = &UNINSTALL_SH[start..];
    let list = &list[..list.find("\n}\n").expect("end of the shell list")];
    let (_, list) = list.split_once("case \"$1\" in").expect("one case");
    let (list, rest) = list.split_once(')').expect("the patterns end");
    assert_eq!(
        rest.split_whitespace().collect::<Vec<_>>().join(" "),
        "return 0 ;; esac return 1",
        "one pattern list, so this test reads all of it"
    );
    list.split(['|', '\\', '\n', ' '])
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .collect()
}

#[test]
fn both_uninstallers_remove_the_same_names() {
    let table: BTreeSet<String> = DATA_FILES
        .iter()
        .filter(|entry| entry.purge)
        .map(|entry| format!("{}{}", entry.name, if entry.prefix { "*" } else { "" }))
        .collect();
    let shell = shell_names();
    assert_eq!(
        shell.difference(&table).collect::<Vec<_>>(),
        Vec::<&String>::new(),
        "in dist/uninstall.sh only"
    );
    assert_eq!(
        table.difference(&shell).collect::<Vec<_>>(),
        Vec::<&String>::new(),
        "in stat-tracker-core/src/data_files.rs only"
    );
}

/// S14: the folders with a common name, and what goes from a shared one.
#[test]
fn both_uninstallers_remove_the_same_children_of_common_folders() {
    let (_, list) = UNINSTALL_SH
        .split_once("common_folder_children() {")
        .expect("the shell list");
    let (_, list) = list.split_once("case \"$1\" in").expect("one case");
    let (list, _) = list.split_once("*) return 1").expect("the last branch");
    let shell: Vec<(String, Vec<String>)> = list
        .split(";;")
        .filter_map(|branch| branch.split_once(')'))
        .map(|(folder, body)| {
            let children = body
                .split('\'')
                .skip(1)
                .step_by(2)
                .filter(|text| *text != "%s\\n")
                .map(str::to_string)
                .collect();
            (folder.trim().to_string(), children)
        })
        .collect();
    let table: Vec<(String, Vec<String>)> = COMMON_FOLDERS
        .iter()
        .map(|(folder, children)| {
            let children = children.iter().map(|child| child.to_string()).collect();
            (folder.to_string(), children)
        })
        .collect();
    assert_eq!(shell, table);
}

/// S5: names both uninstallers used to leave behind.
#[test]
fn the_screen_share_permission_and_the_small_files_go_too() {
    for name in [
        "stats.surrealkv",
        "stats.surrealkv.pre-vacuum-20261028_223456",
        "stats.surrealkv.pre-timeline-20261029_101500.partial",
        "screencast-restore-token",
        "screencast-restore-token.tmp",
        "screencast-restore-token-window",
        "perf.log",
        "perf.log.1",
        "pregame-summary.log",
        "stat_reads.json",
        "pregame_open_game.json",
        "queue_title_held.json",
        "seasons.json",
        "kwin_focus.js",
        "companion_page.json",
        "companion_page.json.4711.0.tmp",
        "companion.pid",
        "companion_toggle",
        "companion_next",
    ] {
        assert!(is_tracker_data_name(name), "{name}");
    }
    for name in ["keep-me.txt", "stats.surrealkv-other", "other-app"] {
        assert!(!is_tracker_data_name(name), "{name}");
    }
}

/// The shell prompt names the training crops, which are pictures, and the
/// saved permission to record the screen.
#[test]
fn the_shell_prompt_names_the_crops_and_the_screen_share_permission() {
    let prompt = UNINSTALL_SH
        .lines()
        .find(|line| line.contains("Also delete local data"))
        .expect("the purge prompt");
    assert!(prompt.contains("training crops"), "{prompt}");
    assert!(prompt.contains("screen-share permission"), "{prompt}");
}

/// Neither uninstaller deletes the reader packs (`templates`) or the
/// folders sync kept aside (`templates-kept`); the member deletes those.
#[test]
fn both_uninstallers_skip_the_reader_packs_and_the_kept_folders() {
    let shell = shell_names();
    for name in ["templates", "templates-kept"] {
        assert!(!is_tracker_data_name(name), "{name}");
        assert!(
            !shell.iter().any(|pattern| pattern == name
                || pattern
                    .strip_suffix('*')
                    .is_some_and(|start| name.starts_with(start))),
            "{name}"
        );
    }
}
