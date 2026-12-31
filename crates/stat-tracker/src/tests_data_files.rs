//! Every name the tracker crates write in the saved-games folder is in
//! `stat_tracker_core::data_files` (S1, S4, S5): a name missing there keeps
//! loose modes, survives "Delete all local match data" and survives an
//! uninstall.
//!
//! The source scan reads the production code of the three crates and checks
//! the first name joined to `data_dir`, the name the folder has everywhere
//! but in [`OTHER_RECEIVERS`]. Call it `data_dir` in new code too, or the
//! scan does not see the write. A second test runs real writers, for the
//! temporary names a scan can miss.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::data_files::{DATA_FILES, Holds, child_matches, data_file};

/// Files that call the saved-games folder `dir`.
const OTHER_RECEIVERS: &[&str] = &[
    "stat-tracker/src/daemon/pregame_dump/queue_held.rs",
    "stat-tracker-core/src/perf_log.rs",
];

const TOKENS: &[&str] = &[
    "screencast-restore-token",
    "screencast-restore-token-window",
    "screencast-restore-token.tmp",
    "screencast-restore-token-window.tmp",
];
const BACKUPS: &[&str] = &["stats.surrealkv.pre-"];
const COMPANION_KEYS: &[&str] = &["companion_next", "companion_prev", "companion_safe"];

/// Joins of a name held in a variable, checked by hand: file, argument and
/// names it can be. Add a line only after a look at where the name is from.
const VARIABLES: &[(&str, &str, &[&str])] = &[
    ("stat-tracker/src/capture/stream/token.rs", "file", TOKENS),
    (
        "stat-tracker/src/capture/stream/token.rs",
        "format!(\"{file}.tmp\")",
        TOKENS,
    ),
    ("stat-tracker/src/storage/idle_vacuum.rs", "name", BACKUPS),
    (
        "stat-tracker/src/storage/migrate_timeline.rs",
        "name",
        BACKUPS,
    ),
    (
        "stat-tracker/src/storage/migrate_timeline.rs",
        "copy",
        BACKUPS,
    ),
    (
        "stat-tracker/src/storage/migrate_timeline.rs",
        "format!(\"{name}.partial\")",
        BACKUPS,
    ),
    (
        "stat-tracker-ui/src/companion_keys.rs",
        "name",
        COMPANION_KEYS,
    ),
    // Names read from the folder, to delete what the table lists.
    ("stat-tracker/src/storage/clear.rs", "name", BACKUPS),
    // Only read there.
    ("stat-tracker/src/report/scrub.rs", "name", &["daemon.log"]),
    ("stat-tracker/src/mapcrops.rs", "rel", &["debug"]),
    ("stat-tracker-core/src/perf_log.rs", "name", &["perf.log"]),
    ("stat-tracker-ui/src/settings_env.rs", "dir", &["templates"]),
    // The names of COMMON_FOLDERS.
    (
        "stat-tracker-ui/src/uninstall_purge.rs",
        "name",
        &["commands", "debug", "shadow", "portraits", "tessdata"],
    ),
];

struct Source {
    /// Path under `crates/`.
    path: String,
    /// The production code: no comment lines, nothing from the first inline
    /// test module on.
    code: String,
}

fn sources() -> Vec<Source> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates/ dir");
    let mut files = Vec::new();
    for krate in ["stat-tracker", "stat-tracker-core", "stat-tracker-ui"] {
        walk(&crates.join(krate).join("src"), &mut files);
    }
    files.sort();
    files
        .into_iter()
        .map(|file| {
            let text = std::fs::read_to_string(&file).expect("read source");
            let path = file.strip_prefix(crates).expect("under crates/");
            Source {
                path: path.to_string_lossy().into_owned(),
                code: production(&text),
            }
        })
        .collect()
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("read source dir").flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        // Test files and folders of the three crates, by their names.
        if name.starts_with("test") || name == "main_tests" || name.contains("_tests") {
            continue;
        }
        if path.is_dir() {
            walk(&path, out);
        } else if name.ends_with(".rs") {
            out.push(path);
        }
    }
}

fn production(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let end = (0..lines.len())
        .find(|&at| {
            lines[at].starts_with("#[cfg(")
                && lines[at].contains("test")
                && lines[at + 1..]
                    .iter()
                    .find(|line| !line.starts_with("#["))
                    .is_some_and(|line| line.contains("mod ") && line.ends_with('{'))
        })
        .unwrap_or(lines.len());
    lines[..end]
        .iter()
        .filter(|line| !line.trim_start().starts_with("//"))
        .flat_map(|line| [line, "\n"])
        .collect()
}

/// `const NAME: &str = …;` of one file: the literal, or the path it copies.
fn consts(code: &str) -> BTreeMap<&str, &str> {
    code.split("const ")
        .skip(1)
        .filter_map(|rest| {
            let (name, rest) = rest.split_once(": &str = ")?;
            let (value, _) = rest.split_once(';')?;
            is_const(name).then_some((name, value.trim()))
        })
        .collect()
}

