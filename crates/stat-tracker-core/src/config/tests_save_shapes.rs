//! Valid ways to write `config.toml` that a save has to edit in place (Q33):
//! other spellings of `[sync]` and `reader`, a symlink, and a file that is
//! there but cannot be read.

use super::{Config, ReaderSetting, SetupDiskPatch, SyncConfig};

fn sign_in() -> SetupDiskPatch {
    SetupDiskPatch {
        setup_completed: None,
        sync: Some(SyncConfig::new("https://crew.example", "fresh-token")),
    }
}

const TOP: &str = "\
# my notes
data_dir = \"/tmp/sst-shapes\"
custom_note = \"mine\" # keep
";

const PAIR: &str = "server_url = \"https://crew.example\"\ntoken = \"fresh-token\"\n";

#[test]
fn the_setup_guide_fills_in_every_spelling_of_sync() {
    for (written, wanted) in [
        (
            "sync = {}\n",
            "sync = { server_url = \"https://crew.example\" , token = \"fresh-token\" }\n",
        ),
        (
            "sync = { token = '' } # site\n",
            "sync = { token = \"fresh-token\" , server_url = \"https://crew.example\" } # site\n",
        ),
        (
            "sync.server_url = 'https://old.example' # site\n",
            "sync.server_url = \"https://crew.example\" # site\nsync.token = \"fresh-token\"\n",
        ),
        (
            "# [sync]\n# token = \"x\"\n\n[sync]\nserver_url = \"https://old.example\"\n",
            "# [sync]\n# token = \"x\"\n\n[sync]\ntoken = \"fresh-token\"\nserver_url = \"https://crew.example\"\n",
        ),
        (
            "[ \"sync\" ] # site\nextra = 1\n",
            "[ \"sync\" ] # site\ntoken = \"fresh-token\"\nserver_url = \"https://crew.example\"\nextra = 1\n",
        ),
        ("[sync]", &format!("[sync]\n{}", swapped(PAIR))),
        (
            "[sync.extra]\nmine = 1\n",
            &format!("\n[sync]\n{}[sync.extra]\nmine = 1\n", swapped(PAIR)),
        ),
    ] {
        let text = format!("{TOP}{written}");
        assert_eq!(
            Config::parse_file_contents(&text).expect(written).sync,
            None
        );
        let saved = Config::text_for_setup_patch(Some(&text), &sign_in())
            .unwrap_or_else(|err| panic!("{written}: {err}"));
        assert!(saved.starts_with(TOP), "{saved}");
        let reloaded = Config::parse_file_contents(&saved).expect("reload");
        assert_eq!(reloaded.sync, sign_in().sync, "{saved}");
        assert_eq!(saved, format!("{TOP}{wanted}"));
    }
}

/// The second key of two missing ones goes above the first.
fn swapped(pair: &str) -> String {
    let (url, token) = pair.split_once('\n').unwrap();
    format!("{token}{url}\n")
}

/// Settings writes through `text_for_save`. With each spelling the change is
/// made and the notes, the unknown keys and the token stay.
#[test]
fn a_settings_save_keeps_notes_unknown_keys_and_the_token() {
    for (top, tables) in [
        ("reader = 'ocr-v1' # mine\n", ""),
        ("reader = \"\"\"ocr-v1\"\"\" # mine\n", ""),
        (
            "sync = { server_url = 'https://crew.example', token = 'tok', extra = 1 }\n",
            "",
        ),
        (
            "sync.server_url = 'https://crew.example'\nsync.token = 'tok'\n",
            "",
        ),
        (
            "",
            "# [sync]\n[sync] # site\ntoken = 'tok' # secret\nserver_url = 'https://crew.example'\n",
        ),
    ] {
        let text = format!("{TOP}{top}{tables}");
        let loaded = Config::parse_file_contents(&text).expect("parses");
        let reader = if loaded.reader == ReaderSetting::New {
            ReaderSetting::OcrV1
        } else {
            ReaderSetting::New
        };
        let edits: [&dyn Fn(&mut Config); 4] = [
            &|c| c.reader = reader,
            &|c| {
                c.reader = reader;
                c.shadow_recognizer = !c.shadow_recognizer;
            },
            &|c| c.debug_ocr = true,
            &|c| {
                c.sync = Some(SyncConfig::new("https://crew.example", "tok-2"));
            },
        ];
        for edit in edits {
            let mut next = loaded.clone();
            edit(&mut next);
            let saved = Config::text_for_save(Some(&text), &next)
                .unwrap_or_else(|err| panic!("{text}: {err}"));
            assert_eq!(Config::parse_file_contents(&saved).unwrap(), next);
            assert!(saved.contains("# my notes\n"), "{saved}");
            assert!(saved.contains("custom_note = \"mine\" # keep\n"), "{saved}");
            for note in ["# mine", "extra = 1", "# [sync]", "# site", "# secret"] {
                assert_eq!(saved.contains(note), text.contains(note), "{note}: {saved}");
            }
        }
    }
}

