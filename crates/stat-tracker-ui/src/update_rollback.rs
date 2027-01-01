//! The installed programs and their bundled libraries, saved before an
//! in-app update so a failed one can put them back.
//!
//! install.sh puts its own files back too, but not after a SIGKILL (the
//! install timeout), and not when it fails after the new programs loaded.

use std::io;
use std::path::{Path, PathBuf};

/// Binaries the installer replaces under `PREFIX/bin`.
pub(crate) const ROLLBACK_BINARIES: &[&str] = &["scuffed-stat-tracker", "stat-tracker-gui"];

/// Bundled libraries and helpers, under `PREFIX`. Only the installer writes here.
const LIB_TREE: &str = "lib/scuffed-stat-tracker";

/// What [`SavedInstall::take`] copied. Paths are relative to the prefix.
pub(crate) struct SavedInstall {
    backup: PathBuf,
    binaries: Vec<&'static str>,
    libs: Vec<PathBuf>,
}

impl SavedInstall {
    /// Copy the installed programs and libraries into `backup`.
    pub(crate) fn take(prefix: &Path, backup: &Path) -> io::Result<Self> {
        std::fs::create_dir_all(backup)?;
        let mut binaries = Vec::new();
        for name in ROLLBACK_BINARIES {
            let live = prefix.join("bin").join(name);
            if live.is_file() {
                copy_with_dirs(&live, &backup.join("bin").join(name))?;
                binaries.push(*name);
            }
        }
        let libs = lib_files(prefix)?;
        for lib in &libs {
            copy_with_dirs(&prefix.join(lib), &backup.join(lib))?;
        }
        Ok(Self {
            backup: backup.to_path_buf(),
            binaries,
            libs,
        })
    }

    /// Put the saved files back when `install` failed, and say so in its
    /// message. Also returns whether that worked. The tracker itself has to
    /// be saved for a rollback to restart anything.
    pub(crate) fn restore_if_failed(
        &self,
        prefix: &Path,
        install: Result<String, String>,
    ) -> (Result<String, String>, bool) {
        let msg = match install {
            Err(msg) if self.has_tracker() => msg,
            other => return (other, false),
        };
        match self.restore(prefix) {
            Ok(()) => {
                tracing::warn!(error = %msg, "update failed: previous version restored");
                let msg = format!("{msg} The previous version was put back.");
                (Err(msg), true)
            }
            Err(e) => {
                let msg = format!("{msg} Putting the previous version back failed too: {e}.");
                (Err(msg), false)
            }
        }
    }

    fn has_tracker(&self) -> bool {
        self.binaries.contains(&"scuffed-stat-tracker")
    }

    /// Put every saved file back, and remove libraries the failed install
    /// added: nothing else would list them for the uninstaller.
    fn restore(&self, prefix: &Path) -> io::Result<()> {
        for lib in &self.libs {
            replace_file(&self.backup.join(lib), &prefix.join(lib))?;
        }
        for lib in lib_files(prefix)? {
            if !self.libs.contains(&lib) {
                std::fs::remove_file(prefix.join(lib))?;
            }
        }
        for name in &self.binaries {
            let rel = Path::new("bin").join(name);
            replace_file(&self.backup.join(&rel), &prefix.join(&rel))?;
        }
        Ok(())
    }
}

fn copy_with_dirs(src: &Path, dest: &Path) -> io::Result<()> {
    if let Some(dir) = dest.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::copy(src, dest).map(|_| ())
}

/// Through a temp file and a rename, so a half-written file is never at the
/// live path.
fn replace_file(src: &Path, dest: &Path) -> io::Result<()> {
    let name = dest.file_name().unwrap_or_default().to_string_lossy();
    let tmp = dest.with_file_name(format!(".{name}.rollback"));
    let done = copy_with_dirs(src, &tmp).and_then(|()| std::fs::rename(&tmp, dest));
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

/// Regular files under [`LIB_TREE`], relative to `prefix`. Empty without the
/// folder. Links are not followed and not listed.
fn lib_files(prefix: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut dirs = vec![PathBuf::from(LIB_TREE)];
    while let Some(dir) = dirs.pop() {
        let entries = match std::fs::read_dir(prefix.join(&dir)) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        for entry in entries {
            let entry = entry?;
            let kind = entry.file_type()?;
            let path = dir.join(entry.file_name());
            if kind.is_dir() {
                dirs.push(path);
            } else if kind.is_file() {
                files.push(path);
            }
        }
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn write(prefix: &Path, rel: &str, body: &str) {
        let path = prefix.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }

    fn read(prefix: &Path, rel: &str) -> String {
        std::fs::read_to_string(prefix.join(rel)).unwrap()
    }

    const TESS4: &str = "lib/scuffed-stat-tracker/ocr/libtesseract.so.4";
    const LEPT: &str = "lib/scuffed-stat-tracker/ocr/liblept.so.5";

    #[test]
    fn restore_puts_programs_and_libraries_back() {
        let prefix = tempfile::tempdir().unwrap();
        let prefix = prefix.path();
        for name in ROLLBACK_BINARIES {
            write(prefix, &format!("bin/{name}"), "old");
        }
        write(prefix, TESS4, "old");
        write(prefix, LEPT, "old");
        write(prefix, "lib/other.so", "not ours");
        let mode = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(prefix.join(LEPT), mode).unwrap();
        let backup = tempfile::tempdir().unwrap();
        let saved = SavedInstall::take(prefix, &backup.path().join("previous")).unwrap();
        assert!(saved.has_tracker());

        // The update replaced one library, removed one and added one.
        write(prefix, "bin/scuffed-stat-tracker", "new");
        write(prefix, LEPT, "new");
        std::fs::remove_file(prefix.join(TESS4)).unwrap();
        let tess5 = "lib/scuffed-stat-tracker/ocr/libtesseract.so.5";
        write(prefix, tess5, "new");

        saved.restore(prefix).unwrap();
        assert_eq!(read(prefix, "bin/scuffed-stat-tracker"), "old");
        assert_eq!(read(prefix, LEPT), "old");
        assert_eq!(read(prefix, TESS4), "old");
        assert!(!prefix.join(tess5).exists());
        assert_eq!(read(prefix, "lib/other.so"), "not ours");
        let mode = std::fs::metadata(prefix.join(LEPT)).unwrap().permissions();
        assert_eq!(mode.mode() & 0o777, 0o755);
        let ocr = std::fs::read_dir(prefix.join("lib/scuffed-stat-tracker/ocr")).unwrap();
        assert_eq!(ocr.count(), 2, "no temp file is left");
    }

    #[test]
    fn an_install_without_bundled_libraries_is_saved_too() {
        let prefix = tempfile::tempdir().unwrap();
        write(prefix.path(), "bin/stat-tracker-gui", "old");
        let backup = tempfile::tempdir().unwrap();
        let saved = SavedInstall::take(prefix.path(), backup.path()).unwrap();
        assert!(!saved.has_tracker());
        write(prefix.path(), "bin/stat-tracker-gui", "new");
        saved.restore(prefix.path()).unwrap();
        assert_eq!(read(prefix.path(), "bin/stat-tracker-gui"), "old");
    }
}
