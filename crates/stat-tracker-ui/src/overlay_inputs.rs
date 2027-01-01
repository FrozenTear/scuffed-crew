//! The files the companion's 250 ms tick draws from: `live_snapshot.json`,
//! `config.toml`, `ui_state.json` and `seasons.json`.
//!
//! Each tick looks at the file facts only. A file is read and parsed again
//! when they changed, and the parsed game list is shared by every page.

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use scuffed_types::Season;
use stat_tracker::config::Config;

use crate::companion_keys::PageKeys;
use crate::model::{Game, SeasonSel};
use crate::{seasons, snapshot};

/// What tells one version of a file from the next. The inode catches a
/// rename into place, the size a write in the same clock tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stamp {
    modified: Option<SystemTime>,
    len: u64,
    inode: u64,
}

fn stamp(path: &Path) -> Option<Stamp> {
    let meta = std::fs::metadata(path).ok()?;
    Some(Stamp {
        modified: meta.modified().ok(),
        len: meta.len(),
        inode: meta.ino(),
    })
}

/// A value parsed from one file, and the file it was parsed from.
pub(crate) struct Watched<T> {
    path: Option<PathBuf>,
    seen: Option<Stamp>,
    pub(crate) value: T,
}

impl<T> Watched<T> {
    fn new(path: Option<PathBuf>, load: impl FnOnce() -> T) -> Self {
        // The facts are taken before the read, so a write that lands during
        // it is read again on the next tick.
        let seen = path.as_deref().and_then(stamp);
        Self {
            path,
            seen,
            value: load(),
        }
    }

    /// Read the file again when it changed. True when it did.
    fn refresh(&mut self, load: impl FnOnce() -> T) -> bool {
        let now = self.path.as_deref().and_then(stamp);
        if now == self.seen {
            return false;
        }
        self.seen = now;
        self.value = load();
        true
    }

    fn mtime(&self) -> Option<SystemTime> {
        self.seen.and_then(|s| s.modified)
    }
}

/// The parsed game list, and the parser's error when it did not parse.
pub(crate) struct GameList {
    pub(crate) games: Vec<Game>,
    pub(crate) unreadable: Option<String>,
}

/// The `ui_state.json` fields the companion draws.
pub(crate) struct UiChoices {
    pub(crate) hotkey_hint: Option<String>,
    pub(crate) keys: PageKeys,
    season: Option<SeasonSel>,
}

pub(crate) struct OverlayInputs {
    data_dir: PathBuf,
    pub(crate) list: Watched<GameList>,
    pub(crate) config: Watched<Config>,
    pub(crate) ui: Watched<UiChoices>,
    pub(crate) seasons: Watched<Vec<Season>>,
}

impl OverlayInputs {
    pub(crate) fn load(data_dir: &Path) -> Self {
        Self {
            data_dir: data_dir.to_path_buf(),
            list: Watched::new(Some(data_dir.join("live_snapshot.json")), || {
                load_list(data_dir)
            }),
            config: Watched::new(Config::config_path().ok(), load_config),
            ui: Watched::new(Some(seasons::ui_state_path(data_dir)), || load_ui(data_dir)),
            seasons: Watched::new(Some(seasons::cache_path(data_dir)), || {
                seasons::load_cache(data_dir).seasons
            }),
        }
    }

    /// Read again what changed. True when anything did. A fixture's game
    /// list is fixed at launch.
    pub(crate) fn refresh(&mut self, fixture: bool) -> bool {
        let dir = &self.data_dir;
        let list = !fixture && self.list.refresh(|| load_list(dir));
        let config = self.config.refresh(load_config);
        let ui = self.ui.refresh(|| load_ui(dir));
        let seasons = self.seasons.refresh(|| seasons::load_cache(dir).seasons);
        list || config || ui || seasons
    }

    pub(crate) fn season(&self) -> SeasonSel {
        seasons::resolve_selection(self.ui.value.season.clone(), &self.seasons.value)
    }

    pub(crate) fn snapshot_mtime(&self) -> Option<SystemTime> {
        self.list.mtime()
    }
}

fn load_config() -> Config {
    Config::load().unwrap_or_default()
}

fn load_list(data_dir: &Path) -> GameList {
    let loaded = snapshot::load_with_status(data_dir);
    GameList {
        games: snapshot::games_from_snapshot(&loaded.snapshot),
        unreadable: loaded.unreadable,
    }
}

fn load_ui(data_dir: &Path) -> UiChoices {
    UiChoices {
        hotkey_hint: seasons::load_overlay_hotkey(data_dir).footer_hint(),
        keys: crate::companion_keys::load_page_keys(data_dir),
        season: seasons::load_ui_state(data_dir),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_read_again_only_after_it_changed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let read = |path: &Path| std::fs::read_to_string(path).unwrap_or_default();
        let mut watched = Watched::new(Some(path.clone()), || read(&path));
        assert!(!watched.refresh(|| panic!("no file, and none appeared")));

        std::fs::write(&path, "one").unwrap();
        assert!(watched.refresh(|| read(&path)));
        assert_eq!(watched.value, "one");
        assert!(!watched.refresh(|| panic!("an unchanged file was read again")));

        // A replaced file with the old size and the old time still counts.
        let old = std::fs::metadata(&path).unwrap().modified().unwrap();
        let tmp = dir.path().join("config.tmp");
        std::fs::write(&tmp, "two").unwrap();
        let file = std::fs::File::options().write(true).open(&tmp).unwrap();
        file.set_modified(old).unwrap();
        std::fs::rename(&tmp, &path).unwrap();
        assert!(watched.refresh(|| read(&path)));
        assert_eq!(watched.value, "two");

        std::fs::remove_file(&path).unwrap();
        assert!(watched.refresh(|| read(&path)));
        assert_eq!(watched.value, "");
    }
}