fn is_const(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

/// The arguments of every `<receiver>.join(…)` in `code`, whitespace out.
fn joined_to<'a>(code: &'a str, receiver: &'a str) -> impl Iterator<Item = String> + 'a {
    code.match_indices(receiver).filter_map(move |(at, _)| {
        let before = code[..at].chars().next_back();
        if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
            return None;
        }
        let mut rest = code[at + receiver.len()..].trim_start();
        for call in ["()", ".clone()", ".as_path()", ".path()"] {
            rest = rest.strip_prefix(call).unwrap_or(rest).trim_start();
        }
        let rest = rest.strip_prefix(".join(")?;
        let mut depth = 1;
        let end = rest.find(|c| {
            depth += i32::from(c == '(') - i32::from(c == ')');
            depth == 0
        })?;
        let arg: String = rest[..end].split_whitespace().collect();
        Some(arg.trim_start_matches('&').trim_end_matches(',').into())
    })
}

struct Names<'a> {
    by_file: BTreeMap<&'a str, BTreeMap<&'a str, &'a str>>,
}

impl Names<'_> {
    /// The names `arg` can be, as used in `file`. Empty when unknown.
    fn of(&self, file: &str, arg: &str) -> Vec<String> {
        if let Some((_, _, names)) = VARIABLES.iter().find(|(f, a, _)| *f == file && *a == arg) {
            return names.iter().map(|name| name.to_string()).collect();
        }
        if let Some(text) = arg.strip_prefix('"').and_then(|a| a.strip_suffix('"')) {
            return vec![text.to_string()];
        }
        if let Some(rest) = arg.strip_prefix("format!(\"") {
            let text = rest.split('"').next().unwrap_or_default();
            return self.format(file, text);
        }
        let name = arg.rsplit("::").next().unwrap_or_default();
        if !is_const(name) {
            return Vec::new();
        }
        // This file's own constant, else every constant of that name.
        let own = self.by_file.get(file).and_then(|c| c.get(name));
        let values: Vec<(&str, &str)> = match own {
            Some(value) => vec![(file, *value)],
            None => self
                .by_file
                .iter()
                .filter_map(|(f, c)| c.get(name).map(|value| (*f, *value)))
                .collect(),
        };
        values
            .into_iter()
            .filter(|(_, value)| *value != arg)
            .flat_map(|(f, value)| self.of(f, value))
            .collect()
    }

    /// `{CONST}` filled in, any other placeholder as `7`. Empty when the
    /// name starts with a variable.
    fn format(&self, file: &str, text: &str) -> Vec<String> {
        let mut out = vec![String::new()];
        for (at, part) in text.split('{').enumerate() {
            let Some((hole, tail)) = part.split_once('}').filter(|_| at > 0) else {
                out.iter_mut().for_each(|name| name.push_str(part));
                continue;
            };
            let fill = if is_const(hole) {
                self.of(file, hole)
            } else if out.iter().all(String::is_empty) {
                Vec::new()
            } else {
                vec!["7".to_string()]
            };
            out = out
                .iter()
                .flat_map(|name| fill.iter().map(move |f| format!("{name}{f}{tail}")))
                .collect();
        }
        out
    }
}

#[test]
fn every_name_joined_to_the_data_folder_is_in_the_table() {
    let sources = sources();
    let names = Names {
        by_file: sources
            .iter()
            .map(|s| (s.path.as_str(), consts(&s.code)))
            .collect(),
    };
    let mut found = std::collections::BTreeSet::new();
    let mut problems = Vec::new();
    for source in &sources {
        let file = source.path.as_str();
        // Dev tools, on folders given on their command line.
        if file.contains("pack_cutter") || file.ends_with("ocr_bench.rs") {
            continue;
        }
        let mut args: Vec<String> = joined_to(&source.code, "data_dir").collect();
        if OTHER_RECEIVERS.contains(&file) {
            args.extend(joined_to(&source.code, "dir"));
        }
        let mut written = Vec::new();
        for arg in args {
            let resolved = names.of(file, &arg);
            if resolved.is_empty() {
                problems.push(format!("{file}: join({arg}): add it to VARIABLES"));
            }
            written.extend(resolved);
        }
        // `path.with_extension("json.tmp")` beside a `….json` of the file.
        for rest in source.code.split(".with_extension(\"").skip(1) {
            let ext = rest.split('"').next().unwrap_or_default();
            let Some(kind) = ext.strip_suffix(".tmp") else {
                continue;
            };
            let temps: Vec<String> = written
                .iter()
                .filter_map(|name| name.strip_suffix(kind))
                .map(|stem| format!("{stem}{ext}"))
                .collect();
            written.extend(temps);
        }
        for name in written {
            let child = name.split('/').next().unwrap_or_default().to_string();
            if data_file(&child).is_none() {
                problems.push(format!(
                    "{file}: `{child}` is not in stat-tracker-core/src/data_files.rs"
                ));
            }
            found.insert(child);
        }
    }
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
    // The scan still sees the code: a name of each kind of join.
    for name in [
        "daemon.log",                  // a literal
        "stats.owner",                 // a constant
        "kwin_focus.js",               // a constant, `data_dir.join` in a call
        "perf.log",                    // another receiver
        "queue_title_held.json",       // another receiver
        "active_game.json.tmp",        // `with_extension`
        "companion_page.json.7.7.tmp", // `format!`
        "templates",                   // the first part of a longer path
    ] {
        assert!(found.contains(name), "the scan no longer finds {name}");
    }
}

