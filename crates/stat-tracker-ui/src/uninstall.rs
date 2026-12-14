//! Uninstall the tracker from this computer.
//!
//! Removes manifest entries under the home folder or the install folder,
//! plus the load-check stage and the hidden previous binaries. A package
//! owned copy is left for its package command. No manifest uses the path list.

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use iced::widget::{button, checkbox, column, container, opaque, row, text};
use iced::{Alignment, Element, Fill, Length, Padding};

use crate::app::Message;
use crate::scroll_gutter::{guttered_area, wrap_text};
use crate::theme::{
    self, FONT_BOLD, FONT_EXTRABOLD, FONT_MEDIUM, FONT_SEMIBOLD, SIZE_BODY, SIZE_FEATURED,
    SIZE_LABEL, SIZE_META, SIZE_TITLE, TEXT, TEXT_2, TEXT_3,
};

pub(crate) use crate::uninstall_names::is_tracker_data_name;

#[path = "uninstall_leftovers.rs"]
mod leftovers;

/// Shell source of the install path list. Parsed, not executed.
pub const INSTALL_PATHS_SH: &str = include_str!("../../stat-tracker/dist/install-paths.sh");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathClass {
    Bin,
    LibDir,
    Desktop,
    Unit,
    DropIn,
    Autostart,
    Helper,
    List,
    Manifest,
    Licenses,
    Data,
    Config,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    Always,
    Purge,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spec {
    pub class: PathClass,
    pub when: When,
    pub template: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageManager {
    Pacman,
    Apt,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageOwner {
    pub manager: PackageManager,
    pub package: String,
}

impl PackageOwner {
    pub fn remove_command(&self) -> String {
        match self.manager {
            PackageManager::Pacman => format!("sudo pacman -R {}", self.package),
            PackageManager::Apt => format!("sudo apt remove {}", self.package),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallOrigin {
    /// User install folder, under the home folder.
    Bootstrap { prefix: PathBuf },
    /// Owned by a system package. `command` is what the user should run.
    Package { command: String },
    /// Not a user install. Nothing is deleted.
    Outside { exe: PathBuf },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UninstallDialog {
    Confirm {
        home: PathBuf,
        prefix: PathBuf,
        /// Unchecked until the user opts in. Local data stays.
        delete_data: bool,
        /// Saved games folder the app is using.
        data_dir: PathBuf,
        /// The .AppImage file, when this copy is one.
        appimage: Option<PathBuf>,
        /// No install record. The dialog lists the original files that exist.
        fallback: bool,
    },
    /// Package manager, or a copy this app must not delete.
    Manual {
        command: Option<String>,
        detail: String,
        paths: Vec<PathBuf>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UninstallRequest {
    pub home: PathBuf,
    pub prefix: PathBuf,
    /// Folder the running app is using for saved games. Not the fixed default
    /// when Settings points somewhere else.
    pub data_dir: PathBuf,
    pub appimage: Option<PathBuf>,
    pub delete_data: bool,
    pub origin: InstallOrigin,
    pub systemctl: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UninstallReport {
    /// True when this copy is not a user install. No path was touched.
    pub skipped: bool,
    pub removed_files: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewGroup {
    pub heading: &'static str,
    pub note: &'static str,
    pub paths: Vec<PathBuf>,
}

pub fn parse_specs(src: &str) -> Vec<Spec> {
    let mut specs = Vec::new();
    for line in src.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(class) = parts.next().and_then(parse_class) else {
            continue;
        };
        let Some(when) = parts.next().and_then(parse_when) else {
            continue;
        };
        let Some(template) = parts.next() else {
            continue;
        };
        if parts.next().is_some() {
            continue;
        }
        if !template.contains("{prefix}") && !template.contains("{home}") {
            continue;
        }
        specs.push(Spec {
            class,
            when,
            template: template.to_string(),
        });
    }
    specs
}

fn parse_class(raw: &str) -> Option<PathClass> {
    Some(match raw {
        "bin" => PathClass::Bin,
        "libdir" => PathClass::LibDir,
        "desktop" => PathClass::Desktop,
        "unit" => PathClass::Unit,
        "dropin" => PathClass::DropIn,
        "autostart" => PathClass::Autostart,
        "helper" => PathClass::Helper,
        "list" => PathClass::List,
        "manifest" => PathClass::Manifest,
        "licenses" => PathClass::Licenses,
        "data" => PathClass::Data,
        "config" => PathClass::Config,
        _ => return None,
    })
}

fn parse_when(raw: &str) -> Option<When> {
    match raw {
        "always" => Some(When::Always),
        "purge" => Some(When::Purge),
        _ => None,
    }
}

pub fn expand_template(template: &str, home: &Path, prefix: &Path) -> PathBuf {
    PathBuf::from(
        template
            .replace("{home}", &home.to_string_lossy())
            .replace("{prefix}", &prefix.to_string_lossy()),
    )
}

pub fn expanded_specs(home: &Path, prefix: &Path) -> Vec<(Spec, PathBuf)> {
    parse_specs(INSTALL_PATHS_SH)
        .into_iter()
        .map(|spec| {
            let path = expand_template(&spec.template, home, prefix);
            (spec, path)
        })
        .collect()
}

pub fn valid_package_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_alphanumeric() {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '+' | '_' | '-'))
}

pub fn parse_pacman_qo(text: &str) -> Option<String> {
    let line = text.lines().find(|line| line.contains(" is owned by "))?;
    let rest = line.split(" is owned by ").nth(1)?;
    let pkg = rest.split_whitespace().next()?;
    valid_package_name(pkg).then(|| pkg.to_string())
}

/// The owning package from `dpkg -S` output. Diversion lines
/// (`diversion by pkg from: …`, `local diversion …`) are skipped. A path
/// shared by several packages reads `pkg1, pkg2: /path`: the first is
/// used. A multiarch name (`pkg:amd64: /path`) gives `pkg`.
pub fn parse_dpkg_s(text: &str) -> Option<String> {
    let line = text.lines().find(|line| {
        let line = line.trim_start();
        line.contains(':')
            && !line.starts_with("diversion by ")
            && !line.starts_with("local diversion")
    })?;
    let owners = line.split(':').next()?;
    let pkg = owners.split(',').next()?.trim();
    valid_package_name(pkg).then(|| pkg.to_string())
}

pub fn probe_package_owner(path: &Path) -> Option<PackageOwner> {
    probe_package_owner_with(path, Path::new("pacman"), Path::new("dpkg"))
}

/// `pacman` and `dpkg` may be absolute paths. The app calls [`probe_package_owner`].
pub fn probe_package_owner_with(path: &Path, pacman: &Path, dpkg: &Path) -> Option<PackageOwner> {
    let target = path.display().to_string();
    if let Some(text) = command_stdout(pacman, &["-Qo".to_string(), target.clone()])
        && let Some(package) = parse_pacman_qo(&text)
    {
        return Some(PackageOwner {
            manager: PackageManager::Pacman,
            package,
        });
    }
    if let Some(text) = command_stdout(dpkg, &["-S".to_string(), target])
        && let Some(package) = parse_dpkg_s(&text)
    {
        return Some(PackageOwner {
            manager: PackageManager::Apt,
            package,
        });
    }
    None
}

fn command_stdout(cmd: &Path, args: &[String]) -> Option<String> {
    let out = Command::new(cmd).args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8(out.stdout).ok()
}

/// AppImage runtime mounts under `/tmp/.mount_*`, or the user launches the
/// `.AppImage` file itself. Either one is a script install.
pub fn is_appimage(exe: &Path) -> bool {
    let name = exe.file_name().unwrap_or_default().to_string_lossy();
    if name.ends_with(".AppImage") || name.ends_with(".appimage") {
        return true;
    }
    exe.components().any(|component| {
        component
            .as_os_str()
            .to_string_lossy()
            .starts_with(".mount_")
    })
}

/// Unit names from `systemd_units_to_disable` in install-paths.sh.
pub fn units_to_disable() -> Vec<String> {
    let Some(start) = INSTALL_PATHS_SH.find("systemd_units_to_disable()") else {
        return Vec::new();
    };
    let rest = &INSTALL_PATHS_SH[start..];
    let Some(marker) = rest.find("<<'EOF'") else {
        return Vec::new();
    };
    let body = &rest[marker + "<<'EOF'".len()..];
    let Some(end) = body.find("\nEOF") else {
        return Vec::new();
    };
    body[..end]
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_string)
        .collect()
}

pub fn prefix_from_gui(exe: &Path) -> Option<PathBuf> {
    if exe.file_name()? != "stat-tracker-gui" {
        return None;
    }
    let bin = exe.parent()?;
    if bin.file_name()? != "bin" {
        return None;
    }
    Some(bin.parent()?.to_path_buf())
}

pub fn decide(exe: &Path, home: &Path, owner: Option<PackageOwner>) -> InstallOrigin {
    // The package manager's answer about this binary wins.
    if let Some(owner) = owner {
        return InstallOrigin::Package {
            command: owner.remove_command(),
        };
    }
    if is_appimage(exe) {
        return InstallOrigin::Bootstrap {
            prefix: home.join(".local"),
        };
    }
    if let Some(prefix) = prefix_from_gui(exe) {
        // /usr and any other prefix outside the home folder is not removed.
        if prefix_within_home(&prefix, home) {
            return InstallOrigin::Bootstrap { prefix };
        }
    }
    InstallOrigin::Outside {
        exe: exe.to_path_buf(),
    }
}

fn prefix_within_home(prefix: &Path, home: &Path) -> bool {
    if contains_dotdot(prefix) || contains_dotdot(home) {
        return false;
    }
    let prefix = lexical(prefix);
    let home = lexical(home);
    prefix.starts_with(&home)
}

fn spec_path(home: &Path, prefix: &Path, class: PathClass) -> PathBuf {
    expanded_specs(home, prefix)
        .into_iter()
        .find(|(spec, _)| spec.class == class)
        .map(|(_, path)| path)
        .unwrap_or_default()
}

pub fn open_dialog(
    exe: &Path,
    home: &Path,
    owner: Option<PackageOwner>,
    data_dir: &Path,
) -> UninstallDialog {
    if !home_is_usable(home) {
        return UninstallDialog::Manual {
            detail: "Could not find your home folder. Nothing will be removed.".into(),
            command: None,
            paths: Vec::new(),
        };
    }
    let appimage = appimage_file(exe);
    match decide(exe, home, owner) {
        InstallOrigin::Bootstrap { prefix } => {
            let plan = removal_plan(home, &prefix, appimage.as_deref());
            UninstallDialog::Confirm {
                home: home.to_path_buf(),
                prefix,
                data_dir: data_dir.to_path_buf(),
                appimage: appimage.clone(),
                delete_data: false,
                fallback: plan.fallback,
            }
        }
        InstallOrigin::Package { command } => UninstallDialog::Manual {
            detail:
                "This copy was installed by your system package manager. Nothing will be removed."
                    .into(),
            command: Some(command),
            paths: Vec::new(),
        },
        InstallOrigin::Outside { exe } => {
            let outside_prefix =
                prefix_from_gui(&exe).filter(|prefix| !prefix_within_home(prefix, home));
            let mut paths = outside_prefix
                .as_ref()
                .map(|prefix| display_paths(home, prefix))
                .unwrap_or_default();
            if outside_prefix.is_some() && path_exists(&exe) && !paths.contains(&exe) {
                paths.push(exe.clone());
            }
            let detail = if outside_prefix.is_some() {
                "Remove it manually.".into()
            } else {
                "Nothing will be removed.".into()
            };
            UninstallDialog::Manual {
                detail,
                command: None,
                paths,
            }
        }
    }
}

fn appimage_file(exe: &Path) -> Option<PathBuf> {
    let name = exe.file_name()?.to_string_lossy();
    if name.ends_with(".AppImage") || name.ends_with(".appimage") {
        return Some(exe.to_path_buf());
    }
    None
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemovalPlan {
    /// True when no manifest exists and `files` is the fixed install list.
    pub fallback: bool,
    /// Exact files. Directories and `config.toml` are not included.
    pub files: Vec<PathBuf>,
}

/// Manifest entries when that file exists. Otherwise the fixed install list.
/// Never expands a directory or a glob. `extra` is the AppImage file, if any.
pub fn removal_plan(home: &Path, prefix: &Path, extra: Option<&Path>) -> RemovalPlan {
    let manifest = spec_path(home, prefix, PathClass::Manifest);
    let mut plan = if manifest.is_file() {
        let files = manifest_lines(home, prefix)
            .into_iter()
            .filter(|path| keep_exact_file(path, home, prefix))
            .collect();
        RemovalPlan {
            fallback: false,
            files,
        }
    } else {
        let mut files: Vec<PathBuf> = expanded_specs(home, prefix)
            .into_iter()
            .filter(|(spec, path)| {
                spec.when == When::Always
                    && !is_directory_class(spec.class)
                    && keep_exact_file(path, home, prefix)
            })
            .map(|(_, path)| path)
            .collect();
        if let Some(root) = license_dir(home, prefix) {
            for path in files_under(&root) {
                if keep_exact_file(&path, home, prefix) && !files.iter().any(|have| have == &path) {
                    files.push(path);
                }
            }
        }
        RemovalPlan {
            fallback: true,
            files,
        }
    };
    if let Some(extra) = extra
        && keep_exact_file(extra, home, prefix)
        && !plan.files.iter().any(|path| path == extra)
    {
        plan.files.push(extra.to_path_buf());
    }
    plan
}

/// Paths to show when this app will not delete anything.
fn display_paths(home: &Path, prefix: &Path) -> Vec<PathBuf> {
    let manifest = spec_path(home, prefix, PathClass::Manifest);
    let candidates = if manifest.is_file() {
        raw_manifest_lines(&manifest)
    } else {
        let mut paths: Vec<PathBuf> = expanded_specs(home, prefix)
            .into_iter()
            .filter(|(spec, _)| spec.when == When::Always && !is_directory_class(spec.class))
            .map(|(_, path)| path)
            .collect();
        if let Some(root) = license_dir(home, prefix) {
            for path in files_under(&root) {
                if !paths.iter().any(|have| have == &path) {
                    paths.push(path);
                }
            }
        }
        paths
    };
    candidates
        .into_iter()
        .filter(|path| !contains_dotdot(path) && path_exists(path))
        .collect()
}

fn keep_exact_file(path: &Path, home: &Path, prefix: &Path) -> bool {
    confined_path(path, home, prefix)
        && !is_config_toml(path)
        && !is_data_or_config_dir(path, home, prefix)
        && !too_broad(path, home)
}

/// Reject `..`, resolve the parent, and require the file to sit under the
/// home folder or the install prefix.
fn confined_path(path: &Path, home: &Path, prefix: &Path) -> bool {
    if !path.is_absolute() || contains_dotdot(path) || path_has_pattern(path) {
        return false;
    }
    let Some(parent) = path.parent() else {
        return false;
    };
    let Some(name) = path.file_name() else {
        return false;
    };
    if name.is_empty() || name == ".." || name == "." {
        return false;
    }
    let Ok(canon_parent) = fs::canonicalize(parent) else {
        return false;
    };
    let resolved = canon_parent.join(name);
    let home_root = fs::canonicalize(home).unwrap_or_else(|_| lexical(home));
    let prefix_root = fs::canonicalize(prefix).unwrap_or_else(|_| lexical(prefix));
    strictly_inside(&resolved, &home_root) || strictly_inside(&resolved, &prefix_root)
}

fn contains_dotdot(path: &Path) -> bool {
    let text = path.to_string_lossy();
    text.split(['/', '\\']).any(|part| part == "..")
        || path
            .components()
            .any(|component| matches!(component, Component::ParentDir))
}

fn strictly_inside(path: &Path, root: &Path) -> bool {
    path.strip_prefix(root)
        .is_ok_and(|rest| rest.components().next().is_some())
}

fn path_exists(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

fn path_has_pattern(path: &Path) -> bool {
    path.to_string_lossy()
        .chars()
        .any(|ch| matches!(ch, '*' | '?' | '['))
}

fn is_config_toml(path: &Path) -> bool {
    path.file_name().and_then(|name| name.to_str()) == Some("config.toml")
}

fn is_data_or_config_dir(path: &Path, home: &Path, prefix: &Path) -> bool {
    path == spec_path(home, prefix, PathClass::Data)
        || path == spec_path(home, prefix, PathClass::Config)
}

/// Home from the environment is empty when it cannot be found. `/` is not a
/// home folder. Uninstall refuses both.
pub fn home_is_usable(home: &Path) -> bool {
    !home.as_os_str().is_empty() && home.is_absolute() && home != Path::new("/") && home.is_dir()
}

/// The AppImage path from the environment counts only when this program is
/// actually an AppImage. A normal install must not pick up a leftover value.
pub fn appimage_override(exe: &Path, from_env: Option<PathBuf>) -> Option<PathBuf> {
    if !is_appimage(exe) {
        return None;
    }
    from_env.filter(|path| !path.as_os_str().is_empty())
}

pub fn preview(
    home: &Path,
    prefix: &Path,
    delete_data: bool,
    data_dir: &Path,
    extra: Option<&Path>,
) -> Vec<PreviewGroup> {
    let plan = removal_plan(home, prefix, extra);
    let files: Vec<PathBuf> = if plan.fallback {
        plan.files
            .iter()
            .filter(|path| path_exists(path))
            .cloned()
            .collect()
    } else {
        plan.files.clone()
    };
    let mut groups = vec![
        PreviewGroup {
            heading: "Files",
            note: if plan.fallback {
                "These are the files from the original install."
            } else {
                "These files will be removed."
            },
            paths: files,
        },
        PreviewGroup {
            heading: "Tracker service",
            note: "The tracker is stopped before anything is removed.",
            paths: vec![],
        },
    ];
    if plan
        .files
        .iter()
        .any(|path| path.ends_with("scuffed-stat-tracker.desktop"))
    {
        groups.push(PreviewGroup {
            heading: "Desktop entry and icon",
            note: "No separate icon file is removed.",
            paths: vec![],
        });
    }
    if let Some(seed) = own_name_seed_dir(data_dir, home, prefix) {
        groups.push(PreviewGroup {
            heading: "Crops of your own name",
            note: "Small pictures of your own in-game name, kept to find your row. Always removed.",
            paths: vec![seed],
        });
    }
    if delete_data {
        let data_note = if !confined_path(data_dir, home, prefix) {
            "This folder is outside your home folder, so it will be left in place."
        } else {
            "Only the tracker's saved games, debug images, and logs in this folder. Other files stay."
        };
        groups.push(PreviewGroup {
            heading: "Saved games",
            note: data_note,
            paths: vec![data_dir.to_path_buf()],
        });
        groups.push(PreviewGroup {
            heading: "Settings",
            note: "Settings, including the sync token.",
            paths: vec![spec_path(home, prefix, PathClass::Config)],
        });
    }
    groups
}

fn raw_manifest_lines(path: &Path) -> Vec<PathBuf> {
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    text.lines()
        .map(str::trim)
        .filter(|line| line.starts_with('/'))
        .map(PathBuf::from)
        .collect()
}

fn manifest_lines(home: &Path, prefix: &Path) -> Vec<PathBuf> {
    let path = spec_path(home, prefix, PathClass::Manifest);
    raw_manifest_lines(&path)
        .into_iter()
        .filter(|line| confined_path(line, home, prefix))
        .collect()
}

pub fn apply(req: &UninstallRequest) -> Result<UninstallReport, String> {
    apply_with_tracker_check(req, crate::daemon::is_daemon_running)
}

/// `tracker_alive` runs after `disable --now`. Production passes
/// [`crate::daemon::is_daemon_running`], which sees a process the GUI
/// started itself. Tests pass a stand-in so they do not need a live `/proc`.
fn apply_with_tracker_check(
    req: &UninstallRequest,
    tracker_alive: fn(&Path) -> bool,
) -> Result<UninstallReport, String> {
    if !home_is_usable(&req.home) {
        return Err("Could not find your home folder. Nothing was removed.".into());
    }
    let InstallOrigin::Bootstrap { prefix } = &req.origin else {
        return Ok(UninstallReport {
            skipped: true,
            removed_files: 0,
        });
    };
    if prefix != &req.prefix || !prefix_within_home(prefix, &req.home) {
        return Ok(UninstallReport {
            skipped: true,
            removed_files: 0,
        });
    }

    // Stop the service and any timer before any file is unlinked.
    stop_units(&req.systemctl, &req.home)?;
    // `disable --now` does not stop a tracker the GUI spawned outside the
    // unit. Leave every file in place while that process is still alive.
    if tracker_alive(&req.data_dir) {
        return Err(STILL_RUNNING.into());
    }

    let plan = removal_plan(&req.home, &req.prefix, req.appimage.as_deref());
    let mut removed: Vec<PathBuf> = Vec::new();
    let mut left: Vec<PathBuf> = plan.files.clone();
    let mut skipped: Vec<PathBuf> = Vec::new();
    while !left.is_empty() {
        let path = left[0].clone();
        match remove_exact_file(&path, &req.home, &req.prefix) {
            Ok(RemoveOutcome::Removed) => {
                removed.push(left.remove(0));
            }
            Ok(RemoveOutcome::Absent) => {
                left.remove(0);
            }
            Ok(RemoveOutcome::Skipped) => {
                skipped.push(left.remove(0));
            }
            Err(_) => {
                return Err(partial_message(&removed, &left));
            }
        }
    }
    if !skipped.is_empty() {
        return Err(partial_message(&removed, &skipped));
    }
    if let Err(still) = leftovers::remove_updater_leftovers(&req.home, &req.prefix) {
        left.push(still);
        return Err(partial_message(&removed, &left));
    }
    if let Some(lib_dir) = lib_dir(&req.home, &req.prefix) {
        rmdir_empty_tree(&lib_dir);
    }
    if let Some(dir) = license_dir(&req.home, &req.prefix) {
        rmdir_empty_tree(&dir);
        if let Some(parent) = dir
            .parent()
            .filter(|parent| parent.file_name().and_then(|name| name.to_str()) == Some("licenses"))
        {
            let _ = fs::remove_dir(parent);
        }
    }
    let _ = run_systemctl(&req.systemctl, &["--user", "daemon-reload"]);

    // The crops of the member's own name never outlive the program, kept
    // data or not.
    remove_own_name_seed(&req.data_dir, &req.home, &req.prefix);

    if req.delete_data {
        let config = spec_path(&req.home, &req.prefix, PathClass::Config);
        if let Err(still) = purge_saved_games(&req.data_dir, &req.home, &req.prefix) {
            left.push(still);
            return Err(partial_message(&removed, &left));
        }
        if let Err(still) = purge_settings(&config, &req.home, &req.prefix) {
            left.push(still);
            return Err(partial_message(&removed, &left));
        }
    }

    Ok(UninstallReport {
        skipped: false,
        removed_files: removed.len(),
    })
}

fn is_real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir() && !meta.file_type().is_symlink())
}

/// `<data_dir>/private/own-name` when it is there to remove: the crops of
/// the member's own in-game name that `reader = "new"` keeps to find the own
/// row. `None` when the saved-games folder is outside the home and install
/// folders, or when a part of the path is a link or not a folder.
fn own_name_seed_dir(data_dir: &Path, home: &Path, prefix: &Path) -> Option<PathBuf> {
    if !confined_path(data_dir, home, prefix) {
        return None;
    }
    let seed = stat_tracker::detect::own_row::seed_dir(data_dir);
    let private = seed.parent()?;
    (is_real_dir(data_dir) && is_real_dir(private) && is_real_dir(&seed)).then_some(seed)
}

/// Delete the own-name crops. They go on every uninstall, with the saved
/// games kept or not. A link on the way is not followed, and a `private`
/// folder that holds anything else stays.
fn remove_own_name_seed(data_dir: &Path, home: &Path, prefix: &Path) {
    let Some(seed) = own_name_seed_dir(data_dir, home, prefix) else {
        return;
    };
    let _ = fs::remove_dir_all(&seed);
    if let Some(private) = seed.parent() {
        let _ = fs::remove_dir(private);
    }
}

fn partial_message(removed: &[PathBuf], left: &[PathBuf]) -> String {
    let removed_text = plain_list(removed);
    let left_text = plain_list(left);
    if removed.is_empty() {
        format!("Uninstall stopped. Nothing was removed. Still there: {left_text}.")
    } else {
        format!("Uninstall stopped. Removed {removed_text}. Still there: {left_text}.")
    }
}

fn plain_list(paths: &[PathBuf]) -> String {
    if paths.is_empty() {
        return "nothing".into();
    }
    paths
        .iter()
        .map(|path| path.display().to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

const STOP_FAILED: &str = "Could not stop the tracker. Nothing was removed.";
const STILL_RUNNING: &str = "The tracker is still running. Nothing was removed.";
/// Internal only. `stop_units` turns this into success when no unit file exists.
const STOP_NOT_INSTALLED: &str = "systemctl-not-installed";

/// Spawn glitches and a unit that is briefly still active. `disable --now`
/// itself waits for the unit; this only covers a failed spawn or a second
/// look at `is-active`.
const STOP_ATTEMPTS: u32 = 6;
const STOP_PAUSE: Duration = Duration::from_millis(40);

fn stop_units(systemctl: &Path, home: &Path) -> Result<(), String> {
    for unit in units_to_disable() {
        match stop_one_unit(systemctl, &unit) {
            Ok(()) => {}
            Err(err) if err == STOP_NOT_INSTALLED => {
                // No systemctl binary. A confirmed-absent unit file means
                // nothing is installed to stop. Any other stat result (the
                // file is there, or the stat itself failed) refuses removal.
                if unit_file_is_absent(&user_unit_file(home)) {
                    return Ok(());
                }
                return Err(STOP_FAILED.into());
            }
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

fn user_unit_file(home: &Path) -> PathBuf {
    home.join(".config/systemd/user/scuffed-stat-tracker.service")
}

/// True only when the path is confirmed missing. A stat error is not absence.
fn unit_file_is_absent(path: &Path) -> bool {
    matches!(
        fs::symlink_metadata(path),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound
    )
}

fn stop_one_unit(systemctl: &Path, unit: &str) -> Result<(), String> {
    let mut saw_active = false;
    for attempt in 0..STOP_ATTEMPTS {
        if attempt > 0 {
            std::thread::sleep(STOP_PAUSE);
        }
        // `STOP_NOT_INSTALLED` propagates so `stop_units` can allow a
        // machine with no unit file through.
        let output = run_systemctl(systemctl, &["--user", "disable", "--now", unit])?;
        if output.status.success() || unit_is_missing(&output) {
            if unit == "scuffed-stat-tracker.service" && service_is_active(systemctl, unit) {
                saw_active = true;
                continue;
            }
            return Ok(());
        }
        if output_is_transient(&output) {
            continue;
        }
        return Err(STOP_FAILED.into());
    }
    if saw_active {
        Err(STILL_RUNNING.into())
    } else {
        Err(STOP_FAILED.into())
    }
}

/// `is-active` prints `active` only while the service is still up.
/// A missing binary, a missing unit, or any other answer is not active.
fn service_is_active(systemctl: &Path, unit: &str) -> bool {
    let Ok(active) = run_systemctl(systemctl, &["--user", "is-active", unit]) else {
        return false;
    };
    let state = String::from_utf8_lossy(&active.stdout);
    matches!(state.trim(), "active" | "activating" | "reloading")
}

fn unit_is_missing(output: &std::process::Output) -> bool {
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    let lower = text.to_ascii_lowercase();
    lower.contains("not found")
        || lower.contains("does not exist")
        || lower.contains("not loaded")
        || lower.contains("no such file")
        || lower.contains("failed to connect to bus")
        || lower.contains("not been booted with systemd")
        || lower.contains("no medium found")
        || lower.contains("failed to connect to user scope")
}

fn output_is_transient(output: &std::process::Output) -> bool {
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    let lower = text.to_ascii_lowercase();
    lower.contains("temporarily unavailable")
        || lower.contains("text file busy")
        || lower.contains("too many open files")
        || lower.contains("transaction is destructive")
        || lower.contains("connection timed out")
        || lower.contains("connection reset")
}

fn io_is_transient(err: &std::io::Error) -> bool {
    matches!(
        err.kind(),
        std::io::ErrorKind::Interrupted
            | std::io::ErrorKind::WouldBlock
            | std::io::ErrorKind::TimedOut
            | std::io::ErrorKind::ExecutableFileBusy
    ) || matches!(err.raw_os_error(), Some(10 | 11 | 23 | 24 | 26))
}

/// A one-component name is a PATH lookup. An absolute stand-in is present
/// only when its inode can be stat'd.
fn binary_is_present(path: &Path) -> bool {
    path.components().count() > 1 && fs::symlink_metadata(path).is_ok()
}

fn run_systemctl(bin: &Path, args: &[&str]) -> Result<std::process::Output, String> {
    for attempt in 0..STOP_ATTEMPTS {
        if attempt > 0 {
            std::thread::sleep(STOP_PAUSE);
        }
        match Command::new(bin).args(args).output() {
            Ok(output) => return Ok(output),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound && !binary_is_present(bin) => {
                return Err(STOP_NOT_INSTALLED.into());
            }
            Err(err) if io_is_transient(&err) || err.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(STOP_FAILED.into()),
        }
    }
    if binary_is_present(bin) {
        Err(STOP_FAILED.into())
    } else {
        Err(STOP_NOT_INSTALLED.into())
    }
}

fn lib_dir(home: &Path, prefix: &Path) -> Option<PathBuf> {
    let path = spec_path(home, prefix, PathClass::LibDir);
    if path.as_os_str().is_empty() {
        None
    } else {
        Some(path)
    }
}

fn is_directory_class(class: PathClass) -> bool {
    matches!(
        class,
        PathClass::LibDir | PathClass::Licenses | PathClass::Data | PathClass::Config
    )
}

fn license_dir(home: &Path, prefix: &Path) -> Option<PathBuf> {
    let path = spec_path(home, prefix, PathClass::Licenses);
    if path.as_os_str().is_empty() {
        None
    } else {
        Some(path)
    }
}

/// Files under `root`. Symlinks are listed and not followed.
fn files_under(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(meta) = fs::symlink_metadata(&dir) else {
            continue;
        };
        if !meta.is_dir() || meta.file_type().is_symlink() {
            continue;
        }
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(child) = fs::symlink_metadata(&path) else {
                continue;
            };
            if child.file_type().is_symlink() || child.is_file() {
                out.push(path);
            } else if child.is_dir() {
                stack.push(path);
            }
        }
    }
    out
}

enum RemoveOutcome {
    Removed,
    /// Not on disk, or a settings file this pass must leave alone.
    Absent,
    /// On disk, but a parent symlink means it was not removed.
    Skipped,
}

fn remove_exact_file(path: &Path, home: &Path, prefix: &Path) -> Result<RemoveOutcome, String> {
    if too_broad(path, home) || is_config_toml(path) {
        return Ok(RemoveOutcome::Absent);
    }
    let target = removal_target(path);
    if parent_is_symlink(path) || !parents_are_real(&target) {
        return Ok(if path_exists(path) || path_exists(&target) {
            RemoveOutcome::Skipped
        } else {
            RemoveOutcome::Absent
        });
    }
    if !confined_path(&target, home, prefix) && !confined_path(path, home, prefix) {
        return Ok(if path_exists(path) {
            RemoveOutcome::Skipped
        } else {
            RemoveOutcome::Absent
        });
    }
    let unlink = if path_exists(&target) { &target } else { path };
    match fs::symlink_metadata(unlink) {
        Ok(meta) if meta.file_type().is_symlink() || meta.is_file() => {
            fs::remove_file(unlink)
                .map_err(|err| format!("could not remove {}: {err}", unlink.display()))?;
            Ok(RemoveOutcome::Removed)
        }
        Ok(_) => Ok(RemoveOutcome::Absent),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(RemoveOutcome::Absent),
        Err(err) => Err(format!("could not read {}: {err}", unlink.display())),
    }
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

/// True when `child` is `dir` or sits inside it.
fn dir_contains(dir: &Path, child: &Path) -> bool {
    child == dir || child.starts_with(dir)
}

fn removal_target(path: &Path) -> PathBuf {
    let Some(parent) = path.parent() else {
        return path.to_path_buf();
    };
    let Some(name) = path.file_name() else {
        return path.to_path_buf();
    };
    fs::canonicalize(parent)
        .map(|canon| canon.join(name))
        .unwrap_or_else(|_| path.to_path_buf())
}

fn parent_is_symlink(path: &Path) -> bool {
    path.parent().is_some_and(|parent| {
        fs::symlink_metadata(parent).is_ok_and(|meta| meta.file_type().is_symlink())
    })
}

/// Delete only the tracker's own files inside `dir`. Never the folder when
/// it contains the install folder, the settings folder, or other files.
/// A symlink is not followed. Returns the path that is still present.
fn purge_saved_games(dir: &Path, home: &Path, prefix: &Path) -> Result<(), PathBuf> {
    if !confined_path(dir, home, prefix) {
        return Ok(());
    }
    let meta = match fs::symlink_metadata(dir) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(_) => return Err(dir.to_path_buf()),
    };
    if meta.file_type().is_symlink() {
        return Err(dir.to_path_buf());
    }
    if !meta.is_dir() {
        return Ok(());
    }
    let config = spec_path(home, prefix, PathClass::Config);
    let protected = dir_contains(dir, prefix) || dir_contains(dir, &config);
    let entries = fs::read_dir(dir).map_err(|_| dir.to_path_buf())?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !is_tracker_data_name(name) {
            continue;
        }
        let child = entry.path();
        let child_meta = fs::symlink_metadata(&child).map_err(|_| child.clone())?;
        if child_meta.file_type().is_symlink() {
            return Err(child);
        }
        if child_meta.is_dir() {
            fs::remove_dir_all(&child).map_err(|_| child)?;
        } else {
            fs::remove_file(&child).map_err(|_| child)?;
        }
    }
    if protected || is_broad_saved_folder(dir, home) {
        return Ok(());
    }
    let _ = fs::remove_dir(dir);
    Ok(())
}

fn purge_settings(dir: &Path, home: &Path, prefix: &Path) -> Result<(), PathBuf> {
    if !confined_path(dir, home, prefix) {
        return Ok(());
    }
    if dir_contains(dir, prefix) {
        return Ok(());
    }
    let meta = match fs::symlink_metadata(dir) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(_) => return Err(dir.to_path_buf()),
    };
    if meta.file_type().is_symlink() {
        return Err(dir.to_path_buf());
    }
    if !meta.is_dir() {
        return Ok(());
    }
    for name in ["config.toml", "session.env"] {
        let file = dir.join(name);
        if !path_exists(&file) {
            continue;
        }
        let meta = fs::symlink_metadata(&file).map_err(|_| file.clone())?;
        if meta.file_type().is_symlink() {
            return Err(file);
        }
        if fs::remove_file(&file).is_err() {
            return Err(file);
        }
    }
    let _ = fs::remove_dir(dir);
    Ok(())
}

fn rmdir_empty_tree(dir: &Path) {
    let Ok(meta) = fs::symlink_metadata(dir) else {
        return;
    };
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return;
    }
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let child = entry.path();
            if child.is_dir() {
                rmdir_empty_tree(&child);
            }
        }
    }
    let _ = fs::remove_dir(dir);
}

fn too_broad(path: &Path, home: &Path) -> bool {
    path == Path::new("/") || path == home || path.as_os_str().is_empty()
}

fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn parents_are_real(path: &Path) -> bool {
    let mut current = path.parent();
    while let Some(dir) = current {
        if dir.as_os_str().is_empty() || dir == Path::new("/") {
            break;
        }
        if let Ok(meta) = fs::symlink_metadata(dir)
            && meta.file_type().is_symlink()
        {
            return false;
        }
        current = dir.parent();
    }
    true
}

pub fn view<'a>(dialog: &'a UninstallDialog, busy: bool) -> Element<'a, Message> {
    let card = match dialog {
        UninstallDialog::Confirm {
            home,
            prefix,
            delete_data,
            data_dir,
            appimage,
            ..
        } => confirm_card(
            home,
            prefix,
            data_dir,
            appimage.as_deref(),
            *delete_data,
            busy,
        ),
        UninstallDialog::Manual {
            command,
            detail,
            paths,
        } => manual_card(detail, command.as_deref(), paths),
    };
    let mut backdrop = theme::BG;
    backdrop.a = 0.88;
    opaque(
        container(card)
            .padding(28)
            .center(Fill)
            .style(move |_theme| container::Style {
                background: Some(iced::Background::Color(backdrop)),
                ..container::Style::default()
            }),
    )
}

fn confirm_card<'a>(
    home: &'a Path,
    prefix: &'a Path,
    data_dir: &'a Path,
    appimage: Option<&'a Path>,
    delete_data: bool,
    busy: bool,
) -> Element<'a, Message> {
    let mut body = column![
        text("Uninstall Scuffed Stat Tracker")
            .size(SIZE_FEATURED)
            .font(FONT_EXTRABOLD)
            .color(TEXT),
        text("These files will be removed. The tracker is stopped first.")
            .size(SIZE_META)
            .font(FONT_MEDIUM)
            .color(TEXT_2),
    ]
    .spacing(8)
    .width(Fill);

    for group in preview(home, prefix, delete_data, data_dir, appimage) {
        body = body.push(group_block(&group));
    }

    let config = spec_path(home, prefix, PathClass::Config);
    body = body.push(
        checkbox(delete_data)
            .label("Also delete saved games and settings")
            .on_toggle(Message::ToggleUninstallData)
            .size(18)
            .text_size(SIZE_BODY)
            .font(FONT_SEMIBOLD)
            .style(checkbox_style),
    );
    body = body.push(
        wrap_text(format!(
            "{}\nSaved games, debug images, and logs.\n{}\nSettings, including the sync token.",
            data_dir.display(),
            config.display()
        ))
        .size(SIZE_LABEL)
        .font(FONT_MEDIUM)
        .color(TEXT_3),
    );

    let cancel = button(
        text("Cancel")
            .size(SIZE_META)
            .font(FONT_SEMIBOLD)
            .color(TEXT),
    )
    .padding(Padding::from([8, 16]))
    .style(theme::ghost_btn())
    .on_press(Message::DismissUninstall);
    let mut confirm = button(
        text(if busy { "Uninstalling..." } else { "Uninstall" })
            .size(SIZE_META)
            .font(FONT_SEMIBOLD)
            .color(theme::danger_ink(true)),
    )
    .padding(Padding::from([8, 16]))
    .style(theme::danger_btn(true));
    if !busy {
        confirm = confirm.on_press(Message::ConfirmUninstall);
    }

    body = body.push(row![cancel, confirm].spacing(8).align_y(Alignment::Center));

    dialog_shell(guttered_area(body, Fill))
}

fn manual_card<'a>(
    detail: &'a str,
    command: Option<&'a str>,
    paths: &'a [PathBuf],
) -> Element<'a, Message> {
    let mut body = column![
        text("Uninstall")
            .size(SIZE_FEATURED)
            .font(FONT_EXTRABOLD)
            .color(TEXT),
        text(detail).size(SIZE_BODY).font(FONT_MEDIUM).color(TEXT_2),
    ]
    .spacing(10)
    .width(Fill);

    for path in paths {
        body = body.push(
            wrap_text(path.display().to_string())
                .size(SIZE_LABEL)
                .font(FONT_MEDIUM)
                .color(TEXT_2),
        );
    }

    if let Some(command) = command {
        body = body.push(
            wrap_text(command)
                .size(SIZE_BODY)
                .font(FONT_SEMIBOLD)
                .color(theme::ACCENT),
        );
        body = body.push(
            button(text("Copy").size(SIZE_META).font(FONT_SEMIBOLD).color(TEXT))
                .padding(Padding::from([8, 16]))
                .style(theme::ghost_btn())
                .on_press(Message::CopyUninstallCmd),
        );
    }

    body = body.push(
        button(
            text("Close")
                .size(SIZE_META)
                .font(FONT_SEMIBOLD)
                .color(theme::ON_ACCENT),
        )
        .padding(Padding::from([8, 16]))
        .style(theme::chip(true))
        .on_press(Message::DismissUninstall),
    );
    dialog_shell(body.into())
}

