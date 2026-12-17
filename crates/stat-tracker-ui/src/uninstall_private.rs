//! The member's private pictures under `<data_dir>/private`: the own-name
//! crops and the HUD hero portrait pictures. They are removed on every
//! uninstall, with the saved games kept or not. A link on the way is not
//! followed.

use std::fs;
use std::path::{Path, PathBuf};

use super::{confined_path, is_real_dir};

/// The uninstall dialog's group for `<data_dir>/private/hud-own-hero`.
pub(crate) const HUD_HERO_HEADING: &str = "Your hero portrait pictures";

/// `dir`, a folder under `<data_dir>/private`, when it is there to remove.
/// `None` when the saved-games folder is outside the home and install
/// folders, or when a part of the path is a link or not a folder.
pub(super) fn private_dir_to_remove(
    data_dir: &Path,
    home: &Path,
    prefix: &Path,
    dir: PathBuf,
) -> Option<PathBuf> {
    if !confined_path(data_dir, home, prefix) {
        return None;
    }
    let private = dir.parent()?;
    (is_real_dir(data_dir) && is_real_dir(private) && is_real_dir(&dir)).then_some(dir)
}

/// `<data_dir>/private/own-name` when it is there to remove: the crops of
/// the member's own in-game name that `reader = "new"` keeps to find the own
/// row ([`private_dir_to_remove`]).
pub(super) fn own_name_seed_dir(data_dir: &Path, home: &Path, prefix: &Path) -> Option<PathBuf> {
    let seed = stat_tracker::detect::own_row::seed_dir(data_dir);
    private_dir_to_remove(data_dir, home, prefix, seed)
}

/// `<data_dir>/private/hud-own-hero` when it is there to remove: the
/// pictures of the member's HUD hero portrait that the opt-in Read my hero
/// from the HUD learns ([`private_dir_to_remove`]).
pub(super) fn hud_own_hero_dir(data_dir: &Path, home: &Path, prefix: &Path) -> Option<PathBuf> {
    let dir = stat_tracker::detect::hud_own_hero::cache_dir(data_dir);
    private_dir_to_remove(data_dir, home, prefix, dir)
}

/// Delete `dir` (from [`private_dir_to_remove`]), then its `private`
/// folder when that is left empty.
pub(super) fn remove_private_dir(dir: Option<PathBuf>) {
    let Some(dir) = dir else {
        return;
    };
    let _ = fs::remove_dir_all(&dir);
    if let Some(private) = dir.parent() {
        let _ = fs::remove_dir(private);
    }
}

/// Delete the member's private pictures: the own-name crops and the HUD
/// hero portrait pictures. They go on every uninstall, with the saved
/// games kept or not. A link on the way is not followed, and a `private`
/// folder that holds anything else stays.
pub(super) fn remove_private_pictures(data_dir: &Path, home: &Path, prefix: &Path) {
    remove_private_dir(own_name_seed_dir(data_dir, home, prefix));
    remove_private_dir(hud_own_hero_dir(data_dir, home, prefix));
}
