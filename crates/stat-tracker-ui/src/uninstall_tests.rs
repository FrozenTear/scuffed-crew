use super::*;

fn write(path: &Path, body: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, body).unwrap();
}

fn make_executable(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(path).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(path, perms).unwrap();
    }
}

fn layout(home: &Path, prefix: &Path) {
    let mut recorded = Vec::new();
    for (spec, path) in expanded_specs(home, prefix) {
        if spec.when != When::Always || is_directory_class(spec.class) {
            continue;
        }
        if spec.class == PathClass::Autostart {
            let unit = spec_path(home, prefix, PathClass::Unit);
            write(&unit, "[Unit]\n");
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            std::os::unix::fs::symlink(&unit, &path).unwrap();
        } else {
            write(&path, "installed\n");
        }
        recorded.push(path);
    }
    let lib = spec_path(home, prefix, PathClass::LibDir);
    let bundled = lib.join("ocr/liblept.so.5");
    write(&bundled, "lib\n");
    recorded.push(bundled);
    let manifest = spec_path(home, prefix, PathClass::Manifest);
    recorded.push(manifest.clone());
    recorded.sort();
    recorded.dedup();
    write(
        &manifest,
        &recorded
            .iter()
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>()
            .join("\n"),
    );
    write(
        &spec_path(home, prefix, PathClass::Data).join("stats.surrealkv/db"),
        "games\n",
    );
    write(
        &spec_path(home, prefix, PathClass::Data).join("debug/crop.png"),
        "crop\n",
    );
    write(
        &spec_path(home, prefix, PathClass::Data).join("shadow/digits.jsonl"),
        "shadow\n",
    );
    write(
        &spec_path(home, prefix, PathClass::Config).join("config.toml"),
        "sync_token = \"secret-token\"\n",
    );
}

fn request(
    home: &Path,
    prefix: &Path,
    delete_data: bool,
    origin: InstallOrigin,
) -> UninstallRequest {
    let systemctl = home.join("systemctl");
    let log = home.join("systemctl.log");
    let unit = spec_path(home, prefix, PathClass::Unit);
    write(
        &systemctl,
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nif [ \"$2\" = disable ]; then\n  if [ ! -f '{}' ]; then echo UNIT_MISSING >> '{}'; echo 'Unit not found' >&2; exit 1; fi\nfi\nexit 0\n",
            log.display(),
            unit.display(),
            log.display()
        ),
    );
    make_executable(&systemctl);
    UninstallRequest {
        home: home.to_path_buf(),
        prefix: prefix.to_path_buf(),
        data_dir: spec_path(home, prefix, PathClass::Data),
        appimage: None,
        delete_data,
        origin,
        systemctl,
        settings_dirs: purge::settings_dirs(home, prefix, None),
    }
}

#[test]
fn path_list_names_what_bootstrap_installs() {
    let specs = parse_specs(INSTALL_PATHS_SH);
    let classes: Vec<_> = specs.iter().map(|spec| spec.class).collect();
    for class in [
        PathClass::Bin,
        PathClass::LibDir,
        PathClass::Desktop,
        PathClass::Unit,
        PathClass::Autostart,
        PathClass::Data,
        PathClass::Config,
        PathClass::Licenses,
    ] {
        assert!(classes.contains(&class), "missing {class:?}");
    }
    let home = Path::new("/home/player");
    let prefix = home.join(".local");
    let paths: Vec<_> = expanded_specs(home, &prefix)
        .into_iter()
        .map(|(_, path)| path)
        .collect();
    assert!(paths.contains(&prefix.join("bin/scuffed-stat-tracker")));
    assert!(paths.contains(&prefix.join("bin/stat-tracker-gui")));
    assert!(paths.contains(&home.join(".local/share/applications/scuffed-stat-tracker.desktop")));
    assert!(paths.contains(&home.join(".config/systemd/user/scuffed-stat-tracker.service")));
    assert!(paths.contains(
        &home.join(
            ".config/systemd/user/graphical-session.target.wants/scuffed-stat-tracker.service"
        )
    ));
    assert!(paths.contains(&home.join(".local/share/scuffed-stat-tracker")));
    assert!(paths.contains(&home.join(".config/scuffed-stat-tracker")));
    assert!(
        specs
            .iter()
            .filter(|spec| spec.class == PathClass::Data || spec.class == PathClass::Config)
            .all(|spec| spec.when == When::Purge)
    );
}

#[test]
fn dpkg_owner_skips_diversions_and_takes_the_first_of_several() {
    let diverted = "diversion by other-pkg from: /usr/bin/stat-tracker-gui\n\
                    diversion by other-pkg to: /usr/bin/stat-tracker-gui.real\n\
                    scuffed-stat-tracker: /usr/bin/stat-tracker-gui\n";
    assert_eq!(
        parse_dpkg_s(diverted).as_deref(),
        Some("scuffed-stat-tracker")
    );
    let local = "local diversion from: /usr/bin/stat-tracker-gui\n\
                 local diversion to: /usr/bin/stat-tracker-gui.distrib\n";
    assert_eq!(parse_dpkg_s(local), None);
    assert_eq!(
        parse_dpkg_s("scuffed-stat-tracker, scuffed-extra: /usr/share/doc/x").as_deref(),
        Some("scuffed-stat-tracker")
    );
    assert_eq!(
        parse_dpkg_s("scuffed-stat-tracker:amd64: /usr/bin/stat-tracker-gui").as_deref(),
        Some("scuffed-stat-tracker")
    );
}

