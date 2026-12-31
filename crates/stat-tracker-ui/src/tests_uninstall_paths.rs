//! Uninstall with links, shared folders and `XDG_CONFIG_HOME` in the way
//! (S7, S14, S15).

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use super::purge::settings_dirs;
use super::*;

struct Case {
    dir: tempfile::TempDir,
    req: UninstallRequest,
}

fn write(path: &Path, body: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
}

/// The files of a whole install and its manifest. There is no systemctl.
fn case(delete_data: bool) -> Case {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let prefix = home.join(".local");
    let files = fixed_install_files(&home, &prefix);
    for path in &files {
        write(path, "installed\n");
    }
    let lines: Vec<_> = files.iter().map(|p| p.display().to_string()).collect();
    let manifest = spec_path(&home, &prefix, PathClass::Manifest);
    write(&manifest, &lines.join("\n"));
    let data_dir = spec_path(&home, &prefix, PathClass::Data);
    write(&data_dir.join("stats.surrealkv/db"), "games\n");
    let settings = spec_path(&home, &prefix, PathClass::Config);
    write(&settings.join("config.toml"), "player_name = \"x\"\n");
    Case {
        req: UninstallRequest {
            data_dir,
            appimage: None,
            delete_data,
            origin: InstallOrigin::Bootstrap {
                prefix: prefix.clone(),
            },
            systemctl: dir.path().join("no-systemctl"),
            settings_dirs: settings_dirs(&home, &prefix, None),
            home,
            prefix,
        },
        dir,
    }
}

fn shown(path: &Path) -> String {
    path.display().to_string()
}

/// S7: `~/.config/systemd/user` as a link, inside or outside the home folder.
#[test]
fn a_linked_systemd_folder_is_named_and_the_rest_goes() {
    for real in ["home/dotfiles/user", "other-disk/user"] {
        for delete_data in [false, true] {
            let Case { dir, req } = case(delete_data);
            let user = req.home.join(".config/systemd/user");
            let real = dir.path().join(real);
            fs::create_dir_all(real.parent().unwrap()).unwrap();
            fs::rename(&user, &real).unwrap();
            symlink(&real, &user).unwrap();
            let crops = req.data_dir.join("private/own-name/seeds.json");
            write(&crops, "crop");
            let unit = user.join("scuffed-stat-tracker.service");

            let groups = preview(&req.home, &req.prefix, delete_data, &req.data_dir, None);
            let stay = groups.iter().find(|g| g.heading == "Files that stay");
            assert!(stay.expect("named before").paths.contains(&unit));
            assert!(!groups[0].paths.contains(&unit), "not under Files");

            let err = apply(&req).unwrap_err();
            assert!(err.contains(&shown(&unit)), "{err}");
            assert!(real.join("scuffed-stat-tracker.service").is_file());
            assert!(!req.prefix.join("bin/stat-tracker-gui").exists());
            assert!(!crops.exists(), "the private pictures go");
            assert_eq!(req.data_dir.exists(), !delete_data);
            assert_eq!(req.settings_dirs[0].exists(), !delete_data);
        }
    }
}

/// S14: a shared folder keeps what the tracker did not write.
#[test]
fn a_shared_data_folder_keeps_other_files_in_common_folders() {
    let ours = [
        "debug/rejected/x.png",
        "debug/row_3.png",
        "shadow/digits.jsonl",
        "commands/cmd_1_2.json",
        "portraits/.seed-geometry",
        "report-kit/s1/scoreboard.png",
    ];
    let theirs = [
        "debug/run.sh",
        "shadow/map.txt",
        "commands/list.txt",
        "portraits/family.png",
        "tessdata/eng.traineddata",
    ];
    let Case { dir: _dir, mut req } = case(true);
    let own = req.data_dir.clone();
    req.data_dir = req.home.join("Games");
    for name in ours.iter().chain(&theirs) {
        write(&req.data_dir.join(name), "x");
        write(&own.join(name), "x");
    }
    apply(&req).unwrap();
    for name in ours {
        assert!(!req.data_dir.join(name).exists(), "{name}");
    }
    for name in theirs {
        assert!(req.data_dir.join(name).exists(), "{name}");
    }

    // In the tracker's own folder they go whole.
    req.data_dir = own.clone();
    apply(&req).unwrap();
    assert!(!own.exists());
}

/// S14: a link in such a folder is not followed, and is named.
#[test]
fn a_link_in_a_shared_common_folder_is_named() {
    let Case { dir, mut req } = case(true);
    req.data_dir = req.home.join("Games");
    let target = dir.path().join("pictures");
    write(&target.join("x.png"), "x");
    fs::create_dir_all(req.data_dir.join("debug")).unwrap();
    let link = req.data_dir.join("debug/rejected");
    symlink(&target, &link).unwrap();
    let err = apply(&req).unwrap_err();
    assert!(err.contains(&shown(&link)), "{err}");
    assert!(target.join("x.png").is_file());
}

