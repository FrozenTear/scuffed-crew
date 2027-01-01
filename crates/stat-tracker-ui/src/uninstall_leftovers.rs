//! Load-check stage and hidden previous binaries left when an update is killed.
//!
//! Same three names as `remove_updater_leftovers` in `dist/uninstall.sh`.
//! A symlink is unlinked and not followed. A previous path that is a
//! directory is left alone. A path outside the home folder and the install
//! folder is left alone.

use std::fs;
use std::path::Path;

use super::{PathClass, confined_path, lib_dir, parent_is_symlink, parents_are_real, spec_path};

pub(super) fn remove_updater_leftovers(
    home: &Path,
    prefix: &Path,
) -> Result<(), std::path::PathBuf> {
    if let Some(lib) = lib_dir(home, prefix)
        && let Some(parent) = lib.parent()
    {
        remove_load_check_stage(&parent.join(".scuffed-stat-tracker-smoke"), home, prefix)?;
    }
    let bin = spec_path(home, prefix, PathClass::Bin);
    if let Some(bin_dir) = bin.parent()
        && bin_dir != Path::new("")
    {
        for name in [
            ".scuffed-stat-tracker.previous",
            ".stat-tracker-gui.previous",
        ] {
            remove_previous_binary(&bin_dir.join(name), home, prefix)?;
        }
    }
    Ok(())
}

fn leftover_is_safe(path: &Path, home: &Path, prefix: &Path) -> bool {
    !parent_is_symlink(path) && parents_are_real(path) && confined_path(path, home, prefix)
}

fn remove_load_check_stage(
    stage: &Path,
    home: &Path,
    prefix: &Path,
) -> Result<(), std::path::PathBuf> {
    let meta = match fs::symlink_metadata(stage) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(_) => return Err(stage.to_path_buf()),
    };
    if !leftover_is_safe(stage, home, prefix) {
        return Ok(());
    }
    if meta.file_type().is_symlink() || meta.is_file() {
        fs::remove_file(stage).map_err(|_| stage.to_path_buf())?;
        return Ok(());
    }
    fs::remove_dir_all(stage).map_err(|_| stage.to_path_buf())
}

fn remove_previous_binary(
    hold: &Path,
    home: &Path,
    prefix: &Path,
) -> Result<(), std::path::PathBuf> {
    let meta = match fs::symlink_metadata(hold) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(_) => return Err(hold.to_path_buf()),
    };
    if !leftover_is_safe(hold, home, prefix) {
        return Ok(());
    }
    // The installer only leaves a regular file or a symlink here.
    if meta.is_dir() && !meta.file_type().is_symlink() {
        return Ok(());
    }
    fs::remove_file(hold).map_err(|_| hold.to_path_buf())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    use super::super::{InstallOrigin, PathClass, UninstallRequest, apply, spec_path};

    fn write(path: &Path, body: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, body).unwrap();
    }

    fn request(home: &Path, prefix: &Path) -> UninstallRequest {
        let systemctl = home.join("systemctl");
        write(&systemctl, "#!/bin/sh\nexit 0\n");
        let mut perms = fs::metadata(&systemctl).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&systemctl, perms).unwrap();
        UninstallRequest {
            home: home.to_path_buf(),
            prefix: prefix.to_path_buf(),
            data_dir: home.join(".local/share/scuffed-stat-tracker"),
            appimage: None,
            delete_data: false,
            origin: InstallOrigin::Bootstrap {
                prefix: prefix.to_path_buf(),
            },
            systemctl,
            settings_dirs: Vec::new(),
        }
    }

    #[test]
    fn uninstall_removes_the_load_check_stage_and_previous_binaries() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let prefix = home.join(".local");
        fs::create_dir_all(&home).unwrap();
        let lib = spec_path(&home, &prefix, PathClass::LibDir);
        let stage = lib.parent().unwrap().join(".scuffed-stat-tracker-smoke");
        write(&stage.join("bin/scuffed-stat-tracker"), "staged\n");
        let bin = prefix.join("bin");
        write(&bin.join(".scuffed-stat-tracker.previous"), "held-daemon\n");
        write(&bin.join(".stat-tracker-gui.previous"), "held-gui\n");
        write(&bin.join("neighbor-tool"), "neighbor\n");
        write(&lib.parent().unwrap().join(".keep-me"), "keep\n");
        apply(&request(&home, &prefix)).unwrap();
        assert!(!stage.exists(), "load-check stage survived uninstall");
        assert!(!bin.join(".scuffed-stat-tracker.previous").exists());
        assert!(!bin.join(".stat-tracker-gui.previous").exists());
        assert_eq!(
            fs::read_to_string(bin.join("neighbor-tool")).unwrap(),
            "neighbor\n"
        );
        assert_eq!(
            fs::read_to_string(lib.parent().unwrap().join(".keep-me")).unwrap(),
            "keep\n"
        );
    }

    #[test]
    fn uninstall_leaves_a_previous_path_that_is_a_directory() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let prefix = home.join(".local");
        fs::create_dir_all(&home).unwrap();
        let hold = prefix.join("bin/.scuffed-stat-tracker.previous");
        write(&hold.join("keep"), "keep\n");
        apply(&request(&home, &prefix)).unwrap();
        assert_eq!(fs::read_to_string(hold.join("keep")).unwrap(), "keep\n");
    }

    #[test]
    fn uninstall_unlinks_a_stage_symlink_without_following_it() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let prefix = home.join(".local");
        fs::create_dir_all(&home).unwrap();
        let real = dir.path().join("real-stage");
        write(&real.join("secret"), "nope\n");
        let lib = spec_path(&home, &prefix, PathClass::LibDir);
        let stage = lib.parent().unwrap().join(".scuffed-stat-tracker-smoke");
        fs::create_dir_all(stage.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&real, &stage).unwrap();
        apply(&request(&home, &prefix)).unwrap();
        assert!(!stage.exists(), "stage symlink survived uninstall");
        assert_eq!(fs::read_to_string(real.join("secret")).unwrap(), "nope\n");
    }
}