#[test]
fn package_commands_match_the_package_manager() {
    assert_eq!(
        parse_pacman_qo("/usr/bin/stat-tracker-gui is owned by scuffed-stat-tracker 1.0-1")
            .as_deref(),
        Some("scuffed-stat-tracker")
    );
    assert_eq!(
        parse_dpkg_s("scuffed-stat-tracker: /usr/bin/stat-tracker-gui").as_deref(),
        Some("scuffed-stat-tracker")
    );
    let pacman = PackageOwner {
        manager: PackageManager::Pacman,
        package: "scuffed-stat-tracker".into(),
    };
    let apt = PackageOwner {
        manager: PackageManager::Apt,
        package: "scuffed-stat-tracker".into(),
    };
    assert_eq!(
        pacman.remove_command(),
        "sudo pacman -R scuffed-stat-tracker"
    );
    assert_eq!(apt.remove_command(), "sudo apt remove scuffed-stat-tracker");
}

#[test]
fn package_managed_install_deletes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let prefix = home.join(".local");
    fs::create_dir_all(&home).unwrap();
    layout(&home, &prefix);
    write(&home.join("keep-me"), "keep");
    let exe = prefix.join("bin/stat-tracker-gui");
    let owner = PackageOwner {
        manager: PackageManager::Pacman,
        package: "scuffed-stat-tracker".into(),
    };
    let origin = decide(&exe, &home, Some(owner.clone()));
    assert_eq!(
        origin,
        InstallOrigin::Package {
            command: "sudo pacman -R scuffed-stat-tracker".into()
        }
    );
    let report = apply(&request(&home, &prefix, true, origin)).unwrap();
    assert!(report.skipped);
    assert_eq!(report.removed_files, 0);
    assert!(exe.is_file());
    assert!(home.join("keep-me").is_file());
    assert!(
        spec_path(&home, &prefix, PathClass::Data)
            .join("stats.surrealkv/db")
            .is_file()
    );
    assert!(!home.join("systemctl.log").is_file());
}

#[test]
fn package_owner_of_a_usr_binary_deletes_nothing() {
    let home = Path::new("/home/player");
    let exe = Path::new("/usr/bin/stat-tracker-gui");
    let owner = PackageOwner {
        manager: PackageManager::Pacman,
        package: "scuffed-stat-tracker".into(),
    };
    assert_eq!(
        decide(exe, home, Some(owner)),
        InstallOrigin::Package {
            command: "sudo pacman -R scuffed-stat-tracker".into()
        }
    );
}

#[test]
fn usr_path_without_a_package_owner_is_not_a_script_install() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    fs::create_dir_all(&home).unwrap();
    let exe = Path::new("/usr/bin/stat-tracker-gui");
    assert!(matches!(
        decide(exe, &home, None),
        InstallOrigin::Outside { .. }
    ));
    let dialog = open_dialog(
        exe,
        &home,
        None,
        &home.join(".local/share/scuffed-stat-tracker"),
    );
    match dialog {
        UninstallDialog::Manual {
            command,
            detail,
            paths,
        } => {
            assert!(command.is_none());
            assert_eq!(detail, "Remove it manually.");
            assert!(paths.is_empty() || paths.iter().all(|path| !path.starts_with("/home")));
        }
        other => panic!("expected a manual dialog, got {other:?}"),
    }
}

#[test]
fn appimage_is_a_script_install() {
    let home = Path::new("/home/player");
    let exe = home.join("Downloads/ScuffedStatTracker.AppImage");
    match decide(&exe, home, None) {
        InstallOrigin::Bootstrap { prefix } => assert_eq!(prefix, home.join(".local")),
        other => panic!("expected a script install, got {other:?}"),
    }
    let mounted = Path::new("/tmp/.mount_ScuffedXXXX/usr/bin/stat-tracker-gui");
    match decide(mounted, home, None) {
        InstallOrigin::Bootstrap { prefix } => assert_eq!(prefix, home.join(".local")),
        other => panic!("expected a mounted AppImage to be a script install, got {other:?}"),
    }
    let cargo = Path::new("/workspace/target/debug/stat-tracker-gui");
    assert!(matches!(
        decide(cargo, home, None),
        InstallOrigin::Outside { .. }
    ));
}

#[test]
fn units_include_the_timer() {
    let units = units_to_disable();
    assert!(
        units
            .iter()
            .any(|unit| unit == "scuffed-stat-tracker.service")
    );
    assert!(
        units
            .iter()
            .any(|unit| unit == "scuffed-stat-tracker.timer")
    );
    assert!(
        units
            .iter()
            .any(|unit| unit == "scuffed-stat-tracker-session.service")
    );
}

