//! "Also delete saved games and settings" of the uninstall dialog.
//!
//! Only the tracker's own files go, never through a link, and never outside
//! the home folder and the install folder. What stays is returned, so the
//! end of the uninstall can name it.

use std::fs;
use std::path::{Path, PathBuf};

use stat_tracker::data_files::{child_matches, is_tracker_data_name, shared_folder_children};

use super::{PathClass, UninstallRequest, confined_path, path_exists, spec_path};

/// The folders that can hold `config.toml` and `session.env`: the one the
/// tracker and the app read, then the one the installer writes to. The same
/// rule as `settings_dirs` in `dist/install-paths.sh`.
pub(super) fn settings_dirs(home: &Path, prefix: &Path, xdg: Option<PathBuf>) -> Vec<PathBuf> {
    let listed = spec_path(home, prefix, PathClass::Config);
    let mut dirs: Vec<PathBuf> = xdg
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join("scuffed-stat-tracker"))
        .into_iter()
        .collect();
    if !dirs.contains(&listed) {
        dirs.push(listed);
    }
    dirs
}

/// [`settings_dirs`] with the `XDG_CONFIG_HOME` of this process.
pub(super) fn settings_dirs_now(home: &Path, prefix: &Path) -> Vec<PathBuf> {
    let xdg = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    settings_dirs(home, prefix, xdg)
}

fn is_broad_saved_folder(dir: &Path, home: &Path) -> bool {
    if dir == home || dir == Path::new("/") {
        return true;
    }
    matches!(
        dir.file_name().and_then(|name| name.to_str()),
        Some(
            "Documents"
                | "Games"
                | "Desktop"
                | "Downloads"
                | "Music"
                | "Pictures"
                | "Videos"
                | "Public"
                | "Templates"
                | "config"
        )
    )
}

/// Delete `path`, a file or a whole folder. A link is not followed and
/// stays. False when it is still there.
fn delete_entry(path: &Path) -> bool {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => false,
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path).is_ok(),
        Ok(_) => fs::remove_file(path).is_ok(),
        Err(_) => false,
    }
}

/// Delete only the tracker's own files inside the saved-games folder. Never
/// the folder when it contains the install folder, a settings folder, or
/// other files. Goes on after a failure and returns the paths that are still
/// present.
pub(super) fn purge_saved_games(req: &UninstallRequest) -> Vec<PathBuf> {
    let dir = req.data_dir.as_path();
    if !confined_path(dir, &req.home, &req.prefix) {
        return Vec::new();
    }
    let meta = match fs::symlink_metadata(dir) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(_) => return vec![dir.to_path_buf()],
    };
    if meta.file_type().is_symlink() {
        return vec![dir.to_path_buf()];
    }
    if !meta.is_dir() {
        return Vec::new();
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return vec![dir.to_path_buf()];
    };
    let mut left = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str().filter(|name| is_tracker_data_name(name)) else {
            continue;
        };
        let child = entry.path();
        match shared_folder_children(dir, name) {
            Some(ours) if super::is_real_dir(&child) => {
                purge_shared_folder(&child, ours, &mut left);
            }
            _ if delete_entry(&child) => {}
            _ => left.push(child),
        }
    }
    let protected = req.prefix.starts_with(dir)
        || req
            .settings_dirs
            .iter()
            .any(|settings| settings.starts_with(dir));
    if !protected && !is_broad_saved_folder(dir, &req.home) {
        let _ = fs::remove_dir(dir);
    }
    left
}

/// Delete the children of `folder` that are the tracker's, then the folder
/// when nothing else is in it.
fn purge_shared_folder(folder: &Path, ours: &[&str], left: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(folder) else {
        left.push(folder.to_path_buf());
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let is_ours = name
            .to_str()
            .is_some_and(|name| ours.iter().any(|pattern| child_matches(pattern, name)));
        if is_ours && !delete_entry(&entry.path()) {
            left.push(entry.path());
        }
    }
    let _ = fs::remove_dir(folder);
}

/// Delete `config.toml` (with the sync token) and `session.env` in every
/// settings folder. Returns the ones that are still there: behind a link,
/// outside the home folder, or not deletable.
pub(super) fn purge_settings(req: &UninstallRequest) -> Vec<PathBuf> {
    let mut left = Vec::new();
    for dir in &req.settings_dirs {
        let ours = super::is_real_dir(dir) && confined_path(dir, &req.home, &req.prefix);
        for name in ["config.toml", "session.env"] {
            let file = dir.join(name);
            if path_exists(&file) && !(ours && delete_entry(&file)) {
                left.push(file);
            }
        }
        if ours && !req.prefix.starts_with(dir) {
            let _ = fs::remove_dir(dir);
        }
    }
    left
}