fn is_game_child(folder: &str, name: &str) -> bool {
    match data_file(folder).map(|entry| entry.holds) {
        Some(Holds::GamesIn(ours)) => ours.iter().any(|pattern| child_matches(pattern, name)),
        _ => panic!("{folder} lists its children"),
    }
}

/// "Delete all local match data" removes only the listed children of these
/// folders, so a name missing there would stay behind.
#[test]
fn every_child_of_a_folder_with_a_common_name_is_in_the_table() {
    let sources = sources();
    let names = Names {
        by_file: sources
            .iter()
            .map(|s| (s.path.as_str(), consts(&s.code)))
            .collect(),
    };
    let mut found = std::collections::BTreeSet::new();
    for source in &sources {
        let file = source.path.as_str();
        let mut args = Vec::new();
        for (folder, receiver) in [("debug", "join(\"debug\")"), ("shadow", "join(\"shadow\")")] {
            args.extend(joined_to(&source.code, receiver).map(|arg| (folder, arg)));
        }
        if file == "stat-tracker/src/ocr/mod.rs" {
            args.extend(joined_to(&source.code, "dir").map(|arg| ("debug", arg)));
        }
        if file == "stat-tracker/src/ocr/preprocess.rs" {
            args.extend(joined_to(&source.code, "debug_dir").map(|arg| ("debug", arg)));
        }
        for (folder, arg) in args {
            // `accepted` and `rejected`, for a log line about old folders.
            if file.ends_with("daemon/debug_dumps.rs") && arg == "name" {
                continue;
            }
            let children = names.of(file, &arg);
            assert!(!children.is_empty(), "{file}: join({arg}) in {folder}/");
            for child in children {
                assert!(
                    is_game_child(folder, &child),
                    "{file}: `{folder}/{child}` is not in stat-tracker-core/src/data_files.rs"
                );
                found.insert(child);
            }
        }
    }
    for name in [
        "poll",
        "pregame",
        "digits.jsonl",
        "row_7.png",
        "crop.png",
        "04_final.png",
    ] {
        assert!(found.contains(name), "the scan no longer finds {name}");
    }
    assert!(is_game_child(
        "debug",
        crate::report::kit::REMOVED_KITS_JSONL
    ));
    let rotated = crate::shadow::log::ShadowLog::heroes(Path::new("/d")).rotated_path();
    let rotated = rotated.file_name().unwrap().to_str().unwrap();
    assert!(is_game_child("shadow", rotated));
}

#[test]
fn real_writers_leave_only_names_of_the_table() {
    let dir = tempfile::tempdir().expect("tempdir");
    let data = dir.path();
    let edit = crate::storage::StoreCommand::RetryRejectedUploads;
    crate::storage::queue_command(data, &edit).unwrap();
    crate::storage::save_mouse_status(data, &crate::storage::MouseStatus::off());
    crate::sync::write_auth_pause(data, "https://example.org", "t").unwrap();
    crate::sync::game_token_for(data, "s1").unwrap();
    crate::sync::mark_training_delete(data).unwrap();
    crate::games::stat_reads::update(data, |_| {});
    for _ in 0..2 {
        crate::perf_log::append_to(data, "line", 1);
    }
    crate::sandbox::ensure_data_dir_writable(data).unwrap();
    let (_, run) = crate::report::marker::start_run(data).unwrap();
    crate::report::kit::record_names(data, "s1", &["a".into()]).unwrap();
    for entry in std::fs::read_dir(data.join("commands")).unwrap().flatten() {
        let name = entry.file_name().into_string().unwrap();
        assert!(is_game_child("commands", &name), "commands/{name}");
    }
    let mut seen = 0;
    for entry in std::fs::read_dir(data).unwrap().flatten() {
        let name = entry.file_name().into_string().unwrap();
        assert!(
            data_file(&name).is_some(),
            "{name} is not in {DATA_FILES:?}"
        );
        seen += 1;
    }
    assert!(seen >= 8, "the writers wrote {seen} entries");
    drop(run);
}