/// alpha.7 O9: the crops of the member's own name go on every uninstall,
/// with the saved games kept. Nothing else in the data folder goes with
/// them, and a link is not followed.
#[test]
fn the_own_name_crops_are_removed_even_when_data_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let prefix = home.join(".local");
    fs::create_dir_all(&home).unwrap();
    let data = spec_path(&home, &prefix, PathClass::Data);
    let seed = data.join("private/own-name");
    let exe = prefix.join("bin/stat-tracker-gui");

    // listed in the dialog, and removed with the data kept
    layout(&home, &prefix);
    write(&seed.join("seeds.json"), "seed");
    let groups = preview(&home, &prefix, false, &data, None);
    assert!(
        groups
            .iter()
            .any(|g| g.heading == "Crops of your own name" && g.paths == vec![seed.clone()])
    );
    let origin = decide(&exe, &home, None);
    apply(&request(&home, &prefix, false, origin)).unwrap();
    assert!(!seed.exists(), "the crops survived a keep-data uninstall");
    assert!(!data.join("private").exists(), "the empty folder was left");
    assert!(data.join("stats.surrealkv/db").is_file(), "games database");

    // another file in private/ stays, and so does its folder
    layout(&home, &prefix);
    write(&seed.join("seeds.json"), "seed");
    write(&data.join("private/keep.txt"), "mine");
    let origin = decide(&exe, &home, None);
    apply(&request(&home, &prefix, false, origin)).unwrap();
    assert!(!seed.exists());
    assert_eq!(
        fs::read_to_string(data.join("private/keep.txt")).unwrap(),
        "mine"
    );

    // a linked private folder is not followed, and not listed
    #[cfg(unix)]
    {
        fs::remove_dir_all(data.join("private")).unwrap();
        let elsewhere = dir.path().join("elsewhere");
        write(&elsewhere.join("own-name/seeds.json"), "not ours");
        std::os::unix::fs::symlink(&elsewhere, data.join("private")).unwrap();
        layout(&home, &prefix);
        assert!(
            !preview(&home, &prefix, false, &data, None)
                .iter()
                .any(|g| g.heading == "Crops of your own name")
        );
        let origin = decide(&exe, &home, None);
        apply(&request(&home, &prefix, false, origin)).unwrap();
        assert!(elsewhere.join("own-name/seeds.json").is_file());
    }

    // no crops: no group in the dialog
    let _ = fs::remove_file(data.join("private"));
    assert!(
        !preview(&home, &prefix, false, &data, None)
            .iter()
            .any(|g| g.heading == "Crops of your own name")
    );
}

/// Nit c: the HUD hero portrait pictures (`private/hud-own-hero`) go the
/// way the own-name crops go: listed, removed on every uninstall with the
/// saved games kept, other files in `private/` kept, a link not followed.
/// The shell uninstaller removes the same folder.
#[test]
fn the_hud_hero_pictures_are_removed_even_when_data_is_kept() {
    use crate::uninstall::HUD_HERO_HEADING;
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let prefix = home.join(".local");
    fs::create_dir_all(&home).unwrap();
    let data = spec_path(&home, &prefix, PathClass::Data);
    let hud = stat_tracker::detect::hud_own_hero::cache_dir(&data);
    assert_eq!(hud, data.join("private/hud-own-hero"));
    let seed = data.join("private/own-name");
    let exe = prefix.join("bin/stat-tracker-gui");

    // listed, and removed with the data kept, beside the own-name crops
    layout(&home, &prefix);
    write(&hud.join("cache.json"), "pictures");
    write(&hud.join("cache.bin"), "pictures");
    write(&seed.join("seeds.json"), "seed");
    let groups = preview(&home, &prefix, false, &data, None);
    assert!(
        groups
            .iter()
            .any(|g| g.heading == HUD_HERO_HEADING && g.paths == vec![hud.clone()])
    );
    let origin = decide(&exe, &home, None);
    apply(&request(&home, &prefix, false, origin)).unwrap();
    assert!(!hud.exists(), "the pictures survived a keep-data uninstall");
    assert!(!seed.exists());
    assert!(!data.join("private").exists(), "the empty folder was left");
    assert!(data.join("stats.surrealkv/db").is_file(), "games database");

    // the HUD folder alone, with another file in private/: that file stays
    layout(&home, &prefix);
    write(&hud.join("cache.json"), "pictures");
    write(&hud.join("cache.bin"), "pictures");
    write(&data.join("private/keep.txt"), "mine");
    let origin = decide(&exe, &home, None);
    apply(&request(&home, &prefix, false, origin)).unwrap();
    assert!(!hud.exists());
    assert_eq!(
        fs::read_to_string(data.join("private/keep.txt")).unwrap(),
        "mine"
    );

    // a linked hud-own-hero folder is not followed, and not listed
    #[cfg(unix)]
    {
        let elsewhere = dir.path().join("elsewhere");
        write(&elsewhere.join("cache.json"), "not ours");
        std::os::unix::fs::symlink(&elsewhere, &hud).unwrap();
        layout(&home, &prefix);
        assert!(
            !preview(&home, &prefix, false, &data, None)
                .iter()
                .any(|g| g.heading == HUD_HERO_HEADING)
        );
        let origin = decide(&exe, &home, None);
        apply(&request(&home, &prefix, false, origin)).unwrap();
        assert!(elsewhere.join("cache.json").is_file());
    }

    // the shell uninstaller removes the same folder, with the same rules
    let sh = include_str!("../../stat-tracker/dist/uninstall.sh");
    assert!(
        sh.contains("remove_private_folder \"$DATA_DIR\" hud-own-hero"),
        "dist/uninstall.sh"
    );
    assert!(sh.contains("remove_private_folder \"$DATA_DIR\" own-name"));
}