/// S15: the token is in `$XDG_CONFIG_HOME`, `session.env` in `~/.config`.
#[test]
fn settings_go_from_xdg_config_home_too() {
    let Case { dir: _dir, mut req } = case(true);
    let xdg = req.home.join("conf");
    req.settings_dirs = settings_dirs(&req.home, &req.prefix, Some(xdg.clone()));
    let token = xdg.join("scuffed-stat-tracker/config.toml");
    let listed = spec_path(&req.home, &req.prefix, PathClass::Config);
    write(&token, "token");
    write(&listed.join("session.env"), "DISPLAY=:0");
    write(&xdg.join("other-app/file"), "other");
    apply(&req).unwrap();
    assert!(!token.parent().unwrap().exists());
    assert!(!listed.exists());
    assert!(xdg.join("other-app/file").is_file());
}

#[test]
fn a_token_that_stays_is_named() {
    let Case { dir, mut req } = case(true);
    let outside = dir.path().join("far");
    req.settings_dirs = settings_dirs(&req.home, &req.prefix, Some(outside.clone()));
    let far = outside.join("scuffed-stat-tracker/config.toml");
    write(&far, "token");
    let linked = req.settings_dirs[1].join("config.toml");
    let dotfile = req.home.join("dotfiles/config.toml");
    fs::create_dir_all(dotfile.parent().unwrap()).unwrap();
    fs::rename(&linked, &dotfile).unwrap();
    symlink(&dotfile, &linked).unwrap();
    write(&req.settings_dirs[1].join("session.env"), "DISPLAY=:0");
    let err = apply(&req).unwrap_err();
    for path in [&far, &linked] {
        assert!(err.contains(&shown(path)), "{err}");
        assert!(path.is_file());
    }
    assert!(!req.settings_dirs[1].join("session.env").exists());
}

#[test]
fn settings_dirs_follow_an_absolute_xdg_config_home_only() {
    let home = Path::new("/home/player");
    let listed = home.join(".config/scuffed-stat-tracker");
    let dirs =
        |xdg: Option<&str>| settings_dirs(home, &home.join(".local"), xdg.map(PathBuf::from));
    assert_eq!(dirs(None), std::slice::from_ref(&listed));
    assert_eq!(dirs(Some("")), std::slice::from_ref(&listed));
    assert_eq!(dirs(Some("conf")), std::slice::from_ref(&listed));
    assert_eq!(
        dirs(Some("/home/player/.config")),
        std::slice::from_ref(&listed)
    );
    assert_eq!(
        dirs(Some("/conf")),
        [PathBuf::from("/conf/scuffed-stat-tracker"), listed]
    );
}

/// Two settings folders with their own saved games: the app deletes the ones
/// it uses, and keeps and names the rest with the file that names them.
#[test]
fn games_of_the_other_settings_folder_are_named_not_lost() {
    for (text, games) in [
        ("data_dir = \"{home}/B\"\n", "B"),
        ("# default\n", ".local/share/scuffed-stat-tracker"),
    ] {
        let Case { dir: _dir, mut req } = case(true);
        let xdg = req.home.join("conf");
        req.settings_dirs = settings_dirs(&req.home, &req.prefix, Some(xdg.clone()));
        req.data_dir = req.home.join("A");
        let used = xdg.join("scuffed-stat-tracker/config.toml");
        write(&used, &format!("data_dir = \"{}\"", shown(&req.data_dir)));
        write(&req.data_dir.join("stats.surrealkv/db"), "games");
        let games = req.home.join(games);
        write(&games.join("stats.surrealkv/db"), "games");
        let config = req.settings_dirs[1].join("config.toml");
        write(&config, &text.replace("{home}", &shown(&req.home)));

        let err = apply(&req).unwrap_err();
        assert!(!req.data_dir.exists() && !used.exists());
        assert!(config.is_file() && games.join("stats.surrealkv/db").is_file());
        assert!(err.contains(&shown(&config)), "{err}");
        assert!(err.contains(&shown(&games)), "{err}");
    }
}

/// A settings file that cannot be read may name saved games, so it stays.
#[test]
fn an_unreadable_other_settings_file_stays() {
    for text in ["data_dir = \"games\"", "not toml"] {
        let Case { dir: _dir, mut req } = case(true);
        req.settings_dirs = settings_dirs(&req.home, &req.prefix, Some(req.home.join("conf")));
        let config = req.settings_dirs[1].join("config.toml");
        write(&config, text);
        let err = apply(&req).unwrap_err();
        assert!(config.is_file());
        assert_eq!(err.matches(&shown(&config)).count(), 1, "{err}");
    }
}

/// S14: the dialog names the folders a shared saved-games folder keeps.
#[test]
fn the_dialog_names_the_kept_common_folders() {
    let Case { dir: _dir, req } = case(true);
    let games = req.home.join("ow-stats");
    for name in ["portraits/ana.png", "debug/row_3.png", "commands/list.txt"] {
        write(&games.join(name), "x");
        write(&req.data_dir.join(name), "x");
    }
    let kept = |data_dir: &Path, delete_data| {
        preview(&req.home, &req.prefix, delete_data, data_dir, None)
            .into_iter()
            .find(|group| group.heading == "Folders that stay")
            .map(|group| group.paths)
    };
    assert_eq!(
        kept(&games, true),
        Some(vec![games.join("commands"), games.join("portraits")])
    );
    assert_eq!(kept(&games, false), None);
    assert_eq!(kept(&req.data_dir, true), None, "the tracker's own folder");
}
