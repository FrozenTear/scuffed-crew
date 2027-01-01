//! What Uninstall shows for this copy of the app.

use std::path::{Path, PathBuf};

use crate::uninstall::{
    PackageOwner, UninstallDialog, appimage_override, open_dialog, probe_package_owner,
};

pub(crate) fn dialog(home: &Path, data_dir: &Path) -> UninstallDialog {
    dialog_for(
        &std::env::current_exe().unwrap_or_default(),
        home,
        data_dir,
        std::env::var_os("APPIMAGE").map(PathBuf::from),
        probe_package_owner,
    )
}

/// `own_exe` is what `current_exe` says. After an update it ends in
/// ` (deleted)`; the install is at the path without that.
fn dialog_for(
    own_exe: &Path,
    home: &Path,
    data_dir: &Path,
    appimage_env: Option<PathBuf>,
    owner: impl FnOnce(&Path) -> Option<PackageOwner>,
) -> UninstallDialog {
    let exe = crate::instance::relaunch_path(own_exe);
    let owner = owner(&exe);
    let mut dialog = open_dialog(&exe, home, owner, data_dir);
    if let UninstallDialog::Confirm { appimage, .. } = &mut dialog
        && appimage.is_none()
    {
        *appimage = appimage_override(&exe, appimage_env);
    }
    dialog
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "Nothing will be removed." was the answer until the app restarted.
    #[test]
    fn an_updated_app_still_finds_its_own_install() {
        let home = tempfile::tempdir().unwrap();
        let bin = home.path().join(".local/bin");
        std::fs::create_dir_all(&bin).unwrap();
        let installed = bin.join("stat-tracker-gui");
        let mut asked = None;
        let dialog = dialog_for(
            &bin.join("stat-tracker-gui (deleted)"),
            home.path(),
            &home.path().join("data"),
            None,
            |exe| {
                asked = Some(exe.to_path_buf());
                None
            },
        );
        assert_eq!(asked, Some(installed), "the package manager's question");
        match dialog {
            UninstallDialog::Confirm { prefix, .. } => {
                assert_eq!(prefix, home.path().join(".local"));
            }
            other => panic!("{other:?}"),
        }
    }
}