#[test]
fn keep_data_leaves_the_data_dir_and_outside_paths() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let prefix = home.join(".local");
    fs::create_dir_all(&home).unwrap();
    layout(&home, &prefix);
    write(&home.join("keep-me"), "keep");
    write(&prefix.join("bin/other-tool"), "other");
    write(&prefix.join("lib/libother.so"), "other");
    write(
        &home.join(".local/share/applications/mimeinfo.cache"),
        "mime",
    );
    write(
        &home.join(".config/systemd/user/some-other.service"),
        "other",
    );
    write(
        &prefix.join("lib/scuffed-stat-tracker/keep-user.txt"),
        "user",
    );
    let neighbor = prefix.join("bin/neighbor-tool");
    write(&neighbor, "neighbor\n");

    let exe = prefix.join("bin/stat-tracker-gui");
    let origin = decide(&exe, &home, None);
    assert!(matches!(origin, InstallOrigin::Bootstrap { .. }));
    let dialog = open_dialog(
        &exe,
        &home,
        None,
        &spec_path(&home, &prefix, PathClass::Data),
    );
    match &dialog {
        UninstallDialog::Confirm { delete_data, .. } => assert!(!*delete_data),
        other => panic!("expected confirm, got {other:?}"),
    }

    let report = apply(&request(&home, &prefix, false, origin)).unwrap();
    assert!(!report.skipped);
    assert!(report.removed_files > 0);
    let log = fs::read_to_string(home.join("systemctl.log")).unwrap();
    assert!(log.contains("disable --now scuffed-stat-tracker.service"));
    assert!(log.contains("disable --now scuffed-stat-tracker.timer"));
    assert!(!log.contains("UNIT_MISSING"));
    assert!(neighbor.is_file(), "file next to the binary was removed");
    assert_eq!(fs::read_to_string(&neighbor).unwrap(), "neighbor\n");
    assert!(!exe.exists());
    assert!(!spec_path(&home, &prefix, PathClass::Desktop).exists());
    assert!(!spec_path(&home, &prefix, PathClass::Unit).exists());
    assert!(!spec_path(&home, &prefix, PathClass::Autostart).exists());
    let data = spec_path(&home, &prefix, PathClass::Data);
    assert!(data.join("stats.surrealkv/db").is_file(), "games database");
    assert!(data.join("debug/crop.png").is_file(), "debug crop");
    assert!(data.join("shadow/digits.jsonl").is_file(), "shadow log");
    let config = spec_path(&home, &prefix, PathClass::Config).join("config.toml");
    assert!(fs::read_to_string(config).unwrap().contains("secret-token"));
    assert_eq!(fs::read_to_string(home.join("keep-me")).unwrap(), "keep");
    assert!(prefix.join("bin/other-tool").is_file());
    assert!(neighbor.is_file());
    assert!(prefix.join("lib/libother.so").is_file());
    assert!(
        home.join(".local/share/applications/mimeinfo.cache")
            .is_file()
    );
    assert!(
        home.join(".config/systemd/user/some-other.service")
            .is_file()
    );
    assert!(
        prefix
            .join("lib/scuffed-stat-tracker/keep-user.txt")
            .is_file()
    );
}

#[test]
fn uninstall_removes_the_license_tree() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let prefix = home.join(".local");
    fs::create_dir_all(&home).unwrap();
    layout(&home, &prefix);
    let licenses = spec_path(&home, &prefix, PathClass::Licenses);
    let notice = licenses.join("extra/NOTICE.txt");
    write(&notice, "license\n");
    let manifest = spec_path(&home, &prefix, PathClass::Manifest);
    let mut recorded = fs::read_to_string(&manifest).unwrap();
    if !recorded.ends_with('\n') {
        recorded.push('\n');
    }
    recorded.push_str(&notice.display().to_string());
    recorded.push('\n');
    fs::write(&manifest, recorded).unwrap();
    let other = prefix.join("share/licenses/other-pkg.txt");
    write(&other, "keep\n");
    let origin = decide(&prefix.join("bin/stat-tracker-gui"), &home, None);
    apply(&request(&home, &prefix, false, origin)).unwrap();
    assert!(!licenses.exists(), "license tree survived");
    assert_eq!(fs::read_to_string(&other).unwrap(), "keep\n");
}

#[test]
fn fallback_removes_the_license_tree() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let prefix = home.join(".local");
    fs::create_dir_all(&home).unwrap();
    layout(&home, &prefix);
    let licenses = spec_path(&home, &prefix, PathClass::Licenses);
    let notice = licenses.join("NOTICE.txt");
    write(&notice, "license\n");
    fs::remove_file(spec_path(&home, &prefix, PathClass::Manifest)).unwrap();
    let origin = decide(&prefix.join("bin/stat-tracker-gui"), &home, None);
    apply(&request(&home, &prefix, false, origin)).unwrap();
    assert!(!licenses.exists(), "fallback left the license tree");
}

#[test]
fn missing_manifest_confirms_the_fixed_list_and_keeps_a_neighbor() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let prefix = home.join(".local");
    fs::create_dir_all(&home).unwrap();
    layout(&home, &prefix);
    let manifest = spec_path(&home, &prefix, PathClass::Manifest);
    fs::remove_file(&manifest).unwrap();
    let neighbor = prefix.join("bin/neighbor-tool");
    write(&neighbor, "neighbor\n");
    let exe = prefix.join("bin/stat-tracker-gui");
    let dialog = open_dialog(
        &exe,
        &home,
        None,
        &spec_path(&home, &prefix, PathClass::Data),
    );
    match &dialog {
        UninstallDialog::Confirm {
            fallback,
            delete_data,
            ..
        } => {
            assert!(*fallback);
            assert!(!*delete_data);
        }
        other => panic!("expected confirm, got {other:?}"),
    }
    let shown: Vec<_> = preview(
        &home,
        &prefix,
        false,
        &spec_path(&home, &prefix, PathClass::Data),
        None,
    )
    .into_iter()
    .flat_map(|group| group.paths)
    .collect();
    assert!(shown.contains(&exe));
    assert!(!shown.contains(&neighbor));
    let origin = decide(&exe, &home, None);
    apply(&request(&home, &prefix, false, origin)).unwrap();
    assert!(!exe.exists());
    assert!(neighbor.is_file());
    assert_eq!(fs::read_to_string(&neighbor).unwrap(), "neighbor\n");
    let config = spec_path(&home, &prefix, PathClass::Config).join("config.toml");
    assert!(fs::read_to_string(config).unwrap().contains("secret-token"));
}

