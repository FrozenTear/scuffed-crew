//! A second tracker install on the same computer (Q81).
//!
//! All installs of one member share the user service, the menu entry, the
//! reading models, the saved games and the settings. Uninstalling one copy
//! leaves alone what the other uses. The same rules as
//! `other_install_program` and `is_for_other_install` in the shell scripts.

use std::fs;
use std::path::{Path, PathBuf};

use super::{PathClass, UninstallRequest, spec_path};

const UNIT: &str = "scuffed-stat-tracker.service";

/// Where packages put user units. Tests must not see a package of the
/// machine they run on.
const SYSTEM_UNIT_DIRS: &[&str] = if cfg!(test) {
    &[]
} else {
    &[
        "/etc/systemd/user",
        "/usr/local/lib/systemd/user",
        "/usr/lib/systemd/user",
    ]
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct OtherInstall {
    /// Its tracker program.
    pub(super) program: PathBuf,
    /// The user service in use starts it, and not the copy to uninstall.
    pub(super) runs_service: bool,
}

/// The other install that a user unit names, if there is one.
pub(super) fn find(home: &Path, prefix: &Path) -> Option<OtherInstall> {
    let system: Vec<PathBuf> = SYSTEM_UNIT_DIRS.iter().map(PathBuf::from).collect();
    find_in(home, prefix, &system)
}

pub(super) fn find_in(home: &Path, prefix: &Path, system: &[PathBuf]) -> Option<OtherInstall> {
    let ours = spec_path(home, prefix, PathClass::Bin);
    let units: Vec<PathBuf> = std::iter::once(&home.join(".config/systemd/user"))
        .chain(system)
        .map(|dir| dir.join(UNIT))
        .filter(|unit| unit.is_file())
        .collect();
    // systemd takes the first one.
    units.iter().enumerate().find_map(|(at, unit)| {
        let program = program_in_file(unit, "ExecStart", home)?;
        is_another_program(&program, &ours).then_some(OtherInstall {
            program,
            runs_service: at == 0,
        })
    })
}

impl OtherInstall {
    /// True when the other install uses the installed file `path`.
    pub(super) fn uses(&self, path: &Path, home: &Path, prefix: &Path) -> bool {
        if path.starts_with(spec_path(home, prefix, PathClass::Data).join("tessdata")) {
            return true;
        }
        if path.starts_with(home.join(".config/systemd/user")) {
            return self.runs_service;
        }
        path.ends_with("scuffed-stat-tracker.desktop")
            && program_in_file(path, "Exec", home).is_some_and(|program| {
                is_another_program(&program, &prefix.join("bin/stat-tracker-gui"))
            })
    }
}

/// The program of the first line `KEY=program` in a unit or desktop file.
/// Quotes, `%h` and `%%` are read the way the installer writes them.
fn program_in_file(file: &Path, key: &str, home: &Path) -> Option<PathBuf> {
    let text = fs::read_to_string(file).ok()?;
    let value = text
        .lines()
        .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))?;
    let value = match value.strip_prefix('"').and_then(|v| v.strip_suffix('"')) {
        Some(quoted) => quoted.replace("\\\"", "\"").replace("\\\\", "\\"),
        None => value.split(' ').next()?.to_string(),
    };
    let value = value
        .replace("%h", &home.to_string_lossy())
        .replace("%%", "%");
    Some(PathBuf::from(value)).filter(|path| path.is_absolute())
}

/// True when `program` is installed and is not `ours`.
fn is_another_program(program: &Path, ours: &Path) -> bool {
    let real_folder = |path: &Path| path.parent().and_then(|dir| fs::canonicalize(dir).ok());
    let same = program == ours
        || (program.file_name() == ours.file_name()
            && real_folder(program).is_some()
            && real_folder(program) == real_folder(ours));
    program.exists() && !same
}

/// True when the tracker that runs now belongs to the other install and may
/// run on, because the saved games stay.
pub(super) fn others_tracker_runs(req: &UninstallRequest) -> bool {
    others_tracker_runs_as(req, || {
        let pid = crate::daemon::daemon_running(&req.data_dir)?;
        stat_tracker::proc_id::proc_exe(pid)
    })
}

pub(super) fn others_tracker_runs_as(
    req: &UninstallRequest,
    running: impl FnOnce() -> Option<PathBuf>,
) -> bool {
    !req.delete_data
        && find(&req.home, &req.prefix).is_some()
        && running().is_some_and(|program| {
            is_another_program(&program, &spec_path(&req.home, &req.prefix, PathClass::Bin))
        })
}

#[cfg(test)]
#[path = "tests_uninstall_second.rs"]
mod tests;