fn group_block(group: &PreviewGroup) -> Element<'static, Message> {
    let (heading, note, paths) = (group.heading, group.note, &group.paths);
    let mut col = column![text(heading).size(SIZE_TITLE).font(FONT_BOLD).color(TEXT)]
        .spacing(4)
        .width(Fill);
    if !note.is_empty() {
        col = col.push(text(note).size(SIZE_LABEL).font(FONT_MEDIUM).color(TEXT_3));
    }
    for path in paths {
        col = col.push(
            wrap_text(path.display().to_string())
                .size(SIZE_LABEL)
                .font(FONT_MEDIUM)
                .color(TEXT_2),
        );
    }
    col.into()
}

fn dialog_shell<'a>(body: Element<'a, Message>) -> Element<'a, Message> {
    container(body)
        .padding(24)
        .width(Length::Fixed(640.0))
        .max_height(560.0)
        .style(theme::surface_panel)
        .into()
}

pub(crate) fn checkbox_style(
    _theme: &iced::Theme,
    status: iced::widget::checkbox::Status,
) -> iced::widget::checkbox::Style {
    let selected = matches!(
        status,
        iced::widget::checkbox::Status::Active { is_checked: true }
            | iced::widget::checkbox::Status::Hovered { is_checked: true }
            | iced::widget::checkbox::Status::Disabled { is_checked: true }
    );
    iced::widget::checkbox::Style {
        background: iced::Background::Color(if selected { theme::ACCENT } else { theme::BG }),
        icon_color: TEXT,
        border: iced::Border {
            color: if selected {
                theme::ACCENT
            } else {
                theme::BORDER
            },
            width: 1.0,
            radius: 4.0.into(),
        },
        text_color: Some(TEXT),
    }
}

#[cfg(test)]
#[path = "uninstall_tests.rs"]
mod tests;