#[test]
fn config_toml_recorded_in_the_manifest_stays_unless_data_is_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let prefix = home.join(".local");
    fs::create_dir_all(&home).unwrap();
    layout(&home, &prefix);
    let config = spec_path(&home, &prefix, PathClass::Config).join("config.toml");
    let manifest = spec_path(&home, &prefix, PathClass::Manifest);
    let mut text = fs::read_to_string(&manifest).unwrap();
    text.push('\n');
    text.push_str(&config.display().to_string());
    text.push('\n');
    fs::write(&manifest, text).unwrap();
    let plan = removal_plan(&home, &prefix, None);
    assert!(!plan.fallback);
    assert!(!plan.files.iter().any(|path| path == &config));
    let origin = decide(&prefix.join("bin/stat-tracker-gui"), &home, None);
    apply(&request(&home, &prefix, false, origin)).unwrap();
    assert!(
        fs::read_to_string(&config)
            .unwrap()
            .contains("secret-token")
    );
}

#[test]
fn purge_removes_data_and_config_only() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let prefix = home.join(".local");
    fs::create_dir_all(&home).unwrap();
    layout(&home, &prefix);
    write(&home.join("keep-me"), "keep");
    let origin = decide(&prefix.join("bin/stat-tracker-gui"), &home, None);
    apply(&request(&home, &prefix, true, origin)).unwrap();
    assert!(!spec_path(&home, &prefix, PathClass::Data).exists());
    assert!(!spec_path(&home, &prefix, PathClass::Config).exists());
    assert_eq!(fs::read_to_string(home.join("keep-me")).unwrap(), "keep");
}

#[test]
fn data_dir_symlink_is_not_followed() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let prefix = home.join(".local");
    let elsewhere = dir.path().join("elsewhere");
    fs::create_dir_all(&home).unwrap();
    layout(&home, &prefix);
    let data = spec_path(&home, &prefix, PathClass::Data);
    fs::remove_dir_all(&data).unwrap();
    write(&elsewhere.join("secret"), "nope");
    std::os::unix::fs::symlink(&elsewhere, &data).unwrap();
    let origin = decide(&prefix.join("bin/stat-tracker-gui"), &home, None);
    let err = apply(&request(&home, &prefix, true, origin)).unwrap_err();
    assert!(err.contains("Still there"), "{err}");
    assert!(!err.contains("Os {"), "{err}");
    assert!(elsewhere.join("secret").is_file());
}

#[test]
fn manifest_cannot_escape_home_or_use_dotdot() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let prefix = home.join(".local");
    fs::create_dir_all(&home).unwrap();
    layout(&home, &prefix);
    let outside = dir.path().join("outside-secret");
    write(&outside, "secret\n");
    let manifest = spec_path(&home, &prefix, PathClass::Manifest);
    let mut text = fs::read_to_string(&manifest).unwrap();
    text.push_str("\n/etc/x\n");
    text.push_str(&format!(
        "{}\n",
        prefix.join("bin/../../outside-secret").display()
    ));
    text.push_str(&format!("{}\n", outside.display()));
    fs::write(&manifest, text).unwrap();
    let plan = removal_plan(&home, &prefix, None);
    assert!(
        plan.files
            .iter()
            .all(|path| !path.ends_with("outside-secret"))
    );
    assert!(plan.files.iter().all(|path| path != Path::new("/etc/x")));
    let origin = decide(&prefix.join("bin/stat-tracker-gui"), &home, None);
    apply(&request(&home, &prefix, false, origin)).unwrap();
    assert_eq!(fs::read_to_string(&outside).unwrap(), "secret\n");
    assert!(!prefix.join("bin/stat-tracker-gui").exists());
}

#[test]
fn prefix_outside_home_lists_paths_and_deletes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let prefix = dir.path().join("opt").join("scuffed");
    fs::create_dir_all(&home).unwrap();
    layout(&home, &prefix);
    let exe = prefix.join("bin/stat-tracker-gui");
    assert!(matches!(
        decide(&exe, &home, None),
        InstallOrigin::Outside { .. }
    ));
    let dialog = open_dialog(&exe, &home, None, &home.join("data"));
    match dialog {
        UninstallDialog::Manual { detail, paths, .. } => {
            assert_eq!(detail, "Remove it manually.");
            assert!(paths.contains(&exe));
        }
        other => panic!("expected a manual dialog, got {other:?}"),
    }
    let mut req = request(
        &home,
        &prefix,
        true,
        InstallOrigin::Bootstrap {
            prefix: prefix.clone(),
        },
    );
    req.prefix = prefix.clone();
    let report = apply(&req).unwrap();
    assert!(report.skipped);
    assert!(exe.is_file());
}

