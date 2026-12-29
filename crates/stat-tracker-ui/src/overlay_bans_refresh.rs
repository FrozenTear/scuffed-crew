//! When the companion rebuilds the Bans and picks model.
//!
//! Rebuild only when the snapshot mtime, the page, More maps, the
//! companion stage, or the remembered locked map changed. A 250 ms tick
//! that sees the same five keeps the last model.

use std::path::Path;
use std::time::SystemTime;

use crate::overlay_pages::{Page, PageState};

/// Inputs that change what Bans and picks draws.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BansRefreshKey {
    pub snapshot_mtime: Option<SystemTime>,
    pub page: Page,
    pub more_maps_open: bool,
    pub stage: Option<StageKey>,
    /// Remembered locked map for this game, from [`stat_tracker::companion_game::locked_map`].
    pub remembered_map: Option<String>,
}

/// The live companion stage fields the bans card reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageKey {
    pub kind: String,
    pub maps: Vec<String>,
    pub seen: i64,
}

impl BansRefreshKey {
    pub fn read(data_dir: &Path, snapshot_mtime: Option<SystemTime>, pages: &PageState) -> Self {
        Self {
            snapshot_mtime,
            page: pages.page,
            more_maps_open: pages.more_maps_open,
            stage: live_stage(data_dir),
            remembered_map: stat_tracker::companion_game::locked_map(
                data_dir,
                chrono::Utc::now().timestamp(),
            ),
        }
    }
}

fn live_stage(data_dir: &Path) -> Option<StageKey> {
    let pid = crate::daemon::read_pid(data_dir)?;
    let stage = stat_tracker::companion_stage::read_companion_stage(data_dir, pid)?;
    Some(StageKey {
        kind: format!("{:?}", stage.kind),
        maps: stage.maps,
        seen: stage.seen,
    })
}
