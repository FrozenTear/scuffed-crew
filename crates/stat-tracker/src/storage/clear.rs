//! "Delete all local match data": every entry of the data folder that holds
//! games goes ([`Holds`]), whether the store opens or not. The rest stays.
//! Files only: nothing here reaches the website.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::data_files::{Holds, LEARNED_DIRS, PRIVATE_DIR, child_matches, data_file};

use super::idle_vacuum::SWAP_MARKER_FILE;
use super::maintain::STORE_DIR_NAME;

/// What a clear could not delete, and why.
#[derive(Debug, Default)]
pub struct NotDeleted(Vec<(PathBuf, String)>);

impl std::fmt::Display for NotDeleted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Some data could not be deleted. Still there: ")?;
        for (at, (path, why)) in self.0.iter().enumerate() {
            let sep = if at == 0 { "" } else { ", " };
            write!(f, "{sep}{} ({why})", path.display())?;
        }
        f.write_str(".")
    }
}

impl std::error::Error for NotDeleted {}

impl NotDeleted {
    /// The names in `dir`. None when it is missing or not a folder.
    fn names_in(&mut self, dir: &Path) -> Vec<String> {
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(e) => {
                if !matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) {
                    self.0.push((dir.into(), e.to_string()));
                }
                return Vec::new();
            }
        };
        let mut names = Vec::new();
        for entry in entries {
            match entry {
                Ok(entry) => names.extend(entry.file_name().into_string().ok()),
                Err(e) => self.0.push((dir.into(), e.to_string())),
            }
        }
        names
    }

    /// Delete `path`, a file or a whole folder. A link is not followed: what
    /// it points to may hold games, so it is reported, not removed.
    fn delete(&mut self, path: &Path) {
        let deleted = match std::fs::symlink_metadata(path) {
            Ok(meta) if meta.is_symlink() => {
                self.0.push((path.into(), "a link, not followed".into()));
                return;
            }
            Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(path),
            Ok(_) => std::fs::remove_file(path),
            Err(e) => Err(e),
        };
        if let Err(e) = deleted
            && e.kind() != ErrorKind::NotFound
        {
            self.0.push((path.into(), e.to_string()));
        }
    }
}

/// Delete the game data in `data_dir`. `store_is_open`: the caller has
/// emptied the live store and still holds it, so its folder stays. Goes on
/// after a failure and returns everything that is still there.
pub(super) fn delete_game_files(data_dir: &Path, store_is_open: bool) -> Result<(), NotDeleted> {
    let mut left = NotDeleted::default();
    // First: the marker names a backup the next open would put back.
    left.delete(&data_dir.join(SWAP_MARKER_FILE));
    for name in left.names_in(data_dir) {
        if name == SWAP_MARKER_FILE || (store_is_open && name == STORE_DIR_NAME) {
            continue;
        }
        let path = data_dir.join(&name);
        match data_file(&name).map(|entry| entry.holds) {
            Some(Holds::Games) => left.delete(&path),
            Some(Holds::GamesIn(_)) if path.is_symlink() => left.delete(&path),
            Some(Holds::GamesIn(ours)) => {
                for child in left.names_in(&path) {
                    if ours.iter().any(|pattern| child_matches(pattern, &child)) {
                        left.delete(&path.join(child));
                    }
                }
                // Only an empty folder goes: the rest is not ours to delete.
                let _ = std::fs::remove_dir(&path);
            }
            Some(Holds::Other) | None => {}
        }
    }
    if left.0.is_empty() { Ok(()) } else { Err(left) }
}

/// Delete the pictures the tracker learned of the member's name and hero
/// portraits. Anything else in their `private` folder stays.
pub fn delete_learned_pictures(data_dir: &Path) -> Result<(), NotDeleted> {
    let mut left = NotDeleted::default();
    let private = data_dir.join(PRIVATE_DIR);
    if private.is_symlink() {
        left.delete(&private);
    } else {
        for dir in LEARNED_DIRS {
            left.delete(&private.join(dir));
        }
        // Only when nothing else is in it.
        let _ = std::fs::remove_dir(&private);
    }
    if left.0.is_empty() { Ok(()) } else { Err(left) }
}

/// The store owner lock, tried for up to a second: a child process started
/// while this process had the store open keeps the lock until its exec.
fn owner_lock(
    data_dir: &Path,
) -> Result<super::StoreDirLock, Box<dyn std::error::Error + Send + Sync>> {
    for _ in 0..50 {
        match super::lock_owner_file(data_dir) {
            Err(e) if super::is_store_busy(e.as_ref()) => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            lock => return lock,
        }
    }
    super::lock_owner_file(data_dir)
}

/// Delete the game data and the store folder. For a store that does not open,
/// and for one that was emptied and closed: SurrealKV keeps the text of
/// deleted rows in its files. A store another tracker has open stays.
pub fn force_clear_data_dir(data_dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    // Held to the end, so no tracker opens the store half deleted.
    let _owner = match owner_lock(data_dir) {
        Err(e) if super::is_store_busy(e.as_ref()) => return Err(e),
        lock => lock.ok(),
    };
    delete_game_files(data_dir, false)?;
    tracing::info!("force-cleared data directory");
    Ok(())
}