#[test]
fn checkbox_deletes_the_configured_data_dir() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let prefix = home.join(".local");
    fs::create_dir_all(&home).unwrap();
    layout(&home, &prefix);
    let custom = home.join("saved-games");
    write(&custom.join("stats.surrealkv/db"), "custom\n");
    let default_data = spec_path(&home, &prefix, PathClass::Data);
    let shown: Vec<_> = preview(&home, &prefix, true, &custom, None)
        .into_iter()
        .flat_map(|group| group.paths)
        .collect();
    assert!(shown.contains(&custom));
    assert!(!shown.contains(&default_data) || custom == default_data);
    let mut req = request(
        &home,
        &prefix,
        true,
        decide(&prefix.join("bin/stat-tracker-gui"), &home, None),
    );
    req.data_dir = custom.clone();
    apply(&req).unwrap();
    assert!(!custom.exists());
    assert!(default_data.join("stats.surrealkv/db").is_file());

    let outside = dir.path().join("outside-data");
    write(&outside.join("db"), "nope\n");
    let saved = preview(&home, &prefix, true, &outside, None)
        .into_iter()
        .find(|group| group.heading == "Saved games")
        .unwrap();
    assert!(saved.paths.contains(&outside));
    assert!(saved.note.contains("left in place"));
    layout(&home, &prefix);
    let mut left = request(
        &home,
        &prefix,
        true,
        decide(&prefix.join("bin/stat-tracker-gui"), &home, None),
    );
    left.data_dir = outside.clone();
    apply(&left).unwrap();
    assert!(outside.join("db").is_file());
}

#[test]
fn appimage_file_is_removed_and_missing_files_are_hidden() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    fs::create_dir_all(home.join("Downloads")).unwrap();
    let image = home.join("Downloads/ScuffedStatTracker.AppImage");
    write(&image, "appimage\n");
    let prefix = home.join(".local");
    fs::create_dir_all(prefix.join("bin")).unwrap();
    let missing = prefix.join("bin/stat-tracker-gui");
    match decide(&image, &home, None) {
        InstallOrigin::Bootstrap { prefix: got } => assert_eq!(got, prefix),
        other => panic!("expected a script install, got {other:?}"),
    }
    let shown: Vec<_> = preview(&home, &prefix, false, &home.join("data"), Some(&image))
        .into_iter()
        .flat_map(|group| group.paths)
        .collect();
    assert!(shown.contains(&image));
    assert!(!shown.contains(&missing));
    let mut req = request(
        &home,
        &prefix,
        false,
        InstallOrigin::Bootstrap {
            prefix: prefix.clone(),
        },
    );
    req.appimage = Some(image.clone());
    write(&req.systemctl, "#!/bin/sh\nexit 0\n");
    make_executable(&req.systemctl);
    apply(&req).unwrap();
    assert!(!image.exists());
}

#[test]
fn probe_package_owner_reads_the_package_manager() {
    let dir = tempfile::tempdir().unwrap();
    let pacman = dir.path().join("pacman");
    write(
        &pacman,
        "#!/bin/sh\nif [ \"$1\" = -Qo ]; then echo \"$2 is owned by scuffed-stat-tracker 1.0-1\"; exit 0; fi\nexit 1\n",
    );
    let dpkg = dir.path().join("dpkg");
    write(&dpkg, "#!/bin/sh\nexit 1\n");
    make_executable(&pacman);
    make_executable(&dpkg);
    let target = Path::new("/usr/bin/stat-tracker-gui");
    let owner = probe_package_owner_with(target, &pacman, &dpkg).unwrap();
    assert_eq!(
        owner.remove_command(),
        "sudo pacman -R scuffed-stat-tracker"
    );
    assert!(probe_package_owner(&dir.path().join("not-a-tracked-binary")).is_none());
}

#[test]
fn systemctl_failure_removes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let prefix = home.join(".local");
    fs::create_dir_all(&home).unwrap();
    layout(&home, &prefix);
    let req = request(
        &home,
        &prefix,
        false,
        decide(&prefix.join("bin/stat-tracker-gui"), &home, None),
    );
    write(&req.systemctl, "#!/bin/sh\necho active\nexit 0\n");
    make_executable(&req.systemctl);
    let err = apply(&req).unwrap_err();
    assert!(err.contains("still running"), "{err}");
    assert!(prefix.join("bin/stat-tracker-gui").is_file());
}

/// `disable --now` does not see a tracker the GUI started itself.
/// Files stay while that process is still alive.
#[test]
fn a_live_tracker_process_blocks_uninstall_after_disable() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let prefix = home.join(".local");
    fs::create_dir_all(&home).unwrap();
    layout(&home, &prefix);
    let req = request(
        &home,
        &prefix,
        false,
        decide(&prefix.join("bin/stat-tracker-gui"), &home, None),
    );
    let err = apply_with_tracker_check(&req, tracker_is_alive).unwrap_err();
    assert_eq!(err, "The tracker is still running. Nothing was removed.");
    assert!(prefix.join("bin/stat-tracker-gui").is_file());
    let log = fs::read_to_string(home.join("systemctl.log")).unwrap();
    assert!(
        log.contains("disable"),
        "the process check runs after disable --now, log={log}"
    );
}

fn tracker_is_alive(_: &Path) -> bool {
    true
}

/// The checkbox test's stand-in used to exit 1 with an empty stderr when
/// the unit file was already gone. That is "not installed", and it must
/// not block removal. This is the failure CI hit.
#[test]
fn missing_unit_file_does_not_block_uninstall() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let prefix = home.join(".local");
    fs::create_dir_all(&home).unwrap();
    layout(&home, &prefix);
    let unit = spec_path(&home, &prefix, PathClass::Unit);
    fs::remove_file(&unit).unwrap();
    let exe = prefix.join("bin/stat-tracker-gui");
    apply(&request(&home, &prefix, false, decide(&exe, &home, None))).unwrap();
    assert!(!exe.exists());
    let log = fs::read_to_string(home.join("systemctl.log")).unwrap();
    assert!(log.contains("UNIT_MISSING"), "{log}");
}

