//! Uninstall of one copy while another install is in use (Q81).

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use super::super::{
    InstallOrigin, PathClass, UninstallRequest, apply_with_tracker_check, preview, spec_path,
};
use super::{find, find_in, others_tracker_runs_as};

fn write(path: &Path, body: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
}

struct Case {
    dir: tempfile::TempDir,
    /// The request to uninstall the copy in `~/second`.
    req: UninstallRequest,
    unit: PathBuf,
    menu: PathBuf,
    model: PathBuf,
    crops: PathBuf,
}

impl Case {
    fn home(&self) -> &Path {
        &self.req.home
    }

    fn main_program(&self) -> PathBuf {
        self.home().join(".local/bin/scuffed-stat-tracker")
    }

    /// What systemctl was asked to do.
    fn asked(&self) -> String {
        fs::read_to_string(self.dir.path().join("log")).unwrap_or_default()
    }
}

/// The main install in `~/.local`, and a second one whose record also lists
/// the shared files. The unit and the menu entry start `starts`.
fn case(starts: &str, delete_data: bool) -> Case {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let prefix = home.join("second");
    for root in [&home.join(".local"), &prefix] {
        write(&root.join("bin/scuffed-stat-tracker"), "tracker");
        write(&root.join("bin/stat-tracker-gui"), "app");
    }
    let unit = spec_path(&home, &prefix, PathClass::Unit);
    write(
        &unit,
        &format!("[Service]\nExecStart=%h/{starts}/bin/scuffed-stat-tracker\n"),
    );
    let menu = spec_path(&home, &prefix, PathClass::Desktop);
    let app = home.join(starts).join("bin/stat-tracker-gui");
    write(&menu, &format!("[Desktop Entry]\nExec={}\n", app.display()));
    let data_dir = spec_path(&home, &prefix, PathClass::Data);
    let model = data_dir.join("tessdata/eng.traineddata");
    write(&model, "model");
    write(&data_dir.join("stats.surrealkv/db"), "games");
    let crops = data_dir.join("private/own-name/seeds.json");
    write(&crops, "crop");
    let manifest = spec_path(&home, &prefix, PathClass::Manifest);
    let listed = [
        prefix.join("bin/scuffed-stat-tracker"),
        prefix.join("bin/stat-tracker-gui"),
        unit.clone(),
        menu.clone(),
        model.clone(),
        manifest.clone(),
    ];
    write(
        &manifest,
        &listed.map(|path| path.display().to_string()).join("\n"),
    );
    let systemctl = dir.path().join("systemctl");
    let log = dir.path().join("log");
    write(
        &systemctl,
        &format!("#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\n", log.display()),
    );
    fs::set_permissions(&systemctl, fs::Permissions::from_mode(0o755)).unwrap();
    Case {
        req: UninstallRequest {
            data_dir,
            appimage: None,
            delete_data,
            origin: InstallOrigin::Bootstrap {
                prefix: prefix.clone(),
            },
            systemctl,
            settings_dirs: Vec::new(),
            home,
            prefix,
        },
        dir,
        unit,
        menu,
        model,
        crops,
    }
}

#[test]
fn removing_a_second_copy_leaves_the_main_install_working() {
    let case = case(".local", false);
    let groups = preview(
        &case.req.home,
        &case.req.prefix,
        false,
        &case.req.data_dir,
        None,
    );
    let other = groups.iter().find(|g| g.heading == "Another install");
    assert_eq!(
        other.expect("named before").paths,
        [
            case.main_program(),
            case.unit.clone(),
            case.menu.clone(),
            case.model.clone()
        ]
    );
    assert!(!groups[0].paths.contains(&case.unit), "not under Files");
    assert!(
        groups
            .iter()
            .all(|g| !g.paths.iter().any(|p| case.crops.starts_with(p)))
    );

    apply_with_tracker_check(&case.req, |_| false).unwrap();
    assert!(!case.req.prefix.join("bin/stat-tracker-gui").exists());
    assert!(!case.asked().contains("disable"), "{}", case.asked());
    for path in [
        &case.main_program(),
        &case.unit,
        &case.menu,
        &case.model,
        &case.crops,
    ] {
        assert!(path.exists(), "{}", path.display());
    }
}

/// The copy whose service is in use still removes everything of its own.
#[test]
fn a_copy_with_its_own_service_goes_whole() {
    let case = case("second", false);
    assert_eq!(find(case.home(), &case.req.prefix), None);
    apply_with_tracker_check(&case.req, |_| false).unwrap();
    assert!(
        case.asked()
            .contains("disable --now scuffed-stat-tracker.service")
    );
    for path in [&case.unit, &case.menu, &case.model, &case.crops] {
        assert!(!path.exists(), "{}", path.display());
    }
    assert!(case.main_program().is_file());
}

/// A system package below our own unit: the service is ours, the models and
/// the pictures are shared.
#[test]
fn a_package_is_found_behind_our_own_unit() {
    let case = case("second", false);
    let system = case.dir.path().join("units");
    let program = case.dir.path().join("usr/bin/scuffed-stat-tracker");
    write(
        &system.join("scuffed-stat-tracker.service"),
        &format!("ExecStart=\"{}\"\n", program.display()),
    );
    let look = || find_in(case.home(), &case.req.prefix, std::slice::from_ref(&system));
    assert_eq!(look(), None, "a unit of a package that is gone");
    write(&program, "tracker");
    let other = look().unwrap();
    assert_eq!((&other.program, other.runs_service), (&program, false));
    assert!(other.uses(&case.model, case.home(), &case.req.prefix));
    assert!(!other.uses(&case.unit, case.home(), &case.req.prefix));
    fs::remove_file(&case.unit).unwrap();
    assert!(
        look().unwrap().runs_service,
        "systemd takes the package's now"
    );
}

/// The other install's tracker runs on only when the games stay.
#[test]
fn only_the_other_installs_tracker_runs_on() {
    let mut case = case(".local", false);
    let main = Some(case.main_program());
    let own = Some(case.req.prefix.join("bin/scuffed-stat-tracker"));
    assert!(others_tracker_runs_as(&case.req, || main.clone()));
    assert!(!others_tracker_runs_as(&case.req, || own));
    assert!(!others_tracker_runs_as(&case.req, || None));
    case.req.delete_data = true;
    assert!(!others_tracker_runs_as(&case.req, || main));
}
