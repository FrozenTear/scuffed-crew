//! The ScreenCast restore token file (`screencast-restore-token`, 0600,
//! tmp + fsync + rename).

use std::path::{Path, PathBuf};

pub(super) const TOKEN_FILE: &str = "screencast-restore-token";

/// Window-mode restore token. A rejected window token deletes only this file.
pub(super) const WINDOW_TOKEN_FILE: &str = super::window::WINDOW_TOKEN_FILE;

pub(super) fn token_file(mode: crate::config::CaptureMode) -> &'static str {
    if mode.is_window() {
        WINDOW_TOKEN_FILE
    } else {
        TOKEN_FILE
    }
}

/// True when the monitor restore token is on disk. The bytes are not logged.
pub fn restore_token_saved(data_dir: &Path) -> bool {
    read_token(data_dir).is_some()
}

pub(crate) fn restore_token_saved_for(data_dir: &Path, mode: crate::config::CaptureMode) -> bool {
    read_named(data_dir, token_file(mode)).is_some()
}

/// Either mode's token. Capture now uses this for its "quit the game" line.
pub fn any_restore_token_saved(data_dir: &Path) -> bool {
    restore_token_saved(data_dir) || read_named(data_dir, WINDOW_TOKEN_FILE).is_some()
}

#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn token_path(data_dir: &Path) -> PathBuf {
    named_path(data_dir, TOKEN_FILE)
}

fn named_path(data_dir: &Path, file: &str) -> PathBuf {
    data_dir.join(file)
}

/// The temp file [`write_token`] renames over the token file.
fn named_tmp_path(data_dir: &Path, file: &str) -> PathBuf {
    data_dir.join(format!("{file}.tmp"))
}

#[cfg_attr(not(test), allow(dead_code))]
fn token_tmp_path(data_dir: &Path) -> PathBuf {
    named_tmp_path(data_dir, TOKEN_FILE)
}

/// Delete the saved restore token and its temp file, so the next share asks
/// for permission again. A file that is not there is not an error. Both
/// files are tried even when the first fails; the first error is returned.
///
/// Only call this while the daemon is stopped: a running share would write
/// a new token when the portal hands one out.
fn remove_named(data_dir: &Path, file: &str) -> std::io::Result<()> {
    let mut first_err = None;
    for path in [named_path(data_dir, file), named_tmp_path(data_dir, file)] {
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                first_err.get_or_insert(e);
            }
        }
    }
    first_err.map_or(Ok(()), Err)
}

pub fn remove_restore_token(data_dir: &Path) -> std::io::Result<()> {
    let mut first_err = None;
    for file in [TOKEN_FILE, WINDOW_TOKEN_FILE] {
        if let Err(err) = remove_named(data_dir, file) {
            first_err.get_or_insert(err);
        }
    }
    first_err.map_or(Ok(()), Err)
}

/// Delete one mode's token. The other mode's file stays.
pub(super) fn remove_mode_token(
    data_dir: &Path,
    mode: crate::config::CaptureMode,
) -> std::io::Result<()> {
    remove_named(data_dir, token_file(mode))
}

fn read_named(data_dir: &Path, file: &str) -> Option<String> {
    let text = std::fs::read_to_string(named_path(data_dir, file)).ok()?;
    let token = text.trim();
    if token.is_empty() {
        None
    } else {
        Some(token.to_string())
    }
}

pub(super) fn read_token(data_dir: &Path) -> Option<String> {
    read_named(data_dir, TOKEN_FILE)
}

pub(super) fn read_token_for(data_dir: &Path, mode: crate::config::CaptureMode) -> Option<String> {
    read_named(data_dir, token_file(mode))
}

#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn write_token(data_dir: &Path, token: &str) {
    write_named(data_dir, TOKEN_FILE, token);
}

pub(super) fn write_token_for(data_dir: &Path, mode: crate::config::CaptureMode, token: &str) {
    write_named(data_dir, token_file(mode), token);
}

fn write_named(data_dir: &Path, file: &str, token: &str) {
    if token.is_empty() {
        return;
    }
    let path = named_path(data_dir, file);
    let tmp = named_tmp_path(data_dir, file);
    let _ = std::fs::remove_file(&tmp);
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let Ok(mut out) = options.open(&tmp) else {
        return;
    };
    if out.write_all(token.as_bytes()).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return;
    }
    let _ = out.sync_all();
    drop(out);
    if std::fs::rename(&tmp, &path).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remove_restore_token_deletes_the_token_and_its_tmp() {
        let dir = tempfile::tempdir().expect("tempdir");
        write_token(dir.path(), "abc");
        std::fs::write(token_tmp_path(dir.path()), "half").unwrap();
        assert!(restore_token_saved(dir.path()));

        remove_restore_token(dir.path()).expect("remove");
        assert!(!token_path(dir.path()).exists());
        assert!(!token_tmp_path(dir.path()).exists());
        // Nothing left to remove is fine.
        remove_restore_token(dir.path()).expect("second remove");
    }

    #[test]
    fn a_rejected_window_token_leaves_the_monitor_token() {
        let dir = tempfile::tempdir().expect("tempdir");
        write_token(dir.path(), "monitor");
        write_token_for(dir.path(), crate::config::CaptureMode::Window, "window");
        remove_mode_token(dir.path(), crate::config::CaptureMode::Window).expect("window");
        assert_eq!(read_token(dir.path()).as_deref(), Some("monitor"));
        assert!(read_token_for(dir.path(), crate::config::CaptureMode::Window).is_none());
        assert!(token_path(dir.path()).exists());
        assert!(!named_path(dir.path(), WINDOW_TOKEN_FILE).exists());
    }

    #[test]
    fn forgetting_permission_deletes_both_mode_tokens() {
        let dir = tempfile::tempdir().expect("tempdir");
        write_token(dir.path(), "monitor");
        write_token_for(dir.path(), crate::config::CaptureMode::Window, "window");
        remove_restore_token(dir.path()).expect("both");
        assert!(!any_restore_token_saved(dir.path()));
    }

    #[test]
    fn remove_restore_token_still_removes_the_tmp_when_the_token_fails() {
        let dir = tempfile::tempdir().expect("tempdir");
        // A directory at the token path makes remove_file fail.
        std::fs::create_dir(token_path(dir.path())).unwrap();
        std::fs::write(token_tmp_path(dir.path()), "half").unwrap();

        remove_restore_token(dir.path()).expect_err("token path is a directory");
        assert!(!token_tmp_path(dir.path()).exists());
    }
}