/// A one-shot "text file busy" / "temporarily unavailable" from systemctl
/// used to abort the uninstall. The stop is retried, then files go.
#[test]
fn transient_stop_failure_is_retried_then_files_are_removed() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let prefix = home.join(".local");
    fs::create_dir_all(&home).unwrap();
    layout(&home, &prefix);
    let req = request(
        &home,
        &prefix,
        false,
        decide(&prefix.join("bin/stat-tracker-gui"), &home, None),
    );
    let count = home.join("systemctl.count");
    write(
        &req.systemctl,
        &format!(
            "#!/bin/sh\nn=0\nif [ -f '{count}' ]; then n=$(cat '{count}'); fi\nn=$((n + 1))\nprintf '%s\\n' \"$n\" > '{count}'\nif [ \"$2\" = disable ] && [ \"$n\" -eq 1 ]; then echo 'Resource temporarily unavailable' >&2; exit 1; fi\nexit 0\n",
            count = count.display()
        ),
    );
    make_executable(&req.systemctl);
    apply(&req).unwrap();
    let attempts: u32 = fs::read_to_string(&count).unwrap().trim().parse().unwrap();
    assert!(
        attempts > 1,
        "a transient systemctl failure must be retried, attempts={attempts}"
    );
    assert!(!prefix.join("bin/stat-tracker-gui").exists());
}

#[test]
fn permission_denied_from_systemctl_removes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let prefix = home.join(".local");
    fs::create_dir_all(&home).unwrap();
    layout(&home, &prefix);
    let req = request(
        &home,
        &prefix,
        false,
        decide(&prefix.join("bin/stat-tracker-gui"), &home, None),
    );
    write(
        &req.systemctl,
        "#!/bin/sh\necho 'Permission denied' >&2\nexit 1\n",
    );
    make_executable(&req.systemctl);
    let err = apply(&req).unwrap_err();
    assert!(err.contains("Could not stop the tracker"), "{err}");
    assert!(prefix.join("bin/stat-tracker-gui").is_file());
}

#[test]
fn missing_systemctl_still_removes_files() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let prefix = home.join(".local");
    fs::create_dir_all(&home).unwrap();
    layout(&home, &prefix);
    let req = request(
        &home,
        &prefix,
        false,
        decide(&prefix.join("bin/stat-tracker-gui"), &home, None),
    );
    fs::remove_file(&req.systemctl).unwrap();
    apply(&req).unwrap();
    assert!(!prefix.join("bin/stat-tracker-gui").exists());
}

/// Q85: without systemd only the process check can see a running tracker.
#[test]
fn missing_systemctl_with_a_live_tracker_removes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let prefix = home.join(".local");
    fs::create_dir_all(&home).unwrap();
    layout(&home, &prefix);
    let req = request(
        &home,
        &prefix,
        false,
        decide(&prefix.join("bin/stat-tracker-gui"), &home, None),
    );
    fs::remove_file(&req.systemctl).unwrap();
    let err = apply_with_tracker_check(&req, tracker_is_alive).unwrap_err();
    assert_eq!(err, STILL_RUNNING);
    assert!(prefix.join("bin/stat-tracker-gui").is_file());
}

#[test]
fn halfway_failure_says_what_is_left() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let prefix = home.join(".local");
    fs::create_dir_all(&home).unwrap();
    layout(&home, &prefix);
    let bin = prefix.join("bin");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(&bin).unwrap().permissions();
        perms.set_mode(0o555);
        fs::set_permissions(&bin, perms).unwrap();
    }
    let origin = decide(&prefix.join("bin/stat-tracker-gui"), &home, None);
    let err = apply(&request(&home, &prefix, false, origin)).unwrap_err();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(&bin).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&bin, perms).unwrap();
    }
    assert!(err.contains("Uninstall stopped"), "{err}");
    assert!(err.contains("Still there"), "{err}");
    assert!(!err.contains("Os {"), "{err}");
    assert!(prefix.join("bin/stat-tracker-gui").is_file());
}

#[test]
fn broad_saved_folders_keep_other_files() {
    for name in [".config", "Documents", "Games"] {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let prefix = home.join(".local");
        fs::create_dir_all(&home).unwrap();
        layout(&home, &prefix);
        let data = home.join(name);
        write(&data.join("stats.surrealkv/db"), "games\n");
        write(&data.join("keep-me.txt"), "stay\n");
        write(&data.join("other-app/file"), "other\n");
        let install_note = prefix.join("keep-install.txt");
        write(&install_note, "install\n");
        let mut req = request(
            &home,
            &prefix,
            true,
            decide(&prefix.join("bin/stat-tracker-gui"), &home, None),
        );
        req.data_dir = data.clone();
        apply(&req).unwrap();
        assert!(data.is_dir(), "{name}");
        assert_eq!(
            fs::read_to_string(data.join("keep-me.txt")).unwrap(),
            "stay\n"
        );
        assert_eq!(
            fs::read_to_string(data.join("other-app/file")).unwrap(),
            "other\n"
        );
        assert!(!data.join("stats.surrealkv").exists(), "{name}");
        assert_eq!(fs::read_to_string(&install_note).unwrap(), "install\n");
        assert!(prefix.is_dir(), "{name}");
        if name == ".config" {
            assert!(!spec_path(&home, &prefix, PathClass::Config).exists());
        }
    }
}

