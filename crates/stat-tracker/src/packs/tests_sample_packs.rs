//! One small synthetic pack per [`PACKS`] entry that its real loader
//! accepts, as install checks that before the swap. No game art.

use super::layout::{BANS_PICKS_PACK_NAME, NAMES_PACK_NAME, QUEUE_TITLE_PACK_NAME, RANK_PACK_NAME};
use super::*;
use crate::shadow::tests_fixtures;

/// The inner files of `name` and its tar at `version`.
pub(super) fn sample_pack(name: &str, version: &str) -> (Vec<(String, Vec<u8>)>, Vec<u8>) {
    let files = sample_files(name);
    let tar = if name == NAMES_PACK_NAME {
        names_tar(version).0
    } else {
        build_pack(name, version, &files)
    };
    (files, tar)
}

/// The inner files of `name`, without the manifest.
pub(super) fn sample_files(name: &str) -> Vec<(String, Vec<u8>)> {
    let icons = |names: &[&str]| -> Vec<(String, Vec<u8>)> {
        names
            .iter()
            .enumerate()
            .map(|(i, path)| (path.to_string(), tiny_png(i as u8 ^ name.len() as u8)))
            .collect()
    };
    match name {
        "heroes-v1.tar" => icons(&["ana.png", "special/skull_01.png"]),
        "heroes-v2.tar" | "heroes-v2-1080.tar" => {
            // Every class of the heroes-v1 sample, as the reader asks.
            icons(&["ana.png", "wrecking-ball.png", "special/skull_01.png"])
        }
        "bans-v1.tar" => icons(&["ana.png", "soldier-76.png"]),
        BANS_PICKS_PACK_NAME => bans_picks::full_pack_files(),
        "maps-v1.tar" => written(|dir| {
            tests_fixtures::banner::write_pack(dir, tests_fixtures::banner::LETTERS);
        }),
        "words-v1.tar" => written(|dir| {
            let word = tests_fixtures::result::word;
            let (victory, defeat) = (word(1, 60, 20), word(2, 60, 20));
            tests_fixtures::result::write_pack(
                dir,
                &[
                    ("accolade_victory.png", &victory),
                    ("accolade_defeat.png", &defeat),
                ],
            );
            std::fs::write(dir.join("words.json"), b"{}").unwrap();
        }),
        NAMES_PACK_NAME => {
            let mut files = written(write_names);
            files.retain(|(path, _)| path != "manifest.json");
            files
        }
        RANK_PACK_NAME | QUEUE_TITLE_PACK_NAME => rank_queue_title::pack_files(name),
        other => panic!("no sample for {other}"),
    }
}

/// The files `write` puts in a fresh folder, by name.
fn written(write: impl FnOnce(&Path)) -> Vec<(String, Vec<u8>)> {
    let tmp = tempfile::tempdir().expect("tempdir");
    write(tmp.path());
    let mut files: Vec<(String, Vec<u8>)> = std::fs::read_dir(tmp.path())
        .expect("read")
        .map(|entry| {
            let entry = entry.expect("entry");
            (
                entry.file_name().to_string_lossy().into_owned(),
                std::fs::read(entry.path()).expect("file"),
            )
        })
        .collect();
    files.sort();
    files
}

/// The synthetic letter pack of the name reader's tests, with its manifest.
fn write_names(dir: &Path) {
    crate::names::tests::write_pack(dir, &["ABC", "CBA", "BAC"]);
    crate::names::tests::to_files_array(dir, None, None);
}

/// A names-v1 tar shaped like the published one, with the reader's manifest
/// at the top level. Returns the tar and the manifest bytes.
pub(super) fn names_tar(version: &str) -> (Vec<u8>, Vec<u8>) {
    let mut files = written(write_names);
    let at = files
        .iter()
        .position(|(path, _)| path == "manifest.json")
        .expect("manifest");
    let (_, manifest) = files.remove(at);
    let mut manifest: serde_json::Value = serde_json::from_slice(&manifest).unwrap();
    manifest["version"] = serde_json::Value::String(version.to_string());
    let manifest = serde_json::to_vec(&manifest).unwrap();
    let mut bytes = ustar_file("manifest.json", &manifest);
    for (path, data) in &files {
        bytes.extend(ustar_file(path, data));
    }
    (finish_tar(bytes), manifest)
}
