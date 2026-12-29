//! When the companion rebuilds the Matchup model.
//!
//! Rebuild only when an input the page depends on changed: the snapshot,
//! the page, the live companion stage, whether that stage is still
//! current, the live unfinished game, the season selection in
//! `ui_state.json`, `seasons.json`, the bans reader switch, and the
//! confirmed HUD hero file.

use std::path::Path;
use std::time::{Duration, SystemTime};

use chrono::Utc;

use crate::overlay::DEFAULT_SESSION_WINDOW_SECS;
use crate::overlay_bans_refresh::StageKey;
use crate::overlay_pages::{Page, PageState};

/// Inputs that change what Matchup draws.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchupRefreshKey {
    pub snapshot_mtime: Option<SystemTime>,
    pub page: Page,
    pub stage: Option<StageKey>,
    pub stage_current: bool,
    pub lock_carry_open: bool,
    pub daemon_pid: Option<u32>,
    pub active_game_mtime: Option<SystemTime>,
    pub active_game_live: bool,
    pub ui_state_mtime: Option<SystemTime>,
    pub seasons_mtime: Option<SystemTime>,
    pub reader_on: bool,
    pub hud_hero_mtime: Option<SystemTime>,
}

impl MatchupRefreshKey {
    pub fn read(
        data_dir: &Path,
        snapshot_mtime: Option<SystemTime>,
        pages: &PageState,
        now: i64,
        poll: Duration,
        reader_on: bool,
    ) -> Self {
        let stage = live_stage(data_dir);
        let stage_current = stage
            .as_ref()
            .is_some_and(|s| stat_tracker::companion_stage::stage_is_current(s.seen, now, poll));
        let lock_carry_open = live_stage_full(data_dir).as_ref().is_some_and(|s| {
            crate::overlay_matchup::lock_carry_open(s, active_game_opened_at(data_dir))
        });
        Self {
            snapshot_mtime,
            page: pages.page,
            stage,
            stage_current,
            lock_carry_open,
            daemon_pid: crate::overlay_matchup::live_daemon_pid(data_dir),
            active_game_mtime: file_mtime(&data_dir.join("active_game.json")),
            active_game_live: crate::overlay::live_active_game_key(
                data_dir,
                DEFAULT_SESSION_WINDOW_SECS,
                Utc::now(),
            )
            .is_some(),
            ui_state_mtime: file_mtime(&crate::seasons::ui_state_path(data_dir)),
            seasons_mtime: file_mtime(&crate::seasons::cache_path(data_dir)),
            reader_on,
            hud_hero_mtime: file_mtime(&data_dir.join("companion_hud_hero.json")),
        }
    }
}

fn live_stage_full(data_dir: &Path) -> Option<stat_tracker::companion_stage::CompanionStage> {
    let pid = crate::overlay_matchup::live_daemon_pid(data_dir)?;
    stat_tracker::companion_stage::read_companion_stage(data_dir, pid)
}

fn active_game_opened_at(data_dir: &Path) -> Option<chrono::DateTime<Utc>> {
    let bytes = std::fs::read(data_dir.join("active_game.json")).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let raw = v.get("opened_at")?.as_str()?;
    chrono::DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|dt| dt.with_timezone(&Utc))
}

fn live_stage(data_dir: &Path) -> Option<StageKey> {
    let stage = live_stage_full(data_dir)?;
    Some(StageKey {
        kind: format!("{:?}", stage.kind),
        maps: stage.maps,
        seen: stage.seen,
    })
}

fn file_mtime(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}