#[test]
fn unusable_home_deletes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let prefix = dir.path().join("opt").join("scuffed");
    let exe = prefix.join("bin/stat-tracker-gui");
    write(&exe, "gui\n");
    assert!(!home_is_usable(Path::new("/")));
    assert!(!home_is_usable(Path::new("")));
    assert!(!home_is_usable(&dir.path().join("missing")));
    for home in [
        PathBuf::from("/"),
        PathBuf::from(""),
        dir.path().join("missing"),
    ] {
        match open_dialog(&exe, &home, None, &dir.path().join("data")) {
            UninstallDialog::Manual { detail, .. } => {
                assert!(detail.contains("home folder"), "{detail}");
            }
            other => panic!("expected a refusal, got {other:?}"),
        }
        let err = apply(&UninstallRequest {
            home,
            prefix: prefix.clone(),
            data_dir: dir.path().join("data"),
            appimage: None,
            delete_data: true,
            origin: InstallOrigin::Bootstrap {
                prefix: prefix.clone(),
            },
            systemctl: dir.path().join("systemctl"),
            settings_dirs: Vec::new(),
        })
        .unwrap_err();
        assert!(err.contains("home folder"), "{err}");
        assert_eq!(fs::read_to_string(&exe).unwrap(), "gui\n");
    }
}

#[test]
fn appimage_env_is_ignored_unless_this_program_is_an_appimage() {
    let image = PathBuf::from("/tmp/Scuffed.AppImage");
    assert_eq!(
        appimage_override(Path::new("/usr/bin/stat-tracker-gui"), Some(image.clone())),
        None
    );
    let mounted = Path::new("/tmp/.mount_Scuffed/stat-tracker-gui");
    assert_eq!(appimage_override(mounted, Some(image.clone())), Some(image));
    assert_eq!(appimage_override(mounted, None), None);
}

#[test]
fn no_user_bus_still_removes_files() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let prefix = home.join(".local");
    fs::create_dir_all(&home).unwrap();
    layout(&home, &prefix);
    let req = request(
        &home,
        &prefix,
        false,
        decide(&prefix.join("bin/stat-tracker-gui"), &home, None),
    );
    write(
        &req.systemctl,
        "#!/bin/sh\necho 'Failed to connect to bus: No such file or directory' >&2\necho 'System has not been booted with systemd as init system (PID 1). Can\\'t operate.' >&2\nexit 1\n",
    );
    make_executable(&req.systemctl);
    apply(&req).unwrap();
    assert!(!prefix.join("bin/stat-tracker-gui").exists());
}

#[test]
fn home_symlink_still_removes_the_tracker_files() {
    let base = tempfile::tempdir().unwrap();
    let real_home = base.path().join("var").join("home").join("user");
    fs::create_dir_all(&real_home).unwrap();
    let home_link = base.path().join("home");
    std::os::unix::fs::symlink(base.path().join("var").join("home"), &home_link).unwrap();
    let home = home_link.join("user");
    let prefix = home.join(".local");
    layout(&home, &prefix);
    let exe = prefix.join("bin/stat-tracker-gui");
    assert!(exe.is_file());
    apply(&request(&home, &prefix, false, decide(&exe, &home, None))).unwrap();
    assert!(!exe.exists());
    assert!(!real_home.join(".local/bin/stat-tracker-gui").exists());
}

#[test]
fn symlink_parent_is_reported_as_still_there() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let prefix = home.join(".local");
    fs::create_dir_all(&home).unwrap();
    layout(&home, &prefix);
    let bin = prefix.join("bin");
    let real_bin = prefix.join("real-bin");
    fs::rename(&bin, &real_bin).unwrap();
    std::os::unix::fs::symlink(&real_bin, &bin).unwrap();
    let err = apply(&request(
        &home,
        &prefix,
        false,
        decide(&bin.join("stat-tracker-gui"), &home, None),
    ))
    .unwrap_err();
    assert!(err.contains("Still there"), "{err}");
    assert!(!err.contains("Uninstall complete"), "{err}");
    assert!(real_bin.join("stat-tracker-gui").is_file());
}

/// A link under a tracker name is named at the end, and the rest still goes.
#[test]
fn a_link_in_the_data_folder_does_not_stop_the_purge() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let prefix = home.join(".local");
    fs::create_dir_all(&home).unwrap();
    layout(&home, &prefix);
    let outside = dir.path().join("outside.log");
    write(&outside, "not ours\n");
    let data = home.join("saved");
    write(&data.join("stats.surrealkv/db"), "games\n");
    write(&data.join("screencast-restore-token"), "token\n");
    for link in ["perf.log", "debug"] {
        std::os::unix::fs::symlink(&outside, data.join(link)).unwrap();
    }
    let config = spec_path(&home, &prefix, PathClass::Config).join("config.toml");
    write(&config, "sync_token = \"secret\"\n");
    let origin = decide(&prefix.join("bin/stat-tracker-gui"), &home, None);
    let mut req = request(&home, &prefix, true, origin);
    req.data_dir = data.clone();
    let err = apply(&req).unwrap_err();
    for link in ["perf.log", "debug"] {
        assert!(
            err.contains(&data.join(link).display().to_string()),
            "{err}"
        );
    }
    let mut left: Vec<_> = fs::read_dir(&data)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    left.sort();
    assert_eq!(left, ["debug", "perf.log"]);
    assert!(!config.exists());
    assert_eq!(fs::read_to_string(&outside).unwrap(), "not ours\n");
}