#[test]
fn a_reader_in_single_quotes_changes_only_its_value() {
    let text = format!("{TOP}reader = 'new' # mine\n");
    let mut next = Config::parse_file_contents(&text).unwrap();
    next.reader = ReaderSetting::OcrV1;
    assert_eq!(
        Config::text_for_save(Some(&text), &next).unwrap(),
        text.replace("'new'", "\"ocr-v1\"")
    );
}

/// Settings and the setup guide, each as "save to this path".
#[cfg(unix)]
fn both_writers() -> [fn(&std::path::Path) -> bool; 2] {
    [
        |path| {
            let next = Config {
                debug_ocr: true,
                ..Config::default()
            };
            next.save_at(path).is_ok()
        },
        |path| Config::apply_setup_patch(path, &sign_in()).is_ok(),
    ]
}

#[cfg(unix)]
#[test]
fn a_save_writes_through_a_symlink() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    for save in both_writers() {
        let dir = tempfile::tempdir().expect("tempdir");
        let at = |name: &str| dir.path().join(name);
        std::fs::create_dir_all(at("dotfiles/tracker")).unwrap();
        std::fs::create_dir(at("config")).unwrap();
        // Two links, both relative. First a file is behind them, then none.
        symlink("../dotfiles/link.toml", at("config/config.toml")).unwrap();
        symlink("tracker/real.toml", at("dotfiles/link.toml")).unwrap();
        let real = at("dotfiles/tracker/real.toml");
        for seed in [Some(TOP), None] {
            match seed {
                Some(text) => std::fs::write(&real, text).unwrap(),
                None => std::fs::remove_file(&real).unwrap(),
            }
            assert!(save(&at("config/config.toml")), "{seed:?}");
            for link in ["config/config.toml", "dotfiles/link.toml"] {
                let kind = std::fs::symlink_metadata(at(link)).unwrap().file_type();
                assert!(kind.is_symlink(), "{link} {seed:?}");
            }
            let text = std::fs::read_to_string(&real).expect("the file behind the links");
            assert_eq!(text.contains("# my notes"), seed.is_some(), "{text}");
            Config::parse_file_contents(&text).expect("a config");
            let mode = std::fs::metadata(&real).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
            let files = std::fs::read_dir(at("dotfiles/tracker")).unwrap().count();
            assert_eq!(files, 1, "no temp file is left");
        }
    }
}

/// Before, Settings took a file it could not read for a missing one, and
/// wrote a new config over it. A link to nowhere was replaced too.
#[cfg(unix)]
#[test]
fn a_save_that_cannot_work_leaves_everything_as_it_was() {
    use std::os::unix::fs::symlink;
    for save in both_writers() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.toml");
        let latin1 = b"# caf\xe9\ncustom_note = \"mine\"\n";
        std::fs::write(&path, latin1).unwrap();
        assert!(!save(&path), "not UTF-8");
        assert_eq!(std::fs::read(&path).unwrap(), latin1);

        for target in ["no-such-folder/config.toml", "config.toml"] {
            std::fs::remove_file(&path).unwrap();
            symlink(target, &path).unwrap();
            assert!(!save(&path), "{target}");
            assert_eq!(
                std::fs::read_link(&path).unwrap(),
                std::path::Path::new(target)
            );
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
